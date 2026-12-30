//! What stands between the application and files, folders and addresses it has no reason to trust.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

/// Close what the process never needs, before anything else runs: libraries come from the application's own folder or from System32,
/// never from the current folder, the PATH or another computer.
pub fn harden() {
    #[cfg(windows)]
    unsafe {
        use windows::core::w;
        use windows::Win32::System::LibraryLoader::{
            SetDefaultDllDirectories, SetDllDirectoryW, LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
        };
        use windows::Win32::System::Threading::{
            ProcessImageLoadPolicy, SetProcessMitigationPolicy,
        };
        let _ = SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_DEFAULT_DIRS);
        let _ = SetDllDirectoryW(w!(""));
        // bit 0: no images from other computers; bit 1: none that a low-integrity program wrote; bit 2: System32 first
        let flags: u32 = 0b111;
        let _ = SetProcessMitigationPolicy(
            ProcessImageLoadPolicy,
            std::ptr::from_ref(&flags).cast(),
            std::mem::size_of_val(&flags),
        );
    }
}

/// A program of Windows by its full path, so that one of the same name lying elsewhere is never started in its place.
pub fn system_program(name: &str) -> PathBuf {
    #[cfg(windows)]
    {
        use windows::Win32::System::SystemInformation::{
            GetSystemDirectoryW, GetWindowsDirectoryW,
        };
        let mut buf = [0u16; 512];
        let n = unsafe {
            if name == "explorer.exe" {
                GetWindowsDirectoryW(Some(&mut buf))
            } else {
                GetSystemDirectoryW(Some(&mut buf))
            }
        } as usize;
        if n > 0 && n < buf.len() {
            return Path::new(&String::from_utf16_lossy(&buf[..n])).join(name);
        }
    }
    PathBuf::from(name)
}

/// The interface shows its own pages and nothing else: a link to anywhere is not followed.
pub fn own_page(scheme: &str, host: Option<&str>, port: Option<u16>) -> bool {
    match (scheme, host) {
        ("tauri", Some("localhost")) => true,
        ("http" | "https", Some("tauri.localhost")) => port.is_none(),
        ("http", Some("localhost")) => cfg!(debug_assertions) && port == Some(1420),
        _ => false,
    }
}

/// The computer a path leads to, when that is not this one. `Err` for the ways of naming devices, which no audio file needs.
fn computer(path: &str) -> Result<Option<String>, String> {
    let p = path.trim_start().replace('/', "\\");
    let Some(rest) = p.strip_prefix(r"\\") else {
        return Ok(None);
    };
    let refused = || Err(format!("{path} is not the path of a file"));
    let rest = if let Some(long) = rest.strip_prefix(r"?\") {
        let b = long.as_bytes();
        if b.len() > 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
            return Ok(None);
        }
        match (long.get(..4), long.get(4..)) {
            (Some(unc), Some(r)) if unc.eq_ignore_ascii_case(r"UNC\") => r.to_string(),
            _ => return refused(),
        }
    } else {
        rest.to_string()
    };
    let host = rest.split('\\').next().unwrap_or("").to_lowercase();
    if host.is_empty() || host == "." || host == "?" {
        return refused();
    }
    Ok(Some(host))
}

/// The other computers that `paths` would connect to, apart from the one that `file` itself is on.
pub fn strangers<'a>(
    file: &Path,
    paths: impl Iterator<Item = &'a str>,
) -> Result<BTreeSet<String>, String> {
    let home = computer(&file.display().to_string()).ok().flatten();
    let mut out = BTreeSet::new();
    for p in paths {
        if let Some(c) = computer(p)?.filter(|c| home.as_ref() != Some(c)) {
            out.insert(c);
        }
    }
    Ok(out)
}

/// Asked before a file that was opened makes the application connect to other computers. Windows signs in to a computer the moment
/// a path on it is looked at, so a file from a stranger could otherwise collect the user's sign-in just by being opened.
pub fn ask_first(
    app: &tauri::AppHandle,
    file: &Path,
    paths: &mut dyn Iterator<Item = &str>,
) -> Result<(), String> {
    static AGREED: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
    let mut new = strangers(file, paths)?;
    let mut agreed = AGREED.lock().unwrap_or_else(|e| e.into_inner());
    new.retain(|c| !agreed.contains(c));
    if new.is_empty() {
        return Ok(());
    }
    // what a file calls a computer is shown, but not at any length
    let mut names: Vec<String> = (new.iter().take(5))
        .map(|c| c.chars().filter(|c| !c.is_control()).take(60).collect())
        .collect();
    if new.len() > names.len() {
        names.push(format!("and {} more", new.len() - names.len()));
    }
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let yes = app
        .dialog()
        .message(format!(
            "{name} uses audio on another computer:\n\n{}\n\nConnect only if you know it.",
            names.join("\n")
        ))
        .title("Vyomdhvani")
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::OkCancelCustom(
            "Connect".into(),
            "Don't open".into(),
        ))
        .blocking_show();
    if !yes {
        return Err(format!("{name} was not opened"));
    }
    agreed.extend(new);
    Ok(())
}

/// Read a text file that should be small. A file that is not is refused before it takes memory.
pub fn read_small(path: &Path, most: u64) -> Result<String, String> {
    use std::io::Read;
    let f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    if !f.metadata().map_err(|e| e.to_string())?.is_file() {
        return Err("it is not a file".into());
    }
    let mut text = String::new();
    let n = (f.take(most + 1).read_to_string(&mut text)).map_err(|e| e.to_string())?;
    if n as u64 > most {
        return Err("it is too large".into());
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_to_another_computer_is_known_however_it_is_written() {
        for p in [
            r"\\nas\music\a.wav",
            "//nas/music/a.wav",
            r"/\NAS\music\a.wav",
            r"\\?\UNC\nas\music\a.wav",
            r"//?/unc/nas/music/a.wav",
            r"  \\nas\music\a.wav",
        ] {
            assert_eq!(computer(p).unwrap().as_deref(), Some("nas"), "{p}");
        }
        assert_eq!(
            computer(r"\\evil@SSL\dav\a.wav").unwrap().as_deref(),
            Some("evil@ssl")
        );
        for p in [r"C:\Music\a.wav", r"\\?\C:\Music\a.wav", "Media/a.wav", ""] {
            assert_eq!(computer(p).unwrap(), None, "{p}");
        }
        for p in [r"\\.\pipe\x", r"\\?\GLOBALROOT\Device\x", r"\\", "//./COM1"] {
            assert!(computer(p).is_err(), "{p}");
        }
        assert!(computer("\\\\?\\é\u{4f60}\u{597d}x").is_err());
    }

    #[test]
    fn a_file_may_use_the_computer_it_is_on() {
        let paths = [r"\\nas\music\a.wav", r"\\other\x.wav", r"D:\b.wav"];
        let at = |f: &str| strangers(Path::new(f), paths.into_iter()).unwrap();
        assert_eq!(
            at(r"\\NAS\projects\song.vydsession")
                .into_iter()
                .collect::<Vec<_>>(),
            ["other"]
        );
        assert_eq!(at(r"C:\song.vydsession").len(), 2);
        assert!(strangers(Path::new("x"), [r"\\.\pipe\x"].into_iter()).is_err());
    }

    #[test]
    fn only_the_pages_of_the_application_are_shown() {
        assert!(own_page("tauri", Some("localhost"), None));
        assert!(own_page("http", Some("tauri.localhost"), None));
        for (s, h) in [
            ("https", "example.com"),
            ("http", "tauri.localhost.example.com"),
            ("file", ""),
            ("data", ""),
            ("javascript", ""),
        ] {
            assert!(!own_page(s, Some(h), None), "{s} {h}");
        }
        assert!(!own_page("http", Some("tauri.localhost"), Some(8080)));
    }

    #[cfg(windows)]
    #[test]
    fn programs_of_windows_are_started_from_where_windows_keeps_them() {
        for name in ["explorer.exe", "cmd.exe"] {
            let p = system_program(name);
            assert!(p.is_absolute() && p.is_file(), "{p:?}");
        }
    }

    #[test]
    fn a_file_that_should_be_small_is_not_read_when_it_is_not() {
        let p = std::env::temp_dir().join(format!("vyom-guard-{}", std::process::id()));
        std::fs::write(&p, "0123456789").unwrap();
        assert_eq!(read_small(&p, 10).unwrap(), "0123456789");
        assert!(read_small(&p, 9).is_err());
        assert!(read_small(&std::env::temp_dir(), 9).is_err());
        let _ = std::fs::remove_file(p);
    }
}
