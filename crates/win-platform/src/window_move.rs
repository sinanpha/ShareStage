//! Moves a presented window off the projector, so it stays reachable under the HDMI stage.

use crate::windows_enum::window_id_to_hwnd;
use core_domain::{MonitorInfo, WindowId};
use std::mem::size_of;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, HMONITOR, MONITORINFO,
    MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowLongW, GetWindowRect, IsHungAppWindow, IsIconic, IsWindow, IsWindowVisible, IsZoomed,
    SetWindowPos, ShowWindow, GWL_EXSTYLE, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SW_MAXIMIZE,
    SW_SHOWNOACTIVATE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
};

fn width(r: &RECT) -> i32 {
    r.right - r.left
}

fn height(r: &RECT) -> i32 {
    r.bottom - r.top
}

fn covers(window: &RECT, monitor: &RECT) -> bool {
    window.left <= monitor.left
        && window.top <= monitor.top
        && window.right >= monitor.right
        && window.bottom >= monitor.bottom
}

/// Where a window of `size` goes on `to`: the same relative place it had on `from`, shrunk and
/// shifted as needed to lie fully inside `to`.
pub(crate) fn placed_on(window: &RECT, size: (i32, i32), from: &RECT, to: &RECT) -> RECT {
    let axis = |pos: i32, len: i32, from_lo: i32, from_len: i32, to_lo: i32, to_len: i32| {
        let len = len.min(to_len);
        let offset = i64::from(pos - from_lo) * i64::from(to_len) / i64::from(from_len.max(1));
        let lo = i64::from(to_lo) + offset.clamp(0, i64::from(to_len - len));
        (lo as i32, len)
    };
    let (left, w) = axis(
        window.left,
        size.0,
        from.left,
        width(from),
        to.left,
        width(to),
    );
    let (top, h) = axis(
        window.top,
        size.1,
        from.top,
        height(from),
        to.top,
        height(to),
    );
    RECT {
        left,
        top,
        right: left + w,
        bottom: top + h,
    }
}

pub(crate) fn monitor_info(monitor: HMONITOR) -> Option<MONITORINFO> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` is a valid MONITORINFO with `cbSize` set.
    unsafe { GetMonitorInfoW(monitor, &mut info) }
        .as_bool()
        .then_some(info)
}

fn monitor_handle(monitor: &MonitorInfo) -> Option<HMONITOR> {
    let center = windows::Win32::Foundation::POINT {
        x: monitor.left + (monitor.width / 2) as i32,
        y: monitor.top + (monitor.height / 2) as i32,
    };
    // SAFETY: plain query by point.
    let handle = unsafe { MonitorFromPoint(center, MONITOR_DEFAULTTONULL) };
    (!handle.is_invalid()).then_some(handle)
}

fn window_rect(hwnd: HWND) -> Option<RECT> {
    let mut rect = RECT::default();
    // SAFETY: `rect` is a valid out pointer; a dead window only makes the call fail.
    unsafe { GetWindowRect(hwnd, &mut rect) }.ok()?;
    Some(rect)
}

/// Whether `id` is a window the user works in, not a bar, a dock or another helper that belongs
/// where it is.
pub fn is_app_window(id: WindowId) -> bool {
    // SAFETY: read-only queries by handle.
    window_id_to_hwnd(id).is_some_and(|hwnd| unsafe {
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        IsWindowVisible(hwnd).as_bool() && ex & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) == 0
    })
}

/// Moves `id` from `from` to `to` without activating it, and returns whether it moved. A
/// maximized window stays maximized.
///
/// Left alone: a window that is mostly on another monitor, minimized, or not responding, and a
/// fullscreen one (a slide show or F11), whose controls are elsewhere, such as the presenter
/// view it would cover on `to`.
pub fn move_window_between_monitors(id: WindowId, from: &MonitorInfo, to: &MonitorInfo) -> bool {
    let Some(hwnd) = window_id_to_hwnd(id) else {
        return false;
    };
    let (Some(from), Some(to)) = (monitor_handle(from), monitor_handle(to)) else {
        return false;
    };
    // SAFETY: state queries and window placement by handle; a window that dies meanwhile only
    // makes the calls fail. A hung window is skipped because these calls wait for its thread.
    unsafe {
        if from == to
            || !IsWindow(Some(hwnd)).as_bool()
            || IsIconic(hwnd).as_bool()
            || IsHungAppWindow(hwnd).as_bool()
            // Not the nearest one: a window being reopened is still far off every display.
            || MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL) != from
        {
            return false;
        }
        let (Some(from_info), Some(to_info), Some(rect)) =
            (monitor_info(from), monitor_info(to), window_rect(hwnd))
        else {
            return false;
        };
        let maximized = IsZoomed(hwnd).as_bool();
        if !maximized && covers(&rect, &from_info.rcMonitor) {
            return false;
        }
        if maximized {
            // Un-maximized first, so its restored place moves too; maximizing then fills `to`.
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
        let Some(start) = window_rect(hwnd) else {
            return false;
        };
        let place = |size: (i32, i32)| placed_on(&start, size, &from_info.rcWork, &to_info.rcWork);
        // Moved before it is sized: crossing to another DPI makes the window rescale itself.
        let first = place((width(&start), height(&start)));
        let _ = SetWindowPos(
            hwnd,
            None,
            first.left,
            first.top,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
        if let Some(scaled) = window_rect(hwnd) {
            let fitted = place((width(&scaled), height(&scaled)));
            if fitted != scaled {
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    fitted.left,
                    fitted.top,
                    width(&fitted),
                    height(&fitted),
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        }
        if maximized {
            let _ = ShowWindow(hwnd, SW_MAXIMIZE);
        }
        // An elevated window refuses all of the above.
        MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) == to
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROJECTOR: RECT = RECT {
        left: -1024,
        top: 600,
        right: 0,
        bottom: 1300,
    };
    const LAPTOP: RECT = RECT {
        left: 0,
        top: 50,
        right: 2880,
        bottom: 1700,
    };

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn a_moved_window_keeps_its_relative_place() {
        // A quarter in and halfway down on the projector: the same on the laptop.
        let w = rect(-768, 950, -368, 1150);
        assert_eq!(
            placed_on(&w, (400, 200), &PROJECTOR, &LAPTOP),
            rect(720, 875, 1120, 1075)
        );
    }

    #[test]
    fn a_moved_window_lies_fully_inside_the_target() {
        // At the far corner: pulled back in.
        let corner = rect(-100, 1250, 500, 1750);
        assert_eq!(
            placed_on(&corner, (600, 500), &PROJECTOR, &LAPTOP),
            rect(2280, 1200, 2880, 1700)
        );
        // Hanging off the start edge.
        let off = rect(-1100, 500, -700, 800);
        assert_eq!(
            placed_on(&off, (400, 300), &PROJECTOR, &LAPTOP),
            rect(0, 50, 400, 350)
        );
        // Larger than the target: shrunk to it.
        assert_eq!(
            placed_on(&LAPTOP, (2880, 1650), &LAPTOP, &PROJECTOR),
            PROJECTOR
        );
    }

    #[test]
    fn only_a_window_over_the_whole_monitor_is_fullscreen() {
        assert!(covers(&PROJECTOR, &PROJECTOR));
        assert!(!covers(&rect(-1024, 628, 0, 1300), &PROJECTOR));
    }

    /// Needs a second display; passes without checking anything when there is none. The window is
    /// fully transparent, so nothing shows on a projector in use.
    #[cfg(feature = "win-integration")]
    #[test]
    fn a_window_on_the_second_display_moves_to_the_first_unless_fullscreen() {
        use crate::windows_enum::hwnd_to_window_id;
        use windows::core::w;
        use windows::Win32::Foundation::COLORREF;
        use windows::Win32::UI::HiDpi::{
            SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, DispatchMessageW, GetForegroundWindow, GetMessageW,
            PostThreadMessageW, SetLayeredWindowAttributes, LWA_ALPHA, MSG, WM_QUIT, WS_EX_LAYERED,
            WS_EX_NOACTIVATE, WS_OVERLAPPEDWINDOW,
        };

        unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let monitors = crate::enumerate_monitors();
        let (Some(first), Some(second)) = (
            monitors.iter().find(|m| m.is_primary).cloned(),
            monitors.iter().find(|m| !m.is_primary).cloned(),
        ) else {
            return;
        };

        // The window lives on another thread, as another app's window would.
        let (tx, rx) = std::sync::mpsc::channel();
        let at = (second.left + 100, second.top + 100);
        let owner = std::thread::spawn(move || unsafe {
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_NOACTIVATE,
                w!("STATIC"),
                w!("ShareStage move test"),
                WS_OVERLAPPEDWINDOW,
                at.0,
                at.1,
                500,
                400,
                None,
                None,
                None,
                None,
            )
            .expect("test window");
            SetLayeredWindowAttributes(hwnd, COLORREF(0), 0, LWA_ALPHA).expect("transparent");
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            tx.send((
                hwnd.0 as isize,
                windows::Win32::System::Threading::GetCurrentThreadId(),
            ))
            .unwrap();
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                DispatchMessageW(&msg);
            }
            let _ = DestroyWindow(hwnd);
        });
        let (raw, thread) = rx.recv().unwrap();
        let hwnd = HWND(raw as *mut _);
        let id = hwnd_to_window_id(hwnd);
        let on = |m: &MonitorInfo| unsafe {
            Some(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST)) == monitor_handle(m)
        };

        // An ordinary window.
        assert!(on(&second));
        assert!(move_window_between_monitors(id, &second, &first));
        assert!(on(&first));
        // Already there: nothing to do.
        assert!(!move_window_between_monitors(id, &second, &first));

        // One being reopened: Windows keeps a minimized window far to the left of every display,
        // and it is still there when it becomes the active one. That is not on the projector.
        unsafe {
            SetWindowPos(
                hwnd,
                None,
                -32000,
                -32000,
                500,
                400,
                SWP_NOZORDER | SWP_NOACTIVATE,
            )
            .unwrap();
        }
        assert!(!move_window_between_monitors(id, &second, &first));
        assert!(!move_window_between_monitors(id, &first, &second));

        // A maximized one stays maximized, and its restored place moves with it.
        unsafe {
            SetWindowPos(
                hwnd,
                None,
                at.0,
                at.1,
                500,
                400,
                SWP_NOZORDER | SWP_NOACTIVATE,
            )
            .unwrap();
            let _ = ShowWindow(hwnd, SW_MAXIMIZE);
        }
        assert!(on(&second));
        assert!(move_window_between_monitors(id, &second, &first));
        assert!(on(&first) && unsafe { IsZoomed(hwnd) }.as_bool());
        assert_ne!(unsafe { GetForegroundWindow() }, hwnd, "takes no focus");
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
        assert!(on(&first));

        // A fullscreen one is left where it is.
        unsafe {
            SetWindowPos(
                hwnd,
                None,
                second.left,
                second.top,
                second.width as i32,
                second.height as i32,
                SWP_NOZORDER | SWP_NOACTIVATE,
            )
            .unwrap();
        }
        assert!(!move_window_between_monitors(id, &second, &first));
        assert!(on(&second));

        unsafe {
            PostThreadMessageW(thread, WM_QUIT, Default::default(), Default::default()).unwrap()
        };
        owner.join().unwrap();
        assert!(!move_window_between_monitors(id, &second, &first), "gone");
    }
}
