use crate::layout::SplitRatio;
use crate::privacy::{PrivacyDecision, PrivacyRuleEngine, RuleId, TemporaryGrant};
use crate::types::WindowId;

/// Logical capture slot on the compositor stage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SlotId {
    A,
    B,
}

/// Live vs per-slot soft-frozen state (used when a window in a split is minimized).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotFeed {
    Live,
    SoftFrozen,
}

/// Window metadata and feed status bound to a single stage slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotState {
    pub hwnd: WindowId,
    pub process_name: String,
    pub title: String,
    pub feed: SlotFeed,
}

/// Active window arrangement on stage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LiveLayout {
    Single(SlotState),
    Split {
        a: SlotState,
        b: SlotState,
        ratio: SplitRatio,
    },
}

/// Fail-closed 6-state presentation stage machine (Standby, Live Single/Split, Frozen, Curtain, AutoShielded).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StageState {
    Standby,
    Live(LiveLayout),
    Frozen {
        previous: LiveLayout,
        soft_minimize: bool,
    },
    Curtain {
        previous: Option<LiveLayout>,
    },
    AutoShielded {
        previous: LiveLayout,
        slot: SlotId,
        rule_id: RuleId,
        rule_label: String,
    },
}

/// Input events processed by `StageMachine`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StageEvent {
    SelectPrimary {
        hwnd: WindowId,
        process_name: String,
        title: String,
    },
    SelectSecondary {
        hwnd: WindowId,
        process_name: String,
        title: String,
    },
    RemoveSecondary,
    SetSplitRatio(SplitRatio),
    ToggleFreeze,
    ToggleCurtain,
    WindowMinimized(WindowId),
    WindowRestored(WindowId),
    WindowClosed(WindowId),
    TitleChanged {
        hwnd: WindowId,
        new_title: String,
    },
    RequestResume {
        allow_temporary_grant: bool,
    },
    GrantTemporaryUnlock {
        hwnd: WindowId,
        rule_id: RuleId,
    },
    /// The user hid `hwnd` ("Ẩn nhanh"): it leaves the Stage at once as if it had closed
    /// (an emptied Stage falls to the curtain) and its temporary grants are dropped.
    HideWindow(WindowId),
    PrivacyRulesUpdated,
}

/// Side effects emitted by `StageMachine::handle` for the platform runtime to execute.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StageEffect {
    StartCapture {
        slot: SlotId,
        hwnd: WindowId,
    },
    StopCapture {
        slot: SlotId,
    },
    SetGate {
        slot: SlotId,
        accepting: bool,
    },
    SnapshotFreeze {
        slot: SlotId,
    },
    ClearFreezeTextures,
    RenderNow,
    PromptUnlockConfirm {
        hwnd: WindowId,
        rule_id: RuleId,
        label: String,
    },
}

/// Pure, OS-independent stage state machine enforcing fail-closed privacy guarantees.
#[derive(Debug, Clone)]
pub struct StageMachine {
    state: StageState,
    grants: Vec<TemporaryGrant>,
}

impl Default for StageMachine {
    fn default() -> Self {
        Self::new()
    }
}

impl StageMachine {
    /// Creates a new stage machine in fail-closed `Standby` with no temporary grants.
    pub fn new() -> Self {
        Self {
            state: StageState::Standby,
            grants: Vec::new(),
        }
    }

    /// Returns the current stage state.
    pub fn state(&self) -> &StageState {
        &self.state
    }

    /// Returns all currently active per-`(hwnd, rule_id)` temporary grants.
    pub fn grants(&self) -> &[TemporaryGrant] {
        &self.grants
    }

    /// Clears all temporary per-`(hwnd, rule_id)` grants (e.g. when privacy rules change).
    pub fn clear_grants(&mut self) {
        self.grants.clear();
    }

    /// Returns HWNDs of slots that are currently live and non-frozen in `StageState::Live`.
    pub fn active_live_hwnds(&self) -> Vec<WindowId> {
        let StageState::Live(layout) = &self.state else {
            return Vec::new();
        };

        let mut hwnds = Vec::with_capacity(2);
        match layout {
            LiveLayout::Single(slot) => {
                if slot.feed == SlotFeed::Live {
                    hwnds.push(slot.hwnd);
                }
            }
            LiveLayout::Split { a, b, .. } => {
                if a.feed == SlotFeed::Live {
                    hwnds.push(a.hwnd);
                }
                if b.feed == SlotFeed::Live {
                    hwnds.push(b.hwnd);
                }
            }
        }
        hwnds
    }

    /// Processes a single event against `engine` and returns ordered runtime side effects.
    pub fn handle(&mut self, event: StageEvent, engine: &PrivacyRuleEngine) -> Vec<StageEffect> {
        match event {
            StageEvent::SelectPrimary {
                hwnd,
                process_name,
                title,
            } => self.handle_select_primary(hwnd, process_name, title, engine),
            StageEvent::SelectSecondary {
                hwnd,
                process_name,
                title,
            } => self.handle_select_secondary(hwnd, process_name, title, engine),
            StageEvent::RemoveSecondary => self.handle_remove_secondary(),
            StageEvent::SetSplitRatio(ratio) => self.handle_set_split_ratio(ratio),
            StageEvent::ToggleFreeze => self.handle_toggle_freeze(engine),
            StageEvent::ToggleCurtain => self.handle_toggle_curtain(engine),
            StageEvent::WindowMinimized(hwnd) => self.handle_window_minimized(hwnd),
            StageEvent::WindowRestored(hwnd) => self.handle_window_restored(hwnd, engine),
            StageEvent::WindowClosed(hwnd) => self.handle_window_closed(hwnd, engine),
            StageEvent::TitleChanged { hwnd, new_title } => {
                self.handle_title_changed(hwnd, new_title, engine)
            }
            StageEvent::RequestResume {
                allow_temporary_grant,
            } => self.handle_request_resume(allow_temporary_grant, engine),
            StageEvent::GrantTemporaryUnlock { hwnd, rule_id } => {
                self.insert_grant(TemporaryGrant { hwnd, rule_id });
                Vec::new()
            }
            StageEvent::HideWindow(hwnd) => self.handle_window_closed(hwnd, engine),
            StageEvent::PrivacyRulesUpdated => self.handle_privacy_rules_updated(engine),
        }
    }

    fn handle_select_primary(
        &mut self,
        hwnd: WindowId,
        process_name: String,
        title: String,
        engine: &PrivacyRuleEngine,
    ) -> Vec<StageEffect> {
        if let PrivacyDecision::Blocked { rule_id, label } =
            engine.evaluate(&process_name, &title, &self.grants, hwnd)
        {
            return vec![StageEffect::PromptUnlockConfirm {
                hwnd,
                rule_id,
                label,
            }];
        }

        let mut effects = Vec::new();
        let previous = take_previous_layout(&mut self.state);
        if let Some(prev_layout) = previous {
            match prev_layout {
                LiveLayout::Single(old_a) => {
                    if old_a.hwnd != hwnd {
                        self.revoke_grants_for(old_a.hwnd);
                    }
                }
                LiveLayout::Split {
                    a: old_a, b: old_b, ..
                } => {
                    if old_a.hwnd != hwnd {
                        self.revoke_grants_for(old_a.hwnd);
                    }
                    if old_b.hwnd != hwnd {
                        self.revoke_grants_for(old_b.hwnd);
                    }
                    effects.push(StageEffect::StopCapture { slot: SlotId::B });
                }
            }
        }

        effects.push(StageEffect::StartCapture {
            slot: SlotId::A,
            hwnd,
        });
        effects.push(StageEffect::SetGate {
            slot: SlotId::A,
            accepting: true,
        });
        effects.push(StageEffect::RenderNow);

        self.state = StageState::Live(LiveLayout::Single(SlotState {
            hwnd,
            process_name,
            title,
            feed: SlotFeed::Live,
        }));
        effects
    }

    fn handle_select_secondary(
        &mut self,
        hwnd: WindowId,
        process_name: String,
        title: String,
        engine: &PrivacyRuleEngine,
    ) -> Vec<StageEffect> {
        let StageState::Live(ref layout) = self.state else {
            return Vec::new();
        };

        let primary_hwnd = match layout {
            LiveLayout::Single(a) | LiveLayout::Split { a, .. } => a.hwnd,
        };
        if hwnd == primary_hwnd {
            return Vec::new();
        }

        if let PrivacyDecision::Blocked { rule_id, label } =
            engine.evaluate(&process_name, &title, &self.grants, hwnd)
        {
            return vec![StageEffect::PromptUnlockConfirm {
                hwnd,
                rule_id,
                label,
            }];
        }

        let StageState::Live(prev_layout) = std::mem::replace(&mut self.state, StageState::Standby)
        else {
            return Vec::new();
        };

        let (a, ratio) = match prev_layout {
            LiveLayout::Single(a) => (a, SplitRatio::Even50),
            LiveLayout::Split { a, b: old_b, ratio } => {
                if old_b.hwnd != hwnd && old_b.hwnd != a.hwnd {
                    self.revoke_grants_for(old_b.hwnd);
                }
                (a, ratio)
            }
        };

        self.state = StageState::Live(LiveLayout::Split {
            a,
            b: SlotState {
                hwnd,
                process_name,
                title,
                feed: SlotFeed::Live,
            },
            ratio,
        });

        vec![
            StageEffect::StartCapture {
                slot: SlotId::B,
                hwnd,
            },
            StageEffect::SetGate {
                slot: SlotId::B,
                accepting: true,
            },
            StageEffect::RenderNow,
        ]
    }

    fn handle_remove_secondary(&mut self) -> Vec<StageEffect> {
        let StageState::Live(LiveLayout::Split { .. }) = self.state else {
            return Vec::new();
        };

        let StageState::Live(LiveLayout::Split { a, b, .. }) =
            std::mem::replace(&mut self.state, StageState::Standby)
        else {
            return Vec::new();
        };

        if b.hwnd != a.hwnd {
            self.revoke_grants_for(b.hwnd);
        }
        self.state = single_or_soft_frozen(a);

        vec![
            StageEffect::StopCapture { slot: SlotId::B },
            StageEffect::RenderNow,
        ]
    }

    fn handle_set_split_ratio(&mut self, new_ratio: SplitRatio) -> Vec<StageEffect> {
        let is_live = matches!(self.state, StageState::Live(_));
        let Some(LiveLayout::Split { ratio, .. }) = state_layout_mut(&mut self.state) else {
            return Vec::new();
        };

        *ratio = new_ratio;
        if is_live {
            vec![StageEffect::RenderNow]
        } else {
            Vec::new()
        }
    }

    fn handle_toggle_freeze(&mut self, engine: &PrivacyRuleEngine) -> Vec<StageEffect> {
        match &self.state {
            StageState::Live(_) => {
                let StageState::Live(layout) =
                    std::mem::replace(&mut self.state, StageState::Standby)
                else {
                    return Vec::new();
                };

                let mut effects = Vec::new();
                match &layout {
                    LiveLayout::Single(a) => {
                        if a.feed == SlotFeed::Live {
                            effects.push(StageEffect::SnapshotFreeze { slot: SlotId::A });
                            effects.push(StageEffect::SetGate {
                                slot: SlotId::A,
                                accepting: false,
                            });
                        }
                    }
                    LiveLayout::Split { a, b, .. } => {
                        if a.feed == SlotFeed::Live {
                            effects.push(StageEffect::SnapshotFreeze { slot: SlotId::A });
                            effects.push(StageEffect::SetGate {
                                slot: SlotId::A,
                                accepting: false,
                            });
                        }
                        if b.feed == SlotFeed::Live {
                            effects.push(StageEffect::SnapshotFreeze { slot: SlotId::B });
                            effects.push(StageEffect::SetGate {
                                slot: SlotId::B,
                                accepting: false,
                            });
                        }
                    }
                }
                effects.push(StageEffect::RenderNow);
                self.state = StageState::Frozen {
                    previous: layout,
                    soft_minimize: false,
                };
                effects
            }
            StageState::Frozen { .. } => {
                let StageState::Frozen { previous, .. } =
                    std::mem::replace(&mut self.state, StageState::Standby)
                else {
                    return Vec::new();
                };
                self.restore_or_shield(previous, engine, false)
            }
            StageState::Standby | StageState::Curtain { .. } | StageState::AutoShielded { .. } => {
                Vec::new()
            }
        }
    }

    fn handle_toggle_curtain(&mut self, engine: &PrivacyRuleEngine) -> Vec<StageEffect> {
        let prev_state = std::mem::replace(&mut self.state, StageState::Standby);
        match prev_state {
            StageState::Standby => {
                self.state = StageState::Curtain { previous: None };
                vec![StageEffect::ClearFreezeTextures, StageEffect::RenderNow]
            }
            StageState::Live(layout)
            | StageState::Frozen {
                previous: layout, ..
            }
            | StageState::AutoShielded {
                previous: layout, ..
            } => {
                let mut effects = Vec::new();
                close_all_gates(&layout, &mut effects);
                effects.push(StageEffect::ClearFreezeTextures);
                effects.push(StageEffect::RenderNow);
                self.state = StageState::Curtain {
                    previous: Some(layout),
                };
                effects
            }
            StageState::Curtain {
                previous: Some(layout),
            } => self.restore_or_shield(layout, engine, false),
            StageState::Curtain { previous: None } => {
                self.state = StageState::Standby;
                vec![StageEffect::RenderNow]
            }
        }
    }

    fn handle_window_minimized(&mut self, hwnd: WindowId) -> Vec<StageEffect> {
        let StageState::Live(_) = self.state else {
            return Vec::new();
        };

        let StageState::Live(layout) = std::mem::replace(&mut self.state, StageState::Standby)
        else {
            return Vec::new();
        };

        match layout {
            LiveLayout::Single(s) if s.hwnd == hwnd => {
                self.state = StageState::Frozen {
                    previous: LiveLayout::Single(s),
                    soft_minimize: true,
                };
                vec![
                    StageEffect::SnapshotFreeze { slot: SlotId::A },
                    StageEffect::SetGate {
                        slot: SlotId::A,
                        accepting: false,
                    },
                    StageEffect::RenderNow,
                ]
            }
            LiveLayout::Split {
                mut a,
                mut b,
                ratio,
            } => {
                let mut effects = Vec::new();
                if a.hwnd == hwnd && a.feed == SlotFeed::Live {
                    a.feed = SlotFeed::SoftFrozen;
                    effects.push(StageEffect::SnapshotFreeze { slot: SlotId::A });
                    effects.push(StageEffect::SetGate {
                        slot: SlotId::A,
                        accepting: false,
                    });
                    effects.push(StageEffect::RenderNow);
                } else if b.hwnd == hwnd && b.feed == SlotFeed::Live {
                    b.feed = SlotFeed::SoftFrozen;
                    effects.push(StageEffect::SnapshotFreeze { slot: SlotId::B });
                    effects.push(StageEffect::SetGate {
                        slot: SlotId::B,
                        accepting: false,
                    });
                    effects.push(StageEffect::RenderNow);
                }
                self.state = StageState::Live(LiveLayout::Split { a, b, ratio });
                effects
            }
            other => {
                self.state = StageState::Live(other);
                Vec::new()
            }
        }
    }

    fn handle_window_restored(
        &mut self,
        hwnd: WindowId,
        engine: &PrivacyRuleEngine,
    ) -> Vec<StageEffect> {
        match &self.state {
            StageState::Frozen {
                previous,
                soft_minimize: true,
            } if layout_contains_hwnd(previous, hwnd) => {
                let StageState::Frozen { previous, .. } =
                    std::mem::replace(&mut self.state, StageState::Standby)
                else {
                    return Vec::new();
                };
                self.restore_or_shield(previous, engine, false)
            }
            StageState::Live(LiveLayout::Split { a, b, .. })
                if (a.hwnd == hwnd && a.feed == SlotFeed::SoftFrozen)
                    || (b.hwnd == hwnd && b.feed == SlotFeed::SoftFrozen) =>
            {
                let StageState::Live(LiveLayout::Split {
                    mut a,
                    mut b,
                    ratio,
                }) = std::mem::replace(&mut self.state, StageState::Standby)
                else {
                    return Vec::new();
                };

                let (slot, decision) = if a.hwnd == hwnd && a.feed == SlotFeed::SoftFrozen {
                    a.feed = SlotFeed::Live;
                    (
                        SlotId::A,
                        engine.evaluate(&a.process_name, &a.title, &self.grants, a.hwnd),
                    )
                } else {
                    b.feed = SlotFeed::Live;
                    (
                        SlotId::B,
                        engine.evaluate(&b.process_name, &b.title, &self.grants, b.hwnd),
                    )
                };

                let layout = LiveLayout::Split { a, b, ratio };
                match decision {
                    PrivacyDecision::Allowed => {
                        self.state = StageState::Live(layout);
                        vec![
                            StageEffect::SetGate {
                                slot,
                                accepting: true,
                            },
                            StageEffect::RenderNow,
                        ]
                    }
                    PrivacyDecision::Blocked { rule_id, label } => {
                        let mut effects = Vec::new();
                        close_all_gates(&layout, &mut effects);
                        effects.push(StageEffect::RenderNow);
                        self.state = StageState::AutoShielded {
                            previous: layout,
                            slot,
                            rule_id,
                            rule_label: label,
                        };
                        effects
                    }
                }
            }
            _ => {
                if !matches!(self.state, StageState::Live(_)) {
                    if let Some(layout) = state_layout_mut(&mut self.state) {
                        match layout {
                            LiveLayout::Single(s) => {
                                if s.hwnd == hwnd && s.feed == SlotFeed::SoftFrozen {
                                    s.feed = SlotFeed::Live;
                                }
                            }
                            LiveLayout::Split { a, b, .. } => {
                                if a.hwnd == hwnd && a.feed == SlotFeed::SoftFrozen {
                                    a.feed = SlotFeed::Live;
                                }
                                if b.hwnd == hwnd && b.feed == SlotFeed::SoftFrozen {
                                    b.feed = SlotFeed::Live;
                                }
                            }
                        }
                    }
                }
                Vec::new()
            }
        }
    }

    fn handle_window_closed(
        &mut self,
        hwnd: WindowId,
        engine: &PrivacyRuleEngine,
    ) -> Vec<StageEffect> {
        self.revoke_grants_for(hwnd);

        let prev_state = std::mem::replace(&mut self.state, StageState::Standby);
        match prev_state {
            StageState::Standby | StageState::Curtain { previous: None } => {
                self.state = prev_state;
                Vec::new()
            }
            StageState::Live(layout) => {
                let mut effects = Vec::new();
                match remove_from_layout(layout, hwnd, &mut effects) {
                    CloseOutcome::NotFound(layout) => {
                        self.state = StageState::Live(layout);
                        Vec::new()
                    }
                    CloseOutcome::BecameEmpty => {
                        effects.push(StageEffect::ClearFreezeTextures);
                        effects.push(StageEffect::RenderNow);
                        self.state = StageState::Curtain { previous: None };
                        effects
                    }
                    CloseOutcome::Degraded {
                        remaining,
                        closed_slot,
                    } => {
                        if closed_slot == SlotId::A {
                            effects.push(StageEffect::SetGate {
                                slot: SlotId::A,
                                accepting: remaining.feed == SlotFeed::Live,
                            });
                        }
                        effects.push(StageEffect::RenderNow);
                        self.state = single_or_soft_frozen(remaining);
                        effects
                    }
                }
            }
            StageState::Frozen {
                previous,
                soft_minimize,
            } => {
                let mut effects = Vec::new();
                match remove_from_layout(previous, hwnd, &mut effects) {
                    CloseOutcome::NotFound(previous) => {
                        self.state = StageState::Frozen {
                            previous,
                            soft_minimize,
                        };
                        Vec::new()
                    }
                    CloseOutcome::BecameEmpty => {
                        effects.push(StageEffect::ClearFreezeTextures);
                        effects.push(StageEffect::RenderNow);
                        self.state = StageState::Curtain { previous: None };
                        effects
                    }
                    CloseOutcome::Degraded { mut remaining, .. } => {
                        effects.push(StageEffect::RenderNow);
                        let was_soft = remaining.feed == SlotFeed::SoftFrozen;
                        remaining.feed = SlotFeed::Live;
                        self.state = StageState::Frozen {
                            previous: LiveLayout::Single(remaining),
                            soft_minimize: soft_minimize || was_soft,
                        };
                        effects
                    }
                }
            }
            StageState::Curtain {
                previous: Some(previous),
            } => {
                let mut effects = Vec::new();
                match remove_from_layout(previous, hwnd, &mut effects) {
                    CloseOutcome::NotFound(previous) => {
                        self.state = StageState::Curtain {
                            previous: Some(previous),
                        };
                        Vec::new()
                    }
                    CloseOutcome::BecameEmpty => {
                        effects.push(StageEffect::ClearFreezeTextures);
                        effects.push(StageEffect::RenderNow);
                        self.state = StageState::Curtain { previous: None };
                        effects
                    }
                    CloseOutcome::Degraded { remaining, .. } => {
                        effects.push(StageEffect::RenderNow);
                        self.state = StageState::Curtain {
                            previous: Some(LiveLayout::Single(remaining)),
                        };
                        effects
                    }
                }
            }
            StageState::AutoShielded {
                previous,
                slot: shielded_slot,
                rule_id,
                rule_label,
            } => {
                let mut effects = Vec::new();
                match remove_from_layout(previous, hwnd, &mut effects) {
                    CloseOutcome::NotFound(previous) => {
                        self.state = StageState::AutoShielded {
                            previous,
                            slot: shielded_slot,
                            rule_id,
                            rule_label,
                        };
                        Vec::new()
                    }
                    CloseOutcome::BecameEmpty => {
                        effects.push(StageEffect::ClearFreezeTextures);
                        effects.push(StageEffect::RenderNow);
                        self.state = StageState::Curtain { previous: None };
                        effects
                    }
                    CloseOutcome::Degraded {
                        remaining,
                        closed_slot,
                    } => {
                        if closed_slot == shielded_slot {
                            let next_layout = LiveLayout::Single(remaining);
                            if let Some((_, _, new_rule_id, new_label)) =
                                self.evaluate_layout(&next_layout, engine)
                            {
                                self.state = StageState::AutoShielded {
                                    previous: next_layout,
                                    slot: SlotId::A,
                                    rule_id: new_rule_id,
                                    rule_label: new_label,
                                };
                            } else {
                                // Closed the offending window; remain fail-closed behind Curtain.
                                effects.push(StageEffect::ClearFreezeTextures);
                                self.state = StageState::Curtain {
                                    previous: Some(next_layout),
                                };
                            }
                        } else {
                            self.state = StageState::AutoShielded {
                                previous: LiveLayout::Single(remaining),
                                slot: SlotId::A,
                                rule_id,
                                rule_label,
                            };
                        }
                        effects.push(StageEffect::RenderNow);
                        effects
                    }
                }
            }
        }
    }

    fn handle_title_changed(
        &mut self,
        hwnd: WindowId,
        new_title: String,
        engine: &PrivacyRuleEngine,
    ) -> Vec<StageEffect> {
        let Some(layout) = state_layout_mut(&mut self.state) else {
            return Vec::new();
        };

        let updated = match layout {
            LiveLayout::Single(s) => {
                if s.hwnd == hwnd {
                    s.title = new_title;
                    true
                } else {
                    false
                }
            }
            LiveLayout::Split { a, b, .. } => {
                let mut any = false;
                if a.hwnd == hwnd {
                    a.title = new_title.clone();
                    any = true;
                }
                if b.hwnd == hwnd {
                    b.title = new_title;
                    any = true;
                }
                any
            }
        };

        if !updated || !matches!(self.state, StageState::Live(_)) {
            return Vec::new();
        }

        let StageState::Live(layout_ref) = &self.state else {
            return Vec::new();
        };
        let Some((slot, _, rule_id, label)) = self.evaluate_layout(layout_ref, engine) else {
            return Vec::new();
        };

        let StageState::Live(layout) = std::mem::replace(&mut self.state, StageState::Standby)
        else {
            return Vec::new();
        };
        let mut effects = Vec::new();
        close_all_gates(&layout, &mut effects);
        effects.push(StageEffect::RenderNow);
        self.state = StageState::AutoShielded {
            previous: layout,
            slot,
            rule_id,
            rule_label: label,
        };
        effects
    }

    fn handle_request_resume(
        &mut self,
        allow_temporary_grant: bool,
        engine: &PrivacyRuleEngine,
    ) -> Vec<StageEffect> {
        let StageState::AutoShielded { .. } = self.state else {
            return Vec::new();
        };

        let StageState::AutoShielded {
            previous,
            slot,
            rule_id,
            ..
        } = std::mem::replace(&mut self.state, StageState::Standby)
        else {
            return Vec::new();
        };

        if allow_temporary_grant {
            if let Some(hwnd) = slot_hwnd(&previous, slot) {
                self.insert_grant(TemporaryGrant { hwnd, rule_id });
            }
        }

        self.restore_or_shield(previous, engine, true)
    }

    fn restore_or_shield(
        &mut self,
        layout: LiveLayout,
        engine: &PrivacyRuleEngine,
        emit_prompt_if_blocked: bool,
    ) -> Vec<StageEffect> {
        if let Some((slot, hwnd, rule_id, label)) = self.evaluate_layout(&layout, engine) {
            self.state = StageState::AutoShielded {
                previous: layout,
                slot,
                rule_id,
                rule_label: label.clone(),
            };
            if emit_prompt_if_blocked {
                return vec![StageEffect::PromptUnlockConfirm {
                    hwnd,
                    rule_id,
                    label,
                }];
            }
            return vec![StageEffect::RenderNow];
        }

        if let LiveLayout::Single(mut s) = layout {
            if s.feed == SlotFeed::SoftFrozen {
                s.feed = SlotFeed::Live;
                self.state = StageState::Frozen {
                    previous: LiveLayout::Single(s),
                    soft_minimize: true,
                };
                return vec![
                    StageEffect::SetGate {
                        slot: SlotId::A,
                        accepting: false,
                    },
                    StageEffect::RenderNow,
                ];
            }
            let single = LiveLayout::Single(s);
            let mut effects = Vec::new();
            open_live_gates(&single, &mut effects);
            effects.push(StageEffect::RenderNow);
            self.state = StageState::Live(single);
            return effects;
        }

        let mut effects = Vec::new();
        open_live_gates(&layout, &mut effects);
        effects.push(StageEffect::RenderNow);
        self.state = StageState::Live(layout);
        effects
    }

    fn handle_privacy_rules_updated(&mut self, engine: &PrivacyRuleEngine) -> Vec<StageEffect> {
        self.grants.clear();
        let prev = std::mem::replace(&mut self.state, StageState::Standby);
        match prev {
            StageState::Live(layout) => {
                if let Some((slot, _, rule_id, label)) = self.evaluate_layout(&layout, engine) {
                    let mut effects = Vec::new();
                    close_all_gates(&layout, &mut effects);
                    effects.push(StageEffect::RenderNow);
                    self.state = StageState::AutoShielded {
                        previous: layout,
                        slot,
                        rule_id,
                        rule_label: label,
                    };
                    effects
                } else {
                    self.state = StageState::Live(layout);
                    Vec::new()
                }
            }
            StageState::AutoShielded { previous, .. } => {
                if let Some((slot, _, rule_id, label)) = self.evaluate_layout(&previous, engine) {
                    self.state = StageState::AutoShielded {
                        previous,
                        slot,
                        rule_id,
                        rule_label: label,
                    };
                    Vec::new()
                } else {
                    // Triggering rule was removed; stay fail-closed behind Curtain so a stale RuleId
                    // cannot grant an unrelated rule.
                    self.state = StageState::Curtain {
                        previous: Some(previous),
                    };
                    vec![StageEffect::ClearFreezeTextures, StageEffect::RenderNow]
                }
            }
            other => {
                self.state = other;
                Vec::new()
            }
        }
    }

    fn evaluate_layout(
        &self,
        layout: &LiveLayout,
        engine: &PrivacyRuleEngine,
    ) -> Option<(SlotId, WindowId, RuleId, String)> {
        match layout {
            LiveLayout::Single(a) => {
                match engine.evaluate(&a.process_name, &a.title, &self.grants, a.hwnd) {
                    PrivacyDecision::Blocked { rule_id, label } => {
                        Some((SlotId::A, a.hwnd, rule_id, label))
                    }
                    PrivacyDecision::Allowed => None,
                }
            }
            LiveLayout::Split { a, b, .. } => {
                if let PrivacyDecision::Blocked { rule_id, label } =
                    engine.evaluate(&a.process_name, &a.title, &self.grants, a.hwnd)
                {
                    return Some((SlotId::A, a.hwnd, rule_id, label));
                }
                if let PrivacyDecision::Blocked { rule_id, label } =
                    engine.evaluate(&b.process_name, &b.title, &self.grants, b.hwnd)
                {
                    return Some((SlotId::B, b.hwnd, rule_id, label));
                }
                None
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

enum CloseOutcome {
    NotFound(LiveLayout),
    BecameEmpty,
    Degraded {
        remaining: SlotState,
        closed_slot: SlotId,
    },
}

fn remove_from_layout(
    layout: LiveLayout,
    hwnd: WindowId,
    effects: &mut Vec<StageEffect>,
) -> CloseOutcome {
    match layout {
        LiveLayout::Single(s) => {
            if s.hwnd == hwnd {
                effects.push(StageEffect::StopCapture { slot: SlotId::A });
                effects.push(StageEffect::SetGate {
                    slot: SlotId::A,
                    accepting: false,
                });
                CloseOutcome::BecameEmpty
            } else {
                CloseOutcome::NotFound(LiveLayout::Single(s))
            }
        }
        LiveLayout::Split { a, b, ratio } => {
            if b.hwnd == hwnd {
                effects.push(StageEffect::StopCapture { slot: SlotId::B });
                CloseOutcome::Degraded {
                    remaining: a,
                    closed_slot: SlotId::B,
                }
            } else if a.hwnd == hwnd {
                effects.push(StageEffect::StopCapture { slot: SlotId::A });
                effects.push(StageEffect::StopCapture { slot: SlotId::B });
                effects.push(StageEffect::StartCapture {
                    slot: SlotId::A,
                    hwnd: b.hwnd,
                });
                CloseOutcome::Degraded {
                    remaining: b,
                    closed_slot: SlotId::A,
                }
            } else {
                CloseOutcome::NotFound(LiveLayout::Split { a, b, ratio })
            }
        }
    }
}

fn take_previous_layout(state: &mut StageState) -> Option<LiveLayout> {
    match std::mem::replace(state, StageState::Standby) {
        StageState::Standby | StageState::Curtain { previous: None } => None,
        StageState::Live(layout)
        | StageState::Frozen {
            previous: layout, ..
        }
        | StageState::Curtain {
            previous: Some(layout),
        }
        | StageState::AutoShielded {
            previous: layout, ..
        } => Some(layout),
    }
}

fn state_layout_mut(state: &mut StageState) -> Option<&mut LiveLayout> {
    match state {
        StageState::Standby | StageState::Curtain { previous: None } => None,
        StageState::Live(layout)
        | StageState::Frozen {
            previous: layout, ..
        }
        | StageState::Curtain {
            previous: Some(layout),
        }
        | StageState::AutoShielded {
            previous: layout, ..
        } => Some(layout),
    }
}

fn single_or_soft_frozen(mut slot: SlotState) -> StageState {
    if slot.feed == SlotFeed::SoftFrozen {
        slot.feed = SlotFeed::Live;
        StageState::Frozen {
            previous: LiveLayout::Single(slot),
            soft_minimize: true,
        }
    } else {
        StageState::Live(LiveLayout::Single(slot))
    }
}

fn layout_contains_hwnd(layout: &LiveLayout, hwnd: WindowId) -> bool {
    match layout {
        LiveLayout::Single(a) => a.hwnd == hwnd,
        LiveLayout::Split { a, b, .. } => a.hwnd == hwnd || b.hwnd == hwnd,
    }
}

fn slot_hwnd(layout: &LiveLayout, slot: SlotId) -> Option<WindowId> {
    match (layout, slot) {
        (LiveLayout::Single(a), SlotId::A) => Some(a.hwnd),
        (LiveLayout::Single(_), SlotId::B) => None,
        (LiveLayout::Split { a, .. }, SlotId::A) => Some(a.hwnd),
        (LiveLayout::Split { b, .. }, SlotId::B) => Some(b.hwnd),
    }
}

fn open_live_gates(layout: &LiveLayout, effects: &mut Vec<StageEffect>) {
    match layout {
        LiveLayout::Single(a) => {
            if a.feed == SlotFeed::Live {
                effects.push(StageEffect::SetGate {
                    slot: SlotId::A,
                    accepting: true,
                });
            }
        }
        LiveLayout::Split { a, b, .. } => {
            if a.feed == SlotFeed::Live {
                effects.push(StageEffect::SetGate {
                    slot: SlotId::A,
                    accepting: true,
                });
            }
            if b.feed == SlotFeed::Live {
                effects.push(StageEffect::SetGate {
                    slot: SlotId::B,
                    accepting: true,
                });
            }
        }
    }
}

fn close_all_gates(layout: &LiveLayout, effects: &mut Vec<StageEffect>) {
    effects.push(StageEffect::SetGate {
        slot: SlotId::A,
        accepting: false,
    });
    if matches!(layout, LiveLayout::Split { .. }) {
        effects.push(StageEffect::SetGate {
            slot: SlotId::B,
            accepting: false,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::PrivacyConfig;

    /// Default app rules plus title rules for the sensitive titles these tests use
    /// (title blocking is opt-in via regex rules in `config.toml`).
    fn test_engine() -> PrivacyRuleEngine {
        let cfg = PrivacyConfig {
            blocked_title_regexes: ["Gmail", "OTP", "Messenger", "Vietcombank"]
                .into_iter()
                .map(title_rule)
                .collect(),
            ..PrivacyConfig::default()
        };
        let (engine, warnings) = PrivacyRuleEngine::from_config(&cfg);
        assert!(warnings.is_empty());
        engine
    }

    fn granted_gmail_live(machine: &mut StageMachine, engine: &PrivacyRuleEngine) -> RuleId {
        let effects = machine.handle(
            StageEvent::SelectPrimary {
                hwnd: WindowId(10),
                process_name: "chrome.exe".to_string(),
                title: "Inbox - Gmail".to_string(),
            },
            engine,
        );
        let rule_id = match effects.as_slice() {
            [StageEffect::PromptUnlockConfirm { rule_id, .. }] => *rule_id,
            other => panic!("expected PromptUnlockConfirm, got {other:?}"),
        };
        machine.handle(
            StageEvent::GrantTemporaryUnlock {
                hwnd: WindowId(10),
                rule_id,
            },
            engine,
        );
        machine.handle(
            StageEvent::SelectPrimary {
                hwnd: WindowId(10),
                process_name: "chrome.exe".to_string(),
                title: "Inbox - Gmail".to_string(),
            },
            engine,
        );
        assert!(matches!(machine.state(), StageState::Live(_)));
        rule_id
    }

    #[test]
    fn hiding_the_live_window_takes_it_off_the_stage_at_once() {
        let engine = test_engine();
        let mut machine = StageMachine::new();
        machine.handle(
            StageEvent::SelectPrimary {
                hwnd: WindowId(1),
                process_name: "notepad.exe".to_string(),
                title: "Notes".to_string(),
            },
            &engine,
        );
        assert!(matches!(machine.state(), StageState::Live(_)));

        let effects = machine.handle(StageEvent::HideWindow(WindowId(1)), &engine);

        assert_eq!(machine.state(), &StageState::Curtain { previous: None });
        assert!(effects.contains(&StageEffect::StopCapture { slot: SlotId::A }));
        assert!(effects.contains(&StageEffect::RenderNow));
    }

    #[test]
    fn hiding_a_live_unlocked_window_also_drops_its_grant() {
        let engine = test_engine();
        let mut machine = StageMachine::new();
        granted_gmail_live(&mut machine, &engine);

        machine.handle(StageEvent::HideWindow(WindowId(10)), &engine);

        assert!(machine.grants().is_empty());
        assert_eq!(machine.state(), &StageState::Curtain { previous: None });
    }

    #[test]
    fn hiding_a_window_not_on_stage_only_drops_its_grant() {
        let engine = test_engine();
        let mut machine = StageMachine::new();
        for hwnd in [WindowId(10), WindowId(11)] {
            machine.handle(
                StageEvent::GrantTemporaryUnlock {
                    hwnd,
                    rule_id: RuleId::TitleRegex(0),
                },
                &engine,
            );
        }

        let effects = machine.handle(StageEvent::HideWindow(WindowId(10)), &engine);

        assert!(effects.is_empty());
        assert_eq!(machine.state(), &StageState::Standby);
        assert_eq!(
            machine.grants(),
            &[TemporaryGrant {
                hwnd: WindowId(11),
                rule_id: RuleId::TitleRegex(0),
            }]
        );
    }

    #[test]
    fn starts_in_standby_default_deny() {
        let engine = test_engine();
        let mut machine = StageMachine::new();

        assert_eq!(machine.state(), &StageState::Standby);
        assert!(machine.grants().is_empty());
        assert!(machine.active_live_hwnds().is_empty());

        let effects = machine.handle(
            StageEvent::SelectPrimary {
                hwnd: WindowId(10),
                process_name: "chrome.exe".to_string(),
                title: "Inbox - Gmail".to_string(),
            },
            &engine,
        );

        assert_eq!(machine.state(), &StageState::Standby);
        assert!(machine.active_live_hwnds().is_empty());
        let rule_id = match effects.as_slice() {
            [StageEffect::PromptUnlockConfirm {
                hwnd: WindowId(10),
                rule_id,
                label,
            }] if label == "Gmail" => *rule_id,
            other => panic!("expected PromptUnlockConfirm for Gmail, got {other:?}"),
        };

        machine.handle(
            StageEvent::GrantTemporaryUnlock {
                hwnd: WindowId(10),
                rule_id,
            },
            &engine,
        );
        assert_eq!(
            machine.grants(),
            &[TemporaryGrant {
                hwnd: WindowId(10),
                rule_id,
            }]
        );

        // Exact (hwnd, rule_id) grant allows selecting that window, but not a different rule on it.
        let otp_effects = machine.handle(
            StageEvent::SelectPrimary {
                hwnd: WindowId(10),
                process_name: "chrome.exe".to_string(),
                title: "Inbox - Gmail - OTP 123456".to_string(),
            },
            &engine,
        );
        assert_eq!(machine.state(), &StageState::Standby);
        assert!(matches!(
            otp_effects.as_slice(),
            [StageEffect::PromptUnlockConfirm {
                hwnd: WindowId(10),
                label,
                ..
            }] if label == "OTP"
        ));

        let ok_effects = machine.handle(
            StageEvent::SelectPrimary {
                hwnd: WindowId(10),
                process_name: "chrome.exe".to_string(),
                title: "Inbox - Gmail".to_string(),
            },
            &engine,
        );
        assert!(matches!(
            machine.state(),
            StageState::Live(LiveLayout::Single(SlotState {
                hwnd: WindowId(10),
                feed: SlotFeed::Live,
                ..
            }))
        ));
        assert_eq!(machine.active_live_hwnds(), vec![WindowId(10)]);
        assert!(ok_effects.contains(&StageEffect::StartCapture {
            slot: SlotId::A,
            hwnd: WindowId(10),
        }));
        assert!(ok_effects.contains(&StageEffect::SetGate {
            slot: SlotId::A,
            accepting: true,
        }));
    }

    #[test]
    fn minimize_one_slot_in_split_soft_freezes_only_that_slot_and_swap_other_preserves_grant() {
        let engine = test_engine();
        let mut machine = StageMachine::new();

        let gmail_rule = match engine.evaluate("chrome.exe", "Inbox - Gmail", &[], WindowId(1)) {
            PrivacyDecision::Blocked { rule_id, .. } => rule_id,
            PrivacyDecision::Allowed => panic!("expected Gmail to be blocked"),
        };
        let zalo_rule = match engine.evaluate("zalo.exe", "Team Chat", &[], WindowId(2)) {
            PrivacyDecision::Blocked { rule_id, .. } => rule_id,
            PrivacyDecision::Allowed => panic!("expected zalo.exe to be blocked"),
        };

        machine.handle(
            StageEvent::GrantTemporaryUnlock {
                hwnd: WindowId(1),
                rule_id: gmail_rule,
            },
            &engine,
        );
        machine.handle(
            StageEvent::GrantTemporaryUnlock {
                hwnd: WindowId(2),
                rule_id: zalo_rule,
            },
            &engine,
        );

        machine.handle(
            StageEvent::SelectPrimary {
                hwnd: WindowId(1),
                process_name: "chrome.exe".to_string(),
                title: "Inbox - Gmail".to_string(),
            },
            &engine,
        );
        machine.handle(
            StageEvent::SelectSecondary {
                hwnd: WindowId(2),
                process_name: "zalo.exe".to_string(),
                title: "Team Chat".to_string(),
            },
            &engine,
        );

        let min_effects = machine.handle(StageEvent::WindowMinimized(WindowId(1)), &engine);
        assert!(min_effects.contains(&StageEffect::SnapshotFreeze { slot: SlotId::A }));
        assert!(min_effects.contains(&StageEffect::SetGate {
            slot: SlotId::A,
            accepting: false,
        }));
        assert!(!min_effects.contains(&StageEffect::SnapshotFreeze { slot: SlotId::B }));
        assert!(!min_effects.contains(&StageEffect::SetGate {
            slot: SlotId::B,
            accepting: false,
        }));

        match machine.state() {
            StageState::Live(LiveLayout::Split { a, b, ratio }) => {
                assert_eq!(a.hwnd, WindowId(1));
                assert_eq!(a.feed, SlotFeed::SoftFrozen);
                assert_eq!(b.hwnd, WindowId(2));
                assert_eq!(b.feed, SlotFeed::Live);
                assert_eq!(*ratio, SplitRatio::Even50);
            }
            other => panic!("expected Live(Split), got {other:?}"),
        }
        assert_eq!(machine.active_live_hwnds(), vec![WindowId(2)]);

        // Swap Slot B to Window 3: preserves Slot A's SoftFrozen state AND Slot A's TemporaryGrant,
        // while revoking replaced Window 2's TemporaryGrant.
        let swap_effects = machine.handle(
            StageEvent::SelectSecondary {
                hwnd: WindowId(3),
                process_name: "powerpnt.exe".to_string(),
                title: "Quarterly Review.pptx".to_string(),
            },
            &engine,
        );
        assert!(swap_effects.contains(&StageEffect::StartCapture {
            slot: SlotId::B,
            hwnd: WindowId(3),
        }));
        assert!(swap_effects.contains(&StageEffect::SetGate {
            slot: SlotId::B,
            accepting: true,
        }));

        match machine.state() {
            StageState::Live(LiveLayout::Split { a, b, .. }) => {
                assert_eq!(a.hwnd, WindowId(1));
                assert_eq!(a.feed, SlotFeed::SoftFrozen);
                assert_eq!(b.hwnd, WindowId(3));
                assert_eq!(b.feed, SlotFeed::Live);
            }
            other => panic!("expected Live(Split), got {other:?}"),
        }
        assert_eq!(
            machine.grants(),
            &[TemporaryGrant {
                hwnd: WindowId(1),
                rule_id: gmail_rule,
            }]
        );
        assert_eq!(machine.active_live_hwnds(), vec![WindowId(3)]);

        // Restoring Window 1 succeeds because its grant was preserved.
        let restore_effects = machine.handle(StageEvent::WindowRestored(WindowId(1)), &engine);
        assert!(restore_effects.contains(&StageEffect::SetGate {
            slot: SlotId::A,
            accepting: true,
        }));
        assert_eq!(machine.active_live_hwnds(), vec![WindowId(1), WindowId(3)]);
    }

    #[test]
    fn title_change_triggers_auto_shield_and_blocks_resume_while_sensitive() {
        let engine = test_engine();
        let mut machine = StageMachine::new();

        machine.handle(
            StageEvent::SelectPrimary {
                hwnd: WindowId(1),
                process_name: "chrome.exe".to_string(),
                title: "Product Roadmap".to_string(),
            },
            &engine,
        );
        machine.handle(
            StageEvent::SelectSecondary {
                hwnd: WindowId(2),
                process_name: "code.exe".to_string(),
                title: "main.rs".to_string(),
            },
            &engine,
        );

        let shield_effects = machine.handle(
            StageEvent::TitleChanged {
                hwnd: WindowId(1),
                new_title: "Inbox - Gmail".to_string(),
            },
            &engine,
        );
        assert!(shield_effects.contains(&StageEffect::SetGate {
            slot: SlotId::A,
            accepting: false,
        }));
        assert!(shield_effects.contains(&StageEffect::SetGate {
            slot: SlotId::B,
            accepting: false,
        }));
        assert!(shield_effects.contains(&StageEffect::RenderNow));
        assert!(machine.active_live_hwnds().is_empty());

        match machine.state() {
            StageState::AutoShielded {
                slot, rule_label, ..
            } => {
                assert_eq!(*slot, SlotId::A);
                assert_eq!(rule_label, "Gmail");
            }
            other => panic!("expected AutoShielded, got {other:?}"),
        }

        // Unconfirmed resume while title is still sensitive must fail-closed.
        let resume_effects = machine.handle(
            StageEvent::RequestResume {
                allow_temporary_grant: false,
            },
            &engine,
        );
        assert!(matches!(machine.state(), StageState::AutoShielded { .. }));
        assert!(matches!(
            resume_effects.as_slice(),
            [StageEffect::PromptUnlockConfirm {
                hwnd: WindowId(1),
                label,
                ..
            }] if label == "Gmail"
        ));

        // ToggleFreeze cannot bypass AutoShielded.
        let freeze_effects = machine.handle(StageEvent::ToggleFreeze, &engine);
        assert!(freeze_effects.is_empty());
        assert!(matches!(machine.state(), StageState::AutoShielded { .. }));
    }

    #[test]
    fn resume_succeeds_after_title_becomes_safe_or_with_explicit_grant() {
        let engine = test_engine();

        // Path A: Title becomes safe, then RequestResume { allow_temporary_grant: false }.
        let mut m1 = StageMachine::new();
        m1.handle(
            StageEvent::SelectPrimary {
                hwnd: WindowId(1),
                process_name: "chrome.exe".to_string(),
                title: "Architecture Slides".to_string(),
            },
            &engine,
        );
        m1.handle(
            StageEvent::TitleChanged {
                hwnd: WindowId(1),
                new_title: "Vietcombank Internet Banking".to_string(),
            },
            &engine,
        );
        assert!(matches!(m1.state(), StageState::AutoShielded { .. }));

        // Switching tab back to safe title keeps AutoShielded until explicit RequestResume.
        let safe_title_effects = m1.handle(
            StageEvent::TitleChanged {
                hwnd: WindowId(1),
                new_title: "Architecture Slides".to_string(),
            },
            &engine,
        );
        assert!(safe_title_effects.is_empty());
        assert!(matches!(m1.state(), StageState::AutoShielded { .. }));

        let resume_ok = m1.handle(
            StageEvent::RequestResume {
                allow_temporary_grant: false,
            },
            &engine,
        );
        assert!(matches!(
            m1.state(),
            StageState::Live(LiveLayout::Single(SlotState {
                hwnd: WindowId(1),
                feed: SlotFeed::Live,
                ..
            }))
        ));
        assert!(resume_ok.contains(&StageEffect::SetGate {
            slot: SlotId::A,
            accepting: true,
        }));
        assert!(resume_ok.contains(&StageEffect::RenderNow));
        assert!(m1.grants().is_empty());

        // Path B: Title remains sensitive, RequestResume { allow_temporary_grant: true }.
        let mut m2 = StageMachine::new();
        m2.handle(
            StageEvent::SelectPrimary {
                hwnd: WindowId(2),
                process_name: "chrome.exe".to_string(),
                title: "Notes".to_string(),
            },
            &engine,
        );
        m2.handle(
            StageEvent::TitleChanged {
                hwnd: WindowId(2),
                new_title: "Inbox - Gmail".to_string(),
            },
            &engine,
        );
        let resume_grant = m2.handle(
            StageEvent::RequestResume {
                allow_temporary_grant: true,
            },
            &engine,
        );
        assert!(matches!(
            m2.state(),
            StageState::Live(LiveLayout::Single(SlotState {
                hwnd: WindowId(2),
                feed: SlotFeed::Live,
                ..
            }))
        ));
        assert_eq!(m2.grants().len(), 1);
        assert_eq!(m2.grants()[0].hwnd, WindowId(2));
        assert!(resume_grant.contains(&StageEffect::SetGate {
            slot: SlotId::A,
            accepting: true,
        }));

        // Path C: Two sensitive rules on same window -> first grant catches the second rule fail-closed.
        let mut m3 = StageMachine::new();
        m3.handle(
            StageEvent::SelectPrimary {
                hwnd: WindowId(3),
                process_name: "chrome.exe".to_string(),
                title: "Notes".to_string(),
            },
            &engine,
        );
        m3.handle(
            StageEvent::TitleChanged {
                hwnd: WindowId(3),
                new_title: "Inbox - Gmail - OTP 999999".to_string(),
            },
            &engine,
        );
        let first_resume = m3.handle(
            StageEvent::RequestResume {
                allow_temporary_grant: true,
            },
            &engine,
        );
        assert!(matches!(m3.state(), StageState::AutoShielded { .. }));
        assert!(matches!(
            first_resume.as_slice(),
            [StageEffect::PromptUnlockConfirm {
                hwnd: WindowId(3),
                label,
                ..
            }] if label == "OTP"
        ));
        let second_resume = m3.handle(
            StageEvent::RequestResume {
                allow_temporary_grant: true,
            },
            &engine,
        );
        assert!(matches!(
            m3.state(),
            StageState::Live(LiveLayout::Single(SlotState {
                hwnd: WindowId(3),
                feed: SlotFeed::Live,
                ..
            }))
        ));
        assert_eq!(m3.grants().len(), 2);
        assert!(second_resume.contains(&StageEffect::SetGate {
            slot: SlotId::A,
            accepting: true,
        }));
    }

    #[test]
    fn closing_one_split_window_degrades_to_single_and_closing_last_enters_curtain() {
        let engine = test_engine();
        let mut machine = StageMachine::new();

        let gmail_rule = match engine.evaluate("chrome.exe", "Inbox - Gmail", &[], WindowId(1)) {
            PrivacyDecision::Blocked { rule_id, .. } => rule_id,
            PrivacyDecision::Allowed => panic!("expected Gmail to be blocked"),
        };
        let zalo_rule = match engine.evaluate("zalo.exe", "Chat", &[], WindowId(2)) {
            PrivacyDecision::Blocked { rule_id, .. } => rule_id,
            PrivacyDecision::Allowed => panic!("expected zalo.exe to be blocked"),
        };

        machine.handle(
            StageEvent::GrantTemporaryUnlock {
                hwnd: WindowId(1),
                rule_id: gmail_rule,
            },
            &engine,
        );
        machine.handle(
            StageEvent::GrantTemporaryUnlock {
                hwnd: WindowId(2),
                rule_id: zalo_rule,
            },
            &engine,
        );

        machine.handle(
            StageEvent::SelectPrimary {
                hwnd: WindowId(1),
                process_name: "chrome.exe".to_string(),
                title: "Inbox - Gmail".to_string(),
            },
            &engine,
        );
        machine.handle(
            StageEvent::SelectSecondary {
                hwnd: WindowId(2),
                process_name: "zalo.exe".to_string(),
                title: "Chat".to_string(),
            },
            &engine,
        );

        // Close Slot B -> degrades to Live(Single(A)), revokes B's grant, keeps A's grant.
        let close_b = machine.handle(StageEvent::WindowClosed(WindowId(2)), &engine);
        assert!(close_b.contains(&StageEffect::StopCapture { slot: SlotId::B }));
        assert!(close_b.contains(&StageEffect::RenderNow));
        assert!(matches!(
            machine.state(),
            StageState::Live(LiveLayout::Single(SlotState {
                hwnd: WindowId(1),
                feed: SlotFeed::Live,
                ..
            }))
        ));
        assert_eq!(
            machine.grants(),
            &[TemporaryGrant {
                hwnd: WindowId(1),
                rule_id: gmail_rule,
            }]
        );

        // Close last remaining window -> clears freeze textures, enters Curtain(None), revokes grant.
        let close_a = machine.handle(StageEvent::WindowClosed(WindowId(1)), &engine);
        assert!(close_a.contains(&StageEffect::StopCapture { slot: SlotId::A }));
        assert!(close_a.contains(&StageEffect::ClearFreezeTextures));
        assert!(close_a.contains(&StageEffect::RenderNow));
        assert_eq!(machine.state(), &StageState::Curtain { previous: None });
        assert!(machine.grants().is_empty());
        assert!(machine.active_live_hwnds().is_empty());
    }

    #[test]
    fn toggle_freeze_and_unfreeze_checks_privacy_fail_closed() {
        let engine = test_engine();
        let mut machine = StageMachine::new();

        machine.handle(
            StageEvent::SelectPrimary {
                hwnd: WindowId(1),
                process_name: "powerpnt.exe".to_string(),
                title: "Deck.pptx".to_string(),
            },
            &engine,
        );
        machine.handle(
            StageEvent::SelectSecondary {
                hwnd: WindowId(2),
                process_name: "chrome.exe".to_string(),
                title: "Docs".to_string(),
            },
            &engine,
        );

        let freeze_effects = machine.handle(StageEvent::ToggleFreeze, &engine);
        assert!(freeze_effects.contains(&StageEffect::SnapshotFreeze { slot: SlotId::A }));
        assert!(freeze_effects.contains(&StageEffect::SnapshotFreeze { slot: SlotId::B }));
        assert!(freeze_effects.contains(&StageEffect::SetGate {
            slot: SlotId::A,
            accepting: false,
        }));
        assert!(freeze_effects.contains(&StageEffect::SetGate {
            slot: SlotId::B,
            accepting: false,
        }));
        assert!(matches!(
            machine.state(),
            StageState::Frozen {
                soft_minimize: false,
                ..
            }
        ));
        assert!(machine.active_live_hwnds().is_empty());

        // Safe unfreeze restores Live and opens gates.
        let unfreeze_ok = machine.handle(StageEvent::ToggleFreeze, &engine);
        assert!(matches!(
            machine.state(),
            StageState::Live(LiveLayout::Split { .. })
        ));
        assert!(unfreeze_ok.contains(&StageEffect::SetGate {
            slot: SlotId::A,
            accepting: true,
        }));
        assert!(unfreeze_ok.contains(&StageEffect::SetGate {
            slot: SlotId::B,
            accepting: true,
        }));

        // Freeze again, then Slot B becomes sensitive while frozen -> unfreeze fails closed into AutoShielded.
        machine.handle(StageEvent::ToggleFreeze, &engine);
        machine.handle(
            StageEvent::TitleChanged {
                hwnd: WindowId(2),
                new_title: "Mã OTP xác thực".to_string(),
            },
            &engine,
        );
        let unfreeze_blocked = machine.handle(StageEvent::ToggleFreeze, &engine);
        assert!(!unfreeze_blocked.contains(&StageEffect::SetGate {
            slot: SlotId::A,
            accepting: true,
        }));
        assert!(!unfreeze_blocked.contains(&StageEffect::SetGate {
            slot: SlotId::B,
            accepting: true,
        }));
        match machine.state() {
            StageState::AutoShielded {
                slot, rule_label, ..
            } => {
                assert_eq!(*slot, SlotId::B);
                assert_eq!(rule_label, "OTP");
            }
            other => panic!("expected AutoShielded on sensitive unfreeze, got {other:?}"),
        }
    }

    #[test]
    fn toggle_curtain_clears_freeze_textures_and_restores_previous() {
        let engine = test_engine();
        let mut machine = StageMachine::new();

        // Standby -> Curtain(None) -> Standby
        let to_curtain = machine.handle(StageEvent::ToggleCurtain, &engine);
        assert!(to_curtain.contains(&StageEffect::ClearFreezeTextures));
        assert_eq!(machine.state(), &StageState::Curtain { previous: None });

        machine.handle(StageEvent::ToggleCurtain, &engine);
        assert_eq!(machine.state(), &StageState::Standby);

        // Live -> Curtain(Some) -> Live
        machine.handle(
            StageEvent::SelectPrimary {
                hwnd: WindowId(1),
                process_name: "powerpnt.exe".to_string(),
                title: "Slides.pptx".to_string(),
            },
            &engine,
        );
        let curtain_live = machine.handle(StageEvent::ToggleCurtain, &engine);
        assert!(curtain_live.contains(&StageEffect::SetGate {
            slot: SlotId::A,
            accepting: false,
        }));
        assert!(curtain_live.contains(&StageEffect::ClearFreezeTextures));
        assert!(matches!(
            machine.state(),
            StageState::Curtain {
                previous: Some(LiveLayout::Single(_))
            }
        ));

        let uncurtain_ok = machine.handle(StageEvent::ToggleCurtain, &engine);
        assert!(uncurtain_ok.contains(&StageEffect::SetGate {
            slot: SlotId::A,
            accepting: true,
        }));
        assert!(matches!(
            machine.state(),
            StageState::Live(LiveLayout::Single(_))
        ));

        // Frozen -> Curtain -> uncurtain when title became sensitive -> AutoShielded
        machine.handle(StageEvent::ToggleFreeze, &engine);
        let curtain_from_frozen = machine.handle(StageEvent::ToggleCurtain, &engine);
        assert!(curtain_from_frozen.contains(&StageEffect::ClearFreezeTextures));
        assert!(matches!(
            machine.state(),
            StageState::Curtain {
                previous: Some(LiveLayout::Single(_))
            }
        ));

        machine.handle(
            StageEvent::TitleChanged {
                hwnd: WindowId(1),
                new_title: "Inbox - Gmail".to_string(),
            },
            &engine,
        );
        let uncurtain_blocked = machine.handle(StageEvent::ToggleCurtain, &engine);
        assert!(!uncurtain_blocked.contains(&StageEffect::SetGate {
            slot: SlotId::A,
            accepting: true,
        }));
        assert!(matches!(
            machine.state(),
            StageState::AutoShielded {
                slot: SlotId::A,
                ..
            }
        ));
    }

    #[test]
    fn remove_secondary_and_select_primary_from_split_cleanup_slots_and_grants() {
        let engine = test_engine();
        let mut machine = StageMachine::new();

        let gmail_rule = match engine.evaluate("chrome.exe", "Inbox - Gmail", &[], WindowId(1)) {
            PrivacyDecision::Blocked { rule_id, .. } => rule_id,
            PrivacyDecision::Allowed => panic!("expected Gmail block"),
        };
        let zalo_rule = match engine.evaluate("zalo.exe", "Chat", &[], WindowId(2)) {
            PrivacyDecision::Blocked { rule_id, .. } => rule_id,
            PrivacyDecision::Allowed => panic!("expected zalo block"),
        };

        machine.handle(
            StageEvent::GrantTemporaryUnlock {
                hwnd: WindowId(1),
                rule_id: gmail_rule,
            },
            &engine,
        );
        machine.handle(
            StageEvent::GrantTemporaryUnlock {
                hwnd: WindowId(2),
                rule_id: zalo_rule,
            },
            &engine,
        );

        machine.handle(
            StageEvent::SelectPrimary {
                hwnd: WindowId(1),
                process_name: "chrome.exe".to_string(),
                title: "Inbox - Gmail".to_string(),
            },
            &engine,
        );
        machine.handle(
            StageEvent::SelectSecondary {
                hwnd: WindowId(2),
                process_name: "zalo.exe".to_string(),
                title: "Chat".to_string(),
            },
            &engine,
        );

        // Minimize A, then RemoveSecondary transitions cleanly to Frozen { Single(A), soft_minimize: true }.
        machine.handle(StageEvent::WindowMinimized(WindowId(1)), &engine);
        let rem_effects = machine.handle(StageEvent::RemoveSecondary, &engine);
        assert!(rem_effects.contains(&StageEffect::StopCapture { slot: SlotId::B }));
        assert!(matches!(
            machine.state(),
            StageState::Frozen {
                previous: LiveLayout::Single(SlotState {
                    hwnd: WindowId(1),
                    feed: SlotFeed::Live,
                    ..
                }),
                soft_minimize: true,
            }
        ));
        assert_eq!(
            machine.grants(),
            &[TemporaryGrant {
                hwnd: WindowId(1),
                rule_id: gmail_rule,
            }]
        );

        // Restore A, add B again, update ratio, then SelectPrimary replaces both and stops B.
        machine.handle(StageEvent::WindowRestored(WindowId(1)), &engine);
        machine.handle(
            StageEvent::SelectSecondary {
                hwnd: WindowId(3),
                process_name: "notepad.exe".to_string(),
                title: "notes.txt".to_string(),
            },
            &engine,
        );
        let ratio_effects = machine.handle(StageEvent::SetSplitRatio(SplitRatio::Left60), &engine);
        assert_eq!(ratio_effects, vec![StageEffect::RenderNow]);
        assert!(matches!(
            machine.state(),
            StageState::Live(LiveLayout::Split {
                ratio: SplitRatio::Left60,
                ..
            })
        ));

        let replace_effects = machine.handle(
            StageEvent::SelectPrimary {
                hwnd: WindowId(4),
                process_name: "powerpnt.exe".to_string(),
                title: "Final.pptx".to_string(),
            },
            &engine,
        );
        assert!(replace_effects.contains(&StageEffect::StopCapture { slot: SlotId::B }));
        assert!(replace_effects.contains(&StageEffect::StartCapture {
            slot: SlotId::A,
            hwnd: WindowId(4),
        }));
        assert!(machine.grants().is_empty());
        assert!(matches!(
            machine.state(),
            StageState::Live(LiveLayout::Single(SlotState {
                hwnd: WindowId(4),
                feed: SlotFeed::Live,
                ..
            }))
        ));
    }

    #[test]
    fn closing_slot_a_in_split_promotes_slot_b_to_slot_a() {
        let engine = test_engine();
        let mut machine = StageMachine::new();

        machine.handle(
            StageEvent::SelectPrimary {
                hwnd: WindowId(1),
                process_name: "notepad.exe".to_string(),
                title: "a.txt".to_string(),
            },
            &engine,
        );
        machine.handle(
            StageEvent::SelectSecondary {
                hwnd: WindowId(2),
                process_name: "code.exe".to_string(),
                title: "b.rs".to_string(),
            },
            &engine,
        );

        let effects = machine.handle(StageEvent::WindowClosed(WindowId(1)), &engine);
        assert!(effects.contains(&StageEffect::StopCapture { slot: SlotId::A }));
        assert!(effects.contains(&StageEffect::StopCapture { slot: SlotId::B }));
        assert!(effects.contains(&StageEffect::StartCapture {
            slot: SlotId::A,
            hwnd: WindowId(2),
        }));
        assert!(effects.contains(&StageEffect::SetGate {
            slot: SlotId::A,
            accepting: true,
        }));
        assert!(matches!(
            machine.state(),
            StageState::Live(LiveLayout::Single(SlotState {
                hwnd: WindowId(2),
                feed: SlotFeed::Live,
                ..
            }))
        ));
    }

    #[test]
    fn closing_slot_a_in_curtain_or_auto_shielded_while_slot_b_soft_frozen_never_produces_live_soft_frozen(
    ) {
        let engine = test_engine();

        // 1. Curtain: Split(A, B: SoftFrozen) -> WindowClosed(A) -> ToggleCurtain enters Frozen(Single(Live), soft_minimize: true)
        let mut m_curtain = StageMachine::new();
        m_curtain.handle(
            StageEvent::SelectPrimary {
                hwnd: WindowId(1),
                process_name: "powerpnt.exe".to_string(),
                title: "Slides.pptx".to_string(),
            },
            &engine,
        );
        m_curtain.handle(
            StageEvent::SelectSecondary {
                hwnd: WindowId(2),
                process_name: "notepad.exe".to_string(),
                title: "Notes.txt".to_string(),
            },
            &engine,
        );
        m_curtain.handle(StageEvent::WindowMinimized(WindowId(2)), &engine);
        m_curtain.handle(StageEvent::ToggleCurtain, &engine);
        m_curtain.handle(StageEvent::WindowClosed(WindowId(1)), &engine);
        assert!(matches!(
            m_curtain.state(),
            StageState::Curtain {
                previous: Some(LiveLayout::Single(SlotState {
                    hwnd: WindowId(2),
                    ..
                }))
            }
        ));

        let uncurtain = m_curtain.handle(StageEvent::ToggleCurtain, &engine);
        assert!(!uncurtain.contains(&StageEffect::SetGate {
            slot: SlotId::A,
            accepting: true,
        }));
        assert!(matches!(
            m_curtain.state(),
            StageState::Frozen {
                previous: LiveLayout::Single(SlotState {
                    hwnd: WindowId(2),
                    feed: SlotFeed::Live,
                    ..
                }),
                soft_minimize: true,
            }
        ));

        // 2. AutoShielded: Split(A, B: SoftFrozen) -> TitleChanged(A="Gmail") -> WindowClosed(A) -> Curtain -> ToggleCurtain
        let mut m_shield = StageMachine::new();
        m_shield.handle(
            StageEvent::SelectPrimary {
                hwnd: WindowId(10),
                process_name: "chrome.exe".to_string(),
                title: "Safe Docs".to_string(),
            },
            &engine,
        );
        m_shield.handle(
            StageEvent::SelectSecondary {
                hwnd: WindowId(20),
                process_name: "code.exe".to_string(),
                title: "lib.rs".to_string(),
            },
            &engine,
        );
        m_shield.handle(StageEvent::WindowMinimized(WindowId(20)), &engine);
        m_shield.handle(
            StageEvent::TitleChanged {
                hwnd: WindowId(10),
                new_title: "Inbox - Gmail".to_string(),
            },
            &engine,
        );
        assert!(matches!(m_shield.state(), StageState::AutoShielded { .. }));

        m_shield.handle(StageEvent::WindowClosed(WindowId(10)), &engine);
        assert!(matches!(
            m_shield.state(),
            StageState::Curtain {
                previous: Some(LiveLayout::Single(SlotState {
                    hwnd: WindowId(20),
                    ..
                }))
            }
        ));

        let uncurtain_shield = m_shield.handle(StageEvent::ToggleCurtain, &engine);
        assert!(!uncurtain_shield.contains(&StageEffect::SetGate {
            slot: SlotId::A,
            accepting: true,
        }));
        assert!(matches!(
            m_shield.state(),
            StageState::Frozen {
                previous: LiveLayout::Single(SlotState {
                    hwnd: WindowId(20),
                    feed: SlotFeed::Live,
                    ..
                }),
                soft_minimize: true,
            }
        ));

        // Restoring Slot B wakes cleanly to Live(Single(Live))
        let restore = m_shield.handle(StageEvent::WindowRestored(WindowId(20)), &engine);
        assert!(restore.contains(&StageEffect::SetGate {
            slot: SlotId::A,
            accepting: true,
        }));
        assert!(matches!(
            m_shield.state(),
            StageState::Live(LiveLayout::Single(SlotState {
                hwnd: WindowId(20),
                feed: SlotFeed::Live,
                ..
            }))
        ));
    }

    fn title_rule(word: &str) -> crate::config::NamedRegexRule {
        crate::config::NamedRegexRule {
            label: word.to_string(),
            pattern: word.to_string(),
        }
    }

    #[test]
    fn privacy_rule_update_clears_grants_so_removing_rule_zero_never_transfers_grant() {
        let mut cfg = PrivacyConfig {
            blocked_processes: Vec::new(),
            blocked_title_regexes: vec![title_rule("Gmail"), title_rule("Messenger")],
            ..PrivacyConfig::default()
        };
        let (engine_v1, warnings) = PrivacyRuleEngine::from_config(&cfg);
        assert!(warnings.is_empty());

        let mut machine = StageMachine::new();
        let gmail_rule = match engine_v1.evaluate("chrome.exe", "Inbox - Gmail", &[], WindowId(1)) {
            PrivacyDecision::Blocked { rule_id, .. } => rule_id,
            PrivacyDecision::Allowed => panic!("expected Gmail rule 0"),
        };
        assert_eq!(gmail_rule, RuleId::TitleRegex(0));

        machine.handle(
            StageEvent::GrantTemporaryUnlock {
                hwnd: WindowId(1),
                rule_id: gmail_rule,
            },
            &engine_v1,
        );
        machine.handle(
            StageEvent::SelectPrimary {
                hwnd: WindowId(1),
                process_name: "chrome.exe".to_string(),
                title: "Inbox - Gmail".to_string(),
            },
            &engine_v1,
        );
        assert!(matches!(machine.state(), StageState::Live(_)));
        assert_eq!(machine.grants().len(), 1);

        // Remove rule 0 ("Gmail") so "Messenger" shifts into index 0.
        cfg.blocked_title_regexes.remove(0);
        let (engine_v2, _) = PrivacyRuleEngine::from_config(&cfg);
        let update_effects = machine.handle(StageEvent::PrivacyRulesUpdated, &engine_v2);
        assert!(update_effects.is_empty());
        assert!(machine.grants().is_empty());

        // Switching to "Messenger" MUST shield immediately instead of reusing old index-0 grant!
        let shield_effects = machine.handle(
            StageEvent::TitleChanged {
                hwnd: WindowId(1),
                new_title: "Messenger Chat".to_string(),
            },
            &engine_v2,
        );
        assert!(shield_effects.contains(&StageEffect::SetGate {
            slot: SlotId::A,
            accepting: false,
        }));
        assert!(matches!(
            machine.state(),
            StageState::AutoShielded {
                rule_id: RuleId::TitleRegex(0),
                ref rule_label,
                ..
            } if rule_label == "Messenger"
        ));

        // Adding a matching rule while already Live immediately shields the window.
        let mut cfg_v3 = cfg.clone();
        cfg_v3.blocked_title_regexes.push(title_rule("Secret"));
        let (engine_v3, _) = PrivacyRuleEngine::from_config(&cfg_v3);
        let mut m2 = StageMachine::new();
        m2.handle(
            StageEvent::SelectPrimary {
                hwnd: WindowId(2),
                process_name: "notepad.exe".to_string(),
                title: "Secret Plan".to_string(),
            },
            &engine_v2,
        );
        assert!(matches!(m2.state(), StageState::Live(_)));
        let immediate_shield = m2.handle(StageEvent::PrivacyRulesUpdated, &engine_v3);
        assert!(immediate_shield.contains(&StageEffect::SetGate {
            slot: SlotId::A,
            accepting: false,
        }));
        assert!(matches!(m2.state(), StageState::AutoShielded { .. }));
    }
}

/// Random event sequences against the privacy guarantees the runtime relies on.
#[cfg(test)]
mod scenario_fuzz {
    use super::*;
    use crate::config::{NamedRegexRule, PrivacyConfig};

    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn pick(&mut self, n: usize) -> usize {
            (self.next() % n as u64) as usize
        }
    }

    const PROCS: [&str; 5] = ["chrome.exe", "excel.exe", "zalo.exe", "winword.exe", ""];
    const TITLES: [&str; 6] = [
        "Report.xlsx",
        "Inbox - Gmail",
        "Slides",
        "Mã OTP 123456",
        "",
        "Q4 plan",
    ];

    #[derive(Clone)]
    struct Win {
        process: &'static str,
        title: String,
        alive: bool,
    }

    fn engine() -> PrivacyRuleEngine {
        let cfg = PrivacyConfig {
            blocked_title_regexes: vec![
                NamedRegexRule {
                    label: "Gmail".into(),
                    pattern: "Gmail".into(),
                },
                NamedRegexRule {
                    label: "OTP".into(),
                    pattern: "OTP".into(),
                },
            ],
            ..PrivacyConfig::default()
        };
        PrivacyRuleEngine::from_config(&cfg).0
    }

    fn slot_ix(s: SlotId) -> usize {
        match s {
            SlotId::A => 0,
            SlotId::B => 1,
        }
    }

    fn live_slot(state: &StageState, s: SlotId) -> Option<&SlotState> {
        match state {
            StageState::Live(LiveLayout::Single(a)) if s == SlotId::A => Some(a),
            StageState::Live(LiveLayout::Split { a, b, .. }) => {
                Some(if s == SlotId::A { a } else { b })
            }
            _ => None,
        }
    }

    #[test]
    fn frames_only_flow_for_live_safe_open_windows_under_random_events() {
        let engine = engine();
        let mut total_restarts = 0usize;
        let mut black = 0usize;
        let mut black_example: Option<String> = None;
        for seed in 1..=3000u64 {
            let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
            let mut world: Vec<Win> = (0..6)
                .map(|_| Win {
                    process: PROCS[rng.pick(PROCS.len())],
                    title: TITLES[rng.pick(TITLES.len())].to_string(),
                    alive: true,
                })
                .collect();
            let mut m = StageMachine::new();
            let mut capturing: [Option<WindowId>; 2] = [None, None];
            let mut gate = [false, false];
            let mut log: Vec<String> = Vec::new();
            let mut restarts = 0usize;

            for step in 0..120 {
                let h = rng.pick(world.len());
                let id = WindowId(h as u64 + 1);
                let w = world[h].clone();
                let ev = match rng.pick(14) {
                    0 | 1 if w.alive => StageEvent::SelectPrimary {
                        hwnd: id,
                        process_name: w.process.into(),
                        title: w.title.clone(),
                    },
                    2 if w.alive => StageEvent::SelectSecondary {
                        hwnd: id,
                        process_name: w.process.into(),
                        title: w.title.clone(),
                    },
                    3 => StageEvent::RemoveSecondary,
                    4 => StageEvent::ToggleFreeze,
                    5 => StageEvent::ToggleCurtain,
                    6 => StageEvent::WindowMinimized(id),
                    7 => StageEvent::WindowRestored(id),
                    8 => {
                        world[h].alive = false;
                        StageEvent::WindowClosed(id)
                    }
                    9 | 10 if w.alive => {
                        let t = TITLES[rng.pick(TITLES.len())].to_string();
                        world[h].title = t.clone();
                        StageEvent::TitleChanged {
                            hwnd: id,
                            new_title: t,
                        }
                    }
                    11 => StageEvent::RequestResume {
                        allow_temporary_grant: rng.pick(2) == 0,
                    },
                    12 => StageEvent::HideWindow(id),
                    _ => StageEvent::SetSplitRatio(SplitRatio::Left60),
                };
                log.push(format!("{step}: {ev:?}"));
                for eff in m.handle(ev, &engine) {
                    match eff {
                        StageEffect::StartCapture { slot, hwnd } => {
                            // start_slot stops the old session first, closing the gate.
                            restarts += usize::from(capturing[slot_ix(slot)].is_some());
                            capturing[slot_ix(slot)] = Some(hwnd);
                            gate[slot_ix(slot)] = false;
                        }
                        StageEffect::StopCapture { slot } => {
                            capturing[slot_ix(slot)] = None;
                            gate[slot_ix(slot)] = false;
                        }
                        StageEffect::SetGate { slot, accepting } => gate[slot_ix(slot)] = accepting,
                        _ => {}
                    }
                }
                for slot in [SlotId::A, SlotId::B] {
                    let i = slot_ix(slot);
                    if let Some(c) = capturing[i] {
                        assert!(
                            world[(c.0 - 1) as usize].alive,
                            "still capturing a closed window: seed {seed}, slot {slot:?}\n{}",
                            log.join("\n")
                        );
                    }
                    if !gate[i] {
                        // Liveness: a live, safe, open window must not show a black slot.
                        if let Some(ls) = live_slot(m.state(), slot) {
                            let win = &world[(ls.hwnd.0 - 1) as usize];
                            let safe =
                                engine.evaluate(win.process, &win.title, m.grants(), ls.hwnd)
                                    == PrivacyDecision::Allowed;
                            if ls.feed == SlotFeed::Live && safe && win.alive {
                                black += 1;
                                if black_example.is_none() {
                                    black_example = Some(format!(
                                        "seed {seed} slot {slot:?} state {:?}\n{}",
                                        m.state(),
                                        log.join("\n")
                                    ));
                                }
                            }
                        }
                        continue;
                    }
                    let ctx = || {
                        format!(
                            "seed {seed}, slot {slot:?}, state {:?}\n{}",
                            m.state(),
                            log.join("\n")
                        )
                    };
                    let cap = capturing[i]
                        .unwrap_or_else(|| panic!("gate open with no capture: {}", ctx()));
                    let ls = live_slot(m.state(), slot)
                        .unwrap_or_else(|| panic!("gate open but slot not live: {}", ctx()));
                    assert_eq!(ls.hwnd, cap, "gate open on another window: {}", ctx());
                    assert_eq!(
                        ls.feed,
                        SlotFeed::Live,
                        "gate open on a frozen feed: {}",
                        ctx()
                    );
                    let win = &world[(cap.0 - 1) as usize];
                    assert!(win.alive, "gate open on a closed window: {}", ctx());
                    let d = engine.evaluate(win.process, &win.title, m.grants(), cap);
                    assert_eq!(
                        d,
                        PrivacyDecision::Allowed,
                        "gate open on a blocked window: {}",
                        ctx()
                    );
                }
            }
            total_restarts += restarts;
        }
        println!("FUZZ capture restarted without a stop first: {total_restarts} times");
        if let Some(ex) = &black_example {
            println!("FUZZ example black slot:\n{ex}");
        }
        assert_eq!(
            black, 0,
            "steps where a live safe window had its gate closed"
        );
    }
}
