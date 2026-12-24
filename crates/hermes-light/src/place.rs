//! Where the window was when it was last open.

use crate::prefs::{Env, Prefs};
use gpui_kit::component::TitleBar;
use gpui_kit::*;

pub fn remember(window: &mut Window, cx: &mut App) {
    // A minimised window says that it is not maximised. What was saved before is right.
    #[cfg(windows)]
    if is_minimised(window) {
        return;
    }
    let (bounds, maximised) = match window.window_bounds() {
        WindowBounds::Windowed(bounds) => (bounds, false),
        WindowBounds::Maximized(bounds) => (bounds, true),
        WindowBounds::Fullscreen(_) => return,
    };
    let place = Some((
        f32::from(bounds.origin.x),
        f32::from(bounds.origin.y),
        f32::from(bounds.size.width),
        f32::from(bounds.size.height),
        maximised,
    ));
    let screen = window.display(cx).and_then(|display| name(&*display));
    let prefs = &Env::get(cx).prefs;
    if prefs.window != place || prefs.screen != screen {
        Env::edit(cx, |prefs| (prefs.window, prefs.screen) = (place, screen));
    }
}

#[cfg(windows)]
fn is_minimised(window: &Window) -> bool {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::{Foundation::HWND, UI::WindowsAndMessaging::IsIconic};

    let Ok(RawWindowHandle::Win32(handle)) = HasWindowHandle::window_handle(window).map(|handle| handle.as_raw())
    else {
        return false;
    };
    // SAFETY: the window is alive for as long as `window` is.
    unsafe { IsIconic(HWND(handle.hwnd.get() as *mut _)) }.as_bool()
}

fn name(display: &dyn PlatformDisplay) -> Option<String> {
    display.uuid().ok().map(|id| id.to_string())
}

/// The window where it was, or as close to it as today's screens allow.
pub fn options(prefs: &Prefs, cx: &App) -> WindowOptions {
    let saved = prefs.window.and_then(|(x, y, width, height, maximised)| {
        let bounds = Bounds::new(point(px(x), px(y)), size(px(width.max(480.)), px(height.max(360.))));
        let displays = cx.displays();
        // Positions count in units of the scaling of their screen, so on screens with different scaling the same
        // numbers can mean two places. The name of the screen decides.
        let display = displays
            .iter()
            .find(|display| prefs.screen.is_some() && name(&***display) == prefs.screen)
            .or_else(|| displays.iter().find(|display| display.bounds().contains(&bounds.center())))
            .cloned()
            .or_else(|| cx.primary_display())?;
        // Windows counts the place of a window from the corner of the free area, not of the screen.
        let area = Bounds::new(display.bounds().origin, display.visible_bounds().size);
        let bounds = fit(bounds, area);
        let bounds = if maximised { WindowBounds::Maximized(bounds) } else { WindowBounds::Windowed(bounds) };
        Some((bounds, Some(display.id())))
    });
    let (bounds, display_id) =
        saved.unwrap_or_else(|| (WindowBounds::centered(None, size(px(1180.), px(800.)), cx), None));
    WindowOptions {
        window_bounds: Some(bounds),
        display_id,
        window_min_size: Some(size(px(480.), px(360.))),
        app_id: Some("HermesLightNative".into()),
        ..TitleBar::window_options()
    }
}

/// The place inside `area` that is closest to the saved one. A window may stick out at the sides or below as long as
/// its centre is on the screen, but its title bar must stay in reach.
fn fit(saved: Bounds<Pixels>, area: Bounds<Pixels>) -> Bounds<Pixels> {
    let size = saved.size.min(&area.size);
    let bounds = Bounds::new(saved.origin, size);
    let origin = if area.contains(&bounds.center()) {
        point(saved.origin.x, saved.origin.y.max(area.top()))
    } else {
        // `clamp` would panic: with fractional scaling the far end can come out a hair before the near one.
        point(
            saved.origin.x.min(area.right() - size.width).max(area.left()),
            saved.origin.y.min(area.bottom() - size.height).max(area.top()),
        )
    };
    Bounds::new(origin, size)
}

/// Windows opens a window on the main screen first. On the way to a screen with another scaling it scales the size a
/// second time, and the window would grow with every start.
#[cfg(windows)]
pub fn undo_scaling(wanted: WindowBounds, window: &mut Window) {
    let WindowBounds::Windowed(wanted) = wanted else { return };
    let size = window.bounds().size;
    if (size.width - wanted.size.width).abs() > px(2.) || (size.height - wanted.size.height).abs() > px(2.) {
        window.resize(wanted.size);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    fn at(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
    }

    #[test]
    fn the_title_bar_stays_in_reach() {
        let area = at(0., 0., 1920., 1040.);
        // Untouched, also where it sticks out a little.
        assert_eq!(fit(at(100., 100., 1180., 800.), area), at(100., 100., 1180., 800.));
        assert_eq!(fit(at(-300., 400., 1180., 800.), area), at(-300., 400., 1180., 800.));
        // Above the screen.
        assert_eq!(fit(at(100., -60., 1180., 800.), area), at(100., 0., 1180., 800.));
        // The screen has become smaller.
        assert_eq!(fit(at(1500., 900., 1180., 800.), area), at(740., 240., 1180., 800.));
        assert_eq!(fit(at(0., 0., 2400., 1300.), area), at(0., 0., 1920., 1040.));
        // A screen to the left.
        assert_eq!(fit(at(500., 80., 1180., 800.), at(-1280., 0., 1280., 984.)), at(-1180., 80., 1180., 800.));
        // As wide as a second screen with 150 %, where sums are not exact.
        let area = at(2560. / 1.5, 0., 1280., 688.);
        assert_eq!(fit(at(100., 0., 1400., 688.), area), area);
    }

    #[test]
    fn settings_of_older_versions_still_load() {
        let prefs: Prefs = serde_json::from_str(r#"{"window":[1.0,2.0,900.0,700.0,true],"text_size":110}"#).unwrap();
        assert_eq!((prefs.window, prefs.screen, prefs.text_size), (Some((1., 2., 900., 700., true)), None, 110));
    }
}
