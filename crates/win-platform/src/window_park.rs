//! Keeps a minimized source playing: Windows stops drawing a minimized window, and Chrome stops
//! when fully covered, so the window is parked at a screen corner with one pixel left on screen.

use crate::window_move::{monitor_info, placed_on};
use crate::windows_enum::window_id_to_hwnd;
use core_domain::WindowId;
use std::mem::size_of;
use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, MonitorFromPoint, MonitorFromRect, HDC, HMONITOR,
    MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowLongW, GetWindowPlacement, GetWindowRect, IsHungAppWindow, IsIconic, IsWindow,
    IsZoomed, SetWindowPlacement, SetWindowPos, GWL_EXSTYLE, HWND_NOTOPMOST, HWND_TOPMOST,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SW_SHOWMAXIMIZED, SW_SHOWMINNOACTIVE,
    SW_SHOWNOACTIVATE, WINDOWPLACEMENT, WPF_RESTORETOMAXIMIZED, WS_EX_TOPMOST,
};

/// Where a window is on screen, taken while it is not minimized (Windows does not tell the size
/// of a snapped or maximized window once it is).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WindowSpot {
    rect: RECT,
    maximized: bool,
}

/// The current spot of `id`, or `None` while it is minimized or gone.
pub fn window_spot(id: WindowId) -> Option<WindowSpot> {
    let hwnd = window_id_to_hwnd(id)?;
    let mut rect = RECT::default();
    // SAFETY: read-only queries; a dead window only makes them fail.
    unsafe {
        if IsIconic(hwnd).as_bool() {
            return None;
        }
        GetWindowRect(hwnd, &mut rect).ok()?;
        Some(WindowSpot {
            rect,
            maximized: IsZoomed(hwnd).as_bool(),
        })
    }
}

/// A source window parked at a screen corner, and how to give it back.
#[derive(Debug, Clone)]
pub struct ParkedWindow {
    id: WindowId,
    spot: WindowSpot,
    /// Un-maximized place, in the workspace coordinates `WINDOWPLACEMENT` uses.
    normal: RECT,
    topmost: bool,
}

/// Parks the minimized window `id` without activating it. `spot` is where it was before. Returns
/// `None`, leaving it minimized, when no corner is free or the window refuses (it is elevated).
pub fn park_minimized_window(id: WindowId, spot: WindowSpot) -> Option<ParkedWindow> {
    let hwnd = usable(id)?;
    let mut placement = new_placement();
    // SAFETY: read-only queries on a window checked just above.
    let topmost = unsafe {
        if !IsIconic(hwnd).as_bool() {
            return None;
        }
        GetWindowPlacement(hwnd, &mut placement).ok()?;
        GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0
    };
    let normal = if spot.maximized {
        placement.rcNormalPosition
    } else {
        to_workspace(spot.rect)
    };
    let parked = ParkedWindow {
        id,
        spot,
        normal,
        topmost,
    };
    if parked.park() {
        return Some(parked);
    }
    None
}

impl ParkedWindow {
    pub fn id(&self) -> WindowId {
        self.id
    }

    /// The corner the window belongs at, or `None` when no corner is free.
    fn corner(&self) -> Option<RECT> {
        let size = (
            self.spot.rect.right - self.spot.rect.left,
            self.spot.rect.bottom - self.spot.rect.top,
        );
        // SAFETY: plain query by point.
        let primary = unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) };
        let info = monitor_info(primary)?;
        let others: Vec<RECT> = monitor_rects()
            .into_iter()
            .filter(|r| *r != info.rcMonitor)
            .collect();
        let (x, y) = parking_corner(size, &info.rcMonitor, &info.rcWork, &others)?;
        Some(RECT {
            left: x,
            top: y,
            right: x + size.0,
            bottom: y + size.1,
        })
    }

    /// Whether the window went somewhere else by itself: Word returns to its place a moment after
    /// it is moved out of view.
    pub fn has_left(&self) -> bool {
        match (window_spot(self.id), self.corner()) {
            (Some(now), Some(corner)) => (now.rect.left, now.rect.top) != (corner.left, corner.top),
            _ => false,
        }
    }

    /// Leaves the window where it is now, no longer held above the others.
    pub fn let_go(&self) {
        if let Some(hwnd) = usable(self.id) {
            self.restore_z(hwnd);
        }
    }

    /// Puts the window at its corner, un-minimizing it if needed: also for one the user minimized
    /// again, or after the displays changed. Returns whether it is there.
    pub fn park(&self) -> bool {
        let Some(hwnd) = usable(self.id) else {
            return false;
        };
        let Some(target) = self.corner() else {
            return false;
        };
        // Not maximized: Windows does not draw the part of a maximized window outside its screen.
        let placement = WINDOWPLACEMENT {
            showCmd: SW_SHOWNOACTIVATE.0 as u32,
            rcNormalPosition: to_workspace(target),
            ..new_placement()
        };
        // SAFETY: placement calls on a window that responds; they fail for an elevated one.
        unsafe {
            if SetWindowPlacement(hwnd, &placement).is_err() {
                return false;
            }
            // Topmost, so a maximized window or the taskbar does not cover that last pixel. Twice:
            // coming from another DPI, the window rescales itself after the first.
            for _ in 0..2 {
                let _ = SetWindowPos(
                    hwnd,
                    Some(HWND_TOPMOST),
                    target.left,
                    target.top,
                    target.right - target.left,
                    target.bottom - target.top,
                    SWP_NOACTIVATE,
                );
            }
            !IsIconic(hwnd).as_bool()
        }
    }

    /// Returns the window to where it was before it was minimized.
    pub fn bring_back(&self) {
        let Some(hwnd) = usable(self.id) else {
            return;
        };
        self.restore_z(hwnd);
        let rect = on_a_screen(self.spot.rect);
        // SAFETY: placement calls on a window that responds.
        unsafe {
            if self.spot.maximized {
                let placement = WINDOWPLACEMENT {
                    showCmd: SW_SHOWMAXIMIZED.0 as u32,
                    rcNormalPosition: self.normal,
                    ..new_placement()
                };
                let _ = SetWindowPlacement(hwnd, &placement);
                return;
            }
            if IsIconic(hwnd).as_bool() {
                // Minimized meanwhile: moving it now would not change where it is restored to,
                // which is still the corner.
                let placement = WINDOWPLACEMENT {
                    showCmd: SW_SHOWNOACTIVATE.0 as u32,
                    rcNormalPosition: to_workspace(rect),
                    ..new_placement()
                };
                let _ = SetWindowPlacement(hwnd, &placement);
            }
            for _ in 0..2 {
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    rect.left,
                    rect.top,
                    rect.right - rect.left,
                    rect.bottom - rect.top,
                    SWP_NOACTIVATE | SWP_NOZORDER,
                );
            }
        }
    }

    /// Minimizes the window for real, so that restoring it returns it to where it was.
    pub fn put_away(&self) {
        let Some(hwnd) = usable(self.id) else {
            return;
        };
        self.restore_z(hwnd);
        let mut placement = WINDOWPLACEMENT {
            showCmd: SW_SHOWMINNOACTIVE.0 as u32,
            rcNormalPosition: self.normal,
            ..new_placement()
        };
        if self.spot.maximized {
            placement.flags = WPF_RESTORETOMAXIMIZED;
        }
        // SAFETY: placement call on a window that responds.
        unsafe {
            let _ = SetWindowPlacement(hwnd, &placement);
        }
    }

    fn restore_z(&self, hwnd: HWND) {
        if self.topmost {
            return;
        }
        // SAFETY: z-order change only.
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_NOTOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }
}

/// The handle of `id` if it can be moved now: the calls here wait for the window's thread, so a
/// hung one is skipped.
fn usable(id: WindowId) -> Option<HWND> {
    // SAFETY: read-only queries by handle.
    window_id_to_hwnd(id).filter(|&hwnd| unsafe {
        IsWindow(Some(hwnd)).as_bool() && !IsHungAppWindow(hwnd).as_bool()
    })
}

fn new_placement() -> WINDOWPLACEMENT {
    WINDOWPLACEMENT {
        length: size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    }
}

/// `rect` in workspace coordinates, whose origin is the main display's work area.
fn to_workspace(rect: RECT) -> RECT {
    // SAFETY: plain query by point.
    let primary = unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) };
    let (dx, dy) = monitor_info(primary).map_or((0, 0), |i| {
        (
            i.rcWork.left - i.rcMonitor.left,
            i.rcWork.top - i.rcMonitor.top,
        )
    });
    RECT {
        left: rect.left - dx,
        top: rect.top - dy,
        right: rect.right - dx,
        bottom: rect.bottom - dy,
    }
}

/// `rect`, or the same size on the nearest display when its own is gone.
fn on_a_screen(rect: RECT) -> RECT {
    if monitor_rects().iter().any(|m| intersects(&rect, m)) {
        return rect;
    }
    // SAFETY: plain query by rectangle.
    let nearest = unsafe { MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST) };
    monitor_info(nearest).map_or(rect, |i| {
        let size = (rect.right - rect.left, rect.bottom - rect.top);
        placed_on(&rect, size, &i.rcWork, &i.rcWork)
    })
}

fn monitor_rects() -> Vec<RECT> {
    unsafe extern "system" fn add(_: HMONITOR, _: HDC, rect: *mut RECT, out: LPARAM) -> BOOL {
        // SAFETY: `out` is the vector below, alive for the whole enumeration.
        unsafe { (*(out.0 as *mut Vec<RECT>)).push(*rect) };
        BOOL(1)
    }
    let mut rects: Vec<RECT> = Vec::new();
    // SAFETY: the callback only runs during this call.
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(add), LPARAM(&raw mut rects as isize));
    }
    rects
}

fn intersects(a: &RECT, b: &RECT) -> bool {
    a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
}

/// Top-left for a window of `size` with one pixel inside `work`, at a corner where the rest of it
/// falls outside every display: bottom right first, then bottom left, top right, top left.
fn parking_corner(
    (w, h): (i32, i32),
    monitor: &RECT,
    work: &RECT,
    others: &[RECT],
) -> Option<(i32, i32)> {
    let (right, left) = (monitor.right - 1, monitor.left + 1 - w);
    let (below, above) = (work.bottom - 1, work.top + 1 - h);
    [(right, below), (left, below), (right, above), (left, above)]
        .into_iter()
        .find(|&(x, y)| {
            let window = RECT {
                left: x,
                top: y,
                right: x + w,
                bottom: y + h,
            };
            !others.iter().any(|m| intersects(&window, m))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn the_parking_corner_never_reaches_another_display() {
        let laptop = rect(0, 0, 1920, 1080);
        let work = rect(0, 0, 1920, 1040);
        let size = (1000, 700);
        let corner = |others: &[RECT]| parking_corner(size, &laptop, &work, others);
        assert_eq!(corner(&[]), Some((1919, 1039)));
        let right = rect(1920, 0, 3840, 1080);
        let left = rect(-1920, 0, 0, 1080);
        assert_eq!(corner(&[right]), Some((-999, 1039)));
        assert_eq!(corner(&[left]), Some((1919, 1039)));
        // A display on each side, as tall as this one: only by not parking is it never seen.
        assert_eq!(corner(&[left, right]), None);
        // Both sides, but the right one sits lower: the top right corner is free.
        let lower_right = rect(1920, 500, 3840, 1580);
        assert_eq!(corner(&[left, lower_right]), Some((1919, -699)));
    }

    /// Uses a fully transparent window, so nothing shows on the screen in use.
    #[cfg(feature = "win-integration")]
    #[test]
    fn a_parked_window_keeps_one_pixel_on_screen_and_comes_back_where_it_was() {
        use crate::windows_enum::hwnd_to_window_id;
        use windows::core::w;
        use windows::Win32::Foundation::COLORREF;
        use windows::Win32::UI::HiDpi::{
            SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, GetForegroundWindow, SetLayeredWindowAttributes,
            ShowWindow, LWA_ALPHA, SW_MAXIMIZE, SW_RESTORE, WS_EX_LAYERED, WS_EX_NOACTIVATE,
            WS_OVERLAPPEDWINDOW,
        };

        unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_NOACTIVATE,
                w!("STATIC"),
                w!("ShareStage park test"),
                WS_OVERLAPPEDWINDOW,
                120,
                140,
                640,
                480,
                None,
                None,
                None,
                None,
            )
        }
        .expect("test window");
        let id = hwnd_to_window_id(hwnd);
        let show = |cmd| unsafe {
            let _ = ShowWindow(hwnd, cmd);
        };
        let iconic = || unsafe { IsIconic(hwnd) }.as_bool();
        let topmost = || unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST.0 != 0;
        unsafe { SetLayeredWindowAttributes(hwnd, COLORREF(0), 0, LWA_ALPHA) }.unwrap();
        show(SW_SHOWNOACTIVATE);

        for maximized in [false, true] {
            if maximized {
                show(SW_MAXIMIZE);
            }
            let before = window_spot(id).expect("on screen");
            assert_eq!(before.maximized, maximized);
            show(SW_SHOWMINNOACTIVE);
            assert_eq!(window_spot(id), None, "no spot while minimized");

            // Maximizing it above may have focused it; parking must not.
            let focused = || unsafe { GetForegroundWindow() } == hwnd;
            let had_focus = focused();
            let Some(parked) = park_minimized_window(id, before) else {
                // No free corner on this machine's displays.
                break;
            };
            let size = |r: RECT| (r.right - r.left, r.bottom - r.top);
            let at_corner = |what: &str| {
                let now = window_spot(id).unwrap_or_else(|| panic!("{what}: not minimized"));
                assert!(!now.maximized && topmost(), "{what}");
                assert_eq!(size(now.rect), size(before.rect), "{what}: same size");
                let seen: Vec<_> = monitor_rects()
                    .into_iter()
                    .filter(|m| intersects(&now.rect, m))
                    .map(|m| now.rect.right.min(m.right) - now.rect.left.max(m.left))
                    .collect();
                assert_eq!(seen, [1], "{what}: one pixel wide on one display");
                assert_eq!(focused(), had_focus, "{what}: takes no focus");
            };
            at_corner("parked");
            // Minimized again by the user: parks again.
            show(SW_SHOWMINNOACTIVE);
            assert!(parked.park());
            at_corner("parked again");
            assert!(!parked.has_left());

            parked.bring_back();
            assert_eq!(window_spot(id), Some(before));
            assert!(!topmost());
            assert!(parked.has_left(), "anywhere but its corner");

            // Minimized while parked, then asked for: back in its place, not at the corner.
            show(SW_SHOWMINNOACTIVE);
            let parked = park_minimized_window(id, before).expect("parks as before");
            show(SW_SHOWMINNOACTIVE);
            parked.bring_back();
            assert_eq!(window_spot(id), Some(before));

            // Put away: really minimized, and restoring it returns it to its place.
            show(SW_SHOWMINNOACTIVE);
            let parked = park_minimized_window(id, before).expect("parks as before");
            parked.put_away();
            assert!(iconic() && !topmost());
            show(SW_RESTORE);
            assert_eq!(window_spot(id), Some(before));
        }
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }
}
