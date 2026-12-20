use crate::privacy::{PrivacyDecision, PrivacyRuleEngine, RuleId, TemporaryGrant};
use crate::types::WindowId;
use std::path::PathBuf;

/// Window metadata for the active recording target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordTarget {
    pub hwnd: WindowId,
    pub process_name: String,
    pub title: String,
}

/// Fail-closed 4-state independent window recording state machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordState {
    Idle,
    Recording {
        target: RecordTarget,
        output_path: PathBuf,
    },
    AutoPausedPrivacy {
        target: RecordTarget,
        rule_id: RuleId,
        rule_label: String,
        output_path: PathBuf,
    },
    Finalizing {
        output_path: PathBuf,
    },
}

/// Input events processed by `RecordMachine`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordEvent {
    Start {
        hwnd: WindowId,
        process_name: String,
        title: String,
        output_path: PathBuf,
    },
    Stop,
    Finalized,
    WindowClosed(WindowId),
    HideWindow(WindowId),
    TitleChanged {
        hwnd: WindowId,
        new_title: String,
    },
    /// User pause (`true`) or resume (`false`); independent of the privacy pause.
    SetUserPaused(bool),
    SafeTitleResumed,
    GrantTemporaryUnlock {
        hwnd: WindowId,
        rule_id: RuleId,
    },
    PrivacyRulesUpdated,
    /// Retarget a running recording to another window (chain recording).
    SwitchTarget {
        hwnd: WindowId,
        process_name: String,
        title: String,
    },
}

/// Side effects emitted by `RecordMachine::handle` for the platform runtime to execute.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordEffect {
    StartRecorder {
        hwnd: WindowId,
        output_path: PathBuf,
    },
    StopRecorder,
    SetRecorderGate {
        accepting: bool,
    },
    PromptUnlockConfirm {
        hwnd: WindowId,
        rule_id: RuleId,
        label: String,
    },
    SwitchRecorderTarget {
        hwnd: WindowId,
    },
}

/// Pure, OS-independent recording state machine enforcing fail-closed privacy guarantees.
#[derive(Debug, Clone)]
pub struct RecordMachine {
    state: RecordState,
    grants: Vec<TemporaryGrant>,
    user_paused: bool,
}

impl Default for RecordMachine {
    fn default() -> Self {
        Self::new()
    }
}

impl RecordMachine {
    /// Creates a new recording machine in fail-closed `Idle` with no temporary grants.
    pub fn new() -> Self {
        Self {
            state: RecordState::Idle,
            grants: Vec::new(),
            user_paused: false,
        }
    }

    /// Returns the current recording state.
    pub fn state(&self) -> &RecordState {
        &self.state
    }

    /// Whether the user has paused the running recording.
    pub fn is_user_paused(&self) -> bool {
        self.user_paused
    }

    /// The recorder gate may be open only while `Recording` and not user-paused.
    pub fn gate_should_accept(&self) -> bool {
        matches!(self.state, RecordState::Recording { .. }) && !self.user_paused
    }

    /// Returns all currently active per-`(hwnd, rule_id)` temporary grants.
    pub fn grants(&self) -> &[TemporaryGrant] {
        &self.grants
    }

    /// Clears all temporary per-`(hwnd, rule_id)` grants.
    pub fn clear_grants(&mut self) {
        self.grants.clear();
    }

    /// Returns the HWND currently bound to `Recording` or `AutoPausedPrivacy`, if any.
    pub fn active_hwnd(&self) -> Option<WindowId> {
        match &self.state {
            RecordState::Recording { target, .. }
            | RecordState::AutoPausedPrivacy { target, .. } => Some(target.hwnd),
            RecordState::Idle | RecordState::Finalizing { .. } => None,
        }
    }

    /// Processes a single event against `engine` and returns ordered runtime side effects.
    pub fn handle(
        &mut self,
        event: RecordEvent,
        engine: &PrivacyRuleEngine,
        auto_shield_on_title_change: bool,
    ) -> Vec<RecordEffect> {
        match event {
            RecordEvent::Start {
                hwnd,
                process_name,
                title,
                output_path,
            } => self.handle_start(hwnd, process_name, title, output_path, engine),
            RecordEvent::Stop => self.handle_stop(),
            RecordEvent::Finalized => self.handle_finalized(),
            RecordEvent::WindowClosed(hwnd) | RecordEvent::HideWindow(hwnd) => {
                self.handle_window_gone(hwnd)
            }
            RecordEvent::TitleChanged { hwnd, new_title } => {
                self.handle_title_changed(hwnd, new_title, engine, auto_shield_on_title_change)
            }
            RecordEvent::SetUserPaused(paused) => self.handle_set_user_paused(paused),
            RecordEvent::SafeTitleResumed => self.handle_safe_title_resumed(engine),
            RecordEvent::GrantTemporaryUnlock { hwnd, rule_id } => {
                self.insert_grant(TemporaryGrant { hwnd, rule_id });
                Vec::new()
            }
            RecordEvent::PrivacyRulesUpdated => self.handle_privacy_rules_updated(engine),
            RecordEvent::SwitchTarget {
                hwnd,
                process_name,
                title,
            } => self.handle_switch_target(hwnd, process_name, title, engine),
        }
    }

    fn handle_start(
        &mut self,
        hwnd: WindowId,
        process_name: String,
        title: String,
        output_path: PathBuf,
        engine: &PrivacyRuleEngine,
    ) -> Vec<RecordEffect> {
        if !matches!(self.state, RecordState::Idle) {
            return Vec::new();
        }

        if let PrivacyDecision::Blocked { rule_id, label } =
            engine.evaluate(&process_name, &title, &self.grants, hwnd)
        {
            return vec![RecordEffect::PromptUnlockConfirm {
                hwnd,
                rule_id,
                label,
            }];
        }

        self.user_paused = false;
        self.state = RecordState::Recording {
            target: RecordTarget {
                hwnd,
                process_name,
                title,
            },
            output_path: output_path.clone(),
        };
        vec![RecordEffect::StartRecorder { hwnd, output_path }]
    }

    fn handle_switch_target(
        &mut self,
        hwnd: WindowId,
        process_name: String,
        title: String,
        engine: &PrivacyRuleEngine,
    ) -> Vec<RecordEffect> {
        let (old_hwnd, was_paused, output_path) = match &self.state {
            RecordState::Recording {
                target,
                output_path,
            } => (target.hwnd, false, output_path.clone()),
            RecordState::AutoPausedPrivacy {
                target,
                output_path,
                ..
            } => (target.hwnd, true, output_path.clone()),
            RecordState::Idle | RecordState::Finalizing { .. } => return Vec::new(),
        };
        if old_hwnd == hwnd {
            return Vec::new();
        }
        self.revoke_grants_for(old_hwnd);

        let target = RecordTarget {
            hwnd,
            process_name,
            title,
        };
        match engine.evaluate(&target.process_name, &target.title, &self.grants, hwnd) {
            PrivacyDecision::Allowed => {
                self.state = RecordState::Recording {
                    target,
                    output_path,
                };
                let mut effects = vec![RecordEffect::SwitchRecorderTarget { hwnd }];
                if was_paused && !self.user_paused {
                    effects.push(RecordEffect::SetRecorderGate { accepting: true });
                }
                effects
            }
            PrivacyDecision::Blocked { rule_id, label } => {
                self.state = RecordState::AutoPausedPrivacy {
                    target,
                    rule_id,
                    rule_label: label,
                    output_path,
                };
                // Close the gate before the new window's frames can arrive.
                vec![
                    RecordEffect::SetRecorderGate { accepting: false },
                    RecordEffect::SwitchRecorderTarget { hwnd },
                ]
            }
        }
    }

    fn handle_set_user_paused(&mut self, paused: bool) -> Vec<RecordEffect> {
        match self.state {
            RecordState::Recording { .. } => {
                if self.user_paused == paused {
                    return Vec::new();
                }
                self.user_paused = paused;
                vec![RecordEffect::SetRecorderGate { accepting: !paused }]
            }
            RecordState::AutoPausedPrivacy { .. } => {
                self.user_paused = paused;
                Vec::new()
            }
            RecordState::Idle | RecordState::Finalizing { .. } => Vec::new(),
        }
    }

    fn handle_stop(&mut self) -> Vec<RecordEffect> {
        match std::mem::replace(&mut self.state, RecordState::Idle) {
            RecordState::Recording { output_path, .. }
            | RecordState::AutoPausedPrivacy { output_path, .. } => {
                self.user_paused = false;
                self.state = RecordState::Finalizing { output_path };
                vec![RecordEffect::StopRecorder]
            }
            prev => {
                self.state = prev;
                Vec::new()
            }
        }
    }

    fn handle_finalized(&mut self) -> Vec<RecordEffect> {
        if matches!(self.state, RecordState::Finalizing { .. }) {
            self.state = RecordState::Idle;
        }
        Vec::new()
    }

    fn handle_window_gone(&mut self, hwnd: WindowId) -> Vec<RecordEffect> {
        self.revoke_grants_for(hwnd);
        match std::mem::replace(&mut self.state, RecordState::Idle) {
            RecordState::Recording {
                target,
                output_path,
            }
            | RecordState::AutoPausedPrivacy {
                target,
                output_path,
                ..
            } if target.hwnd == hwnd => {
                self.user_paused = false;
                self.state = RecordState::Finalizing { output_path };
                vec![RecordEffect::StopRecorder]
            }
            prev => {
                self.state = prev;
                Vec::new()
            }
        }
    }

    fn handle_title_changed(
        &mut self,
        hwnd: WindowId,
        new_title: String,
        engine: &PrivacyRuleEngine,
        auto_shield_on_title_change: bool,
    ) -> Vec<RecordEffect> {
        match std::mem::replace(&mut self.state, RecordState::Idle) {
            RecordState::Recording {
                mut target,
                output_path,
            } => {
                if target.hwnd == hwnd {
                    target.title = new_title;
                    if auto_shield_on_title_change {
                        if let PrivacyDecision::Blocked { rule_id, label } = engine.evaluate(
                            &target.process_name,
                            &target.title,
                            &self.grants,
                            target.hwnd,
                        ) {
                            self.state = RecordState::AutoPausedPrivacy {
                                target,
                                rule_id,
                                rule_label: label,
                                output_path,
                            };
                            return vec![RecordEffect::SetRecorderGate { accepting: false }];
                        }
                    }
                }
                self.state = RecordState::Recording {
                    target,
                    output_path,
                };
                Vec::new()
            }
            RecordState::AutoPausedPrivacy {
                mut target,
                mut rule_id,
                mut rule_label,
                output_path,
            } => {
                if target.hwnd == hwnd {
                    target.title = new_title;
                    if let PrivacyDecision::Blocked {
                        rule_id: next_id,
                        label: next_label,
                    } = engine.evaluate(
                        &target.process_name,
                        &target.title,
                        &self.grants,
                        target.hwnd,
                    ) {
                        rule_id = next_id;
                        rule_label = next_label;
                    }
                }
                self.state = RecordState::AutoPausedPrivacy {
                    target,
                    rule_id,
                    rule_label,
                    output_path,
                };
                Vec::new()
            }
            prev => {
                self.state = prev;
                Vec::new()
            }
        }
    }

    fn handle_safe_title_resumed(&mut self, engine: &PrivacyRuleEngine) -> Vec<RecordEffect> {
        let RecordState::AutoPausedPrivacy { .. } = self.state else {
            return Vec::new();
        };
        let RecordState::AutoPausedPrivacy {
            target,
            output_path,
            ..
        } = std::mem::replace(&mut self.state, RecordState::Idle)
        else {
            return Vec::new();
        };

        match engine.evaluate(
            &target.process_name,
            &target.title,
            &self.grants,
            target.hwnd,
        ) {
            PrivacyDecision::Allowed => {
                self.state = RecordState::Recording {
                    target,
                    output_path,
                };
                if self.user_paused {
                    Vec::new()
                } else {
                    vec![RecordEffect::SetRecorderGate { accepting: true }]
                }
            }
            PrivacyDecision::Blocked { rule_id, label } => {
                self.state = RecordState::AutoPausedPrivacy {
                    target,
                    rule_id,
                    rule_label: label,
                    output_path,
                };
                Vec::new()
            }
        }
    }

    fn handle_privacy_rules_updated(&mut self, engine: &PrivacyRuleEngine) -> Vec<RecordEffect> {
        self.grants.clear();
        match std::mem::replace(&mut self.state, RecordState::Idle) {
            RecordState::Recording {
                target,
                output_path,
            } => {
                if let PrivacyDecision::Blocked { rule_id, label } = engine.evaluate(
                    &target.process_name,
                    &target.title,
                    &self.grants,
                    target.hwnd,
                ) {
                    self.state = RecordState::AutoPausedPrivacy {
                        target,
                        rule_id,
                        rule_label: label,
                        output_path,
                    };
                    vec![RecordEffect::SetRecorderGate { accepting: false }]
                } else {
                    self.state = RecordState::Recording {
                        target,
                        output_path,
                    };
                    Vec::new()
                }
            }
            RecordState::AutoPausedPrivacy {
                target,
                rule_id,
                rule_label,
                output_path,
            } => {
                let (next_id, next_label) = match engine.evaluate(
                    &target.process_name,
                    &target.title,
                    &self.grants,
                    target.hwnd,
                ) {
                    PrivacyDecision::Blocked { rule_id, label } => (rule_id, label),
                    PrivacyDecision::Allowed => (rule_id, rule_label),
                };
                self.state = RecordState::AutoPausedPrivacy {
                    target,
                    rule_id: next_id,
                    rule_label: next_label,
                    output_path,
                };
                Vec::new()
            }
            prev => {
                self.state = prev;
                Vec::new()
            }
        }
    }

    fn insert_grant(&mut self, grant: TemporaryGrant) {
        if !self.grants.contains(&grant) {
            self.grants.push(grant);
        }
    }

    fn revoke_grants_for(&mut self, hwnd: WindowId) {
        self.grants.retain(|grant| grant.hwnd != hwnd);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{NamedRegexRule, PrivacyConfig};

    fn test_engine() -> PrivacyRuleEngine {
        let cfg = PrivacyConfig {
            blocked_title_regexes: ["Gmail", "OTP", "Messenger", "Vietcombank"]
                .into_iter()
                .map(|pattern| NamedRegexRule {
                    label: pattern.to_string(),
                    pattern: pattern.to_string(),
                })
                .collect(),
            ..PrivacyConfig::default()
        };
        let (engine, warnings) = PrivacyRuleEngine::from_config(&cfg);
        assert!(warnings.is_empty());
        engine
    }

    fn safe_start_event(hwnd: WindowId, path: &str) -> RecordEvent {
        RecordEvent::Start {
            hwnd,
            process_name: "code.exe".to_string(),
            title: "main.rs - ShareStage".to_string(),
            output_path: PathBuf::from(path),
        }
    }

    #[test]
    fn start_blocked_app_prompts_unlock_and_stays_idle() {
        let engine = test_engine();
        let mut machine = RecordMachine::new();

        let effects = machine.handle(
            RecordEvent::Start {
                hwnd: WindowId(10),
                process_name: "zalo.exe".to_string(),
                title: "Zalo".to_string(),
                output_path: PathBuf::from("out.mp4"),
            },
            &engine,
            true,
        );

        assert_eq!(machine.state(), &RecordState::Idle);
        assert_eq!(machine.active_hwnd(), None);
        assert_eq!(
            effects,
            vec![RecordEffect::PromptUnlockConfirm {
                hwnd: WindowId(10),
                rule_id: RuleId::Process(0),
                label: "zalo.exe".to_string(),
            }]
        );
    }

    #[test]
    fn granted_start_records_and_stop_finalizes_to_idle() {
        let engine = test_engine();
        let mut machine = RecordMachine::new();
        let hwnd = WindowId(11);
        let out = PathBuf::from("recordings/demo.mp4");

        let blocked_effects = machine.handle(
            RecordEvent::Start {
                hwnd,
                process_name: "chrome.exe".to_string(),
                title: "Inbox - Gmail".to_string(),
                output_path: out.clone(),
            },
            &engine,
            true,
        );
        let rule_id = match blocked_effects.as_slice() {
            [RecordEffect::PromptUnlockConfirm {
                hwnd: h, rule_id, ..
            }] if *h == hwnd => *rule_id,
            other => panic!("expected PromptUnlockConfirm, got {other:?}"),
        };
        assert_eq!(machine.state(), &RecordState::Idle);

        let grant_effects = machine.handle(
            RecordEvent::GrantTemporaryUnlock { hwnd, rule_id },
            &engine,
            true,
        );
        assert!(grant_effects.is_empty());
        assert_eq!(machine.grants(), &[TemporaryGrant { hwnd, rule_id }]);

        let start_effects = machine.handle(
            RecordEvent::Start {
                hwnd,
                process_name: "chrome.exe".to_string(),
                title: "Inbox - Gmail".to_string(),
                output_path: out.clone(),
            },
            &engine,
            true,
        );
        assert_eq!(
            start_effects,
            vec![RecordEffect::StartRecorder {
                hwnd,
                output_path: out.clone(),
            }]
        );
        assert_eq!(machine.active_hwnd(), Some(hwnd));
        assert_eq!(
            machine.state(),
            &RecordState::Recording {
                target: RecordTarget {
                    hwnd,
                    process_name: "chrome.exe".to_string(),
                    title: "Inbox - Gmail".to_string(),
                },
                output_path: out.clone(),
            }
        );

        let stop_effects = machine.handle(RecordEvent::Stop, &engine, true);
        assert_eq!(stop_effects, vec![RecordEffect::StopRecorder]);
        assert_eq!(
            machine.state(),
            &RecordState::Finalizing {
                output_path: out.clone(),
            }
        );
        assert_eq!(machine.active_hwnd(), None);

        let fin_effects = machine.handle(RecordEvent::Finalized, &engine, true);
        assert!(fin_effects.is_empty());
        assert_eq!(machine.state(), &RecordState::Idle);
    }

    #[test]
    fn title_change_pauses_when_auto_shield_enabled_and_always_resumes_on_safe_title() {
        let engine = test_engine();
        let mut machine = RecordMachine::new();
        let hwnd = WindowId(20);
        let out = PathBuf::from("rec.mp4");

        machine.handle(
            RecordEvent::Start {
                hwnd,
                process_name: "chrome.exe".to_string(),
                title: "Docs - Chrome".to_string(),
                output_path: out.clone(),
            },
            &engine,
            false,
        );

        // With auto_shield_on_title_change = false, sensitive title does NOT pause.
        let eff_disabled = machine.handle(
            RecordEvent::TitleChanged {
                hwnd,
                new_title: "Inbox - Gmail".to_string(),
            },
            &engine,
            false,
        );
        assert!(eff_disabled.is_empty());
        assert!(matches!(machine.state(), RecordState::Recording { .. }));

        // With auto_shield_on_title_change = true, sensitive title pauses synchronously.
        let eff_paused = machine.handle(
            RecordEvent::TitleChanged {
                hwnd,
                new_title: "Mã OTP - Bank".to_string(),
            },
            &engine,
            true,
        );
        assert_eq!(
            eff_paused,
            vec![RecordEffect::SetRecorderGate { accepting: false }]
        );
        assert_eq!(
            machine.state(),
            &RecordState::AutoPausedPrivacy {
                target: RecordTarget {
                    hwnd,
                    process_name: "chrome.exe".to_string(),
                    title: "Mã OTP - Bank".to_string(),
                },
                rule_id: RuleId::TitleRegex(1),
                rule_label: "OTP".to_string(),
                output_path: out.clone(),
            }
        );

        // A second TitleChanged to a different blocked regex updates rule_id/rule_label and stays paused.
        let eff_second_block = machine.handle(
            RecordEvent::TitleChanged {
                hwnd,
                new_title: "Vietcombank Login".to_string(),
            },
            &engine,
            true,
        );
        assert!(eff_second_block.is_empty());
        assert_eq!(
            machine.state(),
            &RecordState::AutoPausedPrivacy {
                target: RecordTarget {
                    hwnd,
                    process_name: "chrome.exe".to_string(),
                    title: "Vietcombank Login".to_string(),
                },
                rule_id: RuleId::TitleRegex(3),
                rule_label: "Vietcombank".to_string(),
                output_path: out.clone(),
            }
        );

        // A stale SafeTitleResumed while title is still blocked must NOT resume.
        let eff_stale = machine.handle(RecordEvent::SafeTitleResumed, &engine, true);
        assert!(eff_stale.is_empty());
        assert!(matches!(
            machine.state(),
            RecordState::AutoPausedPrivacy { .. }
        ));

        // Title changes back to safe, then SafeTitleResumed reopens the gate and resumes.
        let eff_safe_title = machine.handle(
            RecordEvent::TitleChanged {
                hwnd,
                new_title: "Docs - Chrome".to_string(),
            },
            &engine,
            true,
        );
        assert!(eff_safe_title.is_empty());
        assert!(matches!(
            machine.state(),
            RecordState::AutoPausedPrivacy { .. }
        ));

        let eff_resumed = machine.handle(RecordEvent::SafeTitleResumed, &engine, true);
        assert_eq!(
            eff_resumed,
            vec![RecordEffect::SetRecorderGate { accepting: true }]
        );
        assert_eq!(
            machine.state(),
            &RecordState::Recording {
                target: RecordTarget {
                    hwnd,
                    process_name: "chrome.exe".to_string(),
                    title: "Docs - Chrome".to_string(),
                },
                output_path: out,
            }
        );
    }

    #[test]
    fn window_closed_and_hide_window_stop_recorder_and_revoke_grants() {
        let engine = test_engine();
        let mut machine = RecordMachine::new();
        let hwnd_a = WindowId(30);
        let hwnd_b = WindowId(31);
        let out_a = PathBuf::from("a.mp4");
        let out_b = PathBuf::from("b.mp4");

        // Grant unlock for hwnd_a and start recording.
        machine.handle(
            RecordEvent::GrantTemporaryUnlock {
                hwnd: hwnd_a,
                rule_id: RuleId::TitleRegex(0),
            },
            &engine,
            true,
        );
        machine.handle(
            RecordEvent::Start {
                hwnd: hwnd_a,
                process_name: "chrome.exe".to_string(),
                title: "Inbox - Gmail".to_string(),
                output_path: out_a.clone(),
            },
            &engine,
            true,
        );
        assert_eq!(machine.grants().len(), 1);

        // Unrelated window close does not stop active recording.
        let unrelated = machine.handle(RecordEvent::WindowClosed(WindowId(999)), &engine, true);
        assert!(unrelated.is_empty());
        assert!(matches!(machine.state(), RecordState::Recording { .. }));

        // Closing active target stops recorder, enters Finalizing, and revokes grants for hwnd_a.
        let closed = machine.handle(RecordEvent::WindowClosed(hwnd_a), &engine, true);
        assert_eq!(closed, vec![RecordEffect::StopRecorder]);
        assert!(machine.grants().is_empty());
        assert_eq!(
            machine.state(),
            &RecordState::Finalizing { output_path: out_a }
        );

        machine.handle(RecordEvent::Finalized, &engine, true);
        assert_eq!(machine.state(), &RecordState::Idle);

        // Now test HideWindow while AutoPausedPrivacy.
        machine.handle(
            RecordEvent::GrantTemporaryUnlock {
                hwnd: hwnd_b,
                rule_id: RuleId::TitleRegex(0),
            },
            &engine,
            true,
        );
        machine.handle(
            RecordEvent::Start {
                hwnd: hwnd_b,
                process_name: "chrome.exe".to_string(),
                title: "Inbox - Gmail".to_string(),
                output_path: out_b.clone(),
            },
            &engine,
            true,
        );
        machine.handle(
            RecordEvent::TitleChanged {
                hwnd: hwnd_b,
                new_title: "OTP 123456".to_string(),
            },
            &engine,
            true,
        );
        assert!(matches!(
            machine.state(),
            RecordState::AutoPausedPrivacy { .. }
        ));

        let hidden = machine.handle(RecordEvent::HideWindow(hwnd_b), &engine, true);
        assert_eq!(hidden, vec![RecordEffect::StopRecorder]);
        assert!(machine.grants().is_empty());
        assert_eq!(
            machine.state(),
            &RecordState::Finalizing { output_path: out_b }
        );
    }

    #[test]
    fn start_while_finalizing_is_ignored_without_clobbering_state() {
        let engine = test_engine();
        let mut machine = RecordMachine::new();
        let hwnd = WindowId(40);
        let original_out = PathBuf::from("first.mp4");

        machine.handle(safe_start_event(hwnd, "first.mp4"), &engine, true);
        machine.handle(RecordEvent::Stop, &engine, true);
        assert_eq!(
            machine.state(),
            &RecordState::Finalizing {
                output_path: original_out.clone(),
            }
        );

        let effects = machine.handle(safe_start_event(WindowId(41), "second.mp4"), &engine, true);
        assert!(effects.is_empty());
        assert_eq!(
            machine.state(),
            &RecordState::Finalizing {
                output_path: original_out,
            }
        );
    }

    #[test]
    fn privacy_rules_updated_clears_grants_and_pauses_newly_blocked_recording() {
        let initial_engine = test_engine();
        let mut machine = RecordMachine::new();
        let hwnd = WindowId(50);
        let out = PathBuf::from("secret.mp4");

        // Unlock Gmail and start recording.
        machine.handle(
            RecordEvent::GrantTemporaryUnlock {
                hwnd,
                rule_id: RuleId::TitleRegex(0),
            },
            &initial_engine,
            true,
        );
        machine.handle(
            RecordEvent::Start {
                hwnd,
                process_name: "chrome.exe".to_string(),
                title: "Inbox - Gmail".to_string(),
                output_path: out.clone(),
            },
            &initial_engine,
            true,
        );
        assert!(matches!(machine.state(), RecordState::Recording { .. }));
        assert_eq!(machine.grants().len(), 1);

        // User edits rules; grants are cleared and recording becomes blocked again.
        let updated_cfg = PrivacyConfig {
            blocked_title_regexes: vec![NamedRegexRule {
                label: "Mail".to_string(),
                pattern: "Gmail".to_string(),
            }],
            ..PrivacyConfig::default()
        };
        let (updated_engine, warnings) = PrivacyRuleEngine::from_config(&updated_cfg);
        assert!(warnings.is_empty());

        let effects = machine.handle(RecordEvent::PrivacyRulesUpdated, &updated_engine, true);
        assert!(machine.grants().is_empty());
        assert_eq!(
            effects,
            vec![RecordEffect::SetRecorderGate { accepting: false }]
        );
        assert_eq!(
            machine.state(),
            &RecordState::AutoPausedPrivacy {
                target: RecordTarget {
                    hwnd,
                    process_name: "chrome.exe".to_string(),
                    title: "Inbox - Gmail".to_string(),
                },
                rule_id: RuleId::TitleRegex(0),
                rule_label: "Mail".to_string(),
                output_path: out,
            }
        );
    }

    #[test]
    fn start_is_ignored_while_recording_or_paused_and_clear_grants_empties_grants() {
        let engine = test_engine();
        let mut machine = RecordMachine::new();
        let hwnd = WindowId(60);
        let out = PathBuf::from("active.mp4");

        machine.handle(
            RecordEvent::GrantTemporaryUnlock {
                hwnd,
                rule_id: RuleId::TitleRegex(0),
            },
            &engine,
            true,
        );
        assert_eq!(machine.grants().len(), 1);

        machine.handle(
            RecordEvent::Start {
                hwnd,
                process_name: "chrome.exe".to_string(),
                title: "Inbox - Gmail".to_string(),
                output_path: out.clone(),
            },
            &engine,
            true,
        );
        assert!(matches!(machine.state(), RecordState::Recording { .. }));

        // Start while Recording is ignored.
        let eff_while_rec =
            machine.handle(safe_start_event(WindowId(61), "other.mp4"), &engine, true);
        assert!(eff_while_rec.is_empty());
        assert_eq!(machine.active_hwnd(), Some(hwnd));

        // Transition to AutoPausedPrivacy; Start while AutoPausedPrivacy is ignored.
        machine.handle(
            RecordEvent::TitleChanged {
                hwnd,
                new_title: "OTP 999999".to_string(),
            },
            &engine,
            true,
        );
        assert!(matches!(
            machine.state(),
            RecordState::AutoPausedPrivacy { .. }
        ));
        let eff_while_paused =
            machine.handle(safe_start_event(WindowId(62), "third.mp4"), &engine, true);
        assert!(eff_while_paused.is_empty());
        assert_eq!(machine.active_hwnd(), Some(hwnd));

        machine.clear_grants();
        assert!(machine.grants().is_empty());
    }

    fn switch_event(hwnd: WindowId, process: &str, title: &str) -> RecordEvent {
        RecordEvent::SwitchTarget {
            hwnd,
            process_name: process.to_string(),
            title: title.to_string(),
        }
    }

    #[test]
    fn switch_target_while_recording_retargets_and_emits_switch_effect() {
        let engine = test_engine();
        let mut machine = RecordMachine::new();
        machine.handle(safe_start_event(WindowId(1), "out.mp4"), &engine, true);

        let effects = machine.handle(
            switch_event(WindowId(2), "code.exe", "lib.rs"),
            &engine,
            true,
        );

        assert_eq!(
            machine.state(),
            &RecordState::Recording {
                target: RecordTarget {
                    hwnd: WindowId(2),
                    process_name: "code.exe".to_string(),
                    title: "lib.rs".to_string(),
                },
                output_path: PathBuf::from("out.mp4"),
            }
        );
        assert!(effects.contains(&RecordEffect::SwitchRecorderTarget { hwnd: WindowId(2) }));
        assert!(!effects.contains(&RecordEffect::StopRecorder));
    }

    #[test]
    fn switch_target_while_privacy_paused_resumes_when_new_window_is_allowed() {
        let engine = test_engine();
        let mut machine = RecordMachine::new();
        machine.handle(safe_start_event(WindowId(1), "out.mp4"), &engine, true);
        machine.handle(
            RecordEvent::TitleChanged {
                hwnd: WindowId(1),
                new_title: "Gmail".to_string(),
            },
            &engine,
            true,
        );
        assert!(matches!(
            machine.state(),
            RecordState::AutoPausedPrivacy { .. }
        ));

        let effects = machine.handle(
            switch_event(WindowId(2), "code.exe", "lib.rs"),
            &engine,
            true,
        );

        assert!(matches!(
            machine.state(),
            RecordState::Recording { target, .. } if target.hwnd == WindowId(2)
        ));
        assert!(effects.contains(&RecordEffect::SwitchRecorderTarget { hwnd: WindowId(2) }));
        assert!(effects.contains(&RecordEffect::SetRecorderGate { accepting: true }));
    }

    #[test]
    fn switch_target_is_ignored_when_idle_or_finalizing() {
        let engine = test_engine();
        let mut machine = RecordMachine::new();
        let effects = machine.handle(
            switch_event(WindowId(2), "code.exe", "lib.rs"),
            &engine,
            true,
        );
        assert!(effects.is_empty());
        assert_eq!(machine.state(), &RecordState::Idle);

        machine.handle(safe_start_event(WindowId(1), "out.mp4"), &engine, true);
        machine.handle(RecordEvent::Stop, &engine, true);
        let before = machine.state().clone();
        assert!(matches!(before, RecordState::Finalizing { .. }));
        let effects = machine.handle(
            switch_event(WindowId(2), "code.exe", "lib.rs"),
            &engine,
            true,
        );
        assert!(effects.is_empty());
        assert_eq!(machine.state(), &before);
    }

    #[test]
    fn switch_target_to_blocked_window_pauses() {
        let engine = test_engine();
        let mut machine = RecordMachine::new();
        machine.handle(safe_start_event(WindowId(1), "out.mp4"), &engine, true);

        let effects = machine.handle(
            switch_event(WindowId(2), "chrome.exe", "Gmail"),
            &engine,
            true,
        );

        assert!(matches!(
            machine.state(),
            RecordState::AutoPausedPrivacy { target, .. } if target.hwnd == WindowId(2)
        ));
        assert!(effects.contains(&RecordEffect::SwitchRecorderTarget { hwnd: WindowId(2) }));
        assert!(effects.contains(&RecordEffect::SetRecorderGate { accepting: false }));
    }

    #[test]
    fn switch_target_to_the_same_window_is_ignored() {
        let engine = test_engine();
        let mut machine = RecordMachine::new();
        machine.handle(safe_start_event(WindowId(1), "out.mp4"), &engine, true);
        let before = machine.state().clone();
        let effects = machine.handle(
            switch_event(WindowId(1), "code.exe", "other"),
            &engine,
            true,
        );
        assert!(effects.is_empty());
        assert_eq!(machine.state(), &before);

        machine.handle(
            RecordEvent::TitleChanged {
                hwnd: WindowId(1),
                new_title: "Gmail".to_string(),
            },
            &engine,
            true,
        );
        let before = machine.state().clone();
        assert!(matches!(before, RecordState::AutoPausedPrivacy { .. }));
        let effects = machine.handle(switch_event(WindowId(1), "code.exe", "safe"), &engine, true);
        assert!(effects.is_empty());
        assert_eq!(machine.state(), &before);
    }

    #[test]
    fn switch_revokes_old_window_grant_and_keeps_new_window_grant() {
        let engine = test_engine();
        let mut machine = RecordMachine::new();
        machine.handle(safe_start_event(WindowId(1), "out.mp4"), &engine, true);
        let old = TemporaryGrant {
            hwnd: WindowId(1),
            rule_id: RuleId::Process(0),
        };
        let new = TemporaryGrant {
            hwnd: WindowId(2),
            rule_id: RuleId::Process(0),
        };
        for g in [&old, &new] {
            machine.handle(
                RecordEvent::GrantTemporaryUnlock {
                    hwnd: g.hwnd,
                    rule_id: g.rule_id,
                },
                &engine,
                true,
            );
        }
        machine.handle(switch_event(WindowId(2), "zalo.exe", "Zalo"), &engine, true);
        assert!(!machine.grants().contains(&old));
        assert!(machine.grants().contains(&new));
        assert!(matches!(machine.state(), RecordState::Recording { .. }));
    }

    fn gate(accepting: bool) -> RecordEffect {
        RecordEffect::SetRecorderGate { accepting }
    }

    fn title_event(hwnd: WindowId, title: &str) -> RecordEvent {
        RecordEvent::TitleChanged {
            hwnd,
            new_title: title.to_string(),
        }
    }

    #[test]
    fn pause_and_resume_toggle_the_gate_while_recording() {
        let engine = test_engine();
        let mut machine = RecordMachine::new();
        machine.handle(safe_start_event(WindowId(1), "out.mp4"), &engine, true);
        assert!(!machine.is_user_paused());
        assert!(machine.gate_should_accept());

        let e = machine.handle(RecordEvent::SetUserPaused(true), &engine, true);
        assert_eq!(e, vec![gate(false)]);
        assert!(machine.is_user_paused());
        assert!(!machine.gate_should_accept());

        let e = machine.handle(RecordEvent::SetUserPaused(true), &engine, true);
        assert!(e.is_empty());

        let e = machine.handle(RecordEvent::SetUserPaused(false), &engine, true);
        assert_eq!(e, vec![gate(true)]);
        assert!(!machine.is_user_paused());
        assert!(machine.gate_should_accept());
    }

    #[test]
    fn user_pause_survives_a_privacy_pause_and_its_end() {
        let engine = test_engine();
        let mut machine = RecordMachine::new();
        let h = WindowId(1);
        machine.handle(safe_start_event(h, "out.mp4"), &engine, true);
        machine.handle(RecordEvent::SetUserPaused(true), &engine, true);

        machine.handle(title_event(h, "Gmail"), &engine, true);
        assert!(matches!(
            machine.state(),
            RecordState::AutoPausedPrivacy { .. }
        ));

        machine.handle(title_event(h, "main.rs"), &engine, true);
        let e = machine.handle(RecordEvent::SafeTitleResumed, &engine, true);
        assert!(matches!(machine.state(), RecordState::Recording { .. }));
        assert!(e.is_empty());
        assert!(machine.is_user_paused());
        assert!(!machine.gate_should_accept());
    }

    #[test]
    fn resume_while_privacy_paused_records_only_after_the_title_is_safe() {
        let engine = test_engine();
        let mut machine = RecordMachine::new();
        let h = WindowId(1);
        machine.handle(safe_start_event(h, "out.mp4"), &engine, true);
        machine.handle(RecordEvent::SetUserPaused(true), &engine, true);
        machine.handle(title_event(h, "Gmail"), &engine, true);

        let e = machine.handle(RecordEvent::SetUserPaused(false), &engine, true);
        assert!(e.is_empty());
        assert!(!machine.gate_should_accept());

        machine.handle(title_event(h, "main.rs"), &engine, true);
        let e = machine.handle(RecordEvent::SafeTitleResumed, &engine, true);
        assert_eq!(e, vec![gate(true)]);
        assert!(machine.gate_should_accept());
    }

    #[test]
    fn chain_switch_keeps_the_user_pause() {
        let engine = test_engine();
        let mut machine = RecordMachine::new();
        machine.handle(safe_start_event(WindowId(1), "out.mp4"), &engine, true);
        machine.handle(RecordEvent::SetUserPaused(true), &engine, true);

        let e = machine.handle(
            switch_event(WindowId(2), "code.exe", "lib.rs"),
            &engine,
            true,
        );
        assert_eq!(
            e,
            vec![RecordEffect::SwitchRecorderTarget { hwnd: WindowId(2) }]
        );
        assert!(machine.is_user_paused());
        assert!(!machine.gate_should_accept());

        // privacy-paused + user-paused, then switch to an allowed window
        machine.handle(title_event(WindowId(2), "Gmail"), &engine, true);
        assert!(matches!(
            machine.state(),
            RecordState::AutoPausedPrivacy { .. }
        ));
        let e = machine.handle(
            switch_event(WindowId(3), "code.exe", "lib.rs"),
            &engine,
            true,
        );
        assert!(matches!(machine.state(), RecordState::Recording { .. }));
        assert_eq!(
            e,
            vec![RecordEffect::SwitchRecorderTarget { hwnd: WindowId(3) }]
        );
        assert!(!machine.gate_should_accept());

        let e = machine.handle(
            switch_event(WindowId(4), "chrome.exe", "Gmail"),
            &engine,
            true,
        );
        assert_eq!(
            e,
            vec![
                gate(false),
                RecordEffect::SwitchRecorderTarget { hwnd: WindowId(4) }
            ]
        );
        assert!(machine.is_user_paused());
    }

    #[test]
    fn a_new_recording_starts_unpaused() {
        let engine = test_engine();
        let mut machine = RecordMachine::new();
        machine.handle(safe_start_event(WindowId(1), "a.mp4"), &engine, true);
        machine.handle(RecordEvent::SetUserPaused(true), &engine, true);
        machine.handle(RecordEvent::Stop, &engine, true);
        machine.handle(RecordEvent::Finalized, &engine, true);
        machine.handle(safe_start_event(WindowId(2), "b.mp4"), &engine, true);
        assert!(!machine.is_user_paused());
        assert!(machine.gate_should_accept());

        machine.handle(RecordEvent::SetUserPaused(true), &engine, true);
        machine.handle(RecordEvent::WindowClosed(WindowId(2)), &engine, true);
        assert!(matches!(machine.state(), RecordState::Finalizing { .. }));
        machine.handle(RecordEvent::Finalized, &engine, true);
        machine.handle(safe_start_event(WindowId(3), "c.mp4"), &engine, true);
        assert!(!machine.is_user_paused());

        machine.handle(RecordEvent::Stop, &engine, true);
        // Finalizing: no-op
        let e = machine.handle(RecordEvent::SetUserPaused(true), &engine, true);
        assert!(e.is_empty());
        assert!(!machine.is_user_paused());
        machine.handle(RecordEvent::Finalized, &engine, true);
        let e = machine.handle(RecordEvent::SetUserPaused(true), &engine, true);
        assert!(e.is_empty());
        assert!(!machine.is_user_paused());
    }

    fn gmail_start_event(hwnd: WindowId) -> RecordEvent {
        RecordEvent::Start {
            hwnd,
            process_name: "chrome.exe".to_string(),
            title: "Inbox - Gmail".to_string(),
            output_path: PathBuf::from("out.mp4"),
        }
    }

    /// Recording "Inbox - Gmail" with no rules, user-paused, then a rule blocks it.
    fn privacy_and_user_paused(machine: &mut RecordMachine) {
        let (open_engine, _) = PrivacyRuleEngine::from_config(&PrivacyConfig::default());
        machine.handle(gmail_start_event(WindowId(1)), &open_engine, true);
        machine.handle(RecordEvent::SetUserPaused(true), &open_engine, true);
        machine.handle(RecordEvent::PrivacyRulesUpdated, &test_engine(), true);
        assert!(matches!(
            machine.state(),
            RecordState::AutoPausedPrivacy { .. }
        ));
        assert!(machine.is_user_paused());
    }

    #[test]
    fn stop_while_privacy_and_user_paused_clears_the_pause() {
        let engine = test_engine();
        let mut machine = RecordMachine::new();
        privacy_and_user_paused(&mut machine);

        let e = machine.handle(RecordEvent::Stop, &engine, true);
        assert_eq!(e, vec![RecordEffect::StopRecorder]);
        assert!(matches!(machine.state(), RecordState::Finalizing { .. }));
        assert!(!machine.is_user_paused());
    }

    #[test]
    fn window_gone_while_privacy_and_user_paused_clears_the_pause() {
        let engine = test_engine();
        for gone in [
            RecordEvent::WindowClosed(WindowId(1)),
            RecordEvent::HideWindow(WindowId(1)),
        ] {
            let mut machine = RecordMachine::new();
            privacy_and_user_paused(&mut machine);

            let e = machine.handle(gone, &engine, true);
            assert_eq!(e, vec![RecordEffect::StopRecorder]);
            assert!(matches!(machine.state(), RecordState::Finalizing { .. }));
            assert!(!machine.is_user_paused());
        }
    }

    #[test]
    fn privacy_rules_update_keeps_the_user_pause_and_never_opens_the_gate() {
        let (open_engine, _) = PrivacyRuleEngine::from_config(&PrivacyConfig::default());
        let mut machine = RecordMachine::new();
        machine.handle(gmail_start_event(WindowId(1)), &open_engine, true);
        machine.handle(RecordEvent::SetUserPaused(true), &open_engine, true);

        // Rules that still allow the window: nothing changes.
        let e = machine.handle(RecordEvent::PrivacyRulesUpdated, &open_engine, true);
        assert!(e.is_empty());
        assert!(matches!(machine.state(), RecordState::Recording { .. }));
        assert!(machine.is_user_paused());

        // Rules that block it: privacy pause on top of the user pause.
        let e = machine.handle(RecordEvent::PrivacyRulesUpdated, &test_engine(), true);
        assert_eq!(e, vec![gate(false)]);
        assert!(machine.is_user_paused());

        // Rules relaxed again and the title deemed safe: still the user's pause.
        let e = machine.handle(RecordEvent::PrivacyRulesUpdated, &open_engine, true);
        assert!(e.is_empty());
        let e = machine.handle(RecordEvent::SafeTitleResumed, &open_engine, true);
        assert!(e.is_empty());
        assert!(matches!(machine.state(), RecordState::Recording { .. }));
        assert!(machine.is_user_paused());
        assert!(!machine.gate_should_accept());
    }
}
