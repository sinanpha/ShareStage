use std::collections::HashSet;

use core_domain::{
    AppConfig, LiveLayout, MonitorInfo, PrivacyConfig, PrivacyDecision, RuleId, SlotFeed,
    SplitRatio, StageEvent, StageState, WindowId, WindowInfo,
};

use crate::layout::LayoutRect;
use crate::strings;
use crate::text_input::TextInputState;

const VK_BACK: u16 = 0x08;
const VK_TAB: u16 = 0x09;
const VK_RETURN: u16 = 0x0D;
const VK_ESCAPE: u16 = 0x1B;
const VK_SPACE: u16 = 0x20;
const VK_END: u16 = 0x23;
const VK_HOME: u16 = 0x24;
const VK_LEFT: u16 = 0x25;
const VK_RIGHT: u16 = 0x27;
const VK_DELETE: u16 = 0x2E;
const VK_A: u16 = 0x41;

/// Ordered hotkey configuration keys corresponding to `Target::HotkeyRow(0..7)`.
pub const HOTKEY_ACTION_IDS: [&str; 7] = [
    "quick_switcher",
    "toggle_freeze",
    "toggle_curtain",
    "toggle_hdmi",
    "toggle_teams_stage",
    "toggle_split",
    "resume_shield",
];

/// Navigation tabs in the ShareStage Control Center window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ControlCenterTab {
    Present,
    Privacy,
    Hotkeys,
    Display,
    Settings,
}

/// Active modal `ContentDialog` state rendered over Control Center or Quick Switcher.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DialogState {
    None,
    UnlockConfirm {
        hwnd: WindowId,
        rule_id: RuleId,
        app_name: String,
        rule_label: String,
        resume_shield: bool,
    },
    CloseTeamsConfirm,
}

/// Active hotkey-recording target in the Hotkeys tab.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HotkeyRecorderState {
    pub action_id: Option<String>,
}

/// Window row shown inside the Spotlight Quick Switcher.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickerWindowEntry {
    pub info: WindowInfo,
    pub decision: PrivacyDecision,
    pub is_active_primary: bool,
    pub is_active_secondary: bool,
}

/// Pure, OS-independent UI model for Control Center, Floating Pill, PiP Flyout, and Quick Switcher.
#[derive(Debug, Clone)]
pub struct UiModel {
    pub tab: ControlCenterTab,
    pub nav_manual_collapsed: bool,
    pub dialog: DialogState,
    pub recorder: HotkeyRecorderState,
    pub config: AppConfig,
    pub stage_state: StageState,
    pub hdmi_enabled: bool,
    pub hdmi_topmost: bool,
    pub teams_enabled: bool,
    pub monitors: Vec<MonitorInfo>,
    pub windows: Vec<PickerWindowEntry>,
    pub pinned_windows: Vec<WindowId>,
    /// Blocked windows the user unlocked into the safe list for this session, with the rule
    /// they were unlocked from. A different rule matching later re-blocks the window.
    pub session_unlocks: Vec<(WindowId, RuleId)>,
    /// Windows the user hid with "Ẩn nhanh" this session; listed under "Đã khóa riêng tư"
    /// until unlocked again, closed, or the app exits.
    pub session_hidden: Vec<WindowId>,
    pub hotkey_conflicts: Vec<(String, String)>,
    pub switcher_search: TextInputState,
    pub privacy_add_input: TextInputState,
    pub curtain_msg_input: TextInputState,
    pub privacy_show_blocked_in_switcher: bool,
    pub privacy_manage_open: bool,
    pub pip_hovered: bool,
    pub busy_keys: HashSet<String>,
    pub status_banner: Option<String>,
    pub hover: Option<Target>,
    pub pressed: Option<Target>,
    pub keyboard_focus: Option<Target>,
    pub scroll_y: f32,
    pub maximized: bool,
}

/// Normalized input events delivered from the Win32 message loop or unit tests.
#[derive(Debug, Clone, PartialEq)]
pub enum UiEvent {
    MouseMove(f32, f32),
    MouseLeave,
    MouseDown(f32, f32),
    MouseUp(f32, f32),
    CaptureChanged,
    Scroll {
        delta: f32,
        max_scroll_y: f32,
    },
    KeyDown {
        vk: u16,
        shift: bool,
        ctrl: bool,
        is_repeat: bool,
    },
    Char(char),
    Paste(String),
    ImeComposition(String),
    ImeCommit(String),
    ImeEnd,
    WindowCloseRequested,
    TeamsStageCloseRequested {
        is_live: bool,
    },
    WindowActivated,
    WorkerCompleted {
        key: String,
        ok: bool,
        message: Option<String>,
    },
}

/// Side-effect commands emitted by `UiModel::handle` for the platform/runtime layer to execute.
#[derive(Debug, Clone, PartialEq)]
#[allow(clippy::large_enum_variant)]
pub enum UiCommand {
    CloseWindow,
    MinimizeWindow,
    MaximizeOrRestore,
    OpenSwitcher,
    CloseSwitcher,
    OpenControlCenter,
    OpenConfigFile,
    OpenLogsDir,
    ExitApp,
    Stage(StageEvent),
    ToggleHdmi,
    SetHdmiTopmost(bool),
    ToggleTeams,
    TuckTeams,
    SaveConfig(AppConfig),
    SetAutostart(bool),
    RebindHotkey { action: String, chord: String },
    ReloadRealState,
    RestoreMinimizedWindow(WindowId),
}

/// Interactive hit-test target across all ShareStage HUD surfaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Target {
    Minimize,
    Maximize,
    Close,
    NavToggle,
    NavItem(ControlCenterTab),
    NavExit,
    PillStatusDot,
    PillFreeze,
    PillCurtain,
    PillHdmi,
    PillTeams,
    PillPin,
    PillSettings,
    PillResumeShield,
    PillRestoreMinimized,
    PresentOpenSwitcher,
    PresentFreeze,
    PresentCurtain,
    PresentSingleLayout,
    PresentRatio(SplitRatio),
    PresentToggleHdmi,
    PresentToggleTeams,
    PresentTuckTeams,
    PresentResumeShield,
    PresentRestoreMinimized,
    ToggleAutoShield,
    ToggleAutoResume,
    ToggleSmartCursor,
    ToggleShowCursor,
    ToggleHideHudFromCapture,
    PrivacyManageToggle,
    PrivacyAddInput,
    PrivacyAddSubmit,
    PrivacyRemoveProcess(usize),
    PrivacyRemoveKeyword(usize),
    PrivacyResetDefaults,
    HotkeyRow(usize),
    DisplayCycleMonitor,
    DisplayCycleTeamsRes,
    DisplayToggleHdmiTopmost,
    DisplayCycleCurtainStyle,
    DisplayCurtainMsgInput,
    DisplayCurtainMsgSave,
    SettingsToggleAutostart,
    SettingsToggleAutoHdmi,
    SettingsOpenConfig,
    SettingsOpenLogs,
    SwitcherSearchInput,
    SwitcherSelectSafe(usize),
    SwitcherSplitSafe(usize),
    SwitcherTogglePin(usize),
    SwitcherToggleBlocked,
    SwitcherUnlockBlocked(usize),
    /// "Ẩn nhanh" on a session-unlocked safe row: lock it again.
    SwitcherQuickHide(usize),
    DialogPrimary,
    DialogCancel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveInput {
    SwitcherSearch,
    PrivacyAdd,
    CurtainMsg,
}

impl UiModel {
    /// Creates a new UI model initialized from `config` in `Standby`.
    pub fn new(config: AppConfig) -> Self {
        let curtain_msg = config.stage.curtain_message.clone();
        let curtain_cursor = curtain_msg.len();
        Self {
            tab: ControlCenterTab::Present,
            nav_manual_collapsed: false,
            dialog: DialogState::None,
            recorder: HotkeyRecorderState::default(),
            config,
            stage_state: StageState::Standby,
            hdmi_enabled: false,
            hdmi_topmost: true,
            teams_enabled: false,
            monitors: Vec::new(),
            windows: Vec::new(),
            pinned_windows: Vec::new(),
            session_unlocks: Vec::new(),
            session_hidden: Vec::new(),
            hotkey_conflicts: Vec::new(),
            switcher_search: TextInputState::default(),
            privacy_add_input: TextInputState::default(),
            curtain_msg_input: TextInputState {
                value: curtain_msg,
                cursor: curtain_cursor,
                selection: None,
                ime_composition: None,
                focused: false,
            },
            privacy_show_blocked_in_switcher: true,
            privacy_manage_open: false,
            pip_hovered: false,
            busy_keys: HashSet::new(),
            status_banner: None,
            hover: None,
            pressed: None,
            keyboard_focus: None,
            scroll_y: 0.0,
            maximized: false,
        }
    }

    /// Creates a populated UI model suitable for pure unit, layout, and headless paint tests.
    pub fn new_for_test() -> Self {
        let mut model = Self::new(AppConfig::default());
        model.monitors = vec![
            MonitorInfo {
                device_name: r"\\.\DISPLAY1".to_string(),
                left: 0,
                top: 0,
                width: 1920,
                height: 1080,
                is_primary: true,
                dpi: 96,
            },
            MonitorInfo {
                device_name: r"\\.\DISPLAY2".to_string(),
                left: 1920,
                top: 0,
                width: 1920,
                height: 1080,
                is_primary: false,
                dpi: 96,
            },
        ];
        model.windows = vec![
            PickerWindowEntry {
                info: WindowInfo {
                    id: WindowId(101),
                    title: "Bao_cao_Q4.xlsx - Excel".to_string(),
                    process_name: "excel.exe".to_string(),
                    class_name: "XLMAIN".to_string(),
                    width: 1280,
                    height: 800,
                    is_minimized: false,
                },
                decision: PrivacyDecision::Allowed,
                is_active_primary: false,
                is_active_secondary: false,
            },
            PickerWindowEntry {
                info: WindowInfo {
                    id: WindowId(102),
                    title: "Google Slides: Kế hoạch Q1".to_string(),
                    process_name: "chrome.exe".to_string(),
                    class_name: "Chrome_WidgetWin_1".to_string(),
                    width: 1440,
                    height: 900,
                    is_minimized: false,
                },
                decision: PrivacyDecision::Allowed,
                is_active_primary: false,
                is_active_secondary: false,
            },
            PickerWindowEntry {
                info: WindowInfo {
                    id: WindowId(103),
                    title: "Nhóm Dự án - Zalo".to_string(),
                    process_name: "zalo.exe".to_string(),
                    class_name: "Qt5152QWindowIcon".to_string(),
                    width: 960,
                    height: 720,
                    is_minimized: false,
                },
                decision: PrivacyDecision::Blocked {
                    rule_id: RuleId::Process(0),
                    label: "zalo.exe".to_string(),
                },
                is_active_primary: false,
                is_active_secondary: false,
            },
        ];
        model
    }

    /// Returns `true` while any asynchronous worker operation is in flight.
    pub fn is_busy(&self) -> bool {
        !self.busy_keys.is_empty()
    }

    /// Returns `true` when `id` is pinned to the top of the Quick Switcher.
    pub fn is_pinned(&self, id: WindowId) -> bool {
        self.pinned_windows.contains(&id)
    }

    /// Pins `id` (appended after existing pins) or unpins it when already pinned.
    pub fn toggle_pin(&mut self, id: WindowId) {
        if let Some(pos) = self.pinned_windows.iter().position(|&p| p == id) {
            self.pinned_windows.remove(pos);
        } else {
            self.pinned_windows.push(id);
        }
    }

    /// Replaces the window list and drops pins for windows that no longer exist.
    ///
    /// A pin survives while its window is in `entries` or `is_alive` still reports it (cloaked,
    /// on another virtual desktop, hidden to tray, briefly untitled). An empty `entries` list
    /// (e.g. a failed enumeration) prunes nothing.
    pub fn set_windows(
        &mut self,
        entries: Vec<PickerWindowEntry>,
        is_alive: impl Fn(WindowId) -> bool,
    ) {
        if !entries.is_empty() {
            self.pinned_windows
                .retain(|pin| entries.iter().any(|e| e.info.id == *pin) || is_alive(*pin));
            self.session_unlocks
                .retain(|(id, _)| entries.iter().any(|e| e.info.id == *id) || is_alive(*id));
            self.session_hidden
                .retain(|id| entries.iter().any(|e| e.info.id == *id) || is_alive(*id));
        }
        self.windows = entries;
    }

    /// Index of the visible safe row the pinned/unpinned divider sits above, if any: `Some(k)`
    /// means the divider goes between rows `k - 1` and `k` (`0 < k <` visible safe rows, max 9).
    pub fn pinned_divider_after(&self) -> Option<usize> {
        let pinned = self.visible_pinned_count();
        let visible = self.filtered_safe_windows().len().min(9);
        (pinned > 0 && pinned < visible).then_some(pinned)
    }

    /// Number of pinned entries within the (at most 9) visible safe rows.
    pub fn visible_pinned_count(&self) -> usize {
        self.filtered_safe_windows()
            .iter()
            .take(9)
            .filter(|e| self.is_pinned(e.info.id))
            .count()
    }

    /// Whether `id` was unlocked into the safe list this session (by any rule).
    pub fn is_session_unlocked(&self, id: WindowId) -> bool {
        self.session_unlocks.iter().any(|(w, _)| *w == id)
    }

    /// The rule `entry` was unlocked from, if the user unlocked it this session and it is
    /// blocked by exactly that rule (or currently allowed by that unlock's grant).
    pub fn session_unlock_rule(&self, entry: &PickerWindowEntry) -> Option<RuleId> {
        match &entry.decision {
            PrivacyDecision::Blocked { rule_id, .. }
                if self.session_unlocks.contains(&(entry.info.id, *rule_id)) =>
            {
                Some(*rule_id)
            }
            // While projected, the window's grant makes the runtime report it as Allowed; it
            // is still a session unlock and keeps its "Ẩn nhanh" button.
            PrivacyDecision::Allowed => self
                .session_unlocks
                .iter()
                .find(|(w, _)| *w == entry.info.id)
                .map(|(_, rule_id)| *rule_id),
            _ => None,
        }
    }

    /// Whether the user hid `id` with "Ẩn nhanh" this session.
    pub fn is_session_hidden(&self, id: WindowId) -> bool {
        self.session_hidden.contains(&id)
    }

    /// Moves `id` to the blocked list ("Ẩn nhanh"): drops its session unlock and hides it.
    pub fn relock_window(&mut self, id: WindowId) {
        self.session_unlocks.retain(|(w, _)| *w != id);
        if !self.session_hidden.contains(&id) {
            self.session_hidden.push(id);
        }
    }

    /// Whether `entry` belongs under "Đã khóa riêng tư": hidden by the user, or blocked by a
    /// rule it was not unlocked from.
    fn is_listed_blocked(&self, entry: &PickerWindowEntry) -> bool {
        self.is_session_hidden(entry.info.id)
            || (matches!(entry.decision, PrivacyDecision::Blocked { .. })
                && self.session_unlock_rule(entry).is_none())
    }

    /// Grant to send before projecting `entry`, if it is a session-unlocked window.
    fn grant_cmds_for(&self, entry: &PickerWindowEntry) -> Vec<UiCommand> {
        self.session_unlock_rule(entry)
            .map(|rule_id| {
                vec![UiCommand::Stage(StageEvent::GrantTemporaryUnlock {
                    hwnd: entry.info.id,
                    rule_id,
                })]
            })
            .unwrap_or_default()
    }

    /// Returns safe (`Allowed` or session-unlocked) windows matching `switcher_search`: pinned windows first in
    /// pin order, then the rest grouped by app name (stable, so recency holds within an app).
    pub fn filtered_safe_windows(&self) -> Vec<&PickerWindowEntry> {
        let query = self.switcher_search.value.trim().to_lowercase();
        let matching: Vec<&PickerWindowEntry> = self
            .windows
            .iter()
            .filter(|entry| !self.is_listed_blocked(entry) && matches_query(&entry.info, &query))
            .collect();
        let mut ordered: Vec<&PickerWindowEntry> = self
            .pinned_windows
            .iter()
            .filter_map(|pin| matching.iter().copied().find(|e| e.info.id == *pin))
            .collect();
        let mut rest: Vec<&PickerWindowEntry> = matching
            .into_iter()
            .filter(|e| !self.is_pinned(e.info.id))
            .collect();
        // Group by app, apps ordered by their most recently used window (the
        // enumeration is z-order, most recent first). Stable, so recency is
        // kept within an app. Entries without a process name go last.
        let mut app_rank: std::collections::HashMap<String, usize> =
            std::collections::HashMap::new();
        for e in &rest {
            let next = app_rank.len();
            app_rank
                .entry(e.info.process_name.to_lowercase())
                .or_insert(next);
        }
        rest.sort_by_cached_key(|e| {
            (
                e.info.process_name.is_empty(),
                app_rank[&e.info.process_name.to_lowercase()],
            )
        });
        ordered.extend(rest);
        ordered
    }

    /// Returns the privacy-blocked and user-hidden windows matching `switcher_search`.
    pub fn filtered_blocked_windows(&self) -> Vec<&PickerWindowEntry> {
        let query = self.switcher_search.value.trim().to_lowercase();
        self.windows
            .iter()
            .filter(|entry| self.is_listed_blocked(entry) && matches_query(&entry.info, &query))
            .collect()
    }

    /// Processes a UI event against the supplied hit-test `rects` and emits runtime commands.
    pub fn handle(&mut self, event: UiEvent, rects: &[LayoutRect]) -> Vec<UiCommand> {
        match event {
            UiEvent::WindowActivated => vec![UiCommand::ReloadRealState],
            UiEvent::WorkerCompleted { key, ok, message } => {
                self.busy_keys.remove(&key);
                if ok || message.is_some() {
                    self.status_banner = message;
                }
                vec![UiCommand::ReloadRealState]
            }
            UiEvent::WindowCloseRequested => {
                if self.is_busy() {
                    Vec::new()
                } else {
                    vec![UiCommand::CloseWindow]
                }
            }
            UiEvent::TeamsStageCloseRequested { is_live } => {
                if self.is_busy() {
                    return Vec::new();
                }
                if is_live {
                    self.dialog = DialogState::CloseTeamsConfirm;
                    self.keyboard_focus = None;
                    self.hover = None;
                    self.pressed = None;
                    Vec::new()
                } else {
                    vec![UiCommand::ToggleTeams]
                }
            }
            UiEvent::MouseMove(x, y) => {
                let hit = crate::layout::hit_test(rects, x, y);
                self.hover = hit;
                self.pip_hovered = matches!(hit, Some(Target::PillStatusDot));
                Vec::new()
            }
            UiEvent::MouseLeave => {
                self.hover = None;
                self.pip_hovered = false;
                Vec::new()
            }
            UiEvent::CaptureChanged => {
                self.pressed = None;
                Vec::new()
            }
            UiEvent::Scroll {
                delta,
                max_scroll_y,
            } => {
                if !self.is_busy() && matches!(self.dialog, DialogState::None) {
                    let max_s = if max_scroll_y.is_finite() {
                        max_scroll_y.max(0.0)
                    } else {
                        0.0
                    };
                    self.scroll_y = if max_s <= 0.0 {
                        0.0
                    } else {
                        (self.scroll_y - delta).clamp(0.0, max_s)
                    };
                }
                Vec::new()
            }
            UiEvent::MouseDown(x, y) => {
                let hit = crate::layout::hit_test(rects, x, y);
                if self.is_busy() && !matches!(hit, Some(Target::Minimize)) {
                    return Vec::new();
                }
                self.keyboard_focus = None;
                self.pressed = hit;
                self.sync_input_focus_from_target(hit);
                if !matches!(hit, Some(Target::HotkeyRow(_))) {
                    self.recorder.action_id = None;
                }
                Vec::new()
            }
            UiEvent::MouseUp(x, y) => {
                let pressed = self.pressed.take();
                let released_on = crate::layout::hit_test(rects, x, y);
                self.hover = released_on;
                let Some(target) = pressed else {
                    return Vec::new();
                };
                if released_on != Some(target) {
                    return Vec::new();
                }
                if self.is_busy() && !matches!(target, Target::Minimize) {
                    return Vec::new();
                }
                self.activate_target(target)
            }
            UiEvent::KeyDown {
                vk,
                shift,
                ctrl,
                is_repeat,
            } => self.handle_key_down(vk, shift, ctrl, is_repeat, rects),
            UiEvent::Char(c) => {
                if !self.is_busy()
                    && matches!(self.dialog, DialogState::None)
                    && self.recorder.action_id.is_none()
                    && !c.is_control()
                {
                    if let Some(ti) = self.focused_text_input_mut() {
                        ti.insert_char(c);
                    }
                }
                Vec::new()
            }
            UiEvent::Paste(text) => {
                if !self.is_busy()
                    && matches!(self.dialog, DialogState::None)
                    && self.recorder.action_id.is_none()
                {
                    if let Some(ti) = self.focused_text_input_mut() {
                        ti.paste(&text);
                    }
                }
                Vec::new()
            }
            UiEvent::ImeComposition(comp) => {
                if !self.is_busy()
                    && matches!(self.dialog, DialogState::None)
                    && self.recorder.action_id.is_none()
                {
                    if let Some(ti) = self.focused_text_input_mut() {
                        ti.set_ime_composition(comp);
                    }
                }
                Vec::new()
            }
            UiEvent::ImeCommit(text) => {
                if !self.is_busy()
                    && matches!(self.dialog, DialogState::None)
                    && self.recorder.action_id.is_none()
                {
                    if let Some(ti) = self.focused_text_input_mut() {
                        ti.commit_ime_result(text);
                    }
                }
                Vec::new()
            }
            UiEvent::ImeEnd => {
                if let Some(ti) = self.focused_text_input_mut() {
                    ti.clear_ime_composition();
                }
                Vec::new()
            }
        }
    }

    fn handle_key_down(
        &mut self,
        vk: u16,
        shift: bool,
        ctrl: bool,
        is_repeat: bool,
        rects: &[LayoutRect],
    ) -> Vec<UiCommand> {
        if self.is_busy() {
            return Vec::new();
        }

        if let Some(action) = self.recorder.action_id.clone() {
            if is_repeat {
                return Vec::new();
            }
            if vk == VK_ESCAPE {
                self.recorder.action_id = None;
                return Vec::new();
            }
            if let Some(chord) = format_recorded_chord(vk, shift, ctrl) {
                self.recorder.action_id = None;
                self.busy_keys.insert("rebind_hotkey".to_string());
                return vec![UiCommand::RebindHotkey { action, chord }];
            }
            return Vec::new();
        }

        if vk == VK_ESCAPE {
            if is_repeat {
                return Vec::new();
            }
            if !matches!(self.dialog, DialogState::None) {
                self.dialog = DialogState::None;
                self.keyboard_focus = None;
                return Vec::new();
            }
            if let Some(ti) = self.focused_text_input_mut() {
                if ti.ime_composition.is_some() {
                    ti.clear_ime_composition();
                    return Vec::new();
                }
            }
            let is_switcher = self.switcher_search.focused
                || rects
                    .iter()
                    .any(|r| matches!(r.target, Target::SwitcherSearchInput));
            if is_switcher {
                let mut cmds = Vec::with_capacity(1);
                self.close_switcher(&mut cmds);
                return cmds;
            }
            return Vec::new();
        }

        if vk == VK_TAB {
            self.advance_tab_focus(rects, shift);
            return Vec::new();
        }

        if matches!(self.dialog, DialogState::None) {
            if let Some(kind) = self.active_input_kind() {
                match vk {
                    VK_BACK => {
                        self.input_by_kind_mut(kind).backspace();
                        return Vec::new();
                    }
                    VK_DELETE => {
                        self.input_by_kind_mut(kind).delete();
                        return Vec::new();
                    }
                    VK_LEFT => {
                        self.input_by_kind_mut(kind).move_left();
                        return Vec::new();
                    }
                    VK_RIGHT => {
                        self.input_by_kind_mut(kind).move_right();
                        return Vec::new();
                    }
                    VK_HOME => {
                        self.input_by_kind_mut(kind).move_home();
                        return Vec::new();
                    }
                    VK_END => {
                        self.input_by_kind_mut(kind).move_end();
                        return Vec::new();
                    }
                    VK_A if ctrl => {
                        self.input_by_kind_mut(kind).select_all();
                        return Vec::new();
                    }
                    VK_RETURN => {
                        if is_repeat {
                            return Vec::new();
                        }
                        return match kind {
                            ActiveInput::SwitcherSearch => {
                                if shift {
                                    self.activate_target(Target::SwitcherSplitSafe(0))
                                } else {
                                    self.activate_target(Target::SwitcherSelectSafe(0))
                                }
                            }
                            ActiveInput::PrivacyAdd => {
                                self.activate_target(Target::PrivacyAddSubmit)
                            }
                            ActiveInput::CurtainMsg => {
                                self.activate_target(Target::DisplayCurtainMsgSave)
                            }
                        };
                    }
                    VK_SPACE => {
                        // Space types into the focused text input via UiEvent::Char(' '), not button activation.
                        return Vec::new();
                    }
                    _ => {}
                }
            }

            // Quick Switcher digit hotkeys 1..=9 when search box is not actively capturing digits.
            let is_switcher = rects
                .iter()
                .any(|r| matches!(r.target, Target::SwitcherSearchInput));
            if is_switcher && (0x31..=0x39).contains(&vk) && (!self.switcher_search.focused || ctrl)
            {
                if is_repeat {
                    return Vec::new();
                }
                let idx = (vk - 0x31) as usize;
                return if shift {
                    self.activate_target(Target::SwitcherSplitSafe(idx))
                } else {
                    self.activate_target(Target::SwitcherSelectSafe(idx))
                };
            }
        }

        if vk == VK_SPACE || vk == VK_RETURN {
            if is_repeat {
                return Vec::new();
            }
            if let Some(target) = self.keyboard_focus {
                return self.activate_target(target);
            }
            if vk == VK_RETURN && !matches!(self.dialog, DialogState::None) {
                return self.activate_target(Target::DialogPrimary);
            }
        }

        Vec::new()
    }

    fn advance_tab_focus(&mut self, rects: &[LayoutRect], shift: bool) {
        let focusables: Vec<Target> = rects
            .iter()
            .filter(|r| r.focusable)
            .map(|r| r.target)
            .collect();
        if focusables.is_empty() {
            self.keyboard_focus = None;
            self.sync_input_focus_from_target(None);
            return;
        }

        let current_focus = self.keyboard_focus.or_else(|| {
            self.active_input_kind().map(|kind| match kind {
                ActiveInput::SwitcherSearch => Target::SwitcherSearchInput,
                ActiveInput::PrivacyAdd => Target::PrivacyAddInput,
                ActiveInput::CurtainMsg => Target::DisplayCurtainMsgInput,
            })
        });

        let next_idx = match current_focus.and_then(|cur| focusables.iter().position(|&t| t == cur))
        {
            Some(pos) => {
                if shift {
                    (pos + focusables.len() - 1) % focusables.len()
                } else {
                    (pos + 1) % focusables.len()
                }
            }
            None => {
                if shift {
                    focusables.len() - 1
                } else {
                    0
                }
            }
        };

        let next_target = focusables[next_idx];
        self.keyboard_focus = Some(next_target);
        self.sync_input_focus_from_target(Some(next_target));
    }

    fn sync_input_focus_from_target(&mut self, target: Option<Target>) {
        // Pin buttons are a mouse-only side action: keep the search box focused so typing continues.
        if !matches!(target, Some(Target::SwitcherTogglePin(_))) {
            self.switcher_search.focused = matches!(target, Some(Target::SwitcherSearchInput));
        }
        self.privacy_add_input.focused = matches!(target, Some(Target::PrivacyAddInput));
        self.curtain_msg_input.focused = matches!(target, Some(Target::DisplayCurtainMsgInput));
    }

    fn close_switcher(&mut self, cmds: &mut Vec<UiCommand>) {
        self.switcher_search.focused = false;
        self.switcher_search.clear_ime_composition();
        self.keyboard_focus = None;
        cmds.push(UiCommand::CloseSwitcher);
    }

    fn active_input_kind(&self) -> Option<ActiveInput> {
        if self.switcher_search.focused
            || matches!(self.keyboard_focus, Some(Target::SwitcherSearchInput))
        {
            Some(ActiveInput::SwitcherSearch)
        } else if self.privacy_add_input.focused
            || matches!(self.keyboard_focus, Some(Target::PrivacyAddInput))
        {
            Some(ActiveInput::PrivacyAdd)
        } else if self.curtain_msg_input.focused
            || matches!(self.keyboard_focus, Some(Target::DisplayCurtainMsgInput))
        {
            Some(ActiveInput::CurtainMsg)
        } else {
            None
        }
    }

    fn input_by_kind_mut(&mut self, kind: ActiveInput) -> &mut TextInputState {
        match kind {
            ActiveInput::SwitcherSearch => &mut self.switcher_search,
            ActiveInput::PrivacyAdd => &mut self.privacy_add_input,
            ActiveInput::CurtainMsg => &mut self.curtain_msg_input,
        }
    }

    fn focused_text_input_mut(&mut self) -> Option<&mut TextInputState> {
        let kind = self.active_input_kind()?;
        Some(self.input_by_kind_mut(kind))
    }

    /// Clamps `scroll_y` to `[0.0, max_scroll_y]` (resetting to `0.0` when `max_scroll_y <= 0.0`).
    pub fn clamp_scroll_y(&mut self, max_scroll_y: f32) {
        let max_s = if max_scroll_y.is_finite() {
            max_scroll_y.max(0.0)
        } else {
            0.0
        };
        if max_s <= 0.0 {
            self.scroll_y = 0.0;
        } else {
            self.scroll_y = self.scroll_y.clamp(0.0, max_s);
        }
    }

    fn first_minimized_stage_hwnd(&self) -> Option<WindowId> {
        match &self.stage_state {
            StageState::Frozen {
                previous,
                soft_minimize: true,
            } => match previous {
                LiveLayout::Single(s) => Some(s.hwnd),
                LiveLayout::Split { a, b, .. } => {
                    if a.feed == SlotFeed::SoftFrozen {
                        Some(a.hwnd)
                    } else {
                        Some(b.hwnd)
                    }
                }
            },
            StageState::Live(LiveLayout::Split { a, b, .. }) => {
                if a.feed == SlotFeed::SoftFrozen {
                    Some(a.hwnd)
                } else if b.feed == SlotFeed::SoftFrozen {
                    Some(b.hwnd)
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    /// Emits a `SaveConfig` command toggling whether the Floating Pill stays pinned on top.
    pub fn toggle_pill_pinned(&mut self) -> Vec<UiCommand> {
        self.save_config_with(|cfg| {
            cfg.general.pill_pinned = !cfg.general.pill_pinned;
        })
    }

    fn save_config_with(&mut self, mutate: impl FnOnce(&mut AppConfig)) -> Vec<UiCommand> {
        let mut next = self.config.clone();
        mutate(&mut next);
        self.busy_keys.insert("save_config".to_string());
        vec![UiCommand::SaveConfig(next)]
    }

    pub(crate) fn activate_target(&mut self, target: Target) -> Vec<UiCommand> {
        match target {
            Target::Minimize => vec![UiCommand::MinimizeWindow],
            Target::Maximize => {
                self.maximized = !self.maximized;
                vec![UiCommand::MaximizeOrRestore]
            }
            Target::Close => vec![UiCommand::CloseWindow],
            Target::NavToggle => {
                self.nav_manual_collapsed = !self.nav_manual_collapsed;
                Vec::new()
            }
            Target::NavItem(tab) => {
                if self.tab != tab {
                    self.tab = tab;
                    self.hover = None;
                    self.pressed = None;
                    self.scroll_y = 0.0;
                    self.recorder.action_id = None;
                    self.privacy_add_input.focused = false;
                    self.curtain_msg_input.focused = false;
                }
                self.keyboard_focus = None;
                Vec::new()
            }
            Target::NavExit => vec![UiCommand::ExitApp],

            Target::PillStatusDot | Target::PresentOpenSwitcher => vec![UiCommand::OpenSwitcher],
            Target::PillSettings => vec![UiCommand::OpenControlCenter],
            Target::PillPin => self.toggle_pill_pinned(),
            Target::PillFreeze | Target::PresentFreeze => {
                vec![UiCommand::Stage(StageEvent::ToggleFreeze)]
            }
            Target::PillCurtain | Target::PresentCurtain => {
                vec![UiCommand::Stage(StageEvent::ToggleCurtain)]
            }
            Target::PillHdmi | Target::PresentToggleHdmi => vec![UiCommand::ToggleHdmi],
            Target::PillTeams | Target::PresentToggleTeams => vec![UiCommand::ToggleTeams],
            Target::PresentTuckTeams => vec![UiCommand::TuckTeams],
            Target::PillResumeShield | Target::PresentResumeShield => {
                vec![UiCommand::Stage(StageEvent::RequestResume {
                    allow_temporary_grant: false,
                })]
            }
            Target::PillRestoreMinimized | Target::PresentRestoreMinimized => self
                .first_minimized_stage_hwnd()
                .map(|hwnd| vec![UiCommand::RestoreMinimizedWindow(hwnd)])
                .unwrap_or_default(),
            Target::PresentSingleLayout => vec![UiCommand::Stage(StageEvent::RemoveSecondary)],
            Target::PresentRatio(ratio) => {
                vec![UiCommand::Stage(StageEvent::SetSplitRatio(ratio))]
            }

            Target::ToggleAutoShield => self.save_config_with(|cfg| {
                cfg.privacy.auto_shield_on_title_change = !cfg.privacy.auto_shield_on_title_change;
            }),
            Target::ToggleAutoResume => self.save_config_with(|cfg| {
                cfg.privacy.auto_resume_after_shield = !cfg.privacy.auto_resume_after_shield;
            }),
            Target::ToggleSmartCursor => self.save_config_with(|cfg| {
                cfg.stage.smart_cursor_privacy = !cfg.stage.smart_cursor_privacy;
            }),
            Target::ToggleShowCursor => self.save_config_with(|cfg| {
                cfg.stage.show_cursor_when_live = !cfg.stage.show_cursor_when_live;
            }),
            Target::ToggleHideHudFromCapture => self.save_config_with(|cfg| {
                cfg.privacy.hide_hud_from_capture = !cfg.privacy.hide_hud_from_capture;
            }),
            Target::PrivacyManageToggle => {
                self.privacy_manage_open = !self.privacy_manage_open;
                self.keyboard_focus = None;
                self.scroll_y = 0.0;
                self.privacy_add_input.focused = false;
                Vec::new()
            }
            Target::PrivacyAddInput => {
                self.privacy_add_input.focused = true;
                Vec::new()
            }
            Target::PrivacyAddSubmit => {
                let trimmed = self.privacy_add_input.value.trim().to_string();
                if trimmed.is_empty() {
                    return Vec::new();
                }
                self.privacy_add_input.value.clear();
                self.privacy_add_input.cursor = 0;
                self.privacy_add_input.selection = None;
                self.privacy_add_input.ime_composition = None;
                self.save_config_with(|cfg| {
                    if trimmed.to_ascii_lowercase().ends_with(".exe") {
                        if !cfg
                            .privacy
                            .blocked_processes
                            .iter()
                            .any(|p| p.eq_ignore_ascii_case(&trimmed))
                        {
                            cfg.privacy.blocked_processes.push(trimmed);
                        }
                    } else if !cfg
                        .privacy
                        .blocked_title_keywords
                        .iter()
                        .any(|k| k.eq_ignore_ascii_case(&trimmed))
                    {
                        cfg.privacy.blocked_title_keywords.push(trimmed);
                    }
                })
            }
            Target::PrivacyRemoveProcess(idx) => {
                if idx >= self.config.privacy.blocked_processes.len() {
                    return Vec::new();
                }
                self.save_config_with(|cfg| {
                    if idx < cfg.privacy.blocked_processes.len() {
                        cfg.privacy.blocked_processes.remove(idx);
                    }
                })
            }
            Target::PrivacyRemoveKeyword(idx) => {
                if idx >= self.config.privacy.blocked_title_keywords.len() {
                    return Vec::new();
                }
                self.save_config_with(|cfg| {
                    if idx < cfg.privacy.blocked_title_keywords.len() {
                        cfg.privacy.blocked_title_keywords.remove(idx);
                    }
                })
            }
            Target::PrivacyResetDefaults => self.save_config_with(|cfg| {
                cfg.privacy = PrivacyConfig::default();
            }),

            Target::HotkeyRow(idx) => {
                if let Some(&action_id) = HOTKEY_ACTION_IDS.get(idx) {
                    self.recorder.action_id = Some(action_id.to_string());
                }
                Vec::new()
            }

            Target::DisplayCycleMonitor => {
                let mut candidates: Vec<String> = vec![String::new()];
                for mon in &self.monitors {
                    if !mon.is_primary {
                        candidates.push(mon.device_name.clone());
                    }
                }
                let next_device = match candidates
                    .iter()
                    .position(|d| *d == self.config.general.preferred_hdmi_device)
                {
                    Some(pos) => candidates[(pos + 1) % candidates.len()].clone(),
                    None => candidates.into_iter().nth(1).unwrap_or_default(),
                };
                self.save_config_with(|cfg| {
                    cfg.general.preferred_hdmi_device = next_device;
                })
            }
            Target::DisplayCycleTeamsRes => self.save_config_with(|cfg| {
                cfg.general.teams_stage_resolution =
                    match cfg.general.teams_stage_resolution.as_str() {
                        "native" => "1920x1080".to_string(),
                        "1920x1080" => "1280x720".to_string(),
                        _ => "native".to_string(),
                    };
            }),
            Target::DisplayToggleHdmiTopmost => {
                self.hdmi_topmost = !self.hdmi_topmost;
                vec![UiCommand::SetHdmiTopmost(self.hdmi_topmost)]
            }
            Target::DisplayCycleCurtainStyle => self.save_config_with(|cfg| {
                cfg.stage.curtain_style = if matches!(
                    cfg.stage.curtain_style.as_str(),
                    "pure_black" | "solid_black"
                ) {
                    "slate_text".to_string()
                } else {
                    "pure_black".to_string()
                };
            }),
            Target::DisplayCurtainMsgInput => {
                self.curtain_msg_input.focused = true;
                Vec::new()
            }
            Target::DisplayCurtainMsgSave => {
                let trimmed = self.curtain_msg_input.value.trim().to_string();
                let next_msg = if trimmed.is_empty() {
                    strings::DISPLAY_CURTAIN_DEFAULT_MSG.to_string()
                } else {
                    trimmed
                };
                self.save_config_with(|cfg| {
                    cfg.stage.curtain_message = next_msg;
                })
            }

            Target::SettingsToggleAutostart => {
                let next = !self.config.general.start_with_windows;
                self.busy_keys.insert("autostart".to_string());
                vec![UiCommand::SetAutostart(next)]
            }
            Target::SettingsToggleAutoHdmi => self.save_config_with(|cfg| {
                cfg.general.auto_attach_hdmi = !cfg.general.auto_attach_hdmi;
            }),
            Target::SettingsOpenConfig => vec![UiCommand::OpenConfigFile],
            Target::SettingsOpenLogs => vec![UiCommand::OpenLogsDir],

            Target::SwitcherSearchInput => {
                self.switcher_search.focused = true;
                Vec::new()
            }
            Target::SwitcherSelectSafe(idx) => {
                let Some(entry) = self.filtered_safe_windows().get(idx).copied().cloned() else {
                    return Vec::new();
                };
                let mut cmds = self.grant_cmds_for(&entry);
                cmds.push(UiCommand::Stage(StageEvent::SelectPrimary {
                    hwnd: entry.info.id,
                    process_name: entry.info.process_name,
                    title: entry.info.title,
                }));
                self.close_switcher(&mut cmds);
                cmds
            }
            Target::SwitcherSplitSafe(idx) => {
                let Some(entry) = self.filtered_safe_windows().get(idx).copied().cloned() else {
                    return Vec::new();
                };
                let mut cmds = self.grant_cmds_for(&entry);
                let stage_event = if matches!(self.stage_state, StageState::Live(_)) {
                    StageEvent::SelectSecondary {
                        hwnd: entry.info.id,
                        process_name: entry.info.process_name,
                        title: entry.info.title,
                    }
                } else {
                    StageEvent::SelectPrimary {
                        hwnd: entry.info.id,
                        process_name: entry.info.process_name,
                        title: entry.info.title,
                    }
                };
                cmds.push(UiCommand::Stage(stage_event));
                self.close_switcher(&mut cmds);
                cmds
            }
            Target::SwitcherQuickHide(idx) => {
                let Some(id) = self.filtered_safe_windows().get(idx).map(|e| e.info.id) else {
                    return Vec::new();
                };
                self.relock_window(id);
                if self.keyboard_focus == Some(Target::SwitcherQuickHide(idx)) {
                    self.keyboard_focus = Some(Target::SwitcherSearchInput);
                }
                vec![UiCommand::Stage(StageEvent::HideWindow(id))]
            }
            Target::SwitcherTogglePin(idx) => {
                let Some(id) = self.filtered_safe_windows().get(idx).map(|e| e.info.id) else {
                    return Vec::new();
                };
                self.toggle_pin(id);
                if self.keyboard_focus == Some(Target::SwitcherTogglePin(idx)) {
                    let new_idx = self
                        .filtered_safe_windows()
                        .iter()
                        .position(|e| e.info.id == id)
                        .filter(|&i| i < 9);
                    self.keyboard_focus = new_idx.map(Target::SwitcherTogglePin);
                }
                Vec::new()
            }
            Target::SwitcherToggleBlocked => {
                self.privacy_show_blocked_in_switcher = !self.privacy_show_blocked_in_switcher;
                self.keyboard_focus = None;
                Vec::new()
            }
            Target::SwitcherUnlockBlocked(idx) => {
                let Some(entry) = self.filtered_blocked_windows().get(idx).copied().cloned() else {
                    return Vec::new();
                };
                // One click, no confirmation: the window moves into the safe list for the
                // session. Projecting it stays a separate, deliberate pick.
                let id = entry.info.id;
                self.session_hidden.retain(|w| *w != id);
                if let PrivacyDecision::Blocked { rule_id, .. } = entry.decision {
                    if !self.session_unlocks.contains(&(id, rule_id)) {
                        self.session_unlocks.push((id, rule_id));
                    }
                }
                if self.keyboard_focus == Some(Target::SwitcherUnlockBlocked(idx)) {
                    self.keyboard_focus = Some(Target::SwitcherSearchInput);
                }
                Vec::new()
            }

            Target::DialogCancel => {
                self.dialog = DialogState::None;
                self.keyboard_focus = None;
                Vec::new()
            }
            Target::DialogPrimary => {
                let dialog = std::mem::replace(&mut self.dialog, DialogState::None);
                self.keyboard_focus = None;
                match dialog {
                    DialogState::None => Vec::new(),
                    DialogState::CloseTeamsConfirm => vec![UiCommand::ToggleTeams],
                    DialogState::UnlockConfirm {
                        hwnd,
                        rule_id,
                        resume_shield,
                        ..
                    } => {
                        if resume_shield {
                            vec![UiCommand::Stage(StageEvent::RequestResume {
                                allow_temporary_grant: true,
                            })]
                        } else {
                            // Unlock into the safe list for the session; projecting is a
                            // separate, deliberate pick.
                            if !self.session_unlocks.contains(&(hwnd, rule_id)) {
                                self.session_unlocks.push((hwnd, rule_id));
                            }
                            Vec::new()
                        }
                    }
                }
            }
        }
    }
}

fn matches_query(info: &WindowInfo, query_lower: &str) -> bool {
    if query_lower.is_empty() {
        return true;
    }
    info.title.to_lowercase().contains(query_lower)
        || info.process_name.to_lowercase().contains(query_lower)
}

fn format_recorded_chord(vk: u16, shift: bool, ctrl: bool) -> Option<String> {
    // Ignore bare modifier keys.
    if matches!(vk, 0x10..=0x12 | 0x5B..=0x5C | 0xA0..=0xA5) {
        return None;
    }
    let key_name = match vk {
        VK_SPACE => "Space".to_string(),
        0x41..=0x5A => ((vk as u8) as char).to_string(),
        0x30..=0x39 => ((vk as u8) as char).to_string(),
        0x70..=0x7B => format!("F{}", vk - 0x70 + 1),
        _ => return None,
    };
    let is_fn_key = (0x70..=0x7B).contains(&vk);
    if !ctrl && !shift && !is_fn_key {
        return None;
    }
    let mut parts = Vec::with_capacity(3);
    if ctrl {
        parts.push("Ctrl".to_string());
    }
    if shift {
        parts.push("Shift".to_string());
    }
    parts.push(key_name);
    Some(parts.join("+"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{
        compute_control_center_layout, compute_pill_layout, compute_switcher_layout,
    };

    #[test]
    fn key_repeat_space_does_not_toggle_and_busy_blocks_close() {
        let mut m = UiModel::new_for_test();
        m.tab = ControlCenterTab::Privacy;
        m.keyboard_focus = Some(Target::ToggleAutoShield);
        let initial_shield = m.config.privacy.auto_shield_on_title_change;

        // Key repeat (is_repeat = true) must be ignored completely.
        let cmds = m.handle(
            UiEvent::KeyDown {
                vk: 0x20,
                shift: false,
                ctrl: false,
                is_repeat: true,
            },
            &[],
        );
        assert!(cmds.is_empty());
        assert!(!m.is_busy());

        // Real press enters busy state and emits SaveConfig WITHOUT prematurely flipping toggle.
        let cmds2 = m.handle(
            UiEvent::KeyDown {
                vk: 0x20,
                shift: false,
                ctrl: false,
                is_repeat: false,
            },
            &[],
        );
        assert!(matches!(cmds2.as_slice(), [UiCommand::SaveConfig(_)]));
        assert_eq!(m.config.privacy.auto_shield_on_title_change, initial_shield);
        assert!(m.is_busy());

        // While busy, WindowCloseRequested and other clicks are blocked, but Minimize works!
        assert!(m.handle(UiEvent::WindowCloseRequested, &[]).is_empty());
        let cc_rects = compute_control_center_layout(&m, 960.0, 640.0, 1.0);
        let min_rect = cc_rects
            .iter()
            .find(|r| r.target == Target::Minimize)
            .expect("minimize rect")
            .rect;
        let mx = min_rect.x + min_rect.width * 0.5;
        let my = min_rect.y + min_rect.height * 0.5;
        assert!(m.handle(UiEvent::MouseDown(mx, my), &cc_rects).is_empty());
        assert_eq!(
            m.handle(UiEvent::MouseUp(mx, my), &cc_rects),
            vec![UiCommand::MinimizeWindow]
        );

        // WorkerCompleted clears busy and requests ReloadRealState.
        let done_cmds = m.handle(
            UiEvent::WorkerCompleted {
                key: "save_config".to_string(),
                ok: true,
                message: None,
            },
            &[],
        );
        assert!(!m.is_busy());
        assert_eq!(done_cmds, vec![UiCommand::ReloadRealState]);
    }

    #[test]
    fn mouse_drag_out_cancels_click_esc_closes_dialog_and_live_teams_close_prompts() {
        let mut m = UiModel::new_for_test();

        // Review Focus #3: closing TeamsStageSink while Live opens CloseTeamsConfirm dialog.
        let cmds_live = m.handle(UiEvent::TeamsStageCloseRequested { is_live: true }, &[]);
        assert!(cmds_live.is_empty());
        assert!(matches!(m.dialog, DialogState::CloseTeamsConfirm));

        // Esc closes dialog without emitting close commands.
        let cmds = m.handle(
            UiEvent::KeyDown {
                vk: 0x1B,
                shift: false,
                ctrl: false,
                is_repeat: false,
            },
            &[],
        );
        assert!(cmds.is_empty());
        assert!(matches!(m.dialog, DialogState::None));

        // Closing TeamsStageSink when NOT live emits ToggleTeams directly.
        let cmds_idle = m.handle(UiEvent::TeamsStageCloseRequested { is_live: false }, &[]);
        assert_eq!(cmds_idle, vec![UiCommand::ToggleTeams]);

        // Drag-out mouse release cancels click and clears `pressed`.
        let (_, _, pill_rects) = compute_pill_layout(&m, 1.0);
        let freeze_rect = pill_rects
            .iter()
            .find(|r| r.target == Target::PillFreeze)
            .expect("pill freeze rect")
            .rect;
        let fx = freeze_rect.x + freeze_rect.width * 0.5;
        let fy = freeze_rect.y + freeze_rect.height * 0.5;
        m.handle(UiEvent::MouseDown(fx, fy), &pill_rects);
        assert_eq!(m.pressed, Some(Target::PillFreeze));

        let cmds2 = m.handle(UiEvent::MouseUp(-10.0, -10.0), &pill_rects);
        assert!(cmds2.is_empty());
        assert!(m.pressed.is_none());
    }

    #[test]
    fn tab_cycles_focusable_skipping_titlebar_and_activated_reloads_state() {
        let mut m = UiModel::new_for_test();
        let rects = compute_control_center_layout(&m, 960.0, 640.0, 1.0);
        let focusable_count = rects.iter().filter(|r| r.focusable).count();
        assert!(focusable_count > 3);

        // Press Tab across all focusable controls + 1 wrap-around; never lands on titlebar buttons.
        for _ in 0..(focusable_count + 2) {
            let cmds = m.handle(
                UiEvent::KeyDown {
                    vk: 0x09,
                    shift: false,
                    ctrl: false,
                    is_repeat: false,
                },
                &rects,
            );
            assert!(cmds.is_empty());
            let focused = m.keyboard_focus.expect("focus should be set after Tab");
            assert!(!matches!(
                focused,
                Target::Minimize | Target::Maximize | Target::Close
            ));
        }

        // Shift+Tab cycles backward cleanly.
        let before_shift = m.keyboard_focus;
        m.handle(
            UiEvent::KeyDown {
                vk: 0x09,
                shift: true,
                ctrl: false,
                is_repeat: false,
            },
            &rects,
        );
        assert_ne!(m.keyboard_focus, before_shift);

        // Switching tabs clears keyboard_focus.
        let nav_privacy = rects
            .iter()
            .find(|r| r.target == Target::NavItem(ControlCenterTab::Privacy))
            .expect("privacy nav")
            .rect;
        let px = nav_privacy.x + nav_privacy.width * 0.5;
        let py = nav_privacy.y + nav_privacy.height * 0.5;
        m.handle(UiEvent::MouseDown(px, py), &rects);
        m.handle(UiEvent::MouseUp(px, py), &rects);
        assert_eq!(m.tab, ControlCenterTab::Privacy);
        assert!(m.keyboard_focus.is_none());

        // WindowActivated always emits ReloadRealState.
        assert_eq!(
            m.handle(UiEvent::WindowActivated, &rects),
            vec![UiCommand::ReloadRealState]
        );
    }

    #[test]
    fn unlocking_from_switcher_needs_no_confirmation() {
        let mut m = UiModel::new_for_test();
        m.privacy_show_blocked_in_switcher = true;
        let (_, _, sw_rects) = compute_switcher_layout(&m, 1.0);
        let unlock_btn = sw_rects
            .iter()
            .find(|r| matches!(r.target, Target::SwitcherUnlockBlocked(0)))
            .expect("blocked unlock button")
            .rect;
        let ux = unlock_btn.x + unlock_btn.width * 0.5;
        let uy = unlock_btn.y + unlock_btn.height * 0.5;
        m.handle(UiEvent::MouseDown(ux, uy), &sw_rects);
        let cmds = m.handle(UiEvent::MouseUp(ux, uy), &sw_rects);
        // One click moves the window into the safe list for the session: no dialog, nothing
        // projected, the switcher stays open.
        assert!(cmds.is_empty());
        assert!(matches!(m.dialog, DialogState::None));
        assert!(safe_ids(&m).contains(&103));
        assert!(m.filtered_blocked_windows().is_empty());
        assert!(m.is_session_unlocked(WindowId(103)));
        m.relock_window(WindowId(103));

        // Search filtering narrows safe and blocked lists.
        m.switcher_search.paste("slides");
        assert_eq!(m.filtered_safe_windows().len(), 1);
        assert_eq!(m.filtered_blocked_windows().len(), 0);
    }

    #[test]
    fn hotkey_recorder_privacy_manage_and_pip_hover_work() {
        let mut m = UiModel::new_for_test();
        m.tab = ControlCenterTab::Hotkeys;
        let cc_rects = compute_control_center_layout(&m, 960.0, 640.0, 1.0);
        let hk0 = cc_rects
            .iter()
            .find(|r| r.target == Target::HotkeyRow(0))
            .unwrap()
            .rect;
        let hx = hk0.x + hk0.width * 0.5;
        let hy = hk0.y + hk0.height * 0.5;
        m.handle(UiEvent::MouseDown(hx, hy), &cc_rects);
        m.handle(UiEvent::MouseUp(hx, hy), &cc_rects);
        assert_eq!(m.recorder.action_id.as_deref(), Some("quick_switcher"));

        // Esc cancels recorder cleanly.
        m.handle(
            UiEvent::KeyDown {
                vk: VK_ESCAPE,
                shift: false,
                ctrl: false,
                is_repeat: false,
            },
            &cc_rects,
        );
        assert!(m.recorder.action_id.is_none());

        // Recording Ctrl+Shift+K emits RebindHotkey and enters busy.
        m.recorder.action_id = Some("toggle_freeze".to_string());
        let cmds = m.handle(
            UiEvent::KeyDown {
                vk: b'K' as u16,
                shift: true,
                ctrl: true,
                is_repeat: false,
            },
            &cc_rects,
        );
        assert_eq!(
            cmds,
            vec![UiCommand::RebindHotkey {
                action: "toggle_freeze".to_string(),
                chord: "Ctrl+Shift+K".to_string(),
            }]
        );
        assert!(m.is_busy());
        m.handle(
            UiEvent::WorkerCompleted {
                key: "rebind_hotkey".to_string(),
                ok: true,
                message: None,
            },
            &cc_rects,
        );
        assert!(!m.is_busy());

        // Privacy add process & keyword via IME + Enter.
        m.tab = ControlCenterTab::Privacy;
        m.privacy_manage_open = true;
        let manage_rects = compute_control_center_layout(&m, 960.0, 640.0, 1.0);
        let add_in = manage_rects
            .iter()
            .find(|r| r.target == Target::PrivacyAddInput)
            .unwrap()
            .rect;
        m.handle(
            UiEvent::MouseDown(add_in.x + 8.0, add_in.y + 8.0),
            &manage_rects,
        );
        m.handle(
            UiEvent::MouseUp(add_in.x + 8.0, add_in.y + 8.0),
            &manage_rects,
        );
        assert!(m.privacy_add_input.focused);
        m.handle(UiEvent::ImeCommit("Lương".to_string()), &manage_rects);
        let save_kw = m.handle(
            UiEvent::KeyDown {
                vk: VK_RETURN,
                shift: false,
                ctrl: false,
                is_repeat: false,
            },
            &manage_rects,
        );
        match save_kw.as_slice() {
            [UiCommand::SaveConfig(cfg)] => {
                assert!(cfg
                    .privacy
                    .blocked_title_keywords
                    .contains(&"Lương".to_string()));
            }
            other => panic!("expected SaveConfig with keyword, got {other:?}"),
        }

        // Hovering PillStatusDot sets pip_hovered; MouseLeave clears it.
        let (_, _, pill_rects) = compute_pill_layout(&m, 1.0);
        let dot = pill_rects
            .iter()
            .find(|r| r.target == Target::PillStatusDot)
            .unwrap()
            .rect;
        m.handle(UiEvent::MouseMove(dot.x + 4.0, dot.y + 4.0), &pill_rects);
        assert!(m.pip_hovered);
        m.handle(UiEvent::MouseLeave, &pill_rects);
        assert!(!m.pip_hovered);
    }

    #[test]
    fn mouse_click_clears_focus_and_settings_autostart_does_not_flicker() {
        let mut m = UiModel::new_for_test();
        m.tab = ControlCenterTab::Settings;
        let rects = compute_control_center_layout(&m, 960.0, 640.0, 1.0);
        m.handle(
            UiEvent::KeyDown {
                vk: VK_TAB,
                shift: false,
                ctrl: false,
                is_repeat: false,
            },
            &rects,
        );
        assert!(m.keyboard_focus.is_some());

        let auto_r = rects
            .iter()
            .find(|r| r.target == Target::SettingsToggleAutostart)
            .unwrap()
            .rect;
        let ax = auto_r.x + auto_r.width * 0.5;
        let ay = auto_r.y + auto_r.height * 0.5;
        m.handle(UiEvent::MouseDown(ax, ay), &rects);
        assert!(m.keyboard_focus.is_none());
        let cmds = m.handle(UiEvent::MouseUp(ax, ay), &rects);
        assert_eq!(cmds, vec![UiCommand::SetAutostart(true)]);
        // Must not flip start_with_windows before WorkerCompleted / ReloadRealState.
        assert!(!m.config.general.start_with_windows);
        assert!(m.is_busy());

        // Clicking a TextInput and pressing Tab advances focus to the next control.
        let mut sw = UiModel::new_for_test();
        let (_, _, sw_rects) = compute_switcher_layout(&sw, 1.0);
        let search_r = sw_rects
            .iter()
            .find(|r| r.target == Target::SwitcherSearchInput)
            .unwrap()
            .rect;
        sw.handle(
            UiEvent::MouseDown(search_r.x + 8.0, search_r.y + 8.0),
            &sw_rects,
        );
        sw.handle(
            UiEvent::MouseUp(search_r.x + 8.0, search_r.y + 8.0),
            &sw_rects,
        );
        assert!(sw.switcher_search.focused);
        assert!(sw.keyboard_focus.is_none());
        sw.handle(
            UiEvent::KeyDown {
                vk: VK_TAB,
                shift: false,
                ctrl: false,
                is_repeat: false,
            },
            &sw_rects,
        );
        assert_eq!(sw.keyboard_focus, Some(Target::SwitcherSelectSafe(0)));
        assert!(!sw.switcher_search.focused);
    }

    #[test]
    fn closing_switcher_clears_search_focus_and_ime_so_control_center_is_not_hijacked() {
        // 1. Closing Quick Switcher via Esc clears switcher_search.focused and keyboard_focus.
        let mut m = UiModel::new_for_test();
        let (_, _, sw_rects) = compute_switcher_layout(&m, 1.0);
        let cc_rects = compute_control_center_layout(&m, 960.0, 640.0, 1.0);
        m.switcher_search.focused = true;
        m.keyboard_focus = Some(Target::SwitcherSearchInput);
        m.handle(UiEvent::Char('s'), &sw_rects);
        assert_eq!(m.switcher_search.value, "s");

        let esc_cmds = m.handle(
            UiEvent::KeyDown {
                vk: VK_ESCAPE,
                shift: false,
                ctrl: false,
                is_repeat: false,
            },
            &sw_rects,
        );
        assert_eq!(esc_cmds, vec![UiCommand::CloseSwitcher]);
        assert!(!m.switcher_search.focused);
        assert!(m.keyboard_focus.is_none());

        // Subsequent Esc / Char in Control Center must NOT mutate switcher_search or emit CloseSwitcher.
        assert!(m
            .handle(
                UiEvent::KeyDown {
                    vk: VK_ESCAPE,
                    shift: false,
                    ctrl: false,
                    is_repeat: false,
                },
                &cc_rects
            )
            .is_empty());
        assert!(m.handle(UiEvent::Char('z'), &cc_rects).is_empty());
        assert_eq!(m.switcher_search.value, "s");

        // 2. Closing via Enter on SwitcherSearchInput clears focus and active IME composition.
        m.switcher_search.focused = true;
        m.keyboard_focus = Some(Target::SwitcherSearchInput);
        m.handle(UiEvent::ImeComposition("baos".to_string()), &sw_rects);
        let enter_cmds = m.handle(
            UiEvent::KeyDown {
                vk: VK_RETURN,
                shift: false,
                ctrl: false,
                is_repeat: false,
            },
            &sw_rects,
        );
        assert!(matches!(
            enter_cmds.as_slice(),
            [
                UiCommand::Stage(StageEvent::SelectPrimary { .. }),
                UiCommand::CloseSwitcher
            ]
        ));
        assert!(!m.switcher_search.focused);
        assert!(m.switcher_search.ime_composition.is_none());
        assert!(m.keyboard_focus.is_none());

        assert!(m
            .handle(
                UiEvent::KeyDown {
                    vk: VK_ESCAPE,
                    shift: false,
                    ctrl: false,
                    is_repeat: false,
                },
                &cc_rects
            )
            .is_empty());
        assert!(m.handle(UiEvent::Char('q'), &cc_rects).is_empty());
        assert_eq!(m.switcher_search.value, "s");
    }

    #[test]
    fn unlock_confirm_from_auto_shielded_emits_request_resume_instead_of_select_primary() {
        let mut m = UiModel::new_for_test();
        m.dialog = DialogState::UnlockConfirm {
            hwnd: WindowId(777),
            rule_id: RuleId::TitleKeyword(0),
            app_name: "chrome.exe".to_string(),
            rule_label: "Gmail".to_string(),
            resume_shield: true,
        };
        let cc_rects = compute_control_center_layout(&m, 960.0, 640.0, 1.0);
        let ok_btn = cc_rects
            .iter()
            .find(|r| r.target == Target::DialogPrimary)
            .expect("dialog primary button")
            .rect;

        m.handle(
            UiEvent::MouseDown(ok_btn.x + 4.0, ok_btn.y + 4.0),
            &cc_rects,
        );
        let cmds = m.handle(UiEvent::MouseUp(ok_btn.x + 4.0, ok_btn.y + 4.0), &cc_rects);
        assert_eq!(
            cmds,
            vec![UiCommand::Stage(StageEvent::RequestResume {
                allow_temporary_grant: true,
            })]
        );
        assert!(matches!(m.dialog, DialogState::None));
    }

    #[test]
    fn scroll_y_clamps_to_zero_on_short_tabs_and_max_scroll_on_tall_privacy_list() {
        use crate::layout::compute_control_center_max_scroll;

        let mut m = UiModel::new_for_test();
        // Present tab fits comfortably in 960x640 -> scrolling down must keep scroll_y == 0.0.
        m.tab = ControlCenterTab::Present;
        let max_present = compute_control_center_max_scroll(&m, 960.0, 640.0, 1.0);
        assert_eq!(max_present, 0.0);
        m.handle(
            UiEvent::Scroll {
                delta: -240.0,
                max_scroll_y: max_present,
            },
            &[],
        );
        assert_eq!(m.scroll_y, 0.0);

        // Tall Privacy manage list exceeds 640px height -> scroll stops at max_scroll_y.
        m.tab = ControlCenterTab::Privacy;
        m.privacy_manage_open = true;
        let max_privacy = compute_control_center_max_scroll(&m, 960.0, 640.0, 1.0);
        assert!(
            max_privacy > 100.0,
            "expected default blocklist to exceed 640px viewport"
        );
        m.handle(
            UiEvent::Scroll {
                delta: -10_000.0,
                max_scroll_y: max_privacy,
            },
            &[],
        );
        assert_eq!(m.scroll_y, max_privacy);

        // Scrolling back up clamps at 0.0.
        m.handle(
            UiEvent::Scroll {
                delta: 10_000.0,
                max_scroll_y: max_privacy,
            },
            &[],
        );
        assert_eq!(m.scroll_y, 0.0);
    }

    #[test]
    fn curtain_style_cycles_with_canonical_pure_black_and_solid_black_alias() {
        let mut m = UiModel::new_for_test();
        m.tab = ControlCenterTab::Display;
        let rects = compute_control_center_layout(&m, 960.0, 640.0, 1.0);
        let btn = rects
            .iter()
            .find(|r| r.target == Target::DisplayCycleCurtainStyle)
            .expect("curtain style button")
            .rect;

        m.handle(UiEvent::MouseDown(btn.x + 4.0, btn.y + 4.0), &rects);
        let cmds = m.handle(UiEvent::MouseUp(btn.x + 4.0, btn.y + 4.0), &rects);
        match cmds.as_slice() {
            [UiCommand::SaveConfig(cfg)] => {
                assert_eq!(cfg.stage.curtain_style, "pure_black");
            }
            other => panic!("expected SaveConfig with pure_black, got {other:?}"),
        }

        // Backward-compatible alias "solid_black" cycles back to "slate_text".
        m.busy_keys.clear();
        m.config.stage.curtain_style = "solid_black".to_string();
        m.handle(UiEvent::MouseDown(btn.x + 4.0, btn.y + 4.0), &rects);
        let cmds2 = m.handle(UiEvent::MouseUp(btn.x + 4.0, btn.y + 4.0), &rects);
        match cmds2.as_slice() {
            [UiCommand::SaveConfig(cfg)] => {
                assert_eq!(cfg.stage.curtain_style, "slate_text");
            }
            other => panic!("expected SaveConfig with slate_text, got {other:?}"),
        }
    }

    #[test]
    fn toggle_hide_hud_from_capture_emits_save_config_and_enters_busy_state() {
        let mut m = UiModel::new_for_test();
        m.tab = ControlCenterTab::Privacy;
        assert!(m.config.privacy.hide_hud_from_capture);
        let rects = compute_control_center_layout(&m, 960.0, 640.0, 1.0);
        let sw = rects
            .iter()
            .find(|r| r.target == Target::ToggleHideHudFromCapture)
            .expect("hide HUD switch rect")
            .rect;

        m.handle(UiEvent::MouseDown(sw.x + 4.0, sw.y + 4.0), &rects);
        let cmds = m.handle(UiEvent::MouseUp(sw.x + 4.0, sw.y + 4.0), &rects);
        assert!(m.is_busy());
        assert!(m.config.privacy.hide_hud_from_capture); // no premature flip
        match cmds.as_slice() {
            [UiCommand::SaveConfig(cfg)] => {
                assert!(!cfg.privacy.hide_hud_from_capture);
            }
            other => panic!("expected SaveConfig with hide_hud_from_capture=false, got {other:?}"),
        }
    }

    #[test]
    fn pill_source_chip_opens_switcher_settings_opens_cc_and_pin_toggles_config() {
        let mut m = UiModel::new_for_test();
        assert!(m.config.general.pill_pinned);
        let (_, _, pill_rects) = compute_pill_layout(&m, 1.0);

        // Clicking source chip directly opens Quick Switcher (not Control Center).
        let dot = pill_rects
            .iter()
            .find(|r| r.target == Target::PillStatusDot)
            .expect("pill source chip")
            .rect;
        m.handle(UiEvent::MouseDown(dot.x + 8.0, dot.y + 8.0), &pill_rects);
        assert_eq!(
            m.handle(UiEvent::MouseUp(dot.x + 8.0, dot.y + 8.0), &pill_rects),
            vec![UiCommand::OpenSwitcher]
        );

        // Clicking Settings gear opens Control Center.
        let gear = pill_rects
            .iter()
            .find(|r| r.target == Target::PillSettings)
            .expect("pill settings")
            .rect;
        m.handle(UiEvent::MouseDown(gear.x + 8.0, gear.y + 8.0), &pill_rects);
        assert_eq!(
            m.handle(UiEvent::MouseUp(gear.x + 8.0, gear.y + 8.0), &pill_rects),
            vec![UiCommand::OpenControlCenter]
        );

        // Clicking Pin toggles pill_pinned via SaveConfig without premature flip.
        let pin = pill_rects
            .iter()
            .find(|r| r.target == Target::PillPin)
            .expect("pill pin")
            .rect;
        m.handle(UiEvent::MouseDown(pin.x + 8.0, pin.y + 8.0), &pill_rects);
        let pin_cmds = m.handle(UiEvent::MouseUp(pin.x + 8.0, pin.y + 8.0), &pill_rects);
        assert!(m.is_busy());
        assert!(m.config.general.pill_pinned);
        match pin_cmds.as_slice() {
            [UiCommand::SaveConfig(cfg)] => assert!(!cfg.general.pill_pinned),
            other => panic!("expected SaveConfig with pill_pinned=false, got {other:?}"),
        }
    }

    #[test]
    fn display_teams_resolution_cycles_native_1080p_720p() {
        let mut m = UiModel::new_for_test();
        m.tab = ControlCenterTab::Display;
        assert_eq!(m.config.general.teams_stage_resolution, "native");
        let rects = compute_control_center_layout(&m, 960.0, 640.0, 1.0);
        let btn = rects
            .iter()
            .find(|r| r.target == Target::DisplayCycleTeamsRes)
            .expect("teams res button")
            .rect;

        for expected in ["1920x1080", "1280x720", "native"] {
            m.busy_keys.clear();
            m.handle(UiEvent::MouseDown(btn.x + 4.0, btn.y + 4.0), &rects);
            let cmds = m.handle(UiEvent::MouseUp(btn.x + 4.0, btn.y + 4.0), &rects);
            match cmds.as_slice() {
                [UiCommand::SaveConfig(cfg)] => {
                    assert_eq!(cfg.general.teams_stage_resolution, expected);
                    m.config = cfg.clone();
                }
                other => panic!("expected SaveConfig with {expected}, got {other:?}"),
            }
        }
    }

    fn unlock_zalo(m: &mut UiModel) {
        let cmds = m.activate_target(Target::SwitcherUnlockBlocked(0));
        assert!(cmds.is_empty(), "unlocking must not project: {cmds:?}");
        assert!(matches!(m.dialog, DialogState::None));
    }

    fn zalo_row(m: &UiModel) -> usize {
        m.filtered_safe_windows()
            .iter()
            .position(|e| e.info.id == WindowId(103))
            .expect("unlocked Zalo in the safe list")
    }

    #[test]
    fn blocked_section_is_expanded_by_default() {
        assert!(UiModel::new_for_test().privacy_show_blocked_in_switcher);
    }

    #[test]
    fn selecting_session_unlocked_window_grants_before_projecting() {
        let mut m = UiModel::new_for_test();
        unlock_zalo(&mut m);
        let row = zalo_row(&m);
        let cmds = m.activate_target(Target::SwitcherSelectSafe(row));
        assert_eq!(
            cmds[0],
            UiCommand::Stage(StageEvent::GrantTemporaryUnlock {
                hwnd: WindowId(103),
                rule_id: RuleId::Process(0),
            })
        );
        assert_eq!(select_primary_id(&cmds), Some(103));
        assert!(cmds.contains(&UiCommand::CloseSwitcher));
        // The unlock outlives the projection: Zalo stays in the safe list.
        assert!(m.is_session_unlocked(WindowId(103)));
    }

    #[test]
    fn splitting_session_unlocked_window_grants_first() {
        let mut m = UiModel::new_for_test();
        unlock_zalo(&mut m);
        let row = zalo_row(&m);
        let cmds = m.activate_target(Target::SwitcherSplitSafe(row));
        assert!(matches!(
            cmds[0],
            UiCommand::Stage(StageEvent::GrantTemporaryUnlock {
                hwnd: WindowId(103),
                ..
            })
        ));
    }

    #[test]
    fn safe_window_selection_emits_no_grant() {
        let mut m = UiModel::new_for_test();
        let cmds = m.activate_target(Target::SwitcherSelectSafe(0));
        assert!(!cmds
            .iter()
            .any(|c| matches!(c, UiCommand::Stage(StageEvent::GrantTemporaryUnlock { .. }))));
    }

    #[test]
    fn quick_hide_relocks_and_hides() {
        let mut m = UiModel::new_for_test();
        unlock_zalo(&mut m);
        let row = zalo_row(&m);
        let cmds = m.activate_target(Target::SwitcherQuickHide(row));
        assert_eq!(
            cmds,
            vec![UiCommand::Stage(StageEvent::HideWindow(WindowId(103)))]
        );
        assert!(!m.is_session_unlocked(WindowId(103)));
        assert!(!safe_ids(&m).contains(&103));
        assert_eq!(m.filtered_blocked_windows().len(), 1);
    }

    #[test]
    fn quick_hide_moves_a_plain_safe_row_to_the_blocked_list_until_unlocked() {
        let mut m = UiModel::new_for_test();
        let id = m.filtered_safe_windows()[0].info.id;
        let blocked_before = m.filtered_blocked_windows().len();

        let cmds = m.activate_target(Target::SwitcherQuickHide(0));
        assert_eq!(cmds, vec![UiCommand::Stage(StageEvent::HideWindow(id))]);
        assert!(m.is_session_hidden(id));
        assert!(!safe_ids(&m).contains(&id.0));
        let blocked = m.filtered_blocked_windows();
        assert_eq!(blocked.len(), blocked_before + 1);
        let idx = blocked.iter().position(|e| e.info.id == id).unwrap();

        // "Mở khóa tạm" brings it straight back; a safe window needs no grant.
        assert!(m
            .activate_target(Target::SwitcherUnlockBlocked(idx))
            .is_empty());
        assert!(!m.is_session_hidden(id));
        assert!(!m.is_session_unlocked(id));
        assert!(safe_ids(&m).contains(&id.0));
    }

    #[test]
    fn set_windows_prunes_hides_of_closed_windows_only() {
        let mut m = UiModel::new_for_test();
        let id = m.filtered_safe_windows()[0].info.id;
        m.activate_target(Target::SwitcherQuickHide(0));
        let without: Vec<_> = m
            .windows
            .iter()
            .filter(|e| e.info.id != id)
            .cloned()
            .collect();
        m.set_windows(without.clone(), |w| w == id);
        assert!(m.is_session_hidden(id), "alive but unlisted keeps it");
        m.set_windows(without, |_| false);
        assert!(!m.is_session_hidden(id), "closed window drops it");
    }

    #[test]
    fn live_unlocked_window_keeps_quick_hide_while_its_grant_allows_it() {
        let mut m = UiModel::new_for_test();
        unlock_zalo(&mut m);
        // While projected, the runtime evaluates Zalo with its grant, so it arrives as Allowed.
        let mut entries = m.windows.clone();
        let zalo = entries
            .iter_mut()
            .find(|e| e.info.id == WindowId(103))
            .unwrap();
        zalo.decision = PrivacyDecision::Allowed;
        zalo.is_active_primary = true;
        m.set_windows(entries, |_| true);
        let row = zalo_row(&m);
        assert_eq!(
            m.activate_target(Target::SwitcherQuickHide(row)),
            vec![UiCommand::Stage(StageEvent::HideWindow(WindowId(103)))]
        );
        // Until the next refresh it still arrives as Allowed; it must stay in the blocked list.
        assert!(!safe_ids(&m).contains(&103));
        assert!(m
            .filtered_blocked_windows()
            .iter()
            .any(|e| e.info.id == WindowId(103)));
    }

    #[test]
    fn session_unlock_is_tied_to_the_rule_that_matched() {
        let mut m = UiModel::new_for_test();
        unlock_zalo(&mut m);
        let mut entries = m.windows.clone();
        let zalo = entries
            .iter_mut()
            .find(|e| e.info.id == WindowId(103))
            .unwrap();
        zalo.decision = PrivacyDecision::Blocked {
            rule_id: RuleId::TitleKeyword(3),
            label: "OTP".to_string(),
        };
        m.set_windows(entries, |_| true);
        assert!(
            !safe_ids(&m).contains(&103),
            "a different rule must re-block"
        );
        assert_eq!(m.filtered_blocked_windows().len(), 1);
    }

    #[test]
    fn set_windows_prunes_unlocks_of_closed_windows_only() {
        let mut m = UiModel::new_for_test();
        unlock_zalo(&mut m);
        let without_zalo: Vec<_> = m
            .windows
            .iter()
            .filter(|e| e.info.id != WindowId(103))
            .cloned()
            .collect();
        m.set_windows(without_zalo.clone(), |id| id == WindowId(103));
        assert!(
            m.is_session_unlocked(WindowId(103)),
            "alive but unlisted keeps it"
        );
        m.set_windows(without_zalo, |_| false);
        assert!(
            !m.is_session_unlocked(WindowId(103)),
            "closed window drops it"
        );
    }

    fn safe_entry(id: u64, title: &str, process: &str) -> PickerWindowEntry {
        PickerWindowEntry {
            info: WindowInfo {
                id: WindowId(id),
                title: title.to_string(),
                process_name: process.to_string(),
                class_name: "TestClass".to_string(),
                width: 800,
                height: 600,
                is_minimized: false,
            },
            decision: PrivacyDecision::Allowed,
            is_active_primary: false,
            is_active_secondary: false,
        }
    }

    fn safe_ids(m: &UiModel) -> Vec<u64> {
        m.filtered_safe_windows()
            .iter()
            .map(|e| e.info.id.0)
            .collect()
    }

    fn select_primary_id(cmds: &[UiCommand]) -> Option<u64> {
        cmds.iter().find_map(|c| match c {
            UiCommand::Stage(StageEvent::SelectPrimary { hwnd, .. }) => Some(hwnd.0),
            _ => None,
        })
    }

    #[test]
    fn pinned_first_then_grouped_by_most_recent_app_stable_within_app() {
        let mut m = UiModel::new_for_test();
        m.set_windows(
            vec![
                safe_entry(1, "Doc A", "WINWORD.EXE"),
                safe_entry(2, "Tab 1", "chrome.exe"),
                safe_entry(3, "Book", "EXCEL.EXE"),
                safe_entry(4, "Tab 2", "chrome.exe"),
                safe_entry(5, "Doc B", "winword.exe"),
            ],
            |_| true,
        );
        m.toggle_pin(WindowId(5));
        m.toggle_pin(WindowId(3));
        // Unpinned: WINWORD (most recent app, idx 0) before chrome (idx 1).
        assert_eq!(safe_ids(&m), vec![5, 3, 1, 2, 4]);
        assert_eq!(m.visible_pinned_count(), 2);
        m.toggle_pin(WindowId(5));
        assert!(!m.is_pinned(WindowId(5)));
        // Both Word windows group together at the app's most recent slot.
        assert_eq!(safe_ids(&m), vec![3, 1, 5, 2, 4]);
    }

    #[test]
    fn set_windows_prunes_closed_pins_but_keeps_blocked_ones() {
        let mut m = UiModel::new_for_test();
        m.toggle_pin(WindowId(101));
        m.toggle_pin(WindowId(103));
        let kept: Vec<PickerWindowEntry> = m
            .windows
            .iter()
            .filter(|e| e.info.id != WindowId(101))
            .cloned()
            .collect();
        // 101 is absent and no longer alive (closed): pruned. 103 stays in the list (blocked).
        m.set_windows(kept, |_| false);
        assert!(!m.is_pinned(WindowId(101)));
        assert!(m.is_pinned(WindowId(103)));
    }

    #[test]
    fn set_windows_keeps_pin_for_absent_but_alive_window() {
        let mut m = UiModel::new_for_test();
        m.toggle_pin(WindowId(101));
        let kept: Vec<PickerWindowEntry> = m
            .windows
            .iter()
            .filter(|e| e.info.id != WindowId(101))
            .cloned()
            .collect();
        // Cloaked / other virtual desktop / briefly untitled: missing from enumeration but alive.
        m.set_windows(kept, |id| id == WindowId(101));
        assert!(m.is_pinned(WindowId(101)));
    }

    #[test]
    fn set_windows_with_empty_list_prunes_nothing() {
        let mut m = UiModel::new_for_test();
        m.toggle_pin(WindowId(101));
        m.toggle_pin(WindowId(102));
        m.set_windows(Vec::new(), |_| false);
        assert!(m.is_pinned(WindowId(101)));
        assert!(m.is_pinned(WindowId(102)));
    }

    #[test]
    fn pin_click_keeps_search_box_focused() {
        let mut m = UiModel::new_for_test();
        let (_, _, rects) = compute_switcher_layout(&m, 1.0);
        let search = rects
            .iter()
            .find(|r| r.target == Target::SwitcherSearchInput)
            .expect("search input")
            .rect;
        m.handle(UiEvent::MouseDown(search.x + 4.0, search.y + 4.0), &rects);
        assert!(m.switcher_search.focused);
        let pin = rects
            .iter()
            .find(|r| r.target == Target::SwitcherTogglePin(0))
            .expect("pin button")
            .rect;
        m.handle(UiEvent::MouseDown(pin.x + 4.0, pin.y + 4.0), &rects);
        m.handle(UiEvent::MouseUp(pin.x + 4.0, pin.y + 4.0), &rects);
        // Row 0 is Excel (101): its app is the most recently used.
        assert!(m.is_pinned(WindowId(101)));
        assert!(m.switcher_search.focused, "pin click must not blur search");
        let (_, _, rects) = compute_switcher_layout(&m, 1.0);
        let cmds = m.handle(UiEvent::Char('e'), &rects);
        assert!(select_primary_id(&cmds).is_none());
        assert_eq!(m.switcher_search.value, "e");
    }

    #[test]
    fn pinned_divider_after_only_between_pinned_and_unpinned() {
        let mut m = UiModel::new_for_test();
        assert_eq!(m.pinned_divider_after(), None);
        m.toggle_pin(WindowId(102));
        assert_eq!(m.pinned_divider_after(), Some(1));
        m.toggle_pin(WindowId(101));
        assert_eq!(m.pinned_divider_after(), None, "all pinned: no divider");
    }

    #[test]
    fn empty_process_name_sorts_after_named_apps() {
        let mut m = UiModel::new_for_test();
        m.set_windows(
            vec![
                safe_entry(1, "Nameless", ""),
                safe_entry(2, "Zed", "zed.exe"),
                safe_entry(3, "Alpha", "alpha.exe"),
            ],
            |_| true,
        );
        // Named apps keep recency order (zed used more recently than alpha); nameless last.
        assert_eq!(safe_ids(&m), vec![2, 3, 1]);
    }

    #[test]
    fn most_recent_app_stays_in_first_nine_even_if_alphabetically_last() {
        let mut m = UiModel::new_for_test();
        let mut entries = vec![safe_entry(100, "Phiếu giải trình", "WINWORD.EXE")];
        entries.extend(
            (1..=10).map(|i| safe_entry(i, &format!("Win {i}"), &format!("app{i:02}.exe"))),
        );
        m.set_windows(entries, |_| true);
        let ids = safe_ids(&m);
        assert_eq!(ids[0], 100, "the most recently used app must lead the list");
        assert_eq!(&ids[1..4], &[1, 2, 3]);
    }

    #[test]
    fn search_filters_pinned_and_keeps_numbering_contiguous() {
        let mut m = UiModel::new_for_test();
        m.toggle_pin(WindowId(101)); // Excel, does not match "slides"
        m.switcher_search.value = "slides".to_string();
        assert_eq!(safe_ids(&m), vec![102]);
        let cmds = m.activate_target(Target::SwitcherSelectSafe(0));
        assert_eq!(select_primary_id(&cmds), Some(102));
    }

    #[test]
    fn blocked_pinned_window_hidden_but_pin_retained() {
        let mut m = UiModel::new_for_test();
        m.toggle_pin(WindowId(102));
        assert_eq!(safe_ids(&m), vec![102, 101]);
        let allowed = m.windows[1].decision.clone();
        m.windows[1].decision = PrivacyDecision::Blocked {
            rule_id: RuleId::Process(0),
            label: "chrome.exe".to_string(),
        };
        assert_eq!(safe_ids(&m), vec![101]);
        assert!(m.is_pinned(WindowId(102)));
        m.windows[1].decision = allowed;
        assert_eq!(safe_ids(&m), vec![102, 101]);
    }

    #[test]
    fn keyboard_pin_toggle_moves_focus_with_window() {
        let mut m = UiModel::new_for_test();
        // Most recent app first: excel (101) at 0, chrome (102) at 1.
        assert_eq!(safe_ids(&m), vec![101, 102]);
        m.keyboard_focus = Some(Target::SwitcherTogglePin(1));
        let cmds = m.activate_target(Target::SwitcherTogglePin(1));
        assert!(cmds.is_empty());
        assert!(m.is_pinned(WindowId(102)));
        assert_eq!(safe_ids(&m), vec![102, 101]);
        assert_eq!(m.keyboard_focus, Some(Target::SwitcherTogglePin(0)));
    }

    #[test]
    fn more_than_nine_pins_digits_map_to_first_nine_pins() {
        let mut m = UiModel::new_for_test();
        m.set_windows(
            (1..=11u64)
                .map(|i| safe_entry(i, &format!("Win {i}"), "app.exe"))
                .collect(),
            |_| true,
        );
        for id in (1..=11u64).rev() {
            m.toggle_pin(WindowId(id));
        }
        assert_eq!(m.visible_pinned_count(), 9);
        let (_, _, rects) = compute_switcher_layout(&m, 1.0);
        let press = |m: &mut UiModel, vk: u16| {
            m.handle(
                UiEvent::KeyDown {
                    vk,
                    shift: false,
                    ctrl: false,
                    is_repeat: false,
                },
                &rects,
            )
        };
        assert_eq!(select_primary_id(&press(&mut m, 0x31)), Some(11));
        assert_eq!(select_primary_id(&press(&mut m, 0x39)), Some(3));
    }
}
