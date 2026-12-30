//! What Setup does to the machine: extract and verify the application, register it with Windows, and take it away again.
//!
//! Everything here is per-user (HKCU, %LOCALAPPDATA%), so no administrator rights are needed. Nothing outside the install
//! folder, Vyomdhvani's own registry keys, its shortcuts and (on request) its saved data is ever touched, and audio files
//! are never read or removed.

use flate2::read::ZlibDecoder;
use flate2::Crc;
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use winreg::enums::*;
use winreg::RegKey;

pub const PRODUCT: &str = "Vyomdhvani";
pub const PUBLISHER: &str = "Deadserpent Studios";
pub const EXE: &str = "Vyomdhvani.exe";
pub const SETUP_COPY: &str = "Vyomdhvani Setup.exe";
pub const BUNDLE_ID: &str = "dev.vyomdhvani.studio";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const UNINST: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Vyomdhvani";
const WEBVIEW2: &str =
    r"Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";
/// Offered for association. MP3 and MP4 stay with the user's music player.
const EXTS: [&str; 7] = ["wav", "flac", "aif", "aiff", "ogg", "opus", "m4a"];
/// The application's own files: always opened with it, whatever is chosen for audio.
const PROJECTS: [&str; 2] = ["vyom", "vydsession"];

static PAYLOAD: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/payload.bin"));

// ------------------------------------------------------------------------------------------ the payload

#[derive(Deserialize, Clone, Debug)]
pub struct FileEntry {
    pub path: String,
    pub size: u64,
    pub crc: u32,
}

#[derive(Deserialize, Clone, Debug)]
pub struct Manifest {
    pub version: String,
    pub files: Vec<FileEntry>,
    pub total: u64,
}

/// The manifest and the offset where the compressed files begin.
pub fn manifest() -> Option<(Manifest, usize)> {
    if PAYLOAD.len() < 12 || &PAYLOAD[..8] != b"VYOMPAY1" {
        return None;
    }
    let n = u32::from_le_bytes(PAYLOAD[8..12].try_into().ok()?) as usize;
    let m: Manifest = serde_json::from_slice(PAYLOAD.get(12..12 + n)?).ok()?;
    Some((m, 12 + n))
}

// ------------------------------------------------------------------------------------------ state

#[derive(Serialize, Default, Clone)]
pub struct Info {
    pub installed: bool,
    pub version: String,
    pub dir: String,
    pub size_mb: u64,
    pub desktop: bool,
    pub start_menu: bool,
    pub assoc: bool,
    pub payload_version: String,
    /// 1 when this Setup is newer than the installed version, 0 when the same, -1 when older
    pub compare: i32,
    pub default_dir: String,
    pub payload_mb: u64,
    pub has_payload: bool,
    pub webview2: bool,
}

#[derive(Deserialize, Clone, Debug)]
pub struct Options {
    pub dir: String,
    pub desktop: bool,
    pub start_menu: bool,
    pub assoc: bool,
    /// "install", "update", "repair" or "modify"
    pub mode: String,
}

pub type Progress<'a> = &'a mut dyn FnMut(u32, &str, &str);

fn hkcu() -> RegKey {
    RegKey::predef(HKEY_CURRENT_USER)
}

fn expand(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(a) = rest.find('%') {
        out.push_str(&rest[..a]);
        match rest[a + 1..].find('%') {
            Some(b) => {
                let name = &rest[a + 1..a + 1 + b];
                out.push_str(&std::env::var(name).unwrap_or_default());
                rest = &rest[a + b + 2..];
            }
            None => {
                out.push_str(&rest[a..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// Desktop and Start Menu folders as the user has them (they are often redirected to OneDrive).
fn shell_folder(name: &str, fallback: &str) -> PathBuf {
    let key = hkcu()
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Explorer\User Shell Folders")
        .ok();
    let v: Option<String> = key.and_then(|k| k.get_value(name).ok());
    PathBuf::from(expand(&v.unwrap_or_else(|| fallback.to_string())))
}

fn desktop_lnk() -> PathBuf {
    shell_folder("Desktop", r"%USERPROFILE%\Desktop").join(format!("{PRODUCT}.lnk"))
}

fn start_lnk() -> PathBuf {
    shell_folder(
        "Programs",
        r"%APPDATA%\Microsoft\Windows\Start Menu\Programs",
    )
    .join(format!("{PRODUCT}.lnk"))
}

pub fn default_dir() -> String {
    format!(
        r"{}\{PRODUCT}",
        std::env::var("LOCALAPPDATA").unwrap_or_else(|_| r"C:\Users\Public".into())
    )
}

pub fn webview2_installed() -> bool {
    let has = |hive: RegKey, path: &str| {
        hive.open_subkey(path)
            .ok()
            .and_then(|k| k.get_value::<String, _>("pv").ok())
            .is_some_and(|v| !v.is_empty() && v != "0.0.0.0")
    };
    has(hkcu(), WEBVIEW2)
        || has(
            RegKey::predef(HKEY_LOCAL_MACHINE),
            &format!(
                r"SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{}",
                &WEBVIEW2[WEBVIEW2.rfind('\\').unwrap() + 1..]
            ),
        )
}

pub fn installed_dir() -> Option<PathBuf> {
    let k = hkcu().open_subkey(UNINST).ok()?;
    let dir: String = k.get_value("InstallLocation").ok()?;
    let p = PathBuf::from(dir.trim_matches('"'));
    (p.join(EXE).exists() || p.join(SETUP_COPY).exists()).then_some(p)
}

fn semver(v: &str) -> (u64, u64, u64) {
    let mut it = v
        .split(|c: char| !c.is_ascii_digit())
        .filter(|s| !s.is_empty())
        .map(|s| s.parse::<u64>().unwrap_or(0));
    (
        it.next().unwrap_or(0),
        it.next().unwrap_or(0),
        it.next().unwrap_or(0),
    )
}

pub fn info() -> Info {
    let m = manifest();
    let mut i = Info {
        default_dir: default_dir(),
        has_payload: m.is_some(),
        payload_version: m
            .as_ref()
            .map(|m| m.0.version.clone())
            .unwrap_or_else(|| VERSION.to_string()),
        payload_mb: m.as_ref().map(|m| m.0.total / 1_000_000).unwrap_or(0),
        webview2: webview2_installed(),
        ..Default::default()
    };
    if let Some(dir) = installed_dir() {
        i.installed = true;
        i.dir = dir.display().to_string();
        if let Ok(k) = hkcu().open_subkey(UNINST) {
            i.version = k.get_value("DisplayVersion").unwrap_or_default();
            let kb: u32 = k.get_value("EstimatedSize").unwrap_or(0);
            i.size_mb = kb as u64 / 1024;
        }
        i.compare = match semver(&i.payload_version).cmp(&semver(&i.version)) {
            std::cmp::Ordering::Greater => 1,
            std::cmp::Ordering::Equal => 0,
            std::cmp::Ordering::Less => -1,
        };
        i.desktop = desktop_lnk().exists();
        i.start_menu = start_lnk().exists();
        i.assoc = hkcu()
            .open_subkey(r"Software\Classes\.flac")
            .ok()
            .and_then(|k| k.get_value::<String, _>("").ok())
            .is_some_and(|v| v == "Vyomdhvani.flac");
    }
    i
}

// ------------------------------------------------------------------------------------------ the running application

pub fn app_running(dir: &Path) -> bool {
    !crate::win32::pids_running(&dir.join(EXE)).is_empty()
}

/// Close the running application the way a user would, give it a few seconds to finish, and end it only if it has not gone.
pub fn close_app(dir: &Path) {
    crate::win32::close_process(&dir.join(EXE), 4000);
}

// ------------------------------------------------------------------------------------------ shortcuts and associations

fn make_shortcut(lnk: &Path, target: &Path, work: &Path) -> Result<(), String> {
    if let Some(p) = lnk.parent() {
        let _ = fs::create_dir_all(p);
    }
    crate::win32::create_shortcut(lnk, target, work, "Vyomdhvani - spatial audio workstation")?;
    lnk.exists()
        .then_some(())
        .ok_or_else(|| format!("could not create the shortcut {}", lnk.display()))
}

#[link(name = "shell32")]
extern "system" {
    fn SHChangeNotify(
        event: i32,
        flags: u32,
        a: *const core::ffi::c_void,
        b: *const core::ffi::c_void,
    );
}

fn notify_assoc() {
    unsafe { SHChangeNotify(0x0800_0000, 0, std::ptr::null(), std::ptr::null()) };
}

/// Make the application the one that opens `exts`.
fn assoc_set(dir: &Path, exts: &[&str]) -> Result<(), String> {
    let exe = dir.join(EXE).display().to_string();
    let classes = hkcu()
        .create_subkey(r"Software\Classes")
        .map_err(|e| e.to_string())?
        .0;
    for ext in exts {
        let class = format!("Vyomdhvani.{ext}");
        let (k, _) = classes
            .create_subkey(format!(".{ext}"))
            .map_err(|e| e.to_string())?;
        let prev: String = k.get_value("").unwrap_or_default();
        if prev != class {
            let _ = k.set_value(format!("{class}_backup"), &prev);
        }
        k.set_value("", &class).map_err(|e| e.to_string())?;
        let (c, _) = classes.create_subkey(&class).map_err(|e| e.to_string())?;
        let what = match PROJECTS.contains(ext) {
            true => format!("{PRODUCT} project"),
            false => format!("{} audio file", ext.to_uppercase()),
        };
        c.set_value("", &what).map_err(|e| e.to_string())?;
        classes
            .create_subkey(format!(r"{class}\DefaultIcon"))
            .map_err(|e| e.to_string())?
            .0
            .set_value("", &format!("\"{exe}\",0"))
            .map_err(|e| e.to_string())?;
        let (o, _) = classes
            .create_subkey(format!(r"{class}\shell\open"))
            .map_err(|e| e.to_string())?;
        o.set_value("", &format!("Open with {PRODUCT}"))
            .map_err(|e| e.to_string())?;
        classes
            .create_subkey(format!(r"{class}\shell\open\command"))
            .map_err(|e| e.to_string())?
            .0
            .set_value("", &format!("\"{exe}\" \"%1\""))
            .map_err(|e| e.to_string())?;
    }
    register_capabilities()?;
    notify_assoc();
    Ok(())
}

const CAPABILITIES: &str = r"Software\Vyomdhvani\Capabilities";

/// Windows 10 and 11 keep the user's own choice of default app (UserChoice) and will not let an installer overwrite it. What an
/// installer can do is declare what the application is able to open: with these keys it is listed under Settings, Default apps, where
/// the user can make it the default for a type with one click.
fn register_capabilities() -> Result<(), String> {
    let (cap, _) = hkcu()
        .create_subkey(CAPABILITIES)
        .map_err(|e| e.to_string())?;
    cap.set_value("ApplicationName", &PRODUCT)
        .map_err(|e| e.to_string())?;
    cap.set_value("ApplicationDescription", &"Spatial audio workstation")
        .map_err(|e| e.to_string())?;
    let (types, _) = cap
        .create_subkey("FileAssociations")
        .map_err(|e| e.to_string())?;
    for ext in EXTS.iter().chain(&PROJECTS) {
        types
            .set_value(format!(".{ext}"), &format!("Vyomdhvani.{ext}"))
            .map_err(|e| e.to_string())?;
    }
    let (reg, _) = hkcu()
        .create_subkey(r"Software\RegisteredApplications")
        .map_err(|e| e.to_string())?;
    reg.set_value(PRODUCT, &CAPABILITIES)
        .map_err(|e| e.to_string())
}

fn unregister_capabilities() {
    if let Ok(reg) =
        hkcu().open_subkey_with_flags(r"Software\RegisteredApplications", KEY_ALL_ACCESS)
    {
        let _ = reg.delete_value(PRODUCT);
    }
    let _ = hkcu().delete_subkey_all(r"Software\Vyomdhvani");
}

/// Undo an association only where it still points at us, so a type the user gave to another player is left alone.
fn assoc_unset(exts: &[&str]) {
    let Ok(classes) = hkcu().open_subkey_with_flags(r"Software\Classes", KEY_ALL_ACCESS) else {
        return;
    };
    for ext in exts {
        let class = format!("Vyomdhvani.{ext}");
        if let Ok(k) = classes.open_subkey_with_flags(format!(".{ext}"), KEY_ALL_ACCESS) {
            let cur: String = k.get_value("").unwrap_or_default();
            if cur == class {
                let backup: String = k.get_value(format!("{class}_backup")).unwrap_or_default();
                if backup.is_empty() {
                    let _ = k.delete_value("");
                } else {
                    let _ = k.set_value("", &backup);
                }
            }
            let _ = k.delete_value(format!("{class}_backup"));
        }
        let _ = classes.delete_subkey_all(&class);
    }
    unregister_capabilities();
    notify_assoc();
}

// ------------------------------------------------------------------------------------------ install

fn stage_of(path: &str) -> (&'static str, &'static str) {
    if path == EXE {
        ("application", "Installing application")
    } else if path == "phonon.dll" || path.starts_with("hrtf/") {
        ("audio", "Installing audio components")
    } else {
        ("resources", "Installing resources and documentation")
    }
}

fn crc_of(path: &Path) -> Result<(u64, u32), String> {
    let mut f = File::open(path).map_err(|e| e.to_string())?;
    let (mut crc, mut buf, mut size) = (Crc::new(), vec![0u8; 256 * 1024], 0u64);
    loop {
        let n = f.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        crc.update(&buf[..n]);
        size += n as u64;
    }
    Ok((size, crc.sum()))
}

/// Check every installed file against the manifest this Setup carries, plus the registration and the web runtime.
pub fn verify(dir: &Path) -> Vec<String> {
    let mut problems = Vec::new();
    let Some((m, _)) = manifest() else {
        return vec!["this copy of Setup has no file list to check against".into()];
    };
    for f in &m.files {
        let p = dir.join(&f.path);
        match crc_of(&p) {
            Err(_) => problems.push(format!("{}: missing", f.path)),
            Ok((size, crc)) if size != f.size || crc != f.crc => {
                problems.push(format!("{}: damaged", f.path))
            }
            Ok(_) => {}
        }
    }
    match hkcu()
        .open_subkey(UNINST)
        .and_then(|k| k.get_value::<String, _>("DisplayVersion"))
    {
        Ok(v) if v == m.version => {}
        Ok(v) => problems.push(format!(
            "the registered version is {v}, the files are {}",
            m.version
        )),
        Err(_) => problems.push("the Apps and features entry is missing".into()),
    }
    if !webview2_installed() {
        problems.push("the Microsoft WebView2 Runtime was not found".into());
    }
    problems
}

pub fn install(o: &Options, p: Progress) -> Result<Vec<String>, String> {
    let dir = PathBuf::from(o.dir.trim());
    if !dir.is_absolute() || dir.parent().is_none() {
        return Err("Choose a folder, such as a folder inside your user profile.".into());
    }
    p(1, "prepare", "Preparing installation");
    fs::create_dir_all(&dir).map_err(|e| format!("Could not create {}: {e}", dir.display()))?;
    if app_running(&dir) {
        return Err("app_running".into());
    }

    if o.mode != "modify" {
        let (m, off) = manifest().ok_or("This copy of Setup does not carry the application.")?;
        let mut dec = ZlibDecoder::new(&PAYLOAD[off..]);
        let (mut done, mut buf) = (0u64, vec![0u8; 256 * 1024]);
        for f in &m.files {
            let (stage, label) = stage_of(&f.path);
            let dest = dir.join(&f.path);
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let part = dest.with_file_name(format!(
                "{}.part",
                dest.file_name().unwrap().to_string_lossy()
            ));
            let mut out =
                File::create(&part).map_err(|e| format!("Could not write {}: {e}", f.path))?;
            let (mut crc, mut left) = (Crc::new(), f.size);
            while left > 0 {
                let want = left.min(buf.len() as u64) as usize;
                let n = dec
                    .read(&mut buf[..want])
                    .map_err(|e| format!("The installation package is damaged ({e})."))?;
                if n == 0 {
                    return Err(
                        "The installation package is incomplete. Download Setup again.".into(),
                    );
                }
                out.write_all(&buf[..n])
                    .map_err(|e| format!("Could not write {}: {e}", f.path))?;
                crc.update(&buf[..n]);
                left -= n as u64;
                done += n as u64;
                p(
                    4 + (done * 80 / m.total.max(1)) as u32,
                    stage,
                    &format!("{label}: {}", f.path),
                );
            }
            drop(out);
            if crc.sum() != f.crc {
                let _ = fs::remove_file(&part);
                return Err(format!(
                    "{} did not match its checksum. Download Setup again.",
                    f.path
                ));
            }
            if dest.exists() {
                fs::remove_file(&dest).map_err(|_| {
                    format!("{} is in use. Close Vyomdhvani and try again.", f.path)
                })?;
            }
            fs::rename(&part, &dest).map_err(|e| format!("Could not place {}: {e}", f.path))?;
        }

        p(86, "register", "Registering with Windows");
        let me = std::env::current_exe().map_err(|e| e.to_string())?;
        let copy = dir.join(SETUP_COPY);
        if me != copy {
            let tmp = dir.join(format!("{SETUP_COPY}.part"));
            fs::copy(&me, &tmp).map_err(|e| format!("Could not keep a copy of Setup: {e}"))?;
            let _ = fs::remove_file(&copy);
            fs::rename(&tmp, &copy).map_err(|e| e.to_string())?;
        }
        let (k, _) = hkcu().create_subkey(UNINST).map_err(|e| e.to_string())?;
        let s = |k: &RegKey, n: &str, v: &str| {
            k.set_value(n, &v.to_string()).map_err(|e| e.to_string())
        };
        s(&k, "DisplayName", PRODUCT)?;
        s(&k, "DisplayVersion", &m.version)?;
        s(&k, "Publisher", PUBLISHER)?;
        s(&k, "InstallLocation", &format!("\"{}\"", dir.display()))?;
        s(
            &k,
            "DisplayIcon",
            &format!("\"{}\"", dir.join(EXE).display()),
        )?;
        s(
            &k,
            "UninstallString",
            &format!("\"{}\" --uninstall", copy.display()),
        )?;
        s(
            &k,
            "ModifyPath",
            &format!("\"{}\" --maintenance", copy.display()),
        )?;
        k.set_value("NoModify", &0u32).map_err(|e| e.to_string())?;
        k.set_value("NoRepair", &1u32).map_err(|e| e.to_string())?;
        k.set_value("EstimatedSize", &((m.total / 1024) as u32))
            .map_err(|e| e.to_string())?;
    }

    p(90, "shortcuts", "Creating shortcuts");
    let (exe, work) = (dir.join(EXE), dir.clone());
    if o.start_menu {
        make_shortcut(&start_lnk(), &exe, &work)?;
    } else if o.mode == "modify" {
        let _ = fs::remove_file(start_lnk());
    }
    if o.desktop {
        make_shortcut(&desktop_lnk(), &exe, &work)?;
    } else if o.mode == "modify" {
        let _ = fs::remove_file(desktop_lnk());
    }

    if o.assoc {
        p(94, "associations", "Registering file types");
        assoc_set(&dir, &EXTS)?;
    } else if o.mode == "modify" {
        p(94, "associations", "Removing file types");
        assoc_unset(&EXTS);
    } else {
        p(94, "associations", "File types left as they are");
    }
    assoc_set(&dir, &PROJECTS)?;

    p(96, "verify", "Verifying installation");
    let problems = verify(&dir);
    p(
        100,
        "verify",
        if problems.is_empty() {
            "Every file verified"
        } else {
            "Verification found problems"
        },
    );
    Ok(problems)
}

// ------------------------------------------------------------------------------------------ uninstall

pub fn uninstall(complete: bool, p: Progress) -> Result<(), String> {
    let dir = installed_dir().ok_or("Vyomdhvani is not installed.")?;
    p(2, "prepare", "Preparing removal");
    if app_running(&dir) {
        return Err("app_running".into());
    }
    p(10, "files", "Removing application files");
    if let Some((m, _)) = manifest() {
        let n = m.files.len().max(1);
        for (i, f) in m.files.iter().enumerate() {
            let _ = fs::remove_file(dir.join(&f.path));
            p(
                10 + (i * 55 / n) as u32,
                "files",
                &format!("Removing {}", f.path),
            );
        }
        // empty folders, deepest first; a folder with anything else in it is left alone
        let mut dirs: Vec<PathBuf> = m
            .files
            .iter()
            .filter_map(|f| dir.join(&f.path).parent().map(|p| p.to_path_buf()))
            .collect();
        dirs.sort_by_key(|d| std::cmp::Reverse(d.components().count()));
        dirs.dedup();
        for d in dirs {
            if d != dir {
                let _ = fs::remove_dir(d);
            }
        }
    }
    p(70, "shortcuts", "Removing shortcuts");
    let _ = fs::remove_file(desktop_lnk());
    let _ = fs::remove_file(start_lnk());
    assoc_unset(&EXTS);
    assoc_unset(&PROJECTS);
    p(80, "register", "Removing the Apps and features entry");
    let _ = fs::remove_file(dir.join(SETUP_COPY));
    let _ = fs::remove_dir(&dir);
    let _ = hkcu().delete_subkey_all(UNINST);
    if complete {
        p(90, "data", "Removing saved settings");
        for var in ["APPDATA", "LOCALAPPDATA"] {
            if let Ok(base) = std::env::var(var) {
                let _ = fs::remove_dir_all(PathBuf::from(base).join(BUNDLE_ID));
            }
        }
    }
    p(100, "done", "Removed");
    Ok(())
}
