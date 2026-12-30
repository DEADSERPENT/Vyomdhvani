//! Vyomdhvani Setup: one window for installing, updating, repairing, verifying and removing Vyomdhvani.
//! The interface is HTML in a WebView2 window (`../ui`); this file is the bridge to the operations in `ops.rs`.
//!
//! The same executable is installed beside the application and registered as its modify and uninstall command, so Apps and
//! features opens this window again. `--silent` runs without a window (unattended installs, scripts and tests).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ops;
mod win32;

use ops::{Info, Options};
use serde::Serialize;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};

/// Where start-up has got to, for the splash window. Each stage is announced as it begins; the splash asks for the current one
/// when it loads (`boot_state`) and follows the `boot` events after that, so it can never show a stage that is not happening.
static BOOT: std::sync::Mutex<(u32, &'static str)> = std::sync::Mutex::new((0, "Starting"));

#[derive(Serialize, Clone)]
struct Boot {
    percent: u32,
    message: &'static str,
    version: &'static str,
}

fn boot_now() -> Boot {
    let (percent, message) = *BOOT.lock().unwrap_or_else(|e| e.into_inner());
    Boot {
        percent,
        message,
        version: env!("CARGO_PKG_VERSION"),
    }
}

fn set_boot(app: Option<&AppHandle>, percent: u32, message: &'static str) {
    *BOOT.lock().unwrap_or_else(|e| e.into_inner()) = (percent, message);
    if let Some(a) = app {
        let _ = a.emit("boot", boot_now());
    }
}

/// When the splash first asked for its state, i.e. when it is on screen; the minimum is counted from here.
static SPLASH_SEEN: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
static STARTED: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
/// Just long enough that the splash does not flash when the window is ready at once; not a delay.
const SPLASH_MIN: Duration = Duration::from_millis(700);
/// The splash belongs to a fresh install only. Opened from Apps and features to modify or remove Vyomdhvani, Setup goes
/// straight to its window.
static SPLASH_SHOWN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn splash_wanted(mode: &str) -> bool {
    mode == "install"
}

/// Report real progress to the window as it happens. Nothing is slowed down to make it look like more work than it is.
fn progress_to(app: AppHandle) -> impl FnMut(u32, &str, &str) {
    move |percent, stage, message| {
        let _ = app.emit(
            "progress",
            Prog {
                percent: percent.min(100),
                stage: stage.into(),
                message: message.into(),
            },
        );
    }
}

#[tauri::command]
fn boot_state() -> Boot {
    let _ = SPLASH_SEEN.set(Instant::now());
    boot_now()
}

#[derive(Serialize, Clone)]
struct Prog {
    percent: u32,
    stage: String,
    message: String,
}

#[derive(Serialize, Clone)]
struct Done {
    ok: bool,
    error: Option<String>,
    problems: Vec<String>,
}

fn args() -> Vec<String> {
    std::env::args().skip(1).collect()
}

fn has(flag: &str) -> bool {
    args().iter().any(|a| a.eq_ignore_ascii_case(flag))
}

fn value(flag: &str) -> Option<String> {
    let a = args();
    a.iter()
        .position(|x| x.eq_ignore_ascii_case(flag))
        .and_then(|i| a.get(i + 1).cloned())
}

// ------------------------------------------------------------------------------------------ commands

#[tauri::command]
fn get_info() -> Info {
    ops::info()
}

/// Which screen to open first: "install", "maintenance" or "uninstall".
#[tauri::command]
fn launch_mode() -> String {
    if has("--uninstall") {
        "uninstall".into()
    } else if has("--maintenance") || ops::installed_dir().is_some() {
        "maintenance".into()
    } else {
        "install".into()
    }
}

#[tauri::command]
async fn pick_folder(app: AppHandle) -> Option<String> {
    use tauri_plugin_dialog::DialogExt;
    app.dialog()
        .file()
        .blocking_pick_folder()
        .and_then(|p| p.into_path().ok())
        .map(|p| p.display().to_string())
}

#[tauri::command]
async fn check_running(dir: String) -> bool {
    ops::app_running(Path::new(&dir))
}

#[tauri::command]
async fn close_running(dir: String) {
    ops::close_app(Path::new(&dir));
}

#[tauri::command]
fn run_install(app: AppHandle, options: Options) {
    std::thread::spawn(move || {
        let mut progress = progress_to(app.clone());
        let done = match ops::install(&options, &mut progress) {
            Ok(problems) => Done {
                ok: true,
                error: None,
                problems,
            },
            Err(e) => Done {
                ok: false,
                error: Some(e),
                problems: vec![],
            },
        };
        let _ = app.emit("done", done);
    });
}

#[tauri::command]
fn run_uninstall(app: AppHandle, complete: bool) {
    std::thread::spawn(move || {
        let mut progress = progress_to(app.clone());
        let done = match ops::uninstall(complete, &mut progress) {
            Ok(()) => Done {
                ok: true,
                error: None,
                problems: vec![],
            },
            Err(e) => Done {
                ok: false,
                error: Some(e),
                problems: vec![],
            },
        };
        let _ = app.emit("done", done);
    });
}

#[tauri::command]
async fn run_verify(dir: String) -> Vec<String> {
    ops::verify(Path::new(&dir))
}

#[tauri::command]
fn launch_app(dir: String) {
    let _ = Command::new(Path::new(&dir).join(ops::EXE))
        .current_dir(&dir)
        .creation_flags(0x0000_0008)
        .spawn();
}

/// Open a document that was installed with the application.
#[tauri::command]
fn open_document(dir: String, name: String) {
    let allowed = ["docs/Vyomdhvani-screens.pdf", "docs/RELEASE-NOTES.txt"];
    if allowed.contains(&name.as_str()) {
        let _ = Command::new(win32::system_program("explorer.exe"))
            .arg(Path::new(&dir).join(name.replace('/', "\\")))
            .creation_flags(0x0800_0000)
            .spawn();
    }
}

/// The interface reports a start-up stage as it begins; the splash follows.
#[tauri::command]
fn boot(app: AppHandle, percent: u32, message: String) {
    let known: &'static str = match message.as_str() {
        "Reading the installation" => "Reading the installation",
        "Preparing the interface" => "Preparing the interface",
        _ => "Ready",
    };
    set_boot(Some(&app), percent.min(100), known);
}

/// The interface is ready: show it and let the splash go.
#[tauri::command]
fn show_main(app: AppHandle) {
    set_boot(Some(&app), 100, "Ready");
    let wait = if !SPLASH_SHOWN.load(std::sync::atomic::Ordering::SeqCst) {
        Duration::ZERO
    } else {
        SPLASH_MIN.saturating_sub(
            SPLASH_SEEN
                .get()
                .or(STARTED.get())
                .map(|t| t.elapsed())
                .unwrap_or_default(),
        )
    };
    std::thread::spawn(move || {
        std::thread::sleep(wait);
        if let Some(w) = app.get_webview_window("main") {
            let _ = w.show();
            let _ = w.set_focus();
        }
        if let Some(s) = app.get_webview_window("splash") {
            let _ = s.close();
        }
    });
}

#[tauri::command]
fn win_minimize(w: WebviewWindow) {
    let _ = w.minimize();
}

/// Close the window. A copy of Setup that was started from a temporary folder to remove the installed one deletes itself.
#[tauri::command]
fn quit(app: AppHandle) {
    if has("--relaunched") {
        // only the temporary copy `relaunch_from_temp` made deletes itself, never a Setup started with the flag from anywhere else
        if let Some(me) = std::env::current_exe().ok().filter(|me| is_temp_copy(me)) {
            // raw_arg: cmd.exe has its own quoting rules, and the standard escaping of an inner quote breaks them
            let _ = Command::new(win32::system_program("cmd.exe"))
                .raw_arg(format!(
                    "/C ping 127.0.0.1 -n 3 >nul & del /F /Q \"{}\"",
                    me.display()
                ))
                .creation_flags(0x0800_0008)
                .spawn();
        }
    }
    app.exit(0);
}

// ------------------------------------------------------------------------------------------ start-up

#[link(name = "user32")]
extern "system" {
    fn MessageBoxW(
        hwnd: *const core::ffi::c_void,
        text: *const u16,
        caption: *const u16,
        kind: u32,
    ) -> i32;
}

fn message(text: &str) {
    let w = |s: &str| {
        s.encode_utf16()
            .chain(std::iter::once(0))
            .collect::<Vec<u16>>()
    };
    unsafe {
        MessageBoxW(
            std::ptr::null(),
            w(text).as_ptr(),
            w("Vyomdhvani Setup").as_ptr(),
            0x10,
        )
    };
}

/// The interface needs the Microsoft WebView2 Runtime (part of Windows 11). Fetch it quietly if it is missing. The bootstrapper
/// goes into a private folder and is run only if Windows confirms its Microsoft signature is valid and trusted.
fn ensure_webview2() {
    if ops::webview2_installed() {
        return;
    }
    let installed = (|| -> Result<(), String> {
        let dir = win32::private_temp_dir()?;
        let file = dir.join("MicrosoftEdgeWebview2Setup.exe");
        win32::download("https://go.microsoft.com/fwlink/p/?LinkId=2124703", &file)?;
        if !win32::signed_by_microsoft(&file) {
            let _ = std::fs::remove_dir_all(&dir);
            return Err("the WebView2 installer does not carry a valid Microsoft signature".into());
        }
        let status = Command::new(&file)
            .args(["/silent", "/install"])
            .creation_flags(0x0800_0000)
            .status()
            .map_err(|e| e.to_string())?;
        let _ = std::fs::remove_dir_all(&dir);
        status
            .success()
            .then_some(())
            .ok_or_else(|| "the WebView2 installer reported a failure".to_string())
    })();
    if installed.is_err() && !ops::webview2_installed() {
        message("Vyomdhvani Setup needs the Microsoft WebView2 Runtime, and it could not be installed automatically.\n\nConnect to the internet and run Setup again, or install it from microsoft.com/edge/webview2.");
        std::process::exit(3);
    }
}

const TEMP_COPY_PREFIX: &str = "vyomdhvani-setup-";

/// `exe` is a temporary copy of Setup made by [`relaunch_from_temp`]: directly in %TEMP%, under the name it gives.
fn is_temp_copy(exe: &Path) -> bool {
    let in_temp = match (
        exe.parent().map(Path::canonicalize),
        std::env::temp_dir().canonicalize(),
    ) {
        (Some(Ok(a)), Ok(b)) => a == b,
        _ => false,
    };
    let named = exe
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.strip_prefix(TEMP_COPY_PREFIX)?.strip_suffix(".exe"))
        .is_some_and(|pid| !pid.is_empty() && pid.bytes().all(|b| b.is_ascii_digit()));
    in_temp && named
}

/// Uninstalling from the installed copy would have to delete the program that is running, so run a temporary copy instead.
fn relaunch_from_temp() -> bool {
    let (Some(dir), Ok(me)) = (ops::installed_dir(), std::env::current_exe()) else {
        return false;
    };
    if me.parent() != Some(dir.as_path()) {
        return false;
    }
    let copy: PathBuf =
        std::env::temp_dir().join(format!("{TEMP_COPY_PREFIX}{}.exe", std::process::id()));
    if std::fs::copy(&me, &copy).is_err() {
        return false;
    }
    let mut a = args();
    a.push("--relaunched".into());
    Command::new(copy).args(a).spawn().is_ok()
}

/// No window: `--silent` with `--install`, `--uninstall` or `--verify`. Writes a log to %TEMP% and returns an exit code.
fn run_silent() -> i32 {
    let log_path = std::env::temp_dir().join("vyomdhvani-setup.log");
    let mut log = String::new();
    let mut note = |s: &str| {
        log.push_str(s);
        log.push('\n');
    };
    let code = if has("--uninstall") {
        let mut p = |_: u32, _: &str, m: &str| println!("{m}");
        match ops::uninstall(has("--complete"), &mut p) {
            Ok(()) => {
                note("uninstalled");
                0
            }
            Err(e) => {
                note(&format!("uninstall failed: {e}"));
                1
            }
        }
    } else if has("--verify") {
        let dir = value("--dir")
            .or_else(|| ops::installed_dir().map(|d| d.display().to_string()))
            .unwrap_or_default();
        let problems = ops::verify(Path::new(&dir));
        note(&format!("verify {dir}: {} problem(s)", problems.len()));
        for p in &problems {
            note(&format!("  {p}"));
        }
        if problems.is_empty() {
            0
        } else {
            4
        }
    } else {
        let opts = Options {
            dir: value("--dir").unwrap_or_else(ops::default_dir),
            desktop: !has("--no-desktop"),
            start_menu: !has("--no-start"),
            assoc: has("--assoc"),
            mode: value("--mode").unwrap_or_else(|| "install".into()),
        };
        let mut p = |_: u32, _: &str, _: &str| {};
        match ops::install(&opts, &mut p) {
            Ok(problems) => {
                note(&format!(
                    "installed to {}: {} problem(s)",
                    opts.dir,
                    problems.len()
                ));
                for x in &problems {
                    note(&format!("  {x}"));
                }
                if problems.is_empty() {
                    0
                } else {
                    4
                }
            }
            Err(e) => {
                note(&format!("install failed: {e}"));
                1
            }
        }
    };
    let _ = std::fs::write(log_path, log);
    code
}

fn main() {
    win32::harden();
    let _ = STARTED.set(Instant::now());
    set_boot(None, 12, "Checking your system");
    if has("--silent") || has("/S") {
        std::process::exit(run_silent());
    }
    if has("--uninstall") && !has("--relaunched") && relaunch_from_temp() {
        return;
    }
    ensure_webview2();
    set_boot(None, 30, "Reading the installation");
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            if let Some(s) = app.get_webview_window("splash") {
                if splash_wanted(&launch_mode()) {
                    SPLASH_SHOWN.store(true, std::sync::atomic::Ordering::SeqCst);
                    let _ = s.show();
                } else {
                    let _ = s.close();
                }
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_info,
            launch_mode,
            pick_folder,
            check_running,
            close_running,
            run_install,
            run_uninstall,
            run_verify,
            launch_app,
            open_document,
            show_main,
            boot,
            boot_state,
            win_minimize,
            quit
        ])
        .run(tauri::generate_context!())
        .expect("Vyomdhvani Setup could not start");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_splash_opens_for_a_fresh_install_only() {
        assert!(splash_wanted("install"));
        assert!(
            !splash_wanted("maintenance"),
            "modify, repair and update open the window directly"
        );
        assert!(
            !splash_wanted("uninstall"),
            "removal opens the window directly"
        );
    }

    #[test]
    fn only_the_temporary_relaunch_copy_counts_as_one() {
        let temp = std::env::temp_dir();
        assert!(is_temp_copy(&temp.join("vyomdhvani-setup-4242.exe")));
        assert!(
            !is_temp_copy(&temp.join("vyomdhvani-setup-.exe")),
            "needs a process id"
        );
        assert!(!is_temp_copy(&temp.join("vyomdhvani-setup-12x.exe")));
        assert!(
            !is_temp_copy(&temp.join("Vyomdhvani Setup.exe")),
            "the installed name"
        );
        assert!(
            !is_temp_copy(&temp.join("sub").join("vyomdhvani-setup-1.exe")),
            "not directly in %TEMP%"
        );
        let downloads = std::env::current_exe().unwrap();
        assert!(
            !is_temp_copy(&downloads),
            "a Setup run from anywhere else never deletes itself"
        );
    }
}
