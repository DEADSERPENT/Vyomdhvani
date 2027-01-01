//! Working on more than one screen: the application opens on the screen in use, and fits whichever screen it is moved to.

use std::sync::Mutex;
use tauri::{AppHandle, LogicalSize, Manager, Monitor, PhysicalPosition, WebviewWindow};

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

/// The screen the window was last fitted to.
static FITTED: Mutex<Option<Area>> = Mutex::new(None);

fn apply(w: &WebviewWindow, a: Area) {
    {
        let mut last = FITTED.lock().unwrap_or_else(|e| e.into_inner());
        if *last == Some(a) {
            return;
        }
        *last = Some(a);
    }
    let z = a.zoom();
    let _ = w.set_min_size(Some(LogicalSize::new(LAYOUT.0 * z, LAYOUT.1 * z)));
    let _ = w.set_zoom(z);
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

/// The main window moved or changed size: fit the screen it is on now. Does nothing while it stays on the same one.
pub fn fit(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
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
