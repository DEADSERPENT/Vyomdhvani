//! Working on more than one screen: the application opens on the screen in use, and fits whichever screen it is moved to.

use std::collections::HashMap;
use std::sync::Mutex;
use tauri::webview::{NewWindowResponse, PageLoadEvent};
use tauri::{
    AppHandle, LogicalSize, Manager, Monitor, PhysicalPosition, Theme, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder,
};

/// The window for another display. The main window draws into it, so both show the same work.
pub const SECOND: &str = "second";

/// The smallest space the interface is laid out for, in its own pixels.
const LAYOUT: (f64, f64) = (1280.0, 680.0);
const SPLASH: (f64, f64) = (800.0, 440.0);

/// A screen's free area (without the taskbar) in physical pixels, and its scale.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Area {
    x: i32,
    y: i32,
    w: u32,
    h: u32,
    scale: f64,
}

impl Area {
    fn of(m: &Monitor) -> Self {
        let r = m.work_area();
        Self {
            x: r.position.x,
            y: r.position.y,
            w: r.size.width,
            h: r.size.height,
            scale: m.scale_factor(),
        }
    }

    /// Where a window of this logical size goes to sit in the middle; its title stays reachable if it is larger than the screen.
    fn centred(&self, (w, h): (f64, f64)) -> (i32, i32) {
        let off = |free: u32, size: f64| ((free as f64 - size * self.scale) / 2.0).max(0.0) as i32;
        (self.x + off(self.w, w), self.y + off(self.h, h))
    }

    /// The interface is drawn smaller on a screen that cannot hold its layout, and at full size on every other.
    fn zoom(&self) -> f64 {
        let fit = |free: u32, need: f64| free as f64 / self.scale / need;
        fit(self.w, LAYOUT.0)
            .min(fit(self.h, LAYOUT.1))
            .clamp(0.4, 1.0)
    }
}

/// The screen each window was last fitted to.
static FITTED: Mutex<Option<HashMap<String, Area>>> = Mutex::new(None);

fn apply(w: &WebviewWindow, a: Area) {
    {
        let mut last = FITTED.lock().unwrap_or_else(|e| e.into_inner());
        let last = last.get_or_insert_default();
        if last.get(w.label()) == Some(&a) {
            return;
        }
        last.insert(w.label().to_string(), a);
    }
    let z = a.zoom();
    let _ = w.set_min_size(Some(LogicalSize::new(LAYOUT.0 * z, LAYOUT.1 * z)));
    let _ = w.set_zoom(z);
}

/// The main window, as the configuration describes it, able to open the second screen and nothing else.
pub fn create_main(app: &tauri::App) -> tauri::Result<()> {
    let windows = &app.config().app.windows;
    let Some(config) = windows.iter().find(|w| w.label == "main") else {
        return Ok(());
    };
    let handle = app.handle().clone();
    WebviewWindowBuilder::from_config(app, config)?
        .on_new_window(move |url, features| {
            if url.as_str() != "about:blank" || handle.get_webview_window(SECOND).is_some() {
                return NewWindowResponse::Deny;
            }
            let Ok(blank) = "about:blank".parse() else {
                return NewWindowResponse::Deny;
            };
            let built = WebviewWindowBuilder::new(&handle, SECOND, WebviewUrl::External(blank))
                .window_features(features)
                .title("Vyomdhvani")
                .theme(Some(Theme::Dark))
                .background_color(tauri::window::Color(17, 16, 14, 255))
                .visible(false)
                .build();
            match built {
                Ok(window) => {
                    place_second(&handle, &window);
                    NewWindowResponse::Create { window }
                }
                Err(e) => {
                    crate::logging::log(&format!("second screen: {e}"));
                    NewWindowResponse::Deny
                }
            }
        })
        .on_page_load(|w, load| {
            // a main window that starts again knows nothing of a second screen left from before
            if load.event() == PageLoadEvent::Started {
                close_second_window(w.app_handle());
            }
        })
        .build()?;
    Ok(())
}

fn close_second_window(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(SECOND) {
        let _ = w.close();
    }
}

/// Close the second screen. A page that closes itself takes only its contents away and leaves the empty window standing.
#[tauri::command]
pub fn close_second(app: AppHandle) {
    close_second_window(&app);
}

/// Bring the main window up: a question or a file dialog asked for from the second screen opens there.
#[tauri::command]
pub fn raise_main(app: AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        if w.is_minimized().unwrap_or(false) {
            let _ = w.unminimize();
        }
        let _ = w.set_focus();
    }
}

/// Fill a display the main window is not on. With one display it opens as an ordinary window over the main one.
fn place_second(app: &AppHandle, w: &WebviewWindow) {
    if let Ok(mut f) = FITTED.lock() {
        if let Some(f) = f.as_mut() {
            f.remove(SECOND);
        }
    }
    let here = app
        .get_webview_window("main")
        .and_then(|m| m.current_monitor().ok().flatten())
        .map(|m| *m.position());
    let other = w
        .available_monitors()
        .unwrap_or_default()
        .into_iter()
        .find(|m| Some(*m.position()) != here);
    if let Some(m) = &other {
        let a = Area::of(m);
        let (x, y) = a.centred(LAYOUT);
        let _ = w.set_position(PhysicalPosition::new(x, y));
        apply(w, a);
    }
    let _ = w.show();
    if other.is_some() {
        let _ = w.maximize();
    }
}

/// Put the splash and the main window on the screen the pointer is on, before either is shown.
pub fn open_on_current(app: &AppHandle) {
    let splash = app.get_webview_window("splash");
    if let Some(main) = app.get_webview_window("main") {
        let here = main
            .cursor_position()
            .ok()
            .and_then(|p| main.monitor_from_point(p.x, p.y).ok().flatten())
            .or_else(|| main.primary_monitor().ok().flatten());
        if let Some(m) = here {
            let a = Area::of(&m);
            if let Some(s) = &splash {
                let (x, y) = a.centred(SPLASH);
                let _ = s.set_position(PhysicalPosition::new(x, y));
            }
            let (x, y) = a.centred(LAYOUT);
            let _ = main.set_position(PhysicalPosition::new(x, y));
            apply(&main, a);
        }
    }
    if let Some(s) = splash {
        let _ = s.show();
    }
}

/// A window moved or changed size: fit the screen it is on now. Does nothing while it stays on the same one.
pub fn fit(app: &AppHandle, label: &str) {
    if label != "main" && label != SECOND {
        return;
    }
    if let Some(w) = app.get_webview_window(label) {
        if w.is_minimized().unwrap_or(false) {
            return;
        }
        if let Ok(Some(m)) = w.current_monitor() {
            apply(&w, Area::of(&m));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(x: i32, y: i32, w: u32, h: u32, scale: f64) -> Area {
        Area { x, y, w, h, scale }
    }

    #[test]
    fn ordinary_screens_keep_full_size() {
        for a in [
            area(0, 0, 2560, 1380, 1.5),
            area(0, 0, 1920, 1040, 1.0),
            area(0, 0, 3840, 2100, 2.0),
            area(0, 0, 1366, 728, 1.0),
        ] {
            assert_eq!(a.zoom(), 1.0, "{a:?}");
        }
    }

    #[test]
    fn a_small_screen_still_holds_the_whole_layout() {
        for a in [
            area(0, 0, 1920, 1008, 1.75),
            area(0, 0, 1280, 680, 1.25),
            area(0, 0, 1080, 1880, 1.0),
            area(0, 0, 1024, 728, 1.0),
        ] {
            let z = a.zoom();
            assert!(z < 1.0, "{a:?}");
            assert!(LAYOUT.0 * z * a.scale <= a.w as f64 + 0.01, "{a:?}");
            assert!(LAYOUT.1 * z * a.scale <= a.h as f64 + 0.01, "{a:?}");
        }
    }

    #[test]
    fn windows_open_inside_the_chosen_screen() {
        // to the left of and above the main screen, where positions are negative
        let a = area(-1920, -300, 1920, 1040, 1.0);
        assert_eq!(a.centred(SPLASH), (-1360, 0));
        // right of the main screen, scaled
        assert_eq!(area(2560, 0, 3840, 2100, 2.0).centred(SPLASH), (3680, 610));
        // never off the top or left edge when the window is the larger one
        assert_eq!(area(2560, 40, 1000, 600, 1.0).centred(LAYOUT), (2560, 40));
    }
}
