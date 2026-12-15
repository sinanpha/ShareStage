use crate::windows_enum::hwnd_to_window_id;
use core_domain::WindowId;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::POINT;
use windows::Win32::UI::WindowsAndMessaging::{
    GetAncestor, GetCursorPos, WindowFromPoint, GA_ROOT,
};

const CURSOR_POLL_INTERVAL: Duration = Duration::from_millis(33);

/// Queries the top-level root `WindowId` under the current OS cursor position.
pub fn window_under_cursor_root() -> Option<WindowId> {
    let mut pt = POINT::default();
    unsafe {
        if GetCursorPos(&mut pt).is_err() {
            return None;
        }
        let hwnd = WindowFromPoint(pt);
        if hwnd.is_invalid() {
            return None;
        }
        let root = GetAncestor(hwnd, GA_ROOT);
        if root.is_invalid() {
            return None;
        }
        Some(hwnd_to_window_id(root))
    }
}

/// Evaluates whether cursor capture should be visible given user preference, smart guard,
/// the root window under the cursor, and currently active live shared windows.
pub fn evaluate_cursor_visibility(
    user_pref: bool,
    smart_guard_enabled: bool,
    cursor_root_hwnd: Option<WindowId>,
    active_live_hwnds: &[WindowId],
) -> bool {
    if !user_pref {
        return false;
    }
    if !smart_guard_enabled {
        return true;
    }
    match cursor_root_hwnd {
        Some(root) => active_live_hwnds.contains(&root),
        None => false,
    }
}

/// Throttled (30 Hz / 33 ms) cursor privacy evaluator that emits only on visibility change.
#[derive(Debug, Default)]
pub struct SmartCursorGuard {
    last_poll: Option<Instant>,
    last_visibility: Option<bool>,
}

impl SmartCursorGuard {
    pub fn new() -> Self {
        Self::default()
    }

    /// Evaluates cursor visibility if at least 33 ms have elapsed since the previous check.
    /// Returns `Some(new_visibility)` only when the effective visibility transitions.
    pub fn poll_if_due(
        &mut self,
        now: Instant,
        user_pref: bool,
        smart_guard_enabled: bool,
        active_live_hwnds: &[WindowId],
    ) -> Option<bool> {
        self.poll_if_due_with_probe(
            now,
            user_pref,
            smart_guard_enabled,
            active_live_hwnds,
            window_under_cursor_root,
        )
    }

    /// Bypasses the 33 ms throttle (e.g., on config or window-selection change) and returns
    /// `Some(new_visibility)` only when the effective visibility transitions.
    pub fn force_evaluate(
        &mut self,
        now: Instant,
        user_pref: bool,
        smart_guard_enabled: bool,
        active_live_hwnds: &[WindowId],
    ) -> Option<bool> {
        self.force_evaluate_with_probe(
            now,
            user_pref,
            smart_guard_enabled,
            active_live_hwnds,
            window_under_cursor_root,
        )
    }

    pub(crate) fn poll_if_due_with_probe<F>(
        &mut self,
        now: Instant,
        user_pref: bool,
        smart_guard_enabled: bool,
        active_live_hwnds: &[WindowId],
        probe: F,
    ) -> Option<bool>
    where
        F: FnOnce() -> Option<WindowId>,
    {
        if let Some(prev) = self.last_poll {
            if now.saturating_duration_since(prev) < CURSOR_POLL_INTERVAL {
                return None;
            }
        }
        self.force_evaluate_with_probe(
            now,
            user_pref,
            smart_guard_enabled,
            active_live_hwnds,
            probe,
        )
    }

    pub(crate) fn force_evaluate_with_probe<F>(
        &mut self,
        now: Instant,
        user_pref: bool,
        smart_guard_enabled: bool,
        active_live_hwnds: &[WindowId],
        probe: F,
    ) -> Option<bool>
    where
        F: FnOnce() -> Option<WindowId>,
    {
        self.last_poll = Some(now);
        let cursor_root = if user_pref && smart_guard_enabled {
            probe()
        } else {
            None
        };
        let next = evaluate_cursor_visibility(
            user_pref,
            smart_guard_enabled,
            cursor_root,
            active_live_hwnds,
        );
        if self.last_visibility == Some(next) {
            None
        } else {
            self.last_visibility = Some(next);
            Some(next)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smart_cursor_hides_when_hovering_private_overlay_and_restores_on_shared() {
        let shared = WindowId(100);
        let private_overlay = WindowId(200);
        let live = [shared];

        assert!(evaluate_cursor_visibility(true, true, Some(shared), &live));
        assert!(!evaluate_cursor_visibility(
            true,
            true,
            Some(private_overlay),
            &live
        ));
        assert!(!evaluate_cursor_visibility(true, true, None, &live));
        assert!(evaluate_cursor_visibility(true, true, Some(shared), &live));

        assert!(!evaluate_cursor_visibility(
            false,
            true,
            Some(shared),
            &live
        ));
        assert!(evaluate_cursor_visibility(
            true,
            false,
            Some(private_overlay),
            &live
        ));
    }

    #[test]
    fn smart_cursor_guard_throttles_30hz_and_emits_only_on_change() {
        let shared = WindowId(10);
        let private_overlay = WindowId(20);
        let live = [shared];

        let mut guard = SmartCursorGuard::new();
        let t0 = Instant::now();

        assert_eq!(
            guard.poll_if_due_with_probe(t0, true, true, &live, || Some(shared)),
            Some(true)
        );

        let mut probe_called_early = false;
        assert_eq!(
            guard.poll_if_due_with_probe(t0 + Duration::from_millis(10), true, true, &live, || {
                probe_called_early = true;
                Some(private_overlay)
            }),
            None
        );
        assert!(!probe_called_early);

        assert_eq!(
            guard.poll_if_due_with_probe(t0 + Duration::from_millis(32), true, true, &live, || {
                Some(private_overlay)
            }),
            None
        );

        assert_eq!(
            guard.poll_if_due_with_probe(t0 + Duration::from_millis(33), true, true, &live, || {
                Some(shared)
            }),
            None
        );

        assert_eq!(
            guard.poll_if_due_with_probe(t0 + Duration::from_millis(66), true, true, &live, || {
                Some(private_overlay)
            }),
            Some(false)
        );

        assert_eq!(
            guard.force_evaluate_with_probe(
                t0 + Duration::from_millis(70),
                true,
                true,
                &live,
                || Some(shared)
            ),
            Some(true)
        );

        assert_eq!(
            guard.force_evaluate_with_probe(
                t0 + Duration::from_millis(75),
                true,
                true,
                &live,
                || Some(shared)
            ),
            None
        );

        assert_eq!(
            guard.poll_if_due_with_probe(t0 + Duration::from_millis(90), true, true, &live, || {
                Some(private_overlay)
            }),
            None
        );

        assert_eq!(
            guard.poll_if_due_with_probe(
                t0 + Duration::from_millis(108),
                true,
                true,
                &live,
                || { Some(private_overlay) }
            ),
            Some(false)
        );
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn window_under_cursor_root_queries_os_cursor_safely() {
        let _ = window_under_cursor_root();
    }
}
