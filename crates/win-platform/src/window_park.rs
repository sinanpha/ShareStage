//! Keeps a minimized source playing: Windows stops drawing a minimized window, and Chrome stops
//! when fully covered, so the window is parked at a screen corner with one pixel left on screen.

use crate::window_move::{monitor_info, placed_on};
use crate::windows_enum::{hwnd_to_window_id, window_id_to_hwnd};
use core_domain::WindowId;
use std::mem::size_of;
use windows::core::{w, BOOL, PCWSTR};
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, MonitorFromPoint, MonitorFromRect, HDC, HMONITOR,
    MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL, MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetPropW, GetWindowLongW, GetWindowPlacement, GetWindowRect, IsHungAppWindow,
    IsIconic, IsWindow, IsZoomed, RemovePropW, SetPropW, SetWindowPlacement, SetWindowPos,
    GWL_EXSTYLE, HWND_NOTOPMOST, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_NOZORDER, SW_SHOWMAXIMIZED, SW_SHOWMINNOACTIVE, SW_SHOWNOACTIVATE, WINDOWPLACEMENT,
    WPF_RESTORETOMAXIMIZED, WS_EX_TOPMOST,
};

/// Marks a parked window, on the window itself: it outlives this process, so a window left parked
/// by one that was killed can be given back, and is not taken for one the user keeps on top.
const PARKED_PROP: PCWSTR = w!("ShareStage.Parked");
const PARKED_TOP_LEFT_PROP: PCWSTR = w!("ShareStage.Parked.TopLeft");
const PARKED_BOTTOM_RIGHT_PROP: PCWSTR = w!("ShareStage.Parked.BottomRight");
const MARKED: isize = 1;
const MARKED_MAXIMIZED: isize = 2;
const MARKED_TOPMOST: isize = 4;

/// Where a window is on screen, taken while it is not minimized (Windows does not tell the size
/// of a snapped or maximized window once it is).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WindowSpot {
    rect: RECT,
    maximized: bool,
}

/// The current spot of `id`, or `None` while it is minimized, being reopened (still off every
/// display) or gone.
pub fn window_spot(id: WindowId) -> Option<WindowSpot> {
    let hwnd = window_id_to_hwnd(id)?;
    let mut rect = RECT::default();
    // SAFETY: read-only queries; a dead window only makes them fail.
    unsafe {
        if IsIconic(hwnd).as_bool() {
            return None;
        }
        GetWindowRect(hwnd, &mut rect).ok()?;
        if MonitorFromRect(&rect, MONITOR_DEFAULTTONULL).is_invalid() {
            return None;
        }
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
    /// The top-left it was last parked at.
    corner: (i32, i32),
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
        match read_mark(hwnd) {
            Some(left_parked) => left_parked.topmost,
            None => GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0,
        }
    };
    let normal = if spot.maximized {
        placement.rcNormalPosition
    } else {
        to_workspace(spot.rect)
    };
    let mut parked = ParkedWindow {
        id,
        spot,
        normal,
        topmost,
        corner: (0, 0),
    };
    parked.mark(hwnd);
    if parked.park() {
        return Some(parked);
    }
    unmark(hwnd);
    None
}

/// Gives back the windows an earlier ShareStage left parked because it was killed: minimized for
/// real, or only no longer on top when the user already took them out of the corner. Returns how
/// many there were. Not while another ShareStage runs.
pub fn release_left_parked_windows() -> usize {
    unsafe extern "system" fn add(hwnd: HWND, out: LPARAM) -> BOOL {
        if let Some(parked) = read_mark(hwnd) {
            // SAFETY: `out` is the vector below, alive for the whole enumeration.
            unsafe { (*(out.0 as *mut Vec<ParkedWindow>)).push(parked) };
        }
        BOOL(1)
    }
    let mut left: Vec<ParkedWindow> = Vec::new();
    // SAFETY: the callback only runs during this call.
    unsafe {
        let _ = EnumWindows(Some(add), LPARAM(&raw mut left as isize));
    }
    for parked in &left {
        parked.release_left_over();
    }
    left.len()
}

/// What `ParkedWindow::mark` wrote on `hwnd`. Enough to put it away, not to bring it back.
fn read_mark(hwnd: HWND) -> Option<ParkedWindow> {
    // SAFETY: read-only queries; a missing property reads as null.
    let [flags, top_left, bottom_right] = unsafe {
        [PARKED_PROP, PARKED_TOP_LEFT_PROP, PARKED_BOTTOM_RIGHT_PROP]
            .map(|name| GetPropW(hwnd, name).0 as isize)
    };
    if flags & MARKED == 0 {
        return None;
    }
    let ((left, top), (right, bottom)) = (unpack(top_left), unpack(bottom_right));
    let normal = RECT {
        left,
        top,
        right,
        bottom,
    };
    Some(ParkedWindow {
        id: hwnd_to_window_id(hwnd),
        spot: WindowSpot {
            rect: normal,
            maximized: flags & MARKED_MAXIMIZED != 0,
        },
        normal,
        topmost: flags & MARKED_TOPMOST != 0,
        corner: (0, 0),
    })
}

fn unmark(hwnd: HWND) {
    // SAFETY: removes our own properties; the values are plain numbers, nothing to free.
    unsafe {
        for name in [PARKED_PROP, PARKED_TOP_LEFT_PROP, PARKED_BOTTOM_RIGHT_PROP] {
            let _ = RemovePropW(hwnd, name);
        }
    }
}

/// Two coordinates in one window property (the app is 64-bit only).
fn pack(x: i32, y: i32) -> isize {
    ((i64::from(x) << 32) | i64::from(y as u32)) as isize
}

fn unpack(value: isize) -> (i32, i32) {
    ((value as i64 >> 32) as i32, value as i32)
}

impl ParkedWindow {
    pub fn id(&self) -> WindowId {
        self.id
    }

    fn mark(&self, hwnd: HWND) {
        let mut flags = MARKED;
        if self.spot.maximized {
            flags |= MARKED_MAXIMIZED;
        }
        if self.topmost {
            flags |= MARKED_TOPMOST;
        }
        let n = self.normal;
        // SAFETY: the values are plain numbers. The flags go last: with them, the rest is there.
        unsafe {
            for (name, value) in [
                (PARKED_TOP_LEFT_PROP, pack(n.left, n.top)),
                (PARKED_BOTTOM_RIGHT_PROP, pack(n.right, n.bottom)),
                (PARKED_PROP, flags),
            ] {
                let _ = SetPropW(hwnd, name, Some(HANDLE(value as *mut _)));
            }
        }
    }

    /// For a window found marked at startup.
    fn release_left_over(&self) {
        let in_use = window_spot(self.id).is_some_and(|now| {
            now.maximized
                || monitor_rects().iter().any(|m| {
                    intersects(&now.rect, m)
                        && now.rect.right.min(m.right) - now.rect.left.max(m.left) > 1
                })
        });
        if !in_use {
            self.put_away();
        } else if let Some(hwnd) = usable(self.id) {
            self.restore_z(hwnd);
        }
    }

    /// The corner the window belongs at, or `None` when no corner is free.
    fn free_corner(&self) -> Option<RECT> {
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
        window_spot(self.id).is_some_and(|now| (now.rect.left, now.rect.top) != self.corner)
    }

    /// Puts the window at its corner, un-minimizing it if needed: also for one the user minimized
    /// again, or after the displays changed. Returns whether it is there.
    pub fn park(&mut self) -> bool {
        let Some(hwnd) = usable(self.id) else {
            return false;
        };
        let Some(target) = self.free_corner() else {
            return false;
        };
        self.corner = (target.left, target.top);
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

    /// No longer parked: back among the other windows.
    fn restore_z(&self, hwnd: HWND) {
        unmark(hwnd);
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

    #[test]
    fn coordinates_survive_the_window_property() {
        for (x, y) in [(0, 0), (120, 140), (-1024, 577), (2879, -1703), (-1, -1)] {
            assert_eq!(unpack(pack(x, y)), (x, y));
        }
    }

    /// Uses a fully transparent window, so nothing shows on the screen in use.
    #[cfg(feature = "win-integration")]
    #[test]
    fn a_parked_window_keeps_one_pixel_on_screen_and_comes_back_where_it_was() {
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
            let Some(mut parked) = park_minimized_window(id, before) else {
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

            // Left parked by a process that was killed: the next one minimizes it for real.
            show(SW_SHOWMINNOACTIVE);
            assert!(park_minimized_window(id, before).is_some());
            assert!(topmost() && release_left_parked_windows() >= 1);
            assert!(iconic() && !topmost());
            show(SW_RESTORE);
            assert_eq!(window_spot(id), Some(before));

            // Left parked, minimized by the user, then parked by the next process: it is not one
            // the user keeps on top.
            show(SW_SHOWMINNOACTIVE);
            assert!(park_minimized_window(id, before).is_some());
            show(SW_SHOWMINNOACTIVE);
            let parked = park_minimized_window(id, before).expect("parks as before");
            parked.bring_back();
            assert!(!topmost());
            assert_eq!(window_spot(id), Some(before));

            // Left parked, but the user has it back on screen: stays there, no longer on top.
            show(SW_SHOWMINNOACTIVE);
            assert!(park_minimized_window(id, before).is_some());
            if maximized {
                show(SW_MAXIMIZE);
            } else {
                unsafe { SetWindowPos(hwnd, None, 120, 140, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE) }
                    .unwrap();
            }
            assert!(release_left_parked_windows() >= 1);
            assert!(!iconic() && !topmost());
            assert_eq!(release_left_parked_windows(), 0, "nothing left over");
        }
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }
}
