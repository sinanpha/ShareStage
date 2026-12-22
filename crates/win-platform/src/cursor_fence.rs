//! Keeps the mouse off the projector while the stage covers it: there it would be lost from the
//! user's sight, over a picture that does not react to clicks.

use core_domain::MonitorInfo;
use windows::Win32::Foundation::RECT;
use windows::Win32::UI::WindowsAndMessaging::{ClipCursor, GetClipCursor};

/// The area the mouse is held in, given back when this is dropped.
#[derive(Debug, Default)]
pub struct CursorFence {
    held: Option<RECT>,
}

impl CursorFence {
    /// Holds the mouse on the displays other than `projector`. Windows lifts such a limit when
    /// another window is activated, so call this again regularly.
    pub fn hold(&mut self, monitors: &[MonitorInfo], projector: &MonitorInfo) {
        let Some(area) = area_without(monitors, projector) else {
            self.release();
            return;
        };
        self.held = Some(area);
        let mut now = RECT::default();
        // SAFETY: plain calls with valid rectangles.
        unsafe {
            // An app may hold the mouse in a smaller area of its own: leave that.
            if GetClipCursor(&mut now).is_err() || !contains(&area, &now) {
                let _ = ClipCursor(Some(&area));
            }
        }
    }

    pub fn release(&mut self) {
        let Some(area) = self.held.take() else {
            return;
        };
        let mut now = RECT::default();
        // SAFETY: plain calls with valid rectangles.
        unsafe {
            if GetClipCursor(&mut now).is_ok() && now == area {
                let _ = ClipCursor(None);
            }
        }
    }
}

impl Drop for CursorFence {
    fn drop(&mut self) {
        self.release();
    }
}

fn rect_of(m: &MonitorInfo) -> RECT {
    RECT {
        left: m.left,
        top: m.top,
        right: m.left + m.width as i32,
        bottom: m.top + m.height as i32,
    }
}

fn contains(outer: &RECT, inner: &RECT) -> bool {
    outer.left <= inner.left
        && outer.top <= inner.top
        && outer.right >= inner.right
        && outer.bottom >= inner.bottom
}

/// The rectangle around every display but `projector`, or `None` when there is no other display
/// or that rectangle would take in part of the projector (it stands between two others).
fn area_without(monitors: &[MonitorInfo], projector: &MonitorInfo) -> Option<RECT> {
    let p = rect_of(projector);
    let area = monitors
        .iter()
        .map(rect_of)
        .filter(|r| *r != p)
        .reduce(|a, b| RECT {
            left: a.left.min(b.left),
            top: a.top.min(b.top),
            right: a.right.max(b.right),
            bottom: a.bottom.max(b.bottom),
        })?;
    let overlaps =
        area.left < p.right && p.left < area.right && area.top < p.bottom && p.top < area.bottom;
    (!overlaps).then_some(area)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn monitor(left: i32, top: i32, width: u32, height: u32) -> MonitorInfo {
        MonitorInfo {
            device_name: format!("{left},{top}"),
            left,
            top,
            width,
            height,
            is_primary: left == 0 && top == 0,
            dpi: 96,
        }
    }

    #[test]
    fn the_mouse_area_leaves_out_only_the_projector() {
        let laptop = monitor(0, 0, 2880, 1800);
        let projector = monitor(-1024, 577, 1024, 768);
        let side = monitor(2880, 0, 1920, 1080);
        let area = |all: &[MonitorInfo]| {
            area_without(all, &projector).map(|r| (r.left, r.top, r.right, r.bottom))
        };
        assert_eq!(
            area(&[laptop.clone(), projector.clone()]),
            Some((0, 0, 2880, 1800))
        );
        assert_eq!(
            area(&[projector.clone(), laptop.clone(), side]),
            Some((0, 0, 4800, 1800))
        );
        // Nowhere else to go, or the projector stands in between: the mouse stays free.
        assert_eq!(area(std::slice::from_ref(&projector)), None);
        let far_left = monitor(-2944, 0, 1920, 1080);
        assert_eq!(area(&[far_left, projector.clone(), laptop]), None);
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn the_mouse_is_held_then_let_go() {
        let clip = || {
            let mut r = RECT::default();
            unsafe { GetClipCursor(&mut r) }.unwrap();
            r
        };
        let monitors = crate::enumerate_monitors();
        let Some(second) = monitors.iter().find(|m| !m.is_primary).cloned() else {
            return;
        };
        let mut fence = CursorFence::default();
        fence.hold(&monitors, &second);
        let Some(area) = area_without(&monitors, &second) else {
            return;
        };
        assert!(contains(&area, &clip()));
        fence.release();
        assert!(!contains(&area, &clip()));
    }
}
