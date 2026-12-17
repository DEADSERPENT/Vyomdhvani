//! Windows calls Setup makes directly, instead of starting PowerShell: finding and closing the running application, creating
//! shortcuts, and downloading and checking the WebView2 bootstrapper. A shell with the execution policy bypassed is what
//! security software looks for in an installer, and each of these has a plain API.

use std::path::{Path, PathBuf};
use windows::core::{Interface, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, TRUE};
use windows::Win32::Security::WinTrust::{
    WinVerifyTrust, WINTRUST_DATA, WINTRUST_DATA_0, WINTRUST_FILE_INFO, WTD_CHOICE_FILE,
    WTD_REVOKE_NONE, WTD_STATEACTION_CLOSE, WTD_STATEACTION_VERIFY, WTD_UI_NONE,
};
use windows::Win32::System::Com::Urlmon::URLDownloadToFileW;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject,
    PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
};
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowThreadProcessId, PostMessageW, WM_CLOSE,
};

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn same_path(a: &str, b: &Path) -> bool {
    let norm = |s: &str| s.replace('/', "\\").to_lowercase();
    norm(a) == norm(&b.display().to_string())
}

/// Process ids whose image is exactly `exe`.
pub fn pids_running(exe: &Path) -> Vec<u32> {
    let mut found = Vec::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return found;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                if let Ok(h) = OpenProcess(
                    PROCESS_QUERY_LIMITED_INFORMATION,
                    false,
                    entry.th32ProcessID,
                ) {
                    let mut buf = [0u16; 1024];
                    let mut len = buf.len() as u32;
                    if QueryFullProcessImageNameW(
                        h,
                        PROCESS_NAME_WIN32,
                        PWSTR(buf.as_mut_ptr()),
                        &mut len,
                    )
                    .is_ok()
                        && same_path(&String::from_utf16_lossy(&buf[..len as usize]), exe)
                    {
                        found.push(entry.th32ProcessID);
                    }
                    let _ = CloseHandle(h);
                }
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    found
}

unsafe extern "system" fn post_close(hwnd: HWND, pid: LPARAM) -> windows::core::BOOL {
    let mut owner = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut owner)) };
    if owner == pid.0 as u32 {
        let _ =
            unsafe { PostMessageW(Some(hwnd), WM_CLOSE, Default::default(), Default::default()) };
    }
    TRUE
}

/// Ask the application at `exe` to close the way a user would (WM_CLOSE to its windows), wait for it, and end it only if it has not
/// gone after `grace_ms`. The application gets the chance to save what it holds.
pub fn close_process(exe: &Path, grace_ms: u64) {
    let pids = pids_running(exe);
    for &pid in &pids {
        unsafe {
            let _ = EnumWindows(Some(post_close), LPARAM(pid as isize));
        }
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(grace_ms);
    while std::time::Instant::now() < deadline && !pids_running(exe).is_empty() {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    for pid in pids_running(exe) {
        unsafe {
            if let Ok(h) = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, false, pid) {
                let _ = TerminateProcess(h, 1);
                let _ = WaitForSingleObject(h, 2000);
                let _ = CloseHandle(h);
            }
        }
    }
}

/// Create a `.lnk` shortcut.
pub fn create_shortcut(
    lnk: &Path,
    target: &Path,
    work: &Path,
    description: &str,
) -> Result<(), String> {
    unsafe {
        // The thread may already be initialised in another mode; the shell link works either way.
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let link: IShellLinkW =
            CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(|e| e.to_string())?;
        let t = wide(&target.display().to_string());
        let w = wide(&work.display().to_string());
        let d = wide(description);
        link.SetPath(PCWSTR(t.as_ptr()))
            .map_err(|e| e.to_string())?;
        link.SetWorkingDirectory(PCWSTR(w.as_ptr()))
            .map_err(|e| e.to_string())?;
        link.SetIconLocation(PCWSTR(t.as_ptr()), 0)
            .map_err(|e| e.to_string())?;
        link.SetDescription(PCWSTR(d.as_ptr()))
            .map_err(|e| e.to_string())?;
        let file: IPersistFile = link.cast().map_err(|e| e.to_string())?;
        let l = wide(&lnk.display().to_string());
        file.Save(PCWSTR(l.as_ptr()), true)
            .map_err(|e| e.to_string())
    }
}

/// Download `url` to `dest`.
pub fn download(url: &str, dest: &Path) -> Result<(), String> {
    let u = wide(url);
    let d = wide(&dest.display().to_string());
    unsafe { URLDownloadToFileW(None, PCWSTR(u.as_ptr()), PCWSTR(d.as_ptr()), 0, None) }
        .map_err(|e| format!("download failed: {e}"))
}

/// True when `file` carries a valid Authenticode signature that chains to a trusted root (the call Windows itself makes before it
/// runs a signed installer). A file that has been altered, or was never signed, fails.
pub fn authenticode_valid(file: &Path) -> bool {
    let path = wide(&file.display().to_string());
    let mut info = WINTRUST_FILE_INFO {
        cbStruct: std::mem::size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: PCWSTR(path.as_ptr()),
        ..Default::default()
    };
    let mut data = WINTRUST_DATA {
        cbStruct: std::mem::size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut info },
        dwStateAction: WTD_STATEACTION_VERIFY,
        ..Default::default()
    };
    let mut action = windows::core::GUID::from_u128(0x00aac56b_cd44_11d0_8cc2_00c04fc295ee); // WINTRUST_ACTION_GENERIC_VERIFY_V2
    let status = unsafe {
        WinVerifyTrust(
            HWND(std::ptr::null_mut()),
            &mut action,
            &mut data as *mut _ as *mut _,
        )
    };
    data.dwStateAction = WTD_STATEACTION_CLOSE;
    unsafe {
        WinVerifyTrust(
            HWND(std::ptr::null_mut()),
            &mut action,
            &mut data as *mut _ as *mut _,
        )
    };
    status == 0
}

/// A fresh, private folder under %TEMP% for a download, so another program cannot plant a file at a name Setup will then run.
pub fn private_temp_dir() -> Result<PathBuf, String> {
    let dir = std::env::temp_dir().join(format!(
        "vyomdhvani-setup-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_its_own_process_by_image_path() {
        let me = std::env::current_exe().unwrap();
        assert!(pids_running(&me).contains(&std::process::id()));
        assert!(pids_running(Path::new(r"C:\no\such\program.exe")).is_empty());
    }

    #[test]
    fn an_unsigned_program_is_not_accepted_as_signed() {
        assert!(
            !authenticode_valid(&std::env::current_exe().unwrap()),
            "a development build carries no signature"
        );
        assert!(!authenticode_valid(Path::new(r"C:\no\such\file.exe")));
    }

    #[test]
    fn creates_a_shortcut_to_a_program() {
        let dir = private_temp_dir().unwrap();
        let lnk = dir.join("test.lnk");
        let exe = std::env::current_exe().unwrap();
        create_shortcut(&lnk, &exe, exe.parent().unwrap(), "test").unwrap();
        assert!(lnk.exists() && std::fs::metadata(&lnk).unwrap().len() > 100);
        let _ = std::fs::remove_dir_all(dir);
    }
}
