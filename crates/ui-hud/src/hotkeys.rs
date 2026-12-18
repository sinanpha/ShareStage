use core_domain::HotkeysConfig;
use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use windows::Win32::Foundation::E_FAIL;

/// Global shortcut action supported by ShareStage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HotkeyAction {
    QuickSwitcher,
    ToggleFreeze,
    ToggleCurtain,
    ToggleHdmi,
    ToggleTeamsStage,
    ToggleSplit,
    ResumeShield,
    ToggleRecord,
}

impl HotkeyAction {
    /// Returns the configuration identifier matching `HOTKEY_ACTION_IDS` in `model.rs`.
    pub const fn as_id(self) -> &'static str {
        match self {
            Self::QuickSwitcher => "quick_switcher",
            Self::ToggleFreeze => "toggle_freeze",
            Self::ToggleCurtain => "toggle_curtain",
            Self::ToggleHdmi => "toggle_hdmi",
            Self::ToggleTeamsStage => "toggle_teams_stage",
            Self::ToggleSplit => "toggle_split",
            Self::ResumeShield => "resume_shield",
            Self::ToggleRecord => "toggle_record",
        }
    }

    /// Maps a configuration identifier from `HOTKEY_ACTION_IDS` back to a [`HotkeyAction`].
    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "quick_switcher" => Some(Self::QuickSwitcher),
            "toggle_freeze" => Some(Self::ToggleFreeze),
            "toggle_curtain" => Some(Self::ToggleCurtain),
            "toggle_hdmi" => Some(Self::ToggleHdmi),
            "toggle_teams_stage" => Some(Self::ToggleTeamsStage),
            "toggle_split" => Some(Self::ToggleSplit),
            "resume_shield" => Some(Self::ResumeShield),
            "toggle_record" => Some(Self::ToggleRecord),
            _ => None,
        }
    }
}

/// Registration failure or duplicate conflict for a configured hotkey chord.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HotkeyConflict {
    pub action: HotkeyAction,
    pub chord: String,
    pub reason: String,
}

/// Parses a human-readable chord string (such as `"Ctrl+Alt+Space"` or `"Ctrl+Shift+K"`)
/// into a `global_hotkey::hotkey::HotKey`.
pub fn parse_hotkey_chord(chord: &str) -> Option<HotKey> {
    let trimmed = chord.trim();
    if trimmed.is_empty() {
        return None;
    }

    let mut normalized = Vec::new();
    for raw in trimmed.split('+') {
        let token = raw.trim();
        if token.is_empty() {
            return None;
        }
        if token.eq_ignore_ascii_case("win") {
            normalized.push("Super");
        } else {
            normalized.push(token);
        }
    }

    normalized.join("+").parse::<HotKey>().ok()
}

/// Manages Win32 global hotkey registration and non-blocking event polling via `global-hotkey`.
pub struct HotkeyManager {
    manager: GlobalHotKeyManager,
    registered: Vec<(HotkeyAction, HotKey)>,
}

impl HotkeyManager {
    /// Creates a `HotkeyManager` bound to the calling thread's Win32 message loop.
    pub fn new() -> windows::core::Result<Self> {
        let manager = GlobalHotKeyManager::new().map_err(|err| {
            windows::core::Error::new(
                E_FAIL,
                format!("failed to create GlobalHotKeyManager: {err}"),
            )
        })?;
        Ok(Self {
            manager,
            registered: Vec::new(),
        })
    }

    /// Replaces all active global hotkeys with bindings from `cfg`, returning any conflicts.
    pub fn register_from_config(&mut self, cfg: &HotkeysConfig) -> Vec<HotkeyConflict> {
        for (_, hk) in self.registered.drain(..) {
            let _ = self.manager.unregister(hk);
        }

        let bindings = [
            (HotkeyAction::QuickSwitcher, cfg.quick_switcher.as_str()),
            (HotkeyAction::ToggleFreeze, cfg.toggle_freeze.as_str()),
            (HotkeyAction::ToggleCurtain, cfg.toggle_curtain.as_str()),
            (HotkeyAction::ToggleHdmi, cfg.toggle_hdmi.as_str()),
            (
                HotkeyAction::ToggleTeamsStage,
                cfg.toggle_teams_stage.as_str(),
            ),
            (HotkeyAction::ToggleSplit, cfg.toggle_split.as_str()),
            (HotkeyAction::ResumeShield, cfg.resume_shield.as_str()),
            (HotkeyAction::ToggleRecord, cfg.toggle_record.as_str()),
        ];

        let mut conflicts = Vec::new();
        for (action, chord) in bindings {
            let Some(hk) = parse_hotkey_chord(chord) else {
                conflicts.push(HotkeyConflict {
                    action,
                    chord: chord.to_string(),
                    reason: "Invalid hotkey chord".to_string(),
                });
                continue;
            };

            if self
                .registered
                .iter()
                .any(|(_, existing)| existing.id() == hk.id())
            {
                conflicts.push(HotkeyConflict {
                    action,
                    chord: chord.to_string(),
                    reason: "Duplicate hotkey chord in configuration".to_string(),
                });
                continue;
            }

            if let Err(err) = self.manager.register(hk) {
                conflicts.push(HotkeyConflict {
                    action,
                    chord: chord.to_string(),
                    reason: err.to_string(),
                });
                continue;
            }

            self.registered.push((action, hk));
        }

        conflicts
    }

    /// Polls the `global-hotkey` event queue and returns the next pressed `HotkeyAction`, if any.
    pub fn poll_action(&self) -> Option<HotkeyAction> {
        while let Ok(event) = GlobalHotKeyEvent::receiver().try_recv() {
            if event.state != HotKeyState::Pressed {
                continue;
            }
            if let Some((action, _)) = self.registered.iter().find(|(_, hk)| hk.id() == event.id) {
                return Some(*action);
            }
        }
        None
    }
}

impl Drop for HotkeyManager {
    fn drop(&mut self) {
        for (_, hk) in self.registered.drain(..) {
            let _ = self.manager.unregister(hk);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_default_hotkey_chords_and_rejects_invalid_strings() {
        let cfg = HotkeysConfig::default();
        assert_eq!(cfg.toggle_record, "Ctrl+Alt+V");
        for chord in [
            &cfg.quick_switcher,
            &cfg.toggle_freeze,
            &cfg.toggle_curtain,
            &cfg.toggle_hdmi,
            &cfg.toggle_teams_stage,
            &cfg.toggle_split,
            &cfg.resume_shield,
            &cfg.toggle_record,
        ] {
            assert!(
                parse_hotkey_chord(chord).is_some(),
                "expected default chord to parse: {chord}"
            );
        }

        assert_eq!(HotkeyAction::ToggleRecord.as_id(), "toggle_record");
        assert_eq!(
            HotkeyAction::from_id("toggle_record"),
            Some(HotkeyAction::ToggleRecord)
        );
        assert_eq!(HotkeyAction::from_id("unknown_action"), None);
        for action in [
            HotkeyAction::QuickSwitcher,
            HotkeyAction::ToggleFreeze,
            HotkeyAction::ToggleCurtain,
            HotkeyAction::ToggleHdmi,
            HotkeyAction::ToggleTeamsStage,
            HotkeyAction::ToggleSplit,
            HotkeyAction::ResumeShield,
            HotkeyAction::ToggleRecord,
        ] {
            assert_eq!(HotkeyAction::from_id(action.as_id()), Some(action));
        }

        assert!(parse_hotkey_chord("Ctrl+Shift+K").is_some());
        assert!(parse_hotkey_chord("Alt+F9").is_some());
        assert!(parse_hotkey_chord("Ctrl+Alt+1").is_some());
        assert!(parse_hotkey_chord("Win+Shift+S").is_some());
        assert!(parse_hotkey_chord("  Ctrl + Alt + F ").is_some());

        assert!(parse_hotkey_chord("Invalid+???").is_none());
        assert!(parse_hotkey_chord("").is_none());
        assert!(parse_hotkey_chord("   ").is_none());
        assert!(parse_hotkey_chord("Ctrl+").is_none());
        assert!(parse_hotkey_chord("Ctrl+Alt").is_none());
        assert!(parse_hotkey_chord("Ctrl+F+Alt").is_none());
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn hotkey_manager_detects_duplicate_and_invalid_chords() {
        let mut mgr = HotkeyManager::new().expect("HotkeyManager::new");
        let cfg = HotkeysConfig {
            quick_switcher: "Ctrl+Alt+F11".to_string(),
            toggle_freeze: "Ctrl+Alt+F11".to_string(),
            toggle_curtain: "Invalid+???".to_string(),
            toggle_hdmi: "Ctrl+Alt+F12".to_string(),
            toggle_teams_stage: "Ctrl+Shift+F11".to_string(),
            toggle_split: "Ctrl+Shift+F12".to_string(),
            resume_shield: "Alt+Shift+F11".to_string(),
            toggle_record: "Alt+Shift+F12".to_string(),
        };
        let conflicts = mgr.register_from_config(&cfg);
        assert!(conflicts
            .iter()
            .any(|c| c.action == HotkeyAction::ToggleFreeze));
        assert!(conflicts
            .iter()
            .any(|c| c.action == HotkeyAction::ToggleCurtain));
        assert!(mgr.poll_action().is_none());
    }
}
