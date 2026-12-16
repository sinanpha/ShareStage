use crate::windows_enum::get_window_title;
use core_domain::{PrivacyDecision, PrivacyRuleEngine, TemporaryGrant, WindowId};
use std::time::{Duration, Instant};

const FALLBACK_POLL_INTERVAL: Duration = Duration::from_millis(250);

/// Metadata identifying a watched window for title/process privacy evaluation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchedWindow {
    pub hwnd: WindowId,
    pub process_name: String,
}

/// Emitted when a watched window violates an active privacy rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchdogTrigger {
    pub hwnd: WindowId,
    pub new_title: String,
    pub decision: PrivacyDecision,
}

/// Synchronous privacy watchdog combining instant WinEvent checks and 250 ms fallback polling.
#[derive(Debug, Default)]
pub struct TitleWatchdog {
    last_fallback_poll: Option<Instant>,
}

impl TitleWatchdog {
    pub fn new() -> Self {
        Self::default()
    }

    /// Reads the current title for `watched.hwnd` and evaluates it against `engine`.
    /// If blocked, invokes `on_blocked` synchronously before returning `Some(WatchdogTrigger)`.
    pub fn check_window_now<F: FnOnce()>(
        &mut self,
        watched: &WatchedWindow,
        engine: &PrivacyRuleEngine,
        grants: &[TemporaryGrant],
        on_blocked: F,
    ) -> Option<WatchdogTrigger> {
        Self::check_window_with_reader(watched, engine, grants, get_window_title, on_blocked)
    }

    /// Runs the 250 ms fallback poll across `watched` windows so apps suppressing
    /// `EVENT_OBJECT_NAMECHANGE` are still caught and blocked synchronously.
    pub fn poll_fallback_if_due<F: FnMut(WindowId)>(
        &mut self,
        now: Instant,
        watched: &[WatchedWindow],
        engine: &PrivacyRuleEngine,
        grants: &[TemporaryGrant],
        on_blocked: F,
    ) -> Vec<WatchdogTrigger> {
        self.poll_fallback_with_reader(now, watched, engine, grants, get_window_title, on_blocked)
    }

    pub(crate) fn check_window_with_reader<R, F>(
        watched: &WatchedWindow,
        engine: &PrivacyRuleEngine,
        grants: &[TemporaryGrant],
        read_title: R,
        on_blocked: F,
    ) -> Option<WatchdogTrigger>
    where
        R: FnOnce(WindowId) -> Option<String>,
        F: FnOnce(),
    {
        let title = read_title(watched.hwnd)?;
        let decision = engine.evaluate(&watched.process_name, &title, grants, watched.hwnd);
        if matches!(decision, PrivacyDecision::Blocked { .. }) {
            on_blocked();
            Some(WatchdogTrigger {
                hwnd: watched.hwnd,
                new_title: title,
                decision,
            })
        } else {
            None
        }
    }

    pub(crate) fn poll_fallback_with_reader<R, F>(
        &mut self,
        now: Instant,
        watched: &[WatchedWindow],
        engine: &PrivacyRuleEngine,
        grants: &[TemporaryGrant],
        mut read_title: R,
        mut on_blocked: F,
    ) -> Vec<WatchdogTrigger>
    where
        R: FnMut(WindowId) -> Option<String>,
        F: FnMut(WindowId),
    {
        if watched.is_empty() {
            return Vec::new();
        }
        if let Some(prev) = self.last_fallback_poll {
            if now.saturating_duration_since(prev) < FALLBACK_POLL_INTERVAL {
                return Vec::new();
            }
        }
        self.last_fallback_poll = Some(now);

        let mut triggers = Vec::new();
        for item in watched {
            if let Some(trigger) =
                Self::check_window_with_reader(item, engine, grants, &mut read_title, || {
                    on_blocked(item.hwnd);
                })
            {
                triggers.push(trigger);
            }
        }
        triggers
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core_domain::{PrivacyConfig, RuleId};
    use std::sync::atomic::{AtomicBool, Ordering};

    /// Title rules for the sensitive titles used in these tests (title blocking is opt-in
    /// via regex rules in `config.toml`).
    fn sensitive_title_cfg() -> PrivacyConfig {
        PrivacyConfig {
            blocked_title_regexes: ["Gmail", "OTP", "Messenger", "Mật khẩu", "Vietcombank"]
                .into_iter()
                .map(|w| core_domain::NamedRegexRule {
                    label: w.to_string(),
                    pattern: format!("(?i){w}"),
                })
                .collect(),
            ..PrivacyConfig::default()
        }
    }

    #[test]
    fn watchdog_triggers_and_closes_gate_synchronously_on_sensitive_title() {
        let (engine, warnings) = PrivacyRuleEngine::from_config(&sensitive_title_cfg());
        assert!(warnings.is_empty());

        let watched = WatchedWindow {
            hwnd: WindowId(42),
            process_name: "chrome.exe".to_string(),
        };
        let gate_accepting = AtomicBool::new(true);

        let safe_trigger = TitleWatchdog::check_window_with_reader(
            &watched,
            &engine,
            &[],
            |_| Some("Q4 Roadmap - Docs".to_string()),
            || gate_accepting.store(false, Ordering::Release),
        );
        assert!(safe_trigger.is_none());
        assert!(gate_accepting.load(Ordering::Acquire));

        let blocked_trigger = TitleWatchdog::check_window_with_reader(
            &watched,
            &engine,
            &[],
            |_| Some("Inbox - Gmail".to_string()),
            || {
                assert!(gate_accepting.load(Ordering::Acquire));
                gate_accepting.store(false, Ordering::Release);
            },
        )
        .expect("sensitive title must trigger");

        assert!(!gate_accepting.load(Ordering::Acquire));
        assert_eq!(blocked_trigger.hwnd, WindowId(42));
        assert_eq!(blocked_trigger.new_title, "Inbox - Gmail");
        assert!(matches!(
            blocked_trigger.decision,
            PrivacyDecision::Blocked {
                rule_id: RuleId::TitleRegex(0),
                ..
            }
        ));

        let granted = [TemporaryGrant {
            hwnd: WindowId(42),
            rule_id: RuleId::TitleRegex(0),
        }];
        let gate_for_grant = AtomicBool::new(true);
        assert!(TitleWatchdog::check_window_with_reader(
            &watched,
            &engine,
            &granted,
            |_| Some("Inbox - Gmail".to_string()),
            || gate_for_grant.store(false, Ordering::Release),
        )
        .is_none());
        assert!(gate_for_grant.load(Ordering::Acquire));

        let mut watchdog = TitleWatchdog::new();
        let t0 = Instant::now();
        let watched_list = [watched];
        let mut blocked_ids = Vec::new();
        let triggers = watchdog.poll_fallback_with_reader(
            t0,
            &watched_list,
            &engine,
            &[],
            |_| Some("OTP Verification".to_string()),
            |id| blocked_ids.push(id),
        );
        assert_eq!(triggers.len(), 1);
        assert_eq!(blocked_ids, vec![WindowId(42)]);

        let early = watchdog.poll_fallback_with_reader(
            t0 + Duration::from_millis(249),
            &watched_list,
            &engine,
            &[],
            |_| Some("OTP Verification".to_string()),
            |id| blocked_ids.push(id),
        );
        assert!(early.is_empty());
        assert_eq!(blocked_ids.len(), 1);

        let due = watchdog.poll_fallback_with_reader(
            t0 + Duration::from_millis(250),
            &watched_list,
            &engine,
            &[],
            |_| Some("OTP Verification".to_string()),
            |id| blocked_ids.push(id),
        );
        assert_eq!(due.len(), 1);
        assert_eq!(blocked_ids, vec![WindowId(42), WindowId(42)]);
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn title_change_win_event_blocks_gate_under_16ms() {
        use crate::hooks::{test_support::SyntheticWindow, WinEventHooks, WinHookEvent};
        use windows::Win32::UI::WindowsAndMessaging::{WINEVENT_OUTOFCONTEXT, WM_APP};

        let win = SyntheticWindow::new("Quarterly Budget - Excel");
        const WM_HOOK_NOTIFY: u32 = WM_APP + 7;
        let (tx, rx) = crossbeam_channel::unbounded();
        let _hooks = WinEventHooks::install_with_flags(
            tx,
            win.hwnd().0 as isize,
            WM_HOOK_NOTIFY,
            WINEVENT_OUTOFCONTEXT,
            None,
        )
        .expect("WinEventHooks install should succeed");

        let _ = win.pump_messages();
        while rx.try_recv().is_ok() {}

        let (engine, _) = PrivacyRuleEngine::from_config(&sensitive_title_cfg());
        let watched = WatchedWindow {
            hwnd: win.window_id(),
            process_name: "chrome.exe".to_string(),
        };
        let mut watchdog = TitleWatchdog::new();
        let gate_accepting = AtomicBool::new(true);

        let started = Instant::now();
        win.set_title("Inbox - Gmail");

        let mut received_name_change = false;
        let deadline = started + Duration::from_millis(500);
        while Instant::now() < deadline {
            let _ = win.pump_messages();
            while let Ok(ev) = rx.try_recv() {
                if ev == WinHookEvent::NameChanged(watched.hwnd) {
                    received_name_change = true;
                    break;
                }
            }
            if received_name_change {
                break;
            }
            std::thread::yield_now();
        }

        assert!(
            received_name_change,
            "expected WinEventHooks to deliver NameChanged for synthetic window"
        );

        let trigger = watchdog.check_window_now(&watched, &engine, &[], || {
            gate_accepting.store(false, Ordering::Release);
        });
        let elapsed = started.elapsed();

        assert!(trigger.is_some());
        assert!(!gate_accepting.load(Ordering::Acquire));
        assert!(
            elapsed < Duration::from_millis(16),
            "expected gate close under 16ms, elapsed={elapsed:?}"
        );

        let fallback_gate = AtomicBool::new(true);
        let fallback_triggers = watchdog.poll_fallback_if_due(
            Instant::now(),
            std::slice::from_ref(&watched),
            &engine,
            &[],
            |id| {
                assert_eq!(id, watched.hwnd);
                fallback_gate.store(false, Ordering::Release);
            },
        );
        assert_eq!(fallback_triggers.len(), 1);
        assert!(!fallback_gate.load(Ordering::Acquire));
    }
}
