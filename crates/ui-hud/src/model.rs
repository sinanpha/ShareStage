use std::collections::HashSet;
use std::path::PathBuf;

use core_domain::{
    AppConfig, LiveLayout, MonitorInfo, PrivacyConfig, PrivacyDecision, RuleId, SlotFeed,
    SplitRatio, StageEvent, StageState, UnlockedApp, WindowId, WindowInfo,
};

use crate::layout::{LayoutRect, SwitcherItem};
use crate::preview::RecordingPreview;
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
const VK_UP: u16 = 0x26;
const VK_RIGHT: u16 = 0x27;
const VK_DOWN: u16 = 0x28;
const VK_DELETE: u16 = 0x2E;
const VK_A: u16 = 0x41;

/// Ordered hotkey configuration keys corresponding to `Target::HotkeyRow(0..8)`.
pub const HOTKEY_ACTION_IDS: [&str; 8] = [
    "quick_switcher",
    "toggle_freeze",
    "toggle_curtain",
    "toggle_hdmi",
    "toggle_teams_stage",
    "toggle_split",
    "resume_shield",
    "toggle_record",
];

/// Active mode tab inside the Quick Switcher popup.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SwitcherMode {
    #[default]
    Present,
    Record,
}

/// Independent window recording status rendered on HUD surfaces.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum RecordUiStatus {
    #[default]
    Idle,
    Recording {
        hwnd: WindowId,
        title: String,
        elapsed_ms: u64,
    },
    AutoPausedPrivacy {
        hwnd: WindowId,
        title: String,
        elapsed_ms: u64,
        rule_label: String,
    },
    Finalizing,
    Saved {
        path: PathBuf,
    },
}

/// Question shown in the modal confirm card inside the Record tab of the switcher.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordConfirm {
    /// Stop the running recording and save it.
    Stop,
    /// Chain off: save the running recording and record this window instead.
    Replace {
        hwnd: WindowId,
        process_name: String,
        title: String,
    },
}

impl RecordUiStatus {
    /// Returns `true` while recording is active, auto-paused for privacy, or finalizing.
    pub fn is_active(&self) -> bool {
        matches!(
            self,
            Self::Recording { .. } | Self::AutoPausedPrivacy { .. } | Self::Finalizing
        )
    }

    /// Returns the window handle currently being recorded (or auto-paused), if any.
    pub fn active_hwnd(&self) -> Option<WindowId> {
        match self {
            Self::Recording { hwnd, .. } | Self::AutoPausedPrivacy { hwnd, .. } => Some(*hwnd),
            Self::Idle | Self::Finalizing | Self::Saved { .. } => None,
        }
    }

    /// Returns the active recording elapsed duration in milliseconds, if recording or paused.
    pub fn elapsed_ms(&self) -> Option<u64> {
        match self {
            Self::Recording { elapsed_ms, .. } | Self::AutoPausedPrivacy { elapsed_ms, .. } => {
                Some(*elapsed_ms)
            }
            Self::Idle | Self::Finalizing | Self::Saved { .. } => None,
        }
    }
}

/// Navigation tabs in the ShareStage Control Center window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ControlCenterTab {
    /// "General".
    Settings,
    Privacy,
    Hotkeys,
    Display,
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
        for_recording: bool,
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
    /// Whether a privacy rule blocks this window when every temporary unlock (stage grant)
    /// is ignored: such a window is never previewed in the switcher, even while a grant
    /// makes `decision` `Allowed`.
    pub blocked_ignoring_grants: bool,
    pub is_active_primary: bool,
    pub is_active_secondary: bool,
}

/// Pure, OS-independent UI model for Control Center, Floating Pill, PiP Flyout, and Quick Switcher.
#[derive(Debug, Clone)]
pub struct UiModel {
    pub tab: ControlCenterTab,
    pub nav_manual_collapsed: bool,
    pub dialog: DialogState,
    /// The dialog is shown on its own: its window is just the card, with nothing under it.
    pub dialog_fills_window: bool,
    pub recorder: HotkeyRecorderState,
    pub config: AppConfig,
    pub stage_state: StageState,
    pub switcher_mode: SwitcherMode,
    pub record_status: RecordUiStatus,
    /// The user paused the running recording (mirrored by the app).
    pub record_user_paused: bool,
    /// Blink phase of the frozen timer while user-paused; always true otherwise.
    pub record_blink_on: bool,
    /// Modal confirm card open inside the Record tab, if any.
    pub record_confirm: Option<RecordConfirm>,
    /// File of the last saved recording, shown in the Record tab until the next one starts
    /// (set and cleared by the app).
    pub last_saved_path: Option<PathBuf>,
    pub hdmi_enabled: bool,
    /// HDMI is turned on but its display is not plugged in yet.
    pub hdmi_waiting: bool,
    pub hdmi_topmost: bool,
    pub teams_enabled: bool,
    pub monitors: Vec<MonitorInfo>,
    pub windows: Vec<PickerWindowEntry>,
    pub pinned_windows: Vec<WindowId>,
    /// Windows last seen blocked by a rule their app is unlocked from (config
    /// `switcher_unlocked_apps`). While projected, a window's grant makes it arrive as
    /// `Allowed`; this remembers which rule to re-grant.
    unlock_cache: Vec<(WindowId, RuleId)>,
    pub hotkey_conflicts: Vec<(String, String)>,
    pub switcher_search: TextInputState,
    pub privacy_add_input: TextInputState,
    pub curtain_msg_input: TextInputState,
    pub privacy_manage_open: bool,
    pub pip_hovered: bool,
    /// Bar opacity while the slider is being dragged (saved on release).
    pub pill_opacity_drag: Option<u8>,
    pub busy_keys: HashSet<String>,
    pub status_banner: Option<String>,
    /// One-off hint about an output the user just tried to turn on (for example HDMI with no
    /// second display). Shown in the Quick Switcher header instead of the outputs description;
    /// cleared when the switcher hides or the output turns on.
    pub output_notice: Option<String>,
    pub hover: Option<Target>,
    pub pressed: Option<Target>,
    pub keyboard_focus: Option<Target>,
    pub scroll_y: f32,
    /// How far the switcher's list is scrolled (logical units).
    pub switcher_scroll: f32,
    /// The main window is on screen (and the bar out of sight behind it).
    pub switcher_open: bool,
    /// The main window shows its Settings tab, not the one `switcher_mode` names.
    pub settings_open: bool,
    /// Room for the main window on its screen (logical height); it shrinks to fit.
    pub switcher_max_h: Option<f32>,
}

/// How many windows each group of the switcher has, whatever is typed in its search box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SwitcherGroupCounts {
    /// Windows that can be shown, the pinned ones included.
    pub safe: usize,
    pub pinned: usize,
    pub locked: usize,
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
    /// Scrolls the switcher's list (logical units, positive goes down).
    SwitcherScroll(f32),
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
    OpenSwitcher,
    OpenRecordSwitcher,
    CloseSwitcher,
    /// Open the main window on its Settings tab.
    OpenControlCenter,
    OpenConfigFile,
    OpenLogsDir,
    ExitApp,
    Stage(StageEvent),
    StartRecording {
        hwnd: WindowId,
        process_name: String,
        title: String,
    },
    StopRecording,
    /// Pause (true) or resume (false) the running recording.
    SetRecordPaused(bool),
    /// Chain mode: move the running recording to this window, into the same file.
    SwitchRecordTarget {
        hwnd: WindowId,
        process_name: String,
        title: String,
    },
    GrantRecordUnlock {
        hwnd: WindowId,
        rule_id: RuleId,
    },
    OpenSavedRecordingFolder,
    PickRecordOutputDir,
    OpenRecordOutputDir,
    ToggleHdmi,
    SetHdmiTopmost(bool),
    ToggleTeams,
    TuckTeams,
    SaveConfig(AppConfig),
    SetAutostart(bool),
    RebindHotkey {
        action: String,
        chord: String,
    },
    ReloadRealState,
    RestoreMinimizedWindow(WindowId),
    /// Show the language list next to this control.
    OpenChoiceMenu(Target),
}

/// Interactive hit-test target across all ShareStage HUD surfaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Target {
    Close,
    NavToggle,
    NavItem(ControlCenterTab),
    NavExit,
    /// Navigation footer item naming the current language; opens the language list.
    NavLanguage,
    /// Switcher footer: open Shortcuts with the "open the switcher" row recording a new key.
    SwitcherChangeShortcut,
    PillStatusDot,
    PillFreeze,
    PillCurtain,
    PillRecordChip,
    /// Recording cluster on the bar: turns the microphone on or off, also mid-recording.
    PillRecordMic,
    /// Recording cluster on the bar: pauses or resumes the recording (⏸/▶).
    PillRecordPause,
    PillRecordStop,
    /// Switcher top row: HDMI projector on/off.
    SwitcherHdmi,
    /// Switcher top row: Meet window on/off.
    SwitcherTeams,
    /// Switcher mode tab: Present.
    SwitcherTabPresent,
    /// Switcher mode tab: Record.
    SwitcherTabRecord,
    /// Main window tab: Settings.
    SwitcherTabSettings,
    SwitcherToggleMic,
    /// Record tab: chain mode on or off (a running recording moves to the clicked window).
    SwitcherToggleChain,
    /// Record tab: "Open folder" next to the saved-file line.
    SwitcherOpenSavedFolder,
    /// Confirm card: stop (or replace) and save.
    RecordConfirmYes,
    /// Confirm card: keep recording.
    RecordConfirmNo,
    /// Confirm card body (text and background): a click there is inside the card, so it neither
    /// answers nor cancels; only a click outside the card cancels.
    RecordConfirmCard,
    SwitcherHeaderStopRecord,
    /// Record tab header: pauses or resumes the recording.
    SwitcherHeaderPauseRecord,
    PillSettings,
    /// "—": folds the main window into the bar; on the bar, minimizes it to the taskbar.
    PillCollapse,
    PillResumeShield,
    PillRestoreMinimized,
    /// Windows tab, with two windows on stage: show only the first.
    PresentSingleLayout,
    /// Windows tab, with two windows on stage: how they share the picture.
    PresentRatio(SplitRatio),
    /// Windows tab, with Meet on: send the Meet window behind the others.
    PresentTuckTeams,
    ToggleSmartCursor,
    ToggleShowCursor,
    ToggleHideHudFromCapture,
    PrivacyManageToggle,
    PrivacyAddInput,
    PrivacyAddSubmit,
    PrivacyRemoveProcess(usize),
    PrivacyResetDefaults,
    HotkeyRow(usize),
    DisplayChooseMonitor,
    DisplayChooseTeamsRes,
    DisplayToggleHdmiTopmost,
    DisplayChooseCurtainStyle,
    /// Display: cycle the floating bar opacity (100 → 85 → 70 → 55 %).
    DisplayPillOpacitySlider,
    DisplayCurtainMsgInput,
    DisplayCurtainMsgSave,
    SettingsToggleAutostart,
    SettingsToggleAutoHdmi,
    SettingsLanguage,
    SettingsOpenConfig,
    SettingsOpenLogs,
    SettingsChangeRecordDir,
    SettingsOpenRecordDir,
    SwitcherSearchInput,
    SwitcherSelectSafe(usize),
    SwitcherRecordSafe(usize),
    SwitcherSplitSafe(usize),
    SwitcherTogglePin(usize),
    SwitcherToggleBlocked,
    SwitcherUnlockBlocked(usize),
    /// "Ẩn" on a safe row: hide the row's app (remembered).
    SwitcherQuickHide(usize),
    /// Record tab: live thumbnail of the recorded window; not a button.
    SwitcherRecordPreview,
    DialogPrimary,
    DialogCancel,
}

impl Target {
    /// The switcher row (index into the safe windows) this target belongs to: the row itself
    /// or one of its buttons.
    pub fn switcher_row(self) -> Option<usize> {
        match self {
            Target::SwitcherSelectSafe(i)
            | Target::SwitcherRecordSafe(i)
            | Target::SwitcherSplitSafe(i)
            | Target::SwitcherTogglePin(i)
            | Target::SwitcherQuickHide(i) => Some(i),
            _ => None,
        }
    }

    /// Whether this target sits in the switcher's scrolling list.
    pub fn is_in_switcher_list(self) -> bool {
        self.switcher_row().is_some()
            || matches!(
                self,
                Target::SwitcherToggleBlocked | Target::SwitcherUnlockBlocked(_)
            )
    }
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
        let curtain_msg = strings::curtain_message(&config.stage.curtain_message).to_string();
        let curtain_cursor = curtain_msg.len();
        Self {
            tab: ControlCenterTab::Settings,
            nav_manual_collapsed: false,
            dialog: DialogState::None,
            dialog_fills_window: false,
            recorder: HotkeyRecorderState::default(),
            config,
            stage_state: StageState::Standby,
            switcher_mode: SwitcherMode::Present,
            record_status: RecordUiStatus::Idle,
            record_user_paused: false,
            record_blink_on: true,
            record_confirm: None,
            last_saved_path: None,
            hdmi_enabled: false,
            hdmi_waiting: false,
            hdmi_topmost: true,
            teams_enabled: false,
            monitors: Vec::new(),
            windows: Vec::new(),
            pinned_windows: Vec::new(),
            unlock_cache: Vec::new(),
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
            privacy_manage_open: false,
            pip_hovered: false,
            pill_opacity_drag: None,
            busy_keys: HashSet::new(),
            status_banner: None,
            output_notice: None,
            hover: None,
            pressed: None,
            keyboard_focus: None,
            scroll_y: 0.0,
            switcher_scroll: 0.0,
            switcher_open: false,
            settings_open: false,
            switcher_max_h: None,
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
                blocked_ignoring_grants: false,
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
                blocked_ignoring_grants: false,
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
                blocked_ignoring_grants: true,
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

    /// The hover hint for the compact bar's icon button under the pointer (with its shortcut
    /// when it has one), or `None` when the pointer is not on one.
    pub fn pill_tooltip(&self) -> Option<String> {
        let keys = &self.config.hotkeys;
        let (label, hotkey) = match self.hover? {
            Target::PillFreeze if matches!(self.stage_state, StageState::Frozen { .. }) => {
                (strings::TIP_RESUME.get(), keys.toggle_freeze.as_str())
            }
            Target::PillFreeze => (strings::TIP_FREEZE.get(), keys.toggle_freeze.as_str()),
            Target::PillCurtain if matches!(self.stage_state, StageState::Curtain { .. }) => {
                (strings::TIP_UNCOVER.get(), keys.toggle_curtain.as_str())
            }
            Target::PillCurtain => (strings::TIP_COVER.get(), keys.toggle_curtain.as_str()),
            Target::PillRecordChip => {
                let tip = match &self.record_status {
                    RecordUiStatus::Recording { .. } if self.record_user_paused => {
                        strings::TIP_RECORD_USER_PAUSED.get()
                    }
                    RecordUiStatus::AutoPausedPrivacy { .. } => strings::TIP_RECORD_PAUSED.get(),
                    RecordUiStatus::Finalizing => strings::TIP_RECORD_FINALIZING.get(),
                    RecordUiStatus::Recording { .. }
                    | RecordUiStatus::Idle
                    | RecordUiStatus::Saved { .. } => strings::TIP_RECORD_ACTIVE.get(),
                };
                (tip, "")
            }
            Target::PillRecordMic if self.config.recording.capture_mic => {
                (strings::TIP_MIC_TURN_OFF.get(), "")
            }
            Target::PillRecordMic => (strings::TIP_MIC_TURN_ON.get(), ""),
            Target::PillRecordPause if self.record_user_paused => {
                (strings::TIP_RECORD_RESUME.get(), "")
            }
            Target::PillRecordPause => (strings::TIP_RECORD_PAUSE.get(), ""),
            Target::PillRecordStop => (strings::TIP_RECORD_STOP.get(), keys.toggle_record.as_str()),
            Target::PillSettings => (strings::PILL_BTN_SETTINGS.get(), ""),
            Target::PillCollapse if self.switcher_open => (strings::TIP_FOLD.get(), ""),
            Target::PillCollapse => (strings::TIP_MINIMIZE.get(), ""),
            Target::Close => (strings::TIP_HIDE_TO_TRAY.get(), ""),
            // The switcher's icon-only row buttons.
            Target::SwitcherSplitSafe(_) => (strings::SWITCHER_MODE_SPLIT.get(), ""),
            Target::SwitcherTogglePin(i) => {
                let id = self.filtered_safe_windows().get(i)?.info.id;
                let tip = if self.is_pinned(id) {
                    strings::TIP_UNPIN_WINDOW.get()
                } else {
                    strings::TIP_PIN_WINDOW.get()
                };
                (tip, "")
            }
            Target::SwitcherQuickHide(_) => (strings::TIP_HIDE_APP.get(), ""),
            _ => return None,
        };
        let hotkey = hotkey.trim();
        Some(if hotkey.is_empty() {
            label.to_string()
        } else {
            format!("{label}  ·  {hotkey}")
        })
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
            self.unlock_cache
                .retain(|(id, _)| entries.iter().any(|e| e.info.id == *id) || is_alive(*id));
        }
        self.windows = entries;
        let seen: Vec<(WindowId, RuleId)> = self
            .windows
            .iter()
            .filter_map(|e| match &e.decision {
                PrivacyDecision::Blocked { rule_id, label } if self.app_unlocked_from(e, label) => {
                    Some((e.info.id, *rule_id))
                }
                _ => None,
            })
            .collect();
        for pair in seen {
            if !self.unlock_cache.contains(&pair) {
                self.unlock_cache.push(pair);
            }
        }
    }

    /// Number of pinned windows among the listed safe rows (they come first).
    pub fn visible_pinned_count(&self) -> usize {
        self.filtered_safe_windows()
            .iter()
            .filter(|e| self.is_pinned(e.info.id))
            .count()
    }

    pub fn switcher_group_counts(&self) -> SwitcherGroupCounts {
        let mut n = SwitcherGroupCounts {
            safe: 0,
            pinned: 0,
            locked: 0,
        };
        for e in &self.windows {
            if self.is_listed_blocked(e) {
                n.locked += 1;
            } else {
                n.safe += 1;
                n.pinned += usize::from(self.is_pinned(e.info.id));
            }
        }
        n
    }

    /// Whether something is typed in the switcher's search box.
    pub fn is_searching_switcher(&self) -> bool {
        !self.switcher_search.value.trim().is_empty()
    }

    /// Whether the private windows are listed: the section is open, or a search is on (its
    /// matches are always listed, so a private window can be found by name).
    pub fn locked_rows_shown(&self) -> bool {
        self.show_blocked_in_switcher() || self.is_searching_switcher()
    }

    /// Scrolls the switcher's list by `delta` logical units (positive goes down).
    pub fn scroll_switcher(&mut self, delta: f32) {
        if self.record_confirm.is_some() || self.dialog != DialogState::None || !delta.is_finite() {
            return;
        }
        let plan = crate::layout::switcher_plan(self);
        self.switcher_scroll = (plan.scroll + delta).clamp(0.0, plan.max_scroll());
    }

    /// Whether the "Đã khóa riêng tư" section of the switcher is expanded (remembered).
    pub fn show_blocked_in_switcher(&self) -> bool {
        self.config.privacy.switcher_show_blocked
    }

    /// Whether `entry`'s app was hidden with "Ẩn" (remembered across runs).
    pub fn is_app_hidden(&self, entry: &PickerWindowEntry) -> bool {
        self.config
            .privacy
            .switcher_hidden_apps
            .iter()
            .any(|app| app.eq_ignore_ascii_case(&entry.info.process_name))
    }

    /// Whether `entry`'s app was unlocked from the rule labelled `rule`.
    fn app_unlocked_from(&self, entry: &PickerWindowEntry, rule: &str) -> bool {
        self.config
            .privacy
            .switcher_unlocked_apps
            .iter()
            .any(|u| u.process.eq_ignore_ascii_case(&entry.info.process_name) && u.rule == rule)
    }

    /// Whether the listed window `id` is hidden with "Ẩn".
    pub fn is_window_hidden(&self, id: WindowId) -> bool {
        self.windows
            .iter()
            .any(|e| e.info.id == id && self.is_app_hidden(e))
    }

    /// Whether the listed window `id` is in the safe list because its app was unlocked.
    pub fn is_window_unlocked(&self, id: WindowId) -> bool {
        self.windows
            .iter()
            .any(|e| e.info.id == id && self.unlock_rule(e).is_some())
    }

    /// The rule `entry` is unlocked from: it is blocked by a rule its app was unlocked from,
    /// or (while projected under that unlock's grant) currently allowed.
    pub fn unlock_rule(&self, entry: &PickerWindowEntry) -> Option<RuleId> {
        match &entry.decision {
            PrivacyDecision::Blocked { rule_id, label } if self.app_unlocked_from(entry, label) => {
                Some(*rule_id)
            }
            PrivacyDecision::Allowed => self
                .unlock_cache
                .iter()
                .find(|(w, _)| *w == entry.info.id)
                .map(|(_, rule_id)| *rule_id),
            _ => None,
        }
    }

    /// Whether a live image of `entry` may be shown in the switcher: it is allowed by every
    /// rule (a temporary unlock does not count) and its app is not hidden.
    pub fn is_previewable(&self, entry: &PickerWindowEntry) -> bool {
        entry.decision == PrivacyDecision::Allowed
            && !entry.blocked_ignoring_grants
            && self.unlock_rule(entry).is_none()
            && !self.is_app_hidden(entry)
    }

    /// The window the switcher flyout previews: the hovered safe row, else the safe row
    /// with keyboard focus. A hovered row that cannot be previewed yields `None` (no fallback).
    pub fn switcher_preview_entry(&self) -> Option<&PickerWindowEntry> {
        if self.record_confirm.is_some() || self.dialog != DialogState::None {
            return None;
        }
        let row = |t: Option<Target>| t?.switcher_row();
        let idx = row(self.hover).or_else(|| row(self.keyboard_focus))?;
        let entry = *self.filtered_safe_windows().get(idx)?;
        // The window list can lag the title poll that paused the recording for privacy.
        if let RecordUiStatus::AutoPausedPrivacy { hwnd, .. } = &self.record_status {
            if *hwnd == entry.info.id {
                return None;
            }
        }
        self.is_previewable(entry).then_some(entry)
    }

    /// What the recording preview shows, if a recording is running or auto-paused.
    pub fn recording_preview(&self) -> Option<RecordingPreview> {
        match &self.record_status {
            RecordUiStatus::Recording { hwnd, title, .. } => Some(RecordingPreview::Live {
                hwnd: *hwnd,
                title: title.clone(),
            }),
            RecordUiStatus::AutoPausedPrivacy { title, .. } => {
                Some(RecordingPreview::PrivacyPaused {
                    title: title.clone(),
                })
            }
            _ => None,
        }
    }

    /// The bar/flyout status text for a recording ("Đang quay: x", or "Tạm dừng: x" while the
    /// user has paused a live recording); `None` when nothing is recorded. One source for every
    /// surface so they cannot drift.
    pub fn recording_status_text(&self) -> Option<String> {
        Some(match self.recording_preview()? {
            RecordingPreview::Live { title, .. } if self.record_user_paused => {
                strings::pill_record_paused_label(&title)
            }
            RecordingPreview::Live { title, .. } | RecordingPreview::PrivacyPaused { title } => {
                strings::pill_recording_label(&title)
            }
        })
    }

    /// Whether the Record tab shows its recording thumbnail. DWM draws the thumbnail above
    /// our own painting, so it must go while a confirm card or dialog is open.
    pub fn record_tab_preview_visible(&self) -> bool {
        self.switcher_mode == SwitcherMode::Record
            && !self.settings_open
            && self.recording_preview().is_some()
            && self.record_confirm.is_none()
            && self.dialog == DialogState::None
    }

    /// Whether `entry` belongs under "Đã khóa riêng tư": its app is hidden, or it is blocked
    /// by a rule its app was not unlocked from.
    fn is_listed_blocked(&self, entry: &PickerWindowEntry) -> bool {
        self.is_app_hidden(entry)
            || (matches!(entry.decision, PrivacyDecision::Blocked { .. })
                && self.unlock_rule(entry).is_none())
    }

    /// Turns the recording microphone on or off and saves the config right away; works
    /// before and during a recording, but not while the file is being saved.
    pub fn toggle_record_mic(&mut self) -> Vec<UiCommand> {
        if matches!(self.record_status, RecordUiStatus::Finalizing) {
            return Vec::new();
        }
        vec![self.persist_config(|cfg| {
            cfg.recording.capture_mic = !cfg.recording.capture_mic;
        })]
    }

    /// Pauses or resumes the running recording at once (no confirm, the switcher stays open).
    /// No-op unless a recording is running (not while saving, not when idle).
    fn toggle_record_user_pause(&mut self) -> Vec<UiCommand> {
        if !matches!(
            self.record_status,
            RecordUiStatus::Recording { .. } | RecordUiStatus::AutoPausedPrivacy { .. }
        ) {
            return Vec::new();
        }
        vec![UiCommand::SetRecordPaused(!self.record_user_paused)]
    }

    /// Turns chain mode on or off and saves the config right away; blocked only while the
    /// file is being saved.
    fn toggle_chain_mode(&mut self) -> Vec<UiCommand> {
        if matches!(self.record_status, RecordUiStatus::Finalizing) {
            return Vec::new();
        }
        vec![self.persist_config(|cfg| {
            cfg.recording.chain_mode = !cfg.recording.chain_mode;
        })]
    }

    /// The hover target to keep: while the confirm card is open only the card reacts, so the
    /// controls behind it get no hover (no status-line swap, no tooltip).
    fn hover_under_confirm_card(&self, hit: Option<Target>) -> Option<Target> {
        if self.record_confirm.is_some()
            && !matches!(
                hit,
                Some(
                    Target::RecordConfirmYes | Target::RecordConfirmNo | Target::RecordConfirmCard
                )
            )
        {
            return None;
        }
        hit
    }

    /// Closes the confirm card when the recording it asks about is no longer running (it
    /// ended by itself or is being saved). Returns `true` if the card was cleared (repaint).
    pub fn drop_stale_record_confirm(&mut self) -> bool {
        if self.record_confirm.is_some() && self.record_status.active_hwnd().is_none() {
            self.record_confirm = None;
            return true;
        }
        false
    }

    /// Opens the stop confirm card (a stop-intent from any control). Nothing to stop when no
    /// recording is running (also while it is being saved).
    fn request_stop_confirm(&mut self) -> Vec<UiCommand> {
        if self.record_status.active_hwnd().is_some() {
            // The card sits in the Record tab.
            self.leave_settings();
            self.record_confirm = Some(RecordConfirm::Stop);
        }
        Vec::new()
    }

    /// Answers the confirm card: "yes" stops or replaces, "no" keeps recording.
    fn answer_record_confirm(&mut self, yes: bool) -> Vec<UiCommand> {
        let Some(confirm) = self.record_confirm.take() else {
            return Vec::new();
        };
        if matches!(
            self.keyboard_focus,
            Some(Target::RecordConfirmYes | Target::RecordConfirmNo)
        ) {
            self.keyboard_focus = None;
        }
        if !yes
            || self.record_status.active_hwnd().is_none()
            || self.switcher_mode != SwitcherMode::Record
        {
            return Vec::new();
        }
        match confirm {
            RecordConfirm::Stop => vec![UiCommand::StopRecording],
            RecordConfirm::Replace {
                hwnd,
                process_name,
                title,
            } => {
                // The window may have closed while the card was open: keep recording as is.
                let Some(entry) = self.windows.iter().find(|e| e.info.id == hwnd) else {
                    return Vec::new();
                };
                let mut cmds = self.record_grant_cmds_for(entry);
                cmds.push(UiCommand::StartRecording {
                    hwnd,
                    process_name,
                    title,
                });
                cmds
            }
        }
    }

    /// Applies `mutate` to the config at once (the switcher reflects it immediately) and asks
    /// the runtime to save it, so the choice is remembered next time.
    fn persist_config(&mut self, mutate: impl FnOnce(&mut AppConfig)) -> UiCommand {
        mutate(&mut self.config);
        self.busy_keys.insert("save_config".to_string());
        UiCommand::SaveConfig(self.config.clone())
    }

    /// "Ẩn": hides `entry`'s whole app (takes its windows off the Stage, drops its unlock)
    /// and remembers it.
    fn hide_app(&mut self, entry: &PickerWindowEntry) -> Vec<UiCommand> {
        let app = entry.info.process_name.to_lowercase();
        let app_windows: Vec<WindowId> = self
            .windows
            .iter()
            .filter(|e| e.info.process_name.eq_ignore_ascii_case(&app))
            .map(|e| e.info.id)
            .collect();
        self.unlock_cache.retain(|(w, _)| !app_windows.contains(w));
        let mut cmds: Vec<UiCommand> = app_windows
            .into_iter()
            .map(|w| UiCommand::Stage(StageEvent::HideWindow(w)))
            .collect();
        cmds.push(self.persist_config(|cfg| {
            let privacy = &mut cfg.privacy;
            privacy
                .switcher_unlocked_apps
                .retain(|u| !u.process.eq_ignore_ascii_case(&app));
            if !privacy
                .switcher_hidden_apps
                .iter()
                .any(|a| a.eq_ignore_ascii_case(&app))
            {
                privacy.switcher_hidden_apps.push(app);
            }
        }));
        cmds
    }

    /// "Mở khóa tạm": moves `entry`'s app into the safe list (un-hides it and, if a rule
    /// blocks it, unlocks it from that rule) and remembers it. Nothing is projected.
    fn unlock_app(&mut self, entry: &PickerWindowEntry) -> Vec<UiCommand> {
        let app = entry.info.process_name.to_lowercase();
        let rule = match &entry.decision {
            PrivacyDecision::Blocked { label, .. } => Some(label.clone()),
            PrivacyDecision::Allowed => None,
        };
        if let Some(rule) = &rule {
            for e in &self.windows {
                if let PrivacyDecision::Blocked { rule_id, label } = &e.decision {
                    let pair = (e.info.id, *rule_id);
                    if label == rule
                        && e.info.process_name.eq_ignore_ascii_case(&app)
                        && !self.unlock_cache.contains(&pair)
                    {
                        self.unlock_cache.push(pair);
                    }
                }
            }
        }
        vec![self.persist_config(|cfg| {
            let privacy = &mut cfg.privacy;
            privacy
                .switcher_hidden_apps
                .retain(|a| !a.eq_ignore_ascii_case(&app));
            if let Some(rule) = rule {
                let unlocked = UnlockedApp { process: app, rule };
                if !privacy.switcher_unlocked_apps.contains(&unlocked) {
                    privacy.switcher_unlocked_apps.push(unlocked);
                }
            }
        })]
    }

    /// Grant to send before projecting `entry`, if it is in the safe list by an unlock.
    fn grant_cmds_for(&self, entry: &PickerWindowEntry) -> Vec<UiCommand> {
        self.unlock_rule(entry)
            .map(|rule_id| {
                vec![UiCommand::Stage(StageEvent::GrantTemporaryUnlock {
                    hwnd: entry.info.id,
                    rule_id,
                })]
            })
            .unwrap_or_default()
    }

    /// Grant to send before recording `entry`, if it is in the safe list by an unlock.
    fn record_grant_cmds_for(&self, entry: &PickerWindowEntry) -> Vec<UiCommand> {
        self.unlock_rule(entry)
            .map(|rule_id| {
                vec![UiCommand::GrantRecordUnlock {
                    hwnd: entry.info.id,
                    rule_id,
                }]
            })
            .unwrap_or_default()
    }

    /// The row's Record / Join / Stop button. The switcher stays open; stopping or replacing the
    /// running recording asks first.
    fn activate_record_safe(&mut self, idx: usize) -> Vec<UiCommand> {
        let Some(entry) = self.filtered_safe_windows().get(idx).copied().cloned() else {
            return Vec::new();
        };
        self.record_row_action(&entry)
    }

    /// Record / Join / Stop for `entry` (a safe row, or a blocked row just unlocked).
    fn record_row_action(&mut self, entry: &PickerWindowEntry) -> Vec<UiCommand> {
        // The previous file is still being saved: no new recording (or join) until it is done.
        if matches!(self.record_status, RecordUiStatus::Finalizing) {
            return Vec::new();
        }
        let recording = self.record_status.active_hwnd();
        if recording == Some(entry.info.id) {
            return self.request_stop_confirm();
        }
        let hwnd = entry.info.id;
        let (process_name, title) = (entry.info.process_name.clone(), entry.info.title.clone());
        if recording.is_some() {
            if self.config.recording.chain_mode {
                // The record machine drops the old window's grant on a switch: the new
                // window's grant has to arrive first.
                let mut cmds = self.record_grant_cmds_for(entry);
                cmds.push(UiCommand::SwitchRecordTarget {
                    hwnd,
                    process_name,
                    title,
                });
                return cmds;
            }
            self.record_confirm = Some(RecordConfirm::Replace {
                hwnd,
                process_name,
                title,
            });
            return Vec::new();
        }
        let mut cmds = self.record_grant_cmds_for(entry);
        cmds.push(UiCommand::StartRecording {
            hwnd,
            process_name,
            title,
        });
        cmds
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
        let is_switcher = rects
            .iter()
            .any(|r| r.target == Target::SwitcherSearchInput);
        if !is_switcher || matches!(event, UiEvent::MouseMove(..)) {
            return self.handle_event(event, rects);
        }
        let from_keyboard = matches!(event, UiEvent::KeyDown { .. });
        let (query, focus) = (self.switcher_search.value.clone(), self.keyboard_focus);
        let cmds = self.handle_event(event, rects);
        if self.switcher_search.value != query {
            // New results are read from the first one.
            self.switcher_scroll = 0.0;
        } else if from_keyboard && self.keyboard_focus != focus {
            if let Some(scroll) = self
                .keyboard_focus
                .and_then(|t| crate::layout::switcher_plan(self).scroll_to_show(t))
            {
                self.switcher_scroll = scroll;
            }
        }
        cmds
    }

    fn handle_event(&mut self, event: UiEvent, rects: &[LayoutRect]) -> Vec<UiCommand> {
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
                if self.pressed == Some(Target::DisplayPillOpacitySlider)
                    && self.pill_opacity_drag.is_some()
                {
                    self.pill_opacity_drag = slider_value_at(rects, x);
                    return Vec::new();
                }
                let hit = crate::layout::hit_test(rects, x, y);
                self.hover = self.hover_under_confirm_card(hit);
                self.pip_hovered = matches!(hit, Some(Target::PillStatusDot));
                Vec::new()
            }
            UiEvent::MouseLeave => {
                self.hover = None;
                self.pip_hovered = false;
                Vec::new()
            }
            UiEvent::CaptureChanged => {
                // Capture lost mid-drag: the slider goes back to the saved value.
                self.pill_opacity_drag = None;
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
            UiEvent::SwitcherScroll(delta) => {
                self.scroll_switcher(delta);
                Vec::new()
            }
            UiEvent::MouseDown(x, y) => {
                let hit = crate::layout::hit_test(rects, x, y);
                if self.is_busy() && !hit.is_some_and(clickable_while_busy) {
                    return Vec::new();
                }
                self.keyboard_focus = None;
                self.pressed = hit;
                if hit == Some(Target::DisplayPillOpacitySlider) {
                    self.pill_opacity_drag = slider_value_at(rects, x);
                }
                self.sync_input_focus_from_target(hit);
                if !matches!(hit, Some(Target::HotkeyRow(_))) {
                    self.recorder.action_id = None;
                }
                Vec::new()
            }
            UiEvent::MouseUp(x, y) => {
                if self.pressed == Some(Target::DisplayPillOpacitySlider) {
                    self.pressed = None;
                    self.hover = crate::layout::hit_test(rects, x, y);
                    let value = slider_value_at(rects, x).or(self.pill_opacity_drag.take());
                    self.pill_opacity_drag = None;
                    return match value {
                        Some(v) => self.set_pill_opacity(v),
                        None => Vec::new(),
                    };
                }
                let pressed = self.pressed.take();
                let released_on = crate::layout::hit_test(rects, x, y);
                self.hover = self.hover_under_confirm_card(released_on);
                if self.record_confirm.is_some() {
                    let on_card_button = |t: Option<Target>| {
                        matches!(t, Some(Target::RecordConfirmYes | Target::RecordConfirmNo))
                    };
                    let on_card = |t: Option<Target>| {
                        on_card_button(t) || t == Some(Target::RecordConfirmCard)
                    };
                    return match pressed {
                        Some(t) if on_card_button(pressed) && released_on == Some(t) => {
                            self.activate_target(t)
                        }
                        // A click that started and ended outside the card answers "keep
                        // recording"; one on the card's text or background, or a drag that began
                        // or ended on the card, does nothing.
                        _ if !on_card(pressed) && !on_card(released_on) => {
                            self.record_confirm = None;
                            Vec::new()
                        }
                        _ => Vec::new(),
                    };
                }
                let Some(target) = pressed else {
                    return Vec::new();
                };
                if released_on != Some(target) {
                    return Vec::new();
                }
                if self.is_busy() && !clickable_while_busy(target) {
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
                    && self.record_confirm.is_none()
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
                    && self.record_confirm.is_none()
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
                    && self.record_confirm.is_none()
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
                    && self.record_confirm.is_none()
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
        // The confirm card owns the keyboard: Enter answers (the focused button, else yes),
        // Esc says no (card only), Tab moves between its two buttons.
        if self.record_confirm.is_some() {
            if is_repeat {
                return Vec::new();
            }
            if vk == VK_RETURN {
                let yes = self.keyboard_focus != Some(Target::RecordConfirmNo);
                return self.answer_record_confirm(yes);
            }
            if vk == VK_ESCAPE {
                return self.answer_record_confirm(false);
            }
            if vk == VK_TAB {
                self.keyboard_focus = Some(match self.keyboard_focus {
                    Some(Target::RecordConfirmYes) => Target::RecordConfirmNo,
                    _ => Target::RecordConfirmYes,
                });
                return Vec::new();
            }
            return Vec::new();
        }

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

        // Arrow keys move the focused bar-opacity slider.
        if self.keyboard_focus == Some(Target::DisplayPillOpacitySlider)
            && matches!(self.dialog, DialogState::None)
            && (vk == VK_LEFT || vk == VK_RIGHT)
        {
            let cur = self.config.general.pill_opacity;
            let next = if vk == VK_LEFT {
                cur.saturating_sub(PILL_OPACITY_STEP)
            } else {
                cur.saturating_add(PILL_OPACITY_STEP)
            };
            return self.set_pill_opacity(next);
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
                || self.settings_open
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

        if (vk == VK_UP || vk == VK_DOWN)
            && matches!(self.dialog, DialogState::None)
            && rects
                .iter()
                .any(|r| r.target == Target::SwitcherSearchInput)
        {
            self.move_switcher_row(vk == VK_DOWN);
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
                                if shift && self.switcher_mode == SwitcherMode::Present {
                                    self.activate_target(Target::SwitcherSplitSafe(0))
                                } else if self.switcher_mode == SwitcherMode::Record {
                                    self.activate_target(Target::SwitcherRecordSafe(0))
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
                return if shift && self.switcher_mode == SwitcherMode::Present {
                    self.activate_target(Target::SwitcherSplitSafe(idx))
                } else if self.switcher_mode == SwitcherMode::Record {
                    self.activate_target(Target::SwitcherRecordSafe(idx))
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

    /// Up/Down in the switcher: from the search box through every row, the private ones too.
    fn move_switcher_row(&mut self, down: bool) {
        let mut stops = vec![Target::SwitcherSearchInput];
        stops.extend(crate::layout::switcher_plan(self).items.iter().filter_map(
            |(item, ..)| match (item, self.switcher_mode) {
                (SwitcherItem::Safe(i), SwitcherMode::Present) => {
                    Some(Target::SwitcherSelectSafe(*i))
                }
                (SwitcherItem::Safe(i), SwitcherMode::Record) => {
                    Some(Target::SwitcherRecordSafe(*i))
                }
                (SwitcherItem::Locked(j), _) => Some(Target::SwitcherUnlockBlocked(*j)),
                _ => None,
            },
        ));
        let on_row = |t: &Target| match self.keyboard_focus {
            Some(f) if f.switcher_row().is_some() => f.switcher_row() == t.switcher_row(),
            f => f == Some(*t),
        };
        let at = stops.iter().position(on_row).unwrap_or(0);
        let next = if down {
            (at + 1).min(stops.len() - 1)
        } else {
            at.saturating_sub(1)
        };
        self.keyboard_focus = Some(stops[next]);
        self.sync_input_focus_from_target(Some(stops[next]));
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

    /// Called by every path that hides the switcher window: the confirm card never outlives it.
    /// The Meet window was closed (by any route): a pending "close the Meet window?" question
    /// is moot, and answering it would open the window again.
    pub fn on_teams_closed(&mut self) {
        if matches!(self.dialog, DialogState::CloseTeamsConfirm) {
            self.dialog = DialogState::None;
            self.keyboard_focus = None;
            self.hover = None;
            self.pressed = None;
        }
    }

    pub fn on_switcher_hidden(&mut self) {
        self.record_confirm = None;
        self.leave_settings();
    }

    /// Turns the main window to its Settings tab, on the page last open there.
    pub fn enter_settings(&mut self) {
        if !self.settings_open {
            self.settings_open = true;
            self.scroll_y = 0.0;
        }
        self.switcher_search.focused = false;
        self.switcher_search.clear_ime_composition();
    }

    /// Turns away from the Settings tab: nothing there keeps waiting for the keyboard.
    pub fn leave_settings(&mut self) {
        if self.settings_open {
            self.settings_open = false;
            self.recorder.action_id = None;
            self.pill_opacity_drag = None;
            self.privacy_add_input.focused = false;
            self.privacy_add_input.clear_ime_composition();
            self.curtain_msg_input.focused = false;
            self.curtain_msg_input.clear_ime_composition();
        }
    }

    fn close_switcher(&mut self, cmds: &mut Vec<UiCommand>) {
        self.on_switcher_hidden();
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
    /// Saves a pick from the language list: a language, or `None` to follow Windows.
    /// The options of a pick-list setting (`target` is its button), in menu order, as
    /// `(stored value, label)`. Empty for targets that are not pick lists.
    pub fn choices_for(&self, target: Target) -> Vec<(String, String)> {
        let own = |v: &str, label: &str| (v.to_string(), label.to_string());
        match target {
            Target::NavLanguage | Target::SettingsLanguage => {
                std::iter::once(own("auto", strings::LANGUAGE_AUTO.get()))
                    .chain(
                        strings::Lang::ALL
                            .into_iter()
                            .map(|l| own(l.code(), l.native_name())),
                    )
                    .collect()
            }
            Target::DisplayChooseMonitor => {
                std::iter::once(own("", strings::DISPLAY_HDMI_TARGET_AUTO.get()))
                    .chain(self.monitors.iter().filter(|m| !m.is_primary).map(|m| {
                        (
                            m.device_name.clone(),
                            format!(
                                "{} ({} × {})",
                                monitor_name(&m.device_name),
                                m.width,
                                m.height
                            ),
                        )
                    }))
                    .collect()
            }
            Target::DisplayChooseTeamsRes => vec![
                own("native", strings::DISPLAY_TEAMS_RES_NATIVE.get()),
                own("1920x1080", strings::DISPLAY_TEAMS_RES_1080P.get()),
                own("1280x720", strings::DISPLAY_TEAMS_RES_720P.get()),
            ],
            Target::DisplayChooseCurtainStyle => vec![
                own("midnight", strings::DISPLAY_CURTAIN_MIDNIGHT.get()),
                own("slate_text", strings::DISPLAY_CURTAIN_SLATE.get()),
                own("pure_black", strings::DISPLAY_CURTAIN_BLACK.get()),
            ],
            _ => Vec::new(),
        }
    }

    /// The stored value a pick-list setting has now, matched to its options.
    pub fn current_choice(&self, target: Target) -> String {
        let g = &self.config.general;
        match target {
            Target::NavLanguage | Target::SettingsLanguage => {
                { strings::Lang::from_code(&g.language).map_or("auto", strings::Lang::code) }
                    .to_string()
            }
            Target::DisplayChooseMonitor => g.preferred_hdmi_device.clone(),
            Target::DisplayChooseTeamsRes => match g.teams_stage_resolution.as_str() {
                "1920x1080" | "1280x720" => g.teams_stage_resolution.clone(),
                _ => "native".to_string(),
            },
            Target::DisplayChooseCurtainStyle => match self.config.stage.curtain_style.as_str() {
                "slate_text" => "slate_text",
                "pure_black" | "solid_black" => "pure_black",
                _ => "midnight",
            }
            .to_string(),
            _ => String::new(),
        }
    }

    /// The label of a pick-list setting's current option (what its button shows).
    pub fn current_choice_label(&self, target: Target) -> String {
        let current = self.current_choice(target);
        self.choices_for(target)
            .into_iter()
            .find(|(v, _)| *v == current)
            .map(|(_, label)| label)
            .unwrap_or_else(|| {
                // A saved HDMI display that is unplugged now (the first second display
                // is used meanwhile).
                strings::DISPLAY_MONITOR_MISSING_TEMPLATE
                    .get()
                    .replace("{name}", &monitor_name(&current))
            })
    }

    /// Applies option `index` of `target`'s pick list (as listed by [`Self::choices_for`]).
    pub fn apply_choice(&mut self, target: Target, index: usize) -> Vec<UiCommand> {
        let Some((value, _)) = self.choices_for(target).into_iter().nth(index) else {
            return Vec::new();
        };
        if value == self.current_choice(target) {
            return Vec::new();
        }
        match target {
            Target::NavLanguage | Target::SettingsLanguage => {
                self.set_language_setting(strings::Lang::from_code(&value))
            }
            Target::DisplayChooseMonitor => {
                self.save_config_with(|cfg| cfg.general.preferred_hdmi_device = value)
            }
            Target::DisplayChooseTeamsRes => {
                self.save_config_with(|cfg| cfg.general.teams_stage_resolution = value)
            }
            Target::DisplayChooseCurtainStyle => {
                self.save_config_with(|cfg| cfg.stage.curtain_style = value)
            }
            _ => Vec::new(),
        }
    }

    pub fn set_language_setting(&mut self, lang: Option<strings::Lang>) -> Vec<UiCommand> {
        let code = lang.map_or("auto", strings::Lang::code);
        if self.config.general.language == code {
            return Vec::new();
        }
        self.save_config_with(|cfg| cfg.general.language = code.to_string())
    }

    /// The bar opacity to show now: the dragged value while the slider is held.
    pub fn pill_opacity(&self) -> u8 {
        // A hand-edited config may hold anything 0–255: show and use the slider's range.
        self.pill_opacity_drag
            .unwrap_or(self.config.general.pill_opacity)
            .clamp(PILL_OPACITY_MIN, 100)
    }

    /// Saves bar opacity `percent` (clamped to the slider's range) if it changed.
    pub fn set_pill_opacity(&mut self, percent: u8) -> Vec<UiCommand> {
        let v = percent.clamp(PILL_OPACITY_MIN, 100);
        if v == self.config.general.pill_opacity {
            return Vec::new();
        }
        self.save_config_with(|cfg| cfg.general.pill_opacity = v)
    }

    fn save_config_with(&mut self, mutate: impl FnOnce(&mut AppConfig)) -> Vec<UiCommand> {
        let mut next = self.config.clone();
        mutate(&mut next);
        self.busy_keys.insert("save_config".to_string());
        vec![UiCommand::SaveConfig(next)]
    }

    pub(crate) fn activate_target(&mut self, target: Target) -> Vec<UiCommand> {
        // The confirm card is modal: only its two buttons react.
        if self.record_confirm.is_some()
            && !matches!(target, Target::RecordConfirmYes | Target::RecordConfirmNo)
        {
            return Vec::new();
        }
        // The main window's own buttons: "—" folds it into the bar, "✕" also hides the bar.
        if self.switcher_open && matches!(target, Target::PillCollapse | Target::Close) {
            let mut cmds = Vec::with_capacity(2);
            self.close_switcher(&mut cmds);
            if target == Target::Close {
                cmds.push(UiCommand::CloseWindow);
            }
            return cmds;
        }
        match target {
            Target::RecordConfirmYes => self.answer_record_confirm(true),
            Target::RecordConfirmNo => self.answer_record_confirm(false),
            // The card's text and background: inside the card, nothing to do.
            Target::RecordConfirmCard => Vec::new(),
            Target::SwitcherToggleChain => self.toggle_chain_mode(),
            Target::SwitcherOpenSavedFolder => {
                if self.last_saved_path.is_some() {
                    vec![UiCommand::OpenSavedRecordingFolder]
                } else {
                    Vec::new()
                }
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
            Target::SwitcherChangeShortcut => {
                self.enter_settings();
                self.keyboard_focus = None;
                self.tab = ControlCenterTab::Hotkeys;
                self.scroll_y = 0.0;
                let action_id = match self.switcher_mode {
                    SwitcherMode::Present => "quick_switcher",
                    SwitcherMode::Record => "toggle_record",
                };
                self.recorder.action_id = Some(action_id.to_string());
                // The page shows the shortcuts and autostart as they are now.
                vec![UiCommand::ReloadRealState]
            }
            Target::NavLanguage => vec![UiCommand::OpenChoiceMenu(target)],

            Target::PillStatusDot => {
                self.switcher_mode = SwitcherMode::Present;
                vec![UiCommand::OpenSwitcher]
            }
            Target::PillRecordChip => {
                self.switcher_mode = SwitcherMode::Record;
                vec![UiCommand::OpenRecordSwitcher]
            }
            Target::PillRecordStop => {
                if self.record_status.active_hwnd().is_none() {
                    return Vec::new();
                }
                // Ask inside the Record tab of the switcher (opened if it is closed).
                self.switcher_mode = SwitcherMode::Record;
                self.request_stop_confirm();
                vec![UiCommand::OpenRecordSwitcher]
            }
            Target::PillSettings => vec![UiCommand::OpenControlCenter],
            Target::PillCollapse => vec![UiCommand::MinimizeWindow],
            Target::PillFreeze => vec![UiCommand::Stage(StageEvent::ToggleFreeze)],
            Target::PillCurtain => vec![UiCommand::Stage(StageEvent::ToggleCurtain)],
            Target::SwitcherHdmi => vec![UiCommand::ToggleHdmi],
            Target::SwitcherTeams => vec![UiCommand::ToggleTeams],
            Target::SwitcherTabPresent
            | Target::SwitcherTabRecord
            | Target::SwitcherTabSettings => {
                // A keyboard user keeps focus on the activated tab; a click leaves no ring.
                self.keyboard_focus = match self.keyboard_focus {
                    Some(
                        Target::SwitcherTabPresent
                        | Target::SwitcherTabRecord
                        | Target::SwitcherTabSettings,
                    ) => Some(target),
                    _ => None,
                };
                if target == Target::SwitcherTabSettings {
                    let was_open = self.settings_open;
                    self.enter_settings();
                    return if was_open {
                        Vec::new()
                    } else {
                        vec![UiCommand::ReloadRealState]
                    };
                }
                self.leave_settings();
                self.switcher_mode = if target == Target::SwitcherTabRecord {
                    SwitcherMode::Record
                } else {
                    SwitcherMode::Present
                };
                Vec::new()
            }
            Target::SwitcherToggleMic | Target::PillRecordMic => self.toggle_record_mic(),
            Target::SwitcherHeaderStopRecord => self.request_stop_confirm(),
            Target::SwitcherHeaderPauseRecord | Target::PillRecordPause => {
                self.toggle_record_user_pause()
            }
            Target::PresentTuckTeams => vec![UiCommand::TuckTeams],
            Target::PillResumeShield => {
                vec![UiCommand::Stage(StageEvent::RequestResume {
                    allow_temporary_grant: false,
                })]
            }
            Target::PillRestoreMinimized => self
                .first_minimized_stage_hwnd()
                .map(|hwnd| vec![UiCommand::RestoreMinimizedWindow(hwnd)])
                .unwrap_or_default(),
            Target::PresentSingleLayout => vec![UiCommand::Stage(StageEvent::RemoveSecondary)],
            Target::PresentRatio(ratio) => {
                vec![UiCommand::Stage(StageEvent::SetSplitRatio(ratio))]
            }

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
                // Only apps can be blocked: "zalo" means "zalo.exe".
                let process = if trimmed.to_ascii_lowercase().ends_with(".exe") {
                    trimmed
                } else {
                    format!("{trimmed}.exe")
                };
                self.save_config_with(|cfg| {
                    if !cfg
                        .privacy
                        .blocked_processes
                        .iter()
                        .any(|p| p.eq_ignore_ascii_case(&process))
                    {
                        cfg.privacy.blocked_processes.push(process);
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
            Target::PrivacyResetDefaults => self.save_config_with(|cfg| {
                cfg.privacy = PrivacyConfig::default();
            }),

            Target::HotkeyRow(idx) => {
                if let Some(&action_id) = HOTKEY_ACTION_IDS.get(idx) {
                    self.recorder.action_id = Some(action_id.to_string());
                }
                Vec::new()
            }

            Target::DisplayChooseMonitor | Target::DisplayChooseTeamsRes => {
                vec![UiCommand::OpenChoiceMenu(target)]
            }
            Target::DisplayToggleHdmiTopmost => {
                self.hdmi_topmost = !self.hdmi_topmost;
                vec![UiCommand::SetHdmiTopmost(self.hdmi_topmost)]
            }
            // Set by dragging (mouse) or the arrow keys, not by a click.
            Target::DisplayPillOpacitySlider => Vec::new(),
            Target::DisplayChooseCurtainStyle => vec![UiCommand::OpenChoiceMenu(target)],
            Target::DisplayCurtainMsgInput => {
                self.curtain_msg_input.focused = true;
                Vec::new()
            }
            Target::DisplayCurtainMsgSave => {
                let next_msg = strings::curtain_message_to_store(&self.curtain_msg_input.value);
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
            Target::SettingsLanguage => vec![UiCommand::OpenChoiceMenu(target)],
            Target::SettingsOpenConfig => vec![UiCommand::OpenConfigFile],
            Target::SettingsOpenLogs => vec![UiCommand::OpenLogsDir],
            Target::SettingsChangeRecordDir => vec![UiCommand::PickRecordOutputDir],
            Target::SettingsOpenRecordDir => vec![UiCommand::OpenRecordOutputDir],

            Target::SwitcherRecordPreview => Vec::new(),
            Target::SwitcherSearchInput => {
                self.switcher_search.focused = true;
                Vec::new()
            }
            Target::SwitcherSelectSafe(idx) => {
                // Record tab: the row is not a button; only SwitcherRecordSafe records or stops.
                if self.switcher_mode == SwitcherMode::Record {
                    return Vec::new();
                }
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
            Target::SwitcherRecordSafe(idx) => self.activate_record_safe(idx),
            Target::SwitcherSplitSafe(idx) => {
                if self.switcher_mode == SwitcherMode::Record {
                    return Vec::new();
                }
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
                let Some(entry) = self.filtered_safe_windows().get(idx).copied().cloned() else {
                    return Vec::new();
                };
                if self.keyboard_focus == Some(Target::SwitcherQuickHide(idx)) {
                    self.keyboard_focus = Some(Target::SwitcherSearchInput);
                }
                self.hide_app(&entry)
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
                        .position(|e| e.info.id == id);
                    self.keyboard_focus = new_idx.map(Target::SwitcherTogglePin);
                }
                Vec::new()
            }
            Target::SwitcherToggleBlocked => {
                self.keyboard_focus = None;
                vec![self.persist_config(|cfg| {
                    cfg.privacy.switcher_show_blocked = !cfg.privacy.switcher_show_blocked;
                })]
            }
            Target::SwitcherUnlockBlocked(idx) => {
                let Some(entry) = self.filtered_blocked_windows().get(idx).copied().cloned() else {
                    return Vec::new();
                };
                // One click, no confirmation: the app moves into the safe list and stays there
                // next time. In Present mode projecting stays a separate deliberate pick; in
                // Record mode it immediately grants record unlock and starts recording.
                if self.keyboard_focus == Some(Target::SwitcherUnlockBlocked(idx)) {
                    self.keyboard_focus = Some(Target::SwitcherSearchInput);
                }
                if self.switcher_mode == SwitcherMode::Record {
                    // Same rules as the row button; the switcher stays open.
                    let mut cmds = self.unlock_app(&entry);
                    cmds.extend(self.record_row_action(&entry));
                    cmds
                } else {
                    self.unlock_app(&entry)
                }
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
                        app_name,
                        resume_shield,
                        for_recording,
                        ..
                    } => {
                        if for_recording {
                            let (process_name, title) = self
                                .windows
                                .iter()
                                .find(|e| e.info.id == hwnd)
                                .map(|e| (e.info.process_name.clone(), e.info.title.clone()))
                                .unwrap_or_else(|| (app_name.clone(), app_name));
                            vec![
                                UiCommand::GrantRecordUnlock { hwnd, rule_id },
                                UiCommand::StartRecording {
                                    hwnd,
                                    process_name,
                                    title,
                                },
                            ]
                        } else if resume_shield {
                            vec![UiCommand::Stage(StageEvent::RequestResume {
                                allow_temporary_grant: true,
                            })]
                        } else {
                            // Unlock into the safe list (remembered); projecting is a
                            // separate, deliberate pick.
                            match self.windows.iter().find(|e| e.info.id == hwnd).cloned() {
                                Some(entry) => self.unlock_app(&entry),
                                None => Vec::new(),
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Lowest bar opacity the slider allows (the bar must stay visible).
pub const PILL_OPACITY_MIN: u8 = 30;
/// Step of the arrow keys on the bar-opacity slider.
pub const PILL_OPACITY_STEP: u8 = 5;

/// Clicks that still work while a background job (e.g. a config save) is pending: collapsing
/// the bar, and the recording controls — a quick Mic → Stop must never lose the Stop.
fn clickable_while_busy(target: Target) -> bool {
    matches!(
        target,
        Target::PillCollapse
            | Target::PillRecordStop
            | Target::PillRecordMic
            | Target::PillRecordPause
            | Target::SwitcherRecordSafe(_)
            | Target::SwitcherHeaderStopRecord
            | Target::SwitcherHeaderPauseRecord
            | Target::SwitcherToggleMic
            | Target::SwitcherToggleChain
            | Target::SwitcherOpenSavedFolder
            | Target::RecordConfirmYes
            | Target::RecordConfirmNo
            | Target::RecordConfirmCard
    )
}

/// Slider value (percent, `PILL_OPACITY_MIN..=100`) at x position `x` on the opacity slider.
fn slider_value_at(rects: &[LayoutRect], x: f32) -> Option<u8> {
    let r = rects
        .iter()
        .find(|r| r.target == Target::DisplayPillOpacitySlider)?
        .rect;
    Some(slider_value_in(r.x, r.width, x))
}

/// Slider value for `x` on a track `track_x..track_x + track_w` (pixels), ends inset by
/// half a knob so the extremes are easy to hit.
pub fn slider_value_in(track_x: f32, track_w: f32, x: f32) -> u8 {
    let inset = (track_w * 0.06).min(10.0);
    let usable = (track_w - inset * 2.0).max(1.0);
    let t = ((x - track_x - inset) / usable).clamp(0.0, 1.0);
    let min = PILL_OPACITY_MIN as f32;
    (min + t * (100.0 - min)).round() as u8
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

/// A display's name for people: `\\.\DISPLAY2` → "Màn hình 2"; other names as they are.
fn monitor_name(device: &str) -> String {
    let digits: String = device
        .rsplit(|c: char| !c.is_ascii_digit())
        .next()
        .unwrap_or("")
        .to_string();
    if device.to_ascii_uppercase().contains("DISPLAY") && !digits.is_empty() {
        strings::DISPLAY_MONITOR_TEMPLATE
            .get()
            .replace("{n}", &digits)
    } else {
        device.to_string()
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bar_icon_hints_name_the_action_and_its_shortcut() {
        let mut m = UiModel::new_for_test();
        m.config.hotkeys.toggle_freeze = "Ctrl+Alt+F".into();
        m.hover = Some(Target::PillFreeze);
        let tip = m.pill_tooltip().expect("freeze hint");
        assert!(tip.starts_with(strings::TIP_FREEZE.get()), "{tip}");
        assert!(tip.ends_with("Ctrl+Alt+F"), "{tip}");
        m.hover = Some(Target::Close);
        assert_eq!(
            m.pill_tooltip().as_deref(),
            Some(strings::TIP_HIDE_TO_TRAY.get())
        );
        m.hover = Some(Target::PillStatusDot);
        assert_eq!(m.pill_tooltip(), None, "the chip has its preview instead");
        m.hover = None;
        assert_eq!(m.pill_tooltip(), None);
    }
    use crate::layout::{
        compute_control_center_layout, compute_pill_layout, compute_switcher_layout,
    };

    #[test]
    fn key_repeat_space_does_not_toggle_and_busy_blocks_close() {
        let mut m = UiModel::new_for_test();
        m.tab = ControlCenterTab::Privacy;
        m.keyboard_focus = Some(Target::ToggleSmartCursor);
        let initial_shield = m.config.stage.smart_cursor_privacy;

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
        assert_eq!(m.config.stage.smart_cursor_privacy, initial_shield);
        assert!(m.is_busy());

        // While busy, WindowCloseRequested and other clicks are blocked, but minimizing works.
        assert!(m.handle(UiEvent::WindowCloseRequested, &[]).is_empty());
        let cc_rects = compute_control_center_layout(&m, 960.0, 640.0, 1.0);
        let min_rect = cc_rects
            .iter()
            .find(|r| r.target == Target::PillCollapse)
            .expect("collapse rect")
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
    fn closing_the_meet_window_drops_its_pending_question_only() {
        let mut m = UiModel::new_for_test();
        m.dialog = DialogState::CloseTeamsConfirm;
        m.keyboard_focus = Some(Target::DialogPrimary);
        m.on_teams_closed();
        assert!(matches!(m.dialog, DialogState::None));
        assert_eq!(m.keyboard_focus, None);
        // Answering it now could only open the window again: nothing is left to answer.
        assert!(m.activate_target(Target::DialogPrimary).is_empty());

        let unlock = DialogState::UnlockConfirm {
            hwnd: WindowId(7),
            rule_id: RuleId::Process(0),
            app_name: "Zalo".into(),
            rule_label: "Zalo".into(),
            resume_shield: false,
            for_recording: false,
        };
        m.dialog = unlock.clone();
        m.on_teams_closed();
        assert_eq!(m.dialog, unlock, "other questions stay");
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
            assert_ne!(focused, Target::Close);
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
        m.config.privacy.switcher_show_blocked = true;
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
        // One click moves the app into the safe list and saves the choice: no dialog,
        // nothing projected, the switcher stays open.
        assert!(matches!(cmds.as_slice(), [UiCommand::SaveConfig(_)]));
        assert!(matches!(m.dialog, DialogState::None));
        assert!(safe_ids(&m).contains(&103));
        assert!(m.filtered_blocked_windows().is_empty());
        assert!(m.is_window_unlocked(WindowId(103)));
        m.config.privacy.switcher_unlocked_apps.clear();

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

        // Privacy add: a bare app name becomes a process rule ("Lương" -> "Lương.exe").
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
                    .blocked_processes
                    .contains(&"Lương.exe".to_string()));
            }
            other => panic!("expected SaveConfig with process, got {other:?}"),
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
            rule_id: RuleId::TitleRegex(0),
            app_name: "chrome.exe".to_string(),
            rule_label: "Gmail".to_string(),
            resume_shield: true,
            for_recording: false,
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
        // The General page fits in 960x900 -> scrolling down must keep scroll_y == 0.0.
        m.tab = ControlCenterTab::Settings;
        let max_present = compute_control_center_max_scroll(&m, 960.0, 900.0, 1.0);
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
    fn curtain_style_is_picked_from_a_list_with_the_current_one_marked() {
        let mut m = UiModel::new_for_test();
        assert_eq!(m.config.stage.curtain_style, "midnight");
        m.tab = ControlCenterTab::Display;
        let rects = compute_control_center_layout(&m, 960.0, 640.0, 1.0);
        let btn = rects
            .iter()
            .find(|r| r.target == Target::DisplayChooseCurtainStyle)
            .expect("curtain style button")
            .rect;
        m.handle(UiEvent::MouseDown(btn.x + 4.0, btn.y + 4.0), &rects);
        let cmds = m.handle(UiEvent::MouseUp(btn.x + 4.0, btn.y + 4.0), &rects);
        assert_eq!(
            cmds,
            vec![UiCommand::OpenChoiceMenu(Target::DisplayChooseCurtainStyle)]
        );

        let t = Target::DisplayChooseCurtainStyle;
        let values: Vec<String> = m.choices_for(t).into_iter().map(|(v, _)| v).collect();
        assert_eq!(values, ["midnight", "slate_text", "pure_black"]);
        assert_eq!(m.current_choice(t), "midnight");
        assert_eq!(
            m.current_choice_label(t),
            strings::DISPLAY_CURTAIN_MIDNIGHT.get()
        );
        assert_eq!(
            saved_config(&m.apply_choice(t, 2)).stage.curtain_style,
            "pure_black"
        );
        // Picking the option already in use saves nothing.
        assert!(m.apply_choice(t, 0).is_empty());
        // The old "solid_black" name counts as pure black.
        m.config.stage.curtain_style = "solid_black".to_string();
        assert_eq!(m.current_choice(t), "pure_black");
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
    fn bar_buttons_open_the_window_on_the_right_tab_or_minimize() {
        let mut m = UiModel::new_for_test();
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

        // Clicking the Settings gear opens the main window on its Settings tab.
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

        // Clicking "—" minimizes the bar to the taskbar.
        let collapse = pill_rects
            .iter()
            .find(|r| r.target == Target::PillCollapse)
            .expect("pill collapse")
            .rect;
        m.handle(
            UiEvent::MouseDown(collapse.x + 8.0, collapse.y + 8.0),
            &pill_rects,
        );
        assert_eq!(
            m.handle(
                UiEvent::MouseUp(collapse.x + 8.0, collapse.y + 8.0),
                &pill_rects
            ),
            vec![UiCommand::MinimizeWindow]
        );
    }

    #[test]
    fn hdmi_display_and_meet_resolution_are_picked_from_lists() {
        let mut m = UiModel::new_for_test();
        assert_eq!(m.config.general.teams_stage_resolution, "native");
        let res = Target::DisplayChooseTeamsRes;
        let values: Vec<String> = m.choices_for(res).into_iter().map(|(v, _)| v).collect();
        assert_eq!(values, ["native", "1920x1080", "1280x720"]);
        m.busy_keys.clear();
        let cfg = saved_config(&m.apply_choice(res, 2));
        assert_eq!(cfg.general.teams_stage_resolution, "1280x720");

        // The HDMI list is "first secondary display" followed by every secondary display.
        let mon = Target::DisplayChooseMonitor;
        let first = m.choices_for(mon);
        assert_eq!(
            first[0],
            (
                String::new(),
                strings::DISPLAY_HDMI_TARGET_AUTO.get().to_string()
            )
        );
        assert_eq!(
            first.len(),
            1 + m.monitors.iter().filter(|x| !x.is_primary).count()
        );
        assert_eq!(
            m.current_choice_label(mon),
            strings::DISPLAY_HDMI_TARGET_AUTO.get()
        );
        // Out-of-range picks do nothing.
        assert!(m.apply_choice(mon, 99).is_empty());
    }

    /// The config a command list asks the runtime to save; panics if there is none.
    fn saved_config(cmds: &[UiCommand]) -> AppConfig {
        cmds.iter()
            .find_map(|c| match c {
                UiCommand::SaveConfig(cfg) => Some(cfg.clone()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("expected SaveConfig in {cmds:?}"))
    }

    /// A fresh model (as after restarting the app) seeing the same windows with `cfg`.
    fn restarted_with(m: &UiModel, cfg: AppConfig) -> UiModel {
        let mut fresh = UiModel::new_for_test();
        fresh.config = cfg;
        fresh.set_windows(m.windows.clone(), |_| true);
        fresh
    }

    fn unlock_zalo(m: &mut UiModel) {
        let cmds = m.activate_target(Target::SwitcherUnlockBlocked(0));
        assert!(
            matches!(cmds.as_slice(), [UiCommand::SaveConfig(_)]),
            "unlocking saves the choice and projects nothing: {cmds:?}"
        );
        assert!(matches!(m.dialog, DialogState::None));
    }

    fn zalo_row(m: &UiModel) -> usize {
        m.filtered_safe_windows()
            .iter()
            .position(|e| e.info.id == WindowId(103))
            .expect("unlocked Zalo in the safe list")
    }

    #[test]
    fn switcher_shortcut_button_opens_shortcuts_ready_to_record() {
        let mut m = UiModel::new_for_test();
        let cmds = m.activate_target(Target::SwitcherChangeShortcut);
        assert_eq!(cmds, vec![UiCommand::ReloadRealState]);
        assert!(m.settings_open, "in the same window");
        assert_eq!(m.tab, ControlCenterTab::Hotkeys);
        assert_eq!(m.recorder.action_id.as_deref(), Some("quick_switcher"));
    }

    #[test]
    fn language_items_open_the_language_list_and_a_pick_saves_it() {
        let mut m = UiModel::new_for_test();
        assert_eq!(
            m.activate_target(Target::NavLanguage),
            vec![UiCommand::OpenChoiceMenu(Target::NavLanguage)]
        );
        assert_eq!(
            m.activate_target(Target::SettingsLanguage),
            vec![UiCommand::OpenChoiceMenu(Target::SettingsLanguage)]
        );
        match m.set_language_setting(Some(strings::Lang::Ja)).as_slice() {
            [UiCommand::SaveConfig(cfg)] => assert_eq!(cfg.general.language, "ja"),
            other => panic!("expected SaveConfig, got {other:?}"),
        }
        m.busy_keys.clear();
        assert!(m.set_language_setting(None).is_empty(), "already automatic");
        m.config.general.language = "ja".to_string();
        match m.set_language_setting(None).as_slice() {
            [UiCommand::SaveConfig(cfg)] => assert_eq!(cfg.general.language, "auto"),
            other => panic!("expected SaveConfig, got {other:?}"),
        }

        // The quick item is a navigation item like the others, just above Exit.
        let m = UiModel::new_for_test();
        let rects = compute_control_center_layout(&m, 627.0, 640.0, 1.0);
        let find = |t: Target| rects.iter().find(|r| r.target == t).map(|r| r.rect);
        let lang = find(Target::NavLanguage).expect("language item");
        let exit = find(Target::NavExit).unwrap();
        let page = find(Target::NavItem(ControlCenterTab::Settings)).unwrap();
        assert_eq!(
            (lang.x, lang.width, lang.height),
            (page.x, page.width, page.height)
        );
        assert!(lang.y + lang.height < exit.y);
    }

    #[test]
    fn hand_edited_odd_values_show_as_something_sensible() {
        let mut m = UiModel::new_for_test();
        m.config.general.pill_opacity = 0;
        assert_eq!(m.pill_opacity(), PILL_OPACITY_MIN);
        m.config.general.pill_opacity = 250;
        assert_eq!(m.pill_opacity(), 100);
        m.config.stage.curtain_style = "rainbow".into();
        assert_eq!(
            m.current_choice(Target::DisplayChooseCurtainStyle),
            "midnight"
        );
        m.config.general.teams_stage_resolution = "999x1".into();
        assert_eq!(m.current_choice(Target::DisplayChooseTeamsRes), "native");
        m.config.general.language = "klingon".into();
        assert_eq!(m.current_choice(Target::SettingsLanguage), "auto");
        m.config.general.preferred_hdmi_device = r"\\.\DISPLAY9".into();
        // An unplugged display says so, with a readable name.
        let label = m.current_choice_label(Target::DisplayChooseMonitor);
        let nine = strings::DISPLAY_MONITOR_TEMPLATE.get().replace("{n}", "9");
        assert_eq!(
            label,
            strings::DISPLAY_MONITOR_MISSING_TEMPLATE
                .get()
                .replace("{name}", &nine)
        );
        assert_eq!(monitor_name("WeirdName"), "WeirdName");
    }

    #[test]
    fn bar_opacity_defaults_to_85_and_follows_the_slider() {
        let mut m = UiModel::new_for_test();
        assert_eq!(m.config.general.pill_opacity, 85);
        assert_eq!(m.pill_opacity(), 85);
        // Ends of a 200 px track (inset 10 px) and its middle.
        assert_eq!(slider_value_in(100.0, 200.0, 50.0), PILL_OPACITY_MIN);
        assert_eq!(slider_value_in(100.0, 200.0, 110.0), PILL_OPACITY_MIN);
        assert_eq!(slider_value_in(100.0, 200.0, 290.0), 100);
        assert_eq!(slider_value_in(100.0, 200.0, 400.0), 100);
        assert_eq!(slider_value_in(100.0, 200.0, 200.0), 65);

        let slider = LayoutRect {
            target: Target::DisplayPillOpacitySlider,
            rect: core_domain::RectF {
                x: 100.0,
                y: 0.0,
                width: 200.0,
                height: 32.0,
            },
            focusable: true,
        };
        let rects = [slider];
        // Drag: the bar previews the value, nothing is saved until release.
        assert!(m.handle(UiEvent::MouseDown(200.0, 16.0), &rects).is_empty());
        assert_eq!(m.pill_opacity(), 65);
        assert!(m.handle(UiEvent::MouseMove(260.0, 90.0), &rects).is_empty());
        let dragged = m.pill_opacity();
        assert!(dragged > 65, "follows the pointer even off the track");
        match m.handle(UiEvent::MouseUp(260.0, 90.0), &rects).as_slice() {
            [UiCommand::SaveConfig(cfg)] => assert_eq!(cfg.general.pill_opacity, dragged),
            other => panic!("expected SaveConfig, got {other:?}"),
        }
        assert_eq!(m.pill_opacity_drag, None);

        // Losing the mouse mid-drag goes back to the saved value.
        m.busy_keys.clear();
        m.handle(UiEvent::MouseDown(110.0, 16.0), &rects);
        assert_eq!(m.pill_opacity(), PILL_OPACITY_MIN);
        m.handle(UiEvent::CaptureChanged, &rects);
        assert_eq!(m.pill_opacity(), 85);

        // Arrow keys step by 5 when the slider has focus, within 30..=100.
        m.keyboard_focus = Some(Target::DisplayPillOpacitySlider);
        let key = |vk| UiEvent::KeyDown {
            vk,
            shift: false,
            ctrl: false,
            is_repeat: false,
        };
        match m.handle(key(VK_RIGHT), &rects).as_slice() {
            [UiCommand::SaveConfig(cfg)] => assert_eq!(cfg.general.pill_opacity, 90),
            other => panic!("expected SaveConfig, got {other:?}"),
        }
        m.busy_keys.clear(); // the save finished
        m.config.general.pill_opacity = 100;
        assert!(m.handle(key(VK_RIGHT), &rects).is_empty(), "already at 100");
        m.busy_keys.clear(); // the save finished
        m.config.general.pill_opacity = 32;
        match m.handle(key(VK_LEFT), &rects).as_slice() {
            [UiCommand::SaveConfig(cfg)] => assert_eq!(cfg.general.pill_opacity, 30),
            other => panic!("expected SaveConfig, got {other:?}"),
        }
    }

    #[test]
    fn blocked_section_is_expanded_by_default() {
        assert!(UiModel::new_for_test().show_blocked_in_switcher());
    }

    #[test]
    fn collapsing_the_blocked_section_is_remembered() {
        let mut m = UiModel::new_for_test();
        let cmds = m.activate_target(Target::SwitcherToggleBlocked);
        let saved = saved_config(&cmds);
        assert!(!saved.privacy.switcher_show_blocked);
        assert!(!m.show_blocked_in_switcher());
        assert!(!restarted_with(&m, saved).show_blocked_in_switcher());
    }

    #[test]
    fn selecting_unlocked_window_grants_before_projecting() {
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
        assert!(m.is_window_unlocked(WindowId(103)));
    }

    #[test]
    fn splitting_unlocked_window_grants_first() {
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
    fn unlock_is_remembered_for_the_app_after_restart() {
        let mut m = UiModel::new_for_test();
        let cmds = m.activate_target(Target::SwitcherUnlockBlocked(0));
        let saved = saved_config(&cmds);
        assert_eq!(
            saved.privacy.switcher_unlocked_apps,
            vec![UnlockedApp {
                process: "zalo.exe".to_string(),
                rule: "zalo.exe".to_string(),
            }]
        );
        let mut fresh = restarted_with(&m, saved);
        assert!(safe_ids(&fresh).contains(&103));
        let row = zalo_row(&fresh);
        let cmds = fresh.activate_target(Target::SwitcherSelectSafe(row));
        assert!(matches!(
            cmds[0],
            UiCommand::Stage(StageEvent::GrantTemporaryUnlock {
                hwnd: WindowId(103),
                rule_id: RuleId::Process(0),
            })
        ));
    }

    #[test]
    fn hiding_an_unlocked_app_hides_it_and_forgets_the_unlock() {
        let mut m = UiModel::new_for_test();
        unlock_zalo(&mut m);
        let row = zalo_row(&m);
        let cmds = m.activate_target(Target::SwitcherQuickHide(row));
        assert_eq!(
            cmds[0],
            UiCommand::Stage(StageEvent::HideWindow(WindowId(103)))
        );
        let saved = saved_config(&cmds);
        assert!(saved.privacy.switcher_unlocked_apps.is_empty());
        assert_eq!(saved.privacy.switcher_hidden_apps, vec!["zalo.exe"]);
        assert!(!m.is_window_unlocked(WindowId(103)));
        assert!(!safe_ids(&m).contains(&103));
        assert_eq!(m.filtered_blocked_windows().len(), 1);
    }

    #[test]
    fn hiding_a_safe_app_is_remembered_until_unlocked() {
        let mut m = UiModel::new_for_test();
        let entry = m.filtered_safe_windows()[0].clone();
        let id = entry.info.id;
        let app = entry.info.process_name.to_lowercase();
        let blocked_before = m.filtered_blocked_windows().len();

        let cmds = m.activate_target(Target::SwitcherQuickHide(0));
        assert_eq!(cmds[0], UiCommand::Stage(StageEvent::HideWindow(id)));
        let saved = saved_config(&cmds);
        assert_eq!(saved.privacy.switcher_hidden_apps, vec![app]);
        assert!(m.is_window_hidden(id));
        assert!(!safe_ids(&m).contains(&id.0));
        assert_eq!(m.filtered_blocked_windows().len(), blocked_before + 1);

        // After a restart the app is still hidden.
        let mut fresh = restarted_with(&m, saved);
        assert!(fresh.is_window_hidden(id));
        let idx = fresh
            .filtered_blocked_windows()
            .iter()
            .position(|e| e.info.id == id)
            .unwrap();

        // "Mở khóa tạm" brings it straight back; a safe app needs no rule unlock.
        let cmds = fresh.activate_target(Target::SwitcherUnlockBlocked(idx));
        let saved = saved_config(&cmds);
        assert!(saved.privacy.switcher_hidden_apps.is_empty());
        assert!(saved.privacy.switcher_unlocked_apps.is_empty());
        assert!(!fresh.is_window_hidden(id));
        assert!(safe_ids(&fresh).contains(&id.0));
    }

    #[test]
    fn hiding_an_app_takes_all_its_windows_off_the_stage() {
        let mut m = UiModel::new_for_test();
        let entry = m.filtered_safe_windows()[0].clone();
        let mut twin = entry.clone();
        twin.info.id = WindowId(999);
        twin.info.title = "Another window".to_string();
        let mut entries = m.windows.clone();
        entries.push(twin);
        m.set_windows(entries, |_| true);

        let cmds = m.activate_target(Target::SwitcherQuickHide(0));
        for id in [entry.info.id, WindowId(999)] {
            assert!(cmds.contains(&UiCommand::Stage(StageEvent::HideWindow(id))));
            assert!(m.is_window_hidden(id));
        }
    }

    #[test]
    fn live_unlocked_window_keeps_its_unlock_while_its_grant_allows_it() {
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
        assert!(m.is_window_unlocked(WindowId(103)));
        let row = zalo_row(&m);
        let cmds = m.activate_target(Target::SwitcherQuickHide(row));
        assert_eq!(
            cmds[0],
            UiCommand::Stage(StageEvent::HideWindow(WindowId(103)))
        );
        // Until the next refresh it still arrives as Allowed; it must stay in the blocked list.
        assert!(!safe_ids(&m).contains(&103));
        assert!(m
            .filtered_blocked_windows()
            .iter()
            .any(|e| e.info.id == WindowId(103)));
    }

    #[test]
    fn unlock_is_tied_to_the_rule_that_matched() {
        let mut m = UiModel::new_for_test();
        unlock_zalo(&mut m);
        let mut entries = m.windows.clone();
        let zalo = entries
            .iter_mut()
            .find(|e| e.info.id == WindowId(103))
            .unwrap();
        zalo.decision = PrivacyDecision::Blocked {
            rule_id: RuleId::TitleRegex(3),
            label: "OTP".to_string(),
        };
        m.set_windows(entries, |_| true);
        assert!(
            !safe_ids(&m).contains(&103),
            "a different rule must re-block"
        );
        assert_eq!(m.filtered_blocked_windows().len(), 1);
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
            blocked_ignoring_grants: false,
            is_active_primary: false,
            is_active_secondary: false,
        }
    }

    fn preview_model(entries: Vec<PickerWindowEntry>) -> UiModel {
        let mut m = UiModel::new_for_test();
        m.windows = entries;
        m
    }

    fn blocked_entry(id: u64, title: &str, process: &str) -> PickerWindowEntry {
        let mut e = safe_entry(id, title, process);
        e.decision = PrivacyDecision::Blocked {
            rule_id: RuleId::Process(0),
            label: process.to_string(),
        };
        e.blocked_ignoring_grants = true;
        e
    }

    #[test]
    fn a_window_allowed_only_by_a_temporary_unlock_is_not_previewed() {
        // "Mở khóa tạm" from the auto-shield: a stage grant makes the window `Allowed`, but
        // a rule still blocks it once every grant is ignored.
        let mut granted = safe_entry(1, "OTP 123456", "a.exe");
        granted.blocked_ignoring_grants = true;
        let mut m = preview_model(vec![granted, safe_entry(2, "B", "b.exe")]);
        assert!(!m.is_previewable(&m.windows[0].clone()));
        m.hover = Some(Target::SwitcherSelectSafe(0));
        assert_eq!(m.switcher_preview_entry(), None);
        // A normally allowed window is still previewed.
        assert!(m.is_previewable(&m.windows[1].clone()));
        m.hover = Some(Target::SwitcherSelectSafe(1));
        assert_eq!(
            m.switcher_preview_entry().map(|e| e.info.id),
            Some(WindowId(2))
        );
    }

    #[test]
    fn an_allowed_window_remembered_as_unlocked_is_not_previewed() {
        // Seen blocked by a rule its app is unlocked from, then projected under that
        // unlock's grant (arrives `Allowed`): the unlock cache still marks it unlocked.
        let mut m = preview_model(vec![]);
        m.config.privacy.switcher_unlocked_apps.push(UnlockedApp {
            process: "d.exe".to_string(),
            rule: "d.exe".to_string(),
        });
        m.set_windows(vec![blocked_entry(4, "D", "d.exe")], |_| true);
        let mut granted = safe_entry(4, "D", "d.exe");
        granted.blocked_ignoring_grants = false;
        m.set_windows(vec![granted, safe_entry(5, "E", "e.exe")], |_| true);
        assert!(m.is_window_unlocked(WindowId(4)));
        assert!(!m.is_previewable(&m.windows[0].clone()));
        assert!(m.is_previewable(&m.windows[1].clone()));
    }

    #[test]
    fn the_recorded_window_is_not_previewed_in_the_switcher_while_paused_for_privacy() {
        let mut m = preview_model(vec![
            safe_entry(1, "A", "a.exe"),
            safe_entry(2, "B", "b.exe"),
        ]);
        // The window list can lag behind the title poll that paused the recording.
        m.record_status = RecordUiStatus::AutoPausedPrivacy {
            hwnd: WindowId(1),
            title: "A".to_string(),
            elapsed_ms: 1,
            rule_label: "a.exe".to_string(),
        };
        m.hover = Some(Target::SwitcherSelectSafe(0));
        assert_eq!(m.switcher_preview_entry(), None);
        // Other rows are still previewed.
        m.hover = Some(Target::SwitcherSelectSafe(1));
        assert_eq!(
            m.switcher_preview_entry().map(|e| e.info.id),
            Some(WindowId(2))
        );
        // Recording (not paused) the same window: it may be previewed.
        m.record_status = RecordUiStatus::Recording {
            hwnd: WindowId(1),
            title: "A".to_string(),
            elapsed_ms: 1,
        };
        m.hover = Some(Target::SwitcherSelectSafe(0));
        assert_eq!(
            m.switcher_preview_entry().map(|e| e.info.id),
            Some(WindowId(1))
        );
    }

    #[test]
    fn hovered_safe_row_is_previewed_and_hover_beats_keyboard_focus() {
        let mut m = preview_model(vec![
            safe_entry(1, "A", "a.exe"),
            safe_entry(2, "B", "b.exe"),
        ]);
        m.hover = Some(Target::SwitcherTogglePin(1));
        m.keyboard_focus = Some(Target::SwitcherSplitSafe(0));
        assert_eq!(
            m.switcher_preview_entry().map(|e| e.info.id),
            Some(WindowId(2))
        );
        m.hover = Some(Target::SwitcherTabRecord);
        assert_eq!(
            m.switcher_preview_entry().map(|e| e.info.id),
            Some(WindowId(1))
        );
        m.hover = None;
        m.keyboard_focus = None;
        assert_eq!(m.switcher_preview_entry(), None);
    }

    #[test]
    fn locked_and_unlocked_windows_are_never_previewed() {
        let mut m = preview_model(vec![
            safe_entry(1, "A", "a.exe"),
            blocked_entry(3, "C", "c.exe"),
            blocked_entry(4, "D", "d.exe"),
        ]);
        m.config.privacy.switcher_unlocked_apps.push(UnlockedApp {
            process: "d.exe".to_string(),
            rule: "d.exe".to_string(),
        });
        let (c, d) = (m.windows[1].clone(), m.windows[2].clone());
        assert!(!m.is_previewable(&c));
        assert!(!m.is_previewable(&d));
        let d_row = m
            .filtered_safe_windows()
            .iter()
            .position(|e| e.info.id == WindowId(4))
            .expect("unlocked D is in the safe list");
        m.hover = Some(Target::SwitcherSelectSafe(d_row));
        m.keyboard_focus = Some(Target::SwitcherSelectSafe(0));
        assert_eq!(m.switcher_preview_entry(), None);
    }

    #[test]
    fn hidden_apps_and_open_overlays_are_not_previewed() {
        let mut m = preview_model(vec![safe_entry(1, "A", "a.exe")]);
        m.hover = Some(Target::SwitcherSelectSafe(0));
        assert!(m.switcher_preview_entry().is_some());
        m.record_confirm = Some(RecordConfirm::Stop);
        assert_eq!(m.switcher_preview_entry(), None);
        m.record_confirm = None;
        m.dialog = DialogState::CloseTeamsConfirm;
        assert_eq!(m.switcher_preview_entry(), None);
        m.dialog = DialogState::None;
        m.config
            .privacy
            .switcher_hidden_apps
            .push("a.exe".to_string());
        assert!(!m.is_previewable(&m.windows[0].clone()));
    }

    #[test]
    fn preview_follows_the_window_now_in_the_hovered_row_after_search_filters() {
        let mut m = preview_model(vec![
            safe_entry(1, "Chrome docs", "chrome.exe"),
            safe_entry(2, "Excel", "excel.exe"),
        ]);
        m.hover = Some(Target::SwitcherSelectSafe(0));
        assert_eq!(
            m.switcher_preview_entry().map(|e| e.info.id),
            Some(WindowId(1))
        );
        m.switcher_search.value = "excel".to_string();
        assert_eq!(
            m.switcher_preview_entry().map(|e| e.info.id),
            Some(WindowId(2))
        );
    }

    #[test]
    fn recording_preview_is_privacy_paused_without_a_window_while_auto_paused() {
        let mut m = UiModel::new_for_test();
        m.record_status = RecordUiStatus::Recording {
            hwnd: WindowId(7),
            title: "Deck".to_string(),
            elapsed_ms: 1,
        };
        assert_eq!(
            m.recording_preview(),
            Some(RecordingPreview::Live {
                hwnd: WindowId(7),
                title: "Deck".to_string()
            })
        );
        m.record_status = RecordUiStatus::AutoPausedPrivacy {
            hwnd: WindowId(7),
            title: "Deck".to_string(),
            elapsed_ms: 1,
            rule_label: "r".to_string(),
        };
        assert_eq!(
            m.recording_preview(),
            Some(RecordingPreview::PrivacyPaused {
                title: "Deck".to_string()
            })
        );
        for s in [
            RecordUiStatus::Idle,
            RecordUiStatus::Finalizing,
            RecordUiStatus::Saved {
                path: PathBuf::from("x.mp4"),
            },
        ] {
            m.record_status = s;
            assert_eq!(m.recording_preview(), None);
        }
    }

    #[test]
    fn record_tab_preview_hidden_while_confirm_card_or_dialog_is_open() {
        let mut m = UiModel::new_for_test();
        m.record_status = RecordUiStatus::Recording {
            hwnd: WindowId(7),
            title: "Deck".to_string(),
            elapsed_ms: 1,
        };
        m.switcher_mode = SwitcherMode::Record;
        assert!(m.record_tab_preview_visible());
        m.record_confirm = Some(RecordConfirm::Stop);
        assert!(!m.record_tab_preview_visible());
        m.record_confirm = None;
        m.dialog = DialogState::CloseTeamsConfirm;
        assert!(!m.record_tab_preview_visible());
        m.dialog = DialogState::None;
        m.switcher_mode = SwitcherMode::Present;
        assert!(!m.record_tab_preview_visible());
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

    fn key(m: &mut UiModel, vk: u16) -> Vec<UiCommand> {
        let rects = compute_switcher_layout(m, 1.0).2;
        m.handle(
            UiEvent::KeyDown {
                vk,
                shift: false,
                ctrl: false,
                is_repeat: false,
            },
            &rects,
        )
    }

    #[test]
    fn arrow_keys_walk_every_row_and_scroll_it_into_view() {
        let mut m = UiModel::new_for_test();
        m.set_windows(
            (1..=30u64)
                .map(|i| safe_entry(i, &format!("Win {i}"), "app.exe"))
                .collect(),
            |_| true,
        );
        m.switcher_search.focused = true;
        m.keyboard_focus = Some(Target::SwitcherSearchInput);
        for i in 0..30 {
            key(&mut m, VK_DOWN);
            assert_eq!(m.keyboard_focus, Some(Target::SwitcherSelectSafe(i)));
            let rects = compute_switcher_layout(&m, 1.0).2;
            let row = rects
                .iter()
                .find(|r| r.target == Target::SwitcherSelectSafe(i))
                .unwrap();
            assert!((row.rect.height - 44.0).abs() <= 1.0, "row {i} is whole");
        }
        key(&mut m, VK_DOWN);
        assert_eq!(m.keyboard_focus, Some(Target::SwitcherSelectSafe(29)));
        assert_eq!(select_primary_id(&key(&mut m, VK_RETURN)), Some(30));

        m.keyboard_focus = Some(Target::SwitcherSelectSafe(0));
        key(&mut m, VK_UP);
        assert_eq!(m.keyboard_focus, Some(Target::SwitcherSearchInput));
        assert!(m.switcher_search.focused, "typing goes on");
    }

    #[test]
    fn typing_a_search_goes_back_to_the_first_result() {
        let mut m = UiModel::new_for_test();
        m.set_windows(
            (1..=30u64)
                .map(|i| safe_entry(i, &format!("Win {i}"), "app.exe"))
                .collect(),
            |_| true,
        );
        m.switcher_search.focused = true;
        let rects = compute_switcher_layout(&m, 1.0).2;
        m.handle(UiEvent::SwitcherScroll(300.0), &rects);
        assert_eq!(m.switcher_scroll, 300.0);
        m.handle(UiEvent::Char('w'), &rects);
        assert_eq!(m.switcher_scroll, 0.0);
        m.handle(UiEvent::SwitcherScroll(-50.0), &rects);
        assert_eq!(m.switcher_scroll, 0.0);
    }

    #[test]
    fn the_window_buttons_fold_the_window_into_the_bar_or_hide_it() {
        let mut m = UiModel::new_for_test();
        m.switcher_open = true;
        assert_eq!(
            m.activate_target(Target::PillCollapse),
            vec![UiCommand::CloseSwitcher]
        );
        assert_eq!(
            m.activate_target(Target::Close),
            vec![UiCommand::CloseSwitcher, UiCommand::CloseWindow]
        );
        // Freeze and Cover leave it open.
        assert!(!m
            .activate_target(Target::PillCurtain)
            .contains(&UiCommand::CloseSwitcher));
        // On the bar, the same button minimizes.
        m.switcher_open = false;
        assert_eq!(
            m.activate_target(Target::PillCollapse),
            vec![UiCommand::MinimizeWindow]
        );
    }

    #[test]
    fn the_three_tabs_switch_in_place_and_esc_folds_from_each() {
        let esc = UiEvent::KeyDown {
            vk: VK_ESCAPE,
            shift: false,
            ctrl: false,
            is_repeat: false,
        };
        let mut m = UiModel::new_for_test();
        m.switcher_open = true;
        m.switcher_search.focused = true;
        assert_eq!(
            m.activate_target(Target::SwitcherTabSettings),
            vec![UiCommand::ReloadRealState]
        );
        assert!(m.settings_open && !m.switcher_search.focused);
        // A shortcut being recorded takes Esc first, then Esc folds the window.
        m.tab = ControlCenterTab::Hotkeys;
        m.activate_target(Target::HotkeyRow(0));
        assert!(m.recorder.action_id.is_some());
        let rects = compute_switcher_layout(&m, 1.0).2;
        assert!(m.handle(esc.clone(), &rects).is_empty());
        assert_eq!(m.handle(esc, &rects), vec![UiCommand::CloseSwitcher]);
        assert!(!m.settings_open, "it opens on a list tab next time");

        // Leaving Settings drops whatever was waiting for a key there.
        m.activate_target(Target::SwitcherTabSettings);
        m.activate_target(Target::HotkeyRow(0));
        assert!(m.activate_target(Target::SwitcherTabRecord).is_empty());
        assert!(!m.settings_open);
        assert_eq!(m.switcher_mode, SwitcherMode::Record);
        assert_eq!(m.recorder.action_id, None);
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
        assert_eq!(m.visible_pinned_count(), 11);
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

    #[test]
    fn switcher_record_tab_toggles_and_starts_or_stops_recording() {
        let mut m = UiModel::new_for_test();
        assert_eq!(m.switcher_mode, SwitcherMode::Present);
        assert_eq!(m.record_status, RecordUiStatus::Idle);

        // Switching to Record tab and back keeps switcher open (no CloseSwitcher).
        assert!(m.activate_target(Target::SwitcherTabRecord).is_empty());
        assert_eq!(m.switcher_mode, SwitcherMode::Record);
        // Choosing the tab you are already on changes nothing.
        assert!(m.activate_target(Target::SwitcherTabRecord).is_empty());
        assert_eq!(m.switcher_mode, SwitcherMode::Record);
        assert!(m.activate_target(Target::SwitcherTabPresent).is_empty());
        assert_eq!(m.switcher_mode, SwitcherMode::Present);

        // A keyboard user who activates a tab keeps focus on that tab.
        m.keyboard_focus = Some(Target::SwitcherTabPresent);
        assert!(m.activate_target(Target::SwitcherTabRecord).is_empty());
        assert_eq!(m.keyboard_focus, Some(Target::SwitcherTabRecord));
        // A mouse click (no tab focused) leaves no focus ring behind.
        m.keyboard_focus = None;
        assert!(m.activate_target(Target::SwitcherTabPresent).is_empty());
        assert_eq!(m.keyboard_focus, None);

        assert!(m.activate_target(Target::SwitcherTabRecord).is_empty());

        // Mic toggle works when Idle and persists immediately.
        assert!(!m.config.recording.capture_mic);
        let mic_cmds = m.activate_target(Target::SwitcherToggleMic);
        assert!(m.config.recording.capture_mic);
        assert_eq!(mic_cmds, vec![UiCommand::SaveConfig(m.config.clone())]);
        m.busy_keys.clear();

        // Mic toggle keeps working while recording (see `mic_toggles_any_time_except_while_saving`).
        m.record_status = RecordUiStatus::Recording {
            hwnd: WindowId(101),
            title: "Bao_cao_Q4.xlsx - Excel".to_string(),
            elapsed_ms: 5_000,
        };
        assert_eq!(m.activate_target(Target::SwitcherToggleMic).len(), 1);
        assert!(!m.config.recording.capture_mic);
        m.busy_keys.clear();

        // A click on the row itself does nothing in the Record tab, even on the row being recorded.
        assert!(m.activate_target(Target::SwitcherSelectSafe(0)).is_empty());
        assert!(m.activate_target(Target::SwitcherSelectSafe(1)).is_empty());
        // Only the row's button or the header Stop asks to stop; the switcher stays open.
        assert!(m.activate_target(Target::SwitcherRecordSafe(0)).is_empty());
        assert_eq!(m.record_confirm, Some(RecordConfirm::Stop));
        assert_eq!(
            m.activate_target(Target::RecordConfirmYes),
            vec![UiCommand::StopRecording]
        );
        assert!(m
            .activate_target(Target::SwitcherHeaderStopRecord)
            .is_empty());
        assert_eq!(m.record_confirm, Some(RecordConfirm::Stop));
        m.activate_target(Target::RecordConfirmNo);

        // Another window while recording with chain off asks first (no chain here).
        assert!(m.activate_target(Target::SwitcherRecordSafe(1)).is_empty());
        assert!(matches!(
            m.record_confirm,
            Some(RecordConfirm::Replace {
                hwnd: WindowId(102),
                ..
            })
        ));
        m.activate_target(Target::RecordConfirmNo);

        // Selecting a window while Idle starts recording it and leaves the switcher open.
        m.record_status = RecordUiStatus::Idle;
        let cmds_b = m.activate_target(Target::SwitcherRecordSafe(1));
        assert_eq!(
            cmds_b,
            vec![UiCommand::StartRecording {
                hwnd: WindowId(102),
                process_name: "chrome.exe".to_string(),
                title: "Google Slides: Kế hoạch Q1".to_string(),
            }]
        );

        m.record_status = RecordUiStatus::Idle;
        let cmds_a = m.activate_target(Target::SwitcherRecordSafe(0));
        assert_eq!(
            cmds_a,
            vec![UiCommand::StartRecording {
                hwnd: WindowId(101),
                process_name: "excel.exe".to_string(),
                title: "Bao_cao_Q4.xlsx - Excel".to_string(),
            }]
        );
        assert_eq!(m.stage_state, StageState::Standby);

        // Digit 1..=9 and Enter (even with Shift held) start recording in Record mode and never split Stage.
        let (_, _, sw_rects) = compute_switcher_layout(&m, 1.0);
        m.switcher_search.focused = false;
        let digit_cmds = m.handle(
            UiEvent::KeyDown {
                vk: 0x31,
                shift: true,
                ctrl: false,
                is_repeat: false,
            },
            &sw_rects,
        );
        assert_eq!(digit_cmds, cmds_a);

        m.switcher_search.focused = true;
        let enter_cmds = m.handle(
            UiEvent::KeyDown {
                vk: VK_RETURN,
                shift: true,
                ctrl: false,
                is_repeat: false,
            },
            &sw_rects,
        );
        assert_eq!(enter_cmds, cmds_a);
        assert!(m.activate_target(Target::SwitcherSplitSafe(0)).is_empty());
        assert_eq!(m.stage_state, StageState::Standby);
    }

    #[test]
    fn record_tab_keys_press_the_record_button() {
        let mut m = UiModel::new_for_test();
        m.busy_keys.clear();
        m.switcher_mode = SwitcherMode::Record;
        let (_, _, rects) = compute_switcher_layout(&m, 1.0);
        let key = |vk| UiEvent::KeyDown {
            vk,
            shift: false,
            ctrl: false,
            is_repeat: false,
        };
        m.switcher_search.focused = true;
        let enter = m.handle(key(VK_RETURN), &rects);
        assert!(matches!(
            enter.as_slice(),
            [UiCommand::StartRecording {
                hwnd: WindowId(101),
                ..
            }]
        ));
        m.busy_keys.clear();
        m.switcher_search.focused = false;
        let digit = m.handle(key(0x32), &rects);
        assert!(matches!(
            digit.as_slice(),
            [UiCommand::StartRecording {
                hwnd: WindowId(102),
                ..
            }]
        ));

        let mut p = UiModel::new_for_test();
        p.busy_keys.clear();
        p.switcher_mode = SwitcherMode::Present;
        let (_, _, rects) = compute_switcher_layout(&p, 1.0);
        p.switcher_search.focused = true;
        let enter = p.handle(key(VK_RETURN), &rects);
        assert!(enter
            .iter()
            .any(|c| matches!(c, UiCommand::Stage(StageEvent::SelectPrimary { .. }))));
        p.busy_keys.clear();
        p.switcher_search.focused = false;
        let digit = p.handle(key(0x32), &rects);
        assert!(digit
            .iter()
            .any(|c| matches!(c, UiCommand::Stage(StageEvent::SelectPrimary { .. }))));
    }

    #[test]
    fn record_mode_unlocked_blocked_app_emits_grant_record_unlock_before_start() {
        // 1. Unlocked app in the safe list emits GrantRecordUnlock before StartRecording.
        let mut m = UiModel::new_for_test();
        unlock_zalo(&mut m);
        m.busy_keys.clear();
        m.switcher_mode = SwitcherMode::Record;
        let row = zalo_row(&m);
        let cmds = m.activate_target(Target::SwitcherRecordSafe(row));
        assert_eq!(
            cmds,
            vec![
                UiCommand::GrantRecordUnlock {
                    hwnd: WindowId(103),
                    rule_id: RuleId::Process(0),
                },
                UiCommand::StartRecording {
                    hwnd: WindowId(103),
                    process_name: "zalo.exe".to_string(),
                    title: "Nhóm Dự án - Zalo".to_string(),
                },
            ]
        );
        assert!(!cmds.iter().any(|c| matches!(c, UiCommand::Stage(_))));

        // 2. Clicking SwitcherUnlockBlocked in Record mode unlocks and starts recording without Stage.
        let mut m2 = UiModel::new_for_test();
        m2.switcher_mode = SwitcherMode::Record;
        let unlock_cmds = m2.activate_target(Target::SwitcherUnlockBlocked(0));
        let grant_pos = unlock_cmds
            .iter()
            .position(|c| {
                matches!(
                    c,
                    UiCommand::GrantRecordUnlock {
                        hwnd: WindowId(103),
                        rule_id: RuleId::Process(0)
                    }
                )
            })
            .expect("GrantRecordUnlock present");
        let start_pos = unlock_cmds
            .iter()
            .position(|c| {
                matches!(
                    c,
                    UiCommand::StartRecording {
                        hwnd: WindowId(103),
                        ..
                    }
                )
            })
            .expect("StartRecording present");
        assert!(grant_pos < start_pos);
        assert!(!unlock_cmds.contains(&UiCommand::CloseSwitcher));
        assert!(!unlock_cmds.iter().any(|c| matches!(c, UiCommand::Stage(_))));

        // 3. Confirming DialogState::UnlockConfirm with for_recording=true never touches Stage.
        let mut m3 = UiModel::new_for_test();
        m3.dialog = DialogState::UnlockConfirm {
            hwnd: WindowId(103),
            rule_id: RuleId::Process(0),
            app_name: "zalo.exe".to_string(),
            rule_label: "zalo.exe".to_string(),
            resume_shield: false,
            for_recording: true,
        };
        let dlg_cmds = m3.activate_target(Target::DialogPrimary);
        assert_eq!(
            dlg_cmds,
            vec![
                UiCommand::GrantRecordUnlock {
                    hwnd: WindowId(103),
                    rule_id: RuleId::Process(0),
                },
                UiCommand::StartRecording {
                    hwnd: WindowId(103),
                    process_name: "zalo.exe".to_string(),
                    title: "Nhóm Dự án - Zalo".to_string(),
                },
            ]
        );
        assert!(matches!(m3.dialog, DialogState::None));
    }

    #[test]
    fn record_mode_change_shortcut_targets_toggle_record() {
        assert_eq!(HOTKEY_ACTION_IDS.len(), 8);
        assert_eq!(HOTKEY_ACTION_IDS[7], "toggle_record");

        let mut m = UiModel::new_for_test();
        m.switcher_mode = SwitcherMode::Record;
        m.activate_target(Target::SwitcherChangeShortcut);
        assert!(m.settings_open);
        assert_eq!(m.tab, ControlCenterTab::Hotkeys);
        assert_eq!(m.recorder.action_id.as_deref(), Some("toggle_record"));
    }

    #[test]
    fn pill_record_targets_emit_expected_commands_and_tooltips() {
        let mut m = UiModel::new_for_test();
        assert!(!RecordUiStatus::Idle.is_active());
        assert_eq!(RecordUiStatus::Idle.active_hwnd(), None);
        assert_eq!(RecordUiStatus::Idle.elapsed_ms(), None);
        let saved_status = RecordUiStatus::Saved {
            path: PathBuf::from("demo.mp4"),
        };
        assert!(!saved_status.is_active());
        assert_eq!(saved_status.active_hwnd(), None);
        assert_eq!(saved_status.elapsed_ms(), None);

        assert_eq!(m.switcher_mode, SwitcherMode::Present);
        assert_eq!(
            m.activate_target(Target::PillRecordChip),
            vec![UiCommand::OpenRecordSwitcher]
        );
        assert_eq!(m.switcher_mode, SwitcherMode::Record);
        assert_eq!(
            m.activate_target(Target::PillStatusDot),
            vec![UiCommand::OpenSwitcher]
        );
        assert_eq!(m.switcher_mode, SwitcherMode::Present);
        assert_eq!(
            m.activate_target(Target::PillRecordChip),
            vec![UiCommand::OpenRecordSwitcher]
        );
        m.record_status = RecordUiStatus::Recording {
            hwnd: WindowId(101),
            title: "Excel".to_string(),
            elapsed_ms: 1_000,
        };
        // Stopping from the bar asks first, in the Record tab of the switcher.
        assert_eq!(
            m.activate_target(Target::PillRecordStop),
            vec![UiCommand::OpenRecordSwitcher]
        );
        assert_eq!(m.switcher_mode, SwitcherMode::Record);
        assert_eq!(m.record_confirm, Some(RecordConfirm::Stop));
        m.record_confirm = None;
        m.record_status = RecordUiStatus::Idle;
        assert_eq!(
            m.activate_target(Target::SettingsChangeRecordDir),
            vec![UiCommand::PickRecordOutputDir]
        );
        assert_eq!(
            m.activate_target(Target::SettingsOpenRecordDir),
            vec![UiCommand::OpenRecordOutputDir]
        );

        m.record_status = RecordUiStatus::Recording {
            hwnd: WindowId(101),
            title: "Excel".to_string(),
            elapsed_ms: 12_000,
        };
        assert!(m.record_status.is_active());
        assert_eq!(m.record_status.active_hwnd(), Some(WindowId(101)));
        assert_eq!(m.record_status.elapsed_ms(), Some(12_000));
        m.hover = Some(Target::PillRecordChip);
        let tip_rec = m.pill_tooltip().expect("recording chip tooltip");
        assert!(!tip_rec.is_empty() && !tip_rec.contains('!'));

        m.record_status = RecordUiStatus::AutoPausedPrivacy {
            hwnd: WindowId(101),
            title: "Gmail".to_string(),
            elapsed_ms: 12_000,
            rule_label: "Gmail".to_string(),
        };
        assert!(m.record_status.is_active());
        assert_eq!(m.record_status.active_hwnd(), Some(WindowId(101)));
        assert_eq!(m.record_status.elapsed_ms(), Some(12_000));
        let tip_paused = m.pill_tooltip().expect("paused chip tooltip");
        assert!(!tip_paused.is_empty() && !tip_paused.contains('!'));
        assert_ne!(tip_paused, tip_rec);

        m.record_status = RecordUiStatus::Finalizing;
        assert!(m.record_status.is_active());
        assert_eq!(m.record_status.active_hwnd(), None);
        assert_eq!(m.record_status.elapsed_ms(), None);
        assert!(m.activate_target(Target::PillRecordStop).is_empty());
        let tip_fin = m.pill_tooltip().expect("finalizing chip tooltip");
        assert!(!tip_fin.is_empty() && !tip_fin.contains('!'));

        m.hover = Some(Target::PillRecordStop);
        let tip_stop = m.pill_tooltip().expect("stop button tooltip");
        assert!(tip_stop.contains(&m.config.hotkeys.toggle_record));
        assert!(!tip_stop.contains('!'));
    }

    #[test]
    fn record_controls_are_not_swallowed_while_a_save_is_pending() {
        let mut m = UiModel::new_for_test();
        m.set_windows(vec![safe_entry(101, "Excel", "excel.exe")], |_| true);
        m.switcher_mode = SwitcherMode::Record;
        m.record_status = RecordUiStatus::Recording {
            hwnd: WindowId(101),
            title: "Excel".to_string(),
            elapsed_ms: 5_000,
        };
        let click = |m: &mut UiModel, target: Target| {
            // A save (e.g. from a mic toggle a moment ago) is still in flight.
            m.busy_keys.insert("save_config".to_string());
            let rects = [LayoutRect {
                target,
                rect: core_domain::RectF {
                    x: 0.0,
                    y: 0.0,
                    width: 40.0,
                    height: 40.0,
                },
                focusable: true,
            }];
            assert!(m.handle(UiEvent::MouseDown(10.0, 10.0), &rects).is_empty());
            m.handle(UiEvent::MouseUp(10.0, 10.0), &rects)
        };

        assert_eq!(
            click(&mut m, Target::PillRecordStop),
            vec![UiCommand::OpenRecordSwitcher]
        );
        assert_eq!(m.record_confirm, Some(RecordConfirm::Stop));
        assert_eq!(
            click(&mut m, Target::RecordConfirmYes),
            vec![UiCommand::StopRecording]
        );
        assert_eq!(m.record_confirm, None);
        let before = m.config.recording.capture_mic;
        assert_eq!(
            click(&mut m, Target::PillRecordMic),
            vec![UiCommand::SaveConfig(m.config.clone())]
        );
        assert_eq!(m.config.recording.capture_mic, !before);
        assert_eq!(
            click(&mut m, Target::SwitcherToggleMic),
            vec![UiCommand::SaveConfig(m.config.clone())]
        );
        assert_eq!(m.config.recording.capture_mic, before);
        assert!(click(&mut m, Target::SwitcherRecordSafe(0)).is_empty());
        assert_eq!(m.record_confirm, Some(RecordConfirm::Stop));
        assert!(click(&mut m, Target::RecordConfirmNo).is_empty());
        assert_eq!(m.record_confirm, None);
        assert!(click(&mut m, Target::SwitcherHeaderStopRecord).is_empty());
        assert_eq!(m.record_confirm, Some(RecordConfirm::Stop));
        assert!(click(&mut m, Target::RecordConfirmNo).is_empty());
        assert_eq!(
            click(&mut m, Target::SwitcherToggleChain),
            vec![UiCommand::SaveConfig(m.config.clone())]
        );

        // Other clicks still wait for the save.
        assert!(click(&mut m, Target::PillSettings).is_empty());
    }

    #[test]
    fn mic_toggles_any_time_except_while_saving() {
        let mut m = UiModel::new_for_test();
        m.switcher_mode = SwitcherMode::Record;

        // Flips `capture_mic` once and saves the config right away.
        let expect_flip = |m: &mut UiModel, target: Target, ctx: &str| {
            let before = m.config.recording.capture_mic;
            let cmds = m.activate_target(target);
            assert_eq!(m.config.recording.capture_mic, !before, "{ctx}: {target:?}");
            assert_eq!(
                cmds,
                vec![UiCommand::SaveConfig(m.config.clone())],
                "{ctx}: {target:?}"
            );
            m.busy_keys.clear();
        };

        // Idle: the switcher toggle works.
        assert!(!m.config.recording.capture_mic);
        expect_flip(&mut m, Target::SwitcherToggleMic, "idle");
        assert!(m.config.recording.capture_mic);

        // Recording and auto-paused: both the switcher toggle and the bar button work.
        for status in [
            RecordUiStatus::Recording {
                hwnd: WindowId(101),
                title: "Excel".to_string(),
                elapsed_ms: 12_000,
            },
            RecordUiStatus::AutoPausedPrivacy {
                hwnd: WindowId(101),
                title: "Zalo".to_string(),
                elapsed_ms: 12_000,
                rule_label: "zalo.exe".to_string(),
            },
        ] {
            m.record_status = status.clone();
            let ctx = format!("{status:?}");
            expect_flip(&mut m, Target::SwitcherToggleMic, &ctx);
            expect_flip(&mut m, Target::PillRecordMic, &ctx);
            expect_flip(&mut m, Target::PillRecordMic, &ctx);
        }

        // Saving the file: neither does anything.
        m.record_status = RecordUiStatus::Finalizing;
        let before = m.config.recording.capture_mic;
        assert!(m.activate_target(Target::SwitcherToggleMic).is_empty());
        assert!(m.activate_target(Target::PillRecordMic).is_empty());
        assert!(m.toggle_record_mic().is_empty());
        assert_eq!(m.config.recording.capture_mic, before);

        // The bar button's tooltip names what a click does.
        m.record_status = RecordUiStatus::Recording {
            hwnd: WindowId(101),
            title: "Excel".to_string(),
            elapsed_ms: 12_000,
        };
        m.hover = Some(Target::PillRecordMic);
        m.config.recording.capture_mic = true;
        assert_eq!(
            m.pill_tooltip().as_deref(),
            Some(strings::TIP_MIC_TURN_OFF.get())
        );
        m.config.recording.capture_mic = false;
        assert_eq!(
            m.pill_tooltip().as_deref(),
            Some(strings::TIP_MIC_TURN_ON.get())
        );
    }

    // ---- Record tab round 3: stay open, confirm card, chain mode, saved path ----

    fn record_two_rows() -> UiModel {
        let mut m = UiModel::new_for_test();
        m.set_windows(
            vec![
                safe_entry(101, "Excel", "excel.exe"),
                safe_entry(102, "Slides", "chrome.exe"),
            ],
            |_| true,
        );
        m.busy_keys.clear();
        m.switcher_mode = SwitcherMode::Record;
        m
    }

    fn recording(hwnd: u64) -> RecordUiStatus {
        RecordUiStatus::Recording {
            hwnd: WindowId(hwnd),
            title: "Excel".to_string(),
            elapsed_ms: 5_000,
        }
    }

    fn key_event(vk: u16) -> UiEvent {
        UiEvent::KeyDown {
            vk,
            shift: false,
            ctrl: false,
            is_repeat: false,
        }
    }

    #[test]
    fn record_tab_record_and_stop_keep_the_switcher_open() {
        let mut m = record_two_rows();
        let cmds = m.activate_target(Target::SwitcherRecordSafe(0));
        assert!(matches!(
            cmds.as_slice(),
            [UiCommand::StartRecording { .. }]
        ));
        assert!(!cmds.contains(&UiCommand::CloseSwitcher));
        m.record_status = recording(101);
        for t in [
            Target::SwitcherRecordSafe(0),
            Target::SwitcherHeaderStopRecord,
        ] {
            assert!(!m.activate_target(t).contains(&UiCommand::CloseSwitcher));
            assert_eq!(m.record_confirm, Some(RecordConfirm::Stop));
            let cmds = m.activate_target(Target::RecordConfirmYes);
            assert_eq!(cmds, vec![UiCommand::StopRecording]);
        }
    }

    #[test]
    fn stop_asks_first_then_stops_on_yes() {
        let mut m = record_two_rows();
        m.record_status = recording(101);
        assert!(m.activate_target(Target::SwitcherRecordSafe(0)).is_empty());
        assert_eq!(m.record_confirm, Some(RecordConfirm::Stop));
        assert_eq!(
            m.activate_target(Target::RecordConfirmYes),
            vec![UiCommand::StopRecording]
        );
        assert_eq!(m.record_confirm, None);
        assert!(m
            .activate_target(Target::SwitcherHeaderStopRecord)
            .is_empty());
        assert_eq!(m.record_confirm, Some(RecordConfirm::Stop));
    }

    #[test]
    fn cancel_keeps_recording() {
        let mut m = record_two_rows();
        m.record_status = recording(101);
        m.activate_target(Target::SwitcherRecordSafe(0));
        assert!(m.activate_target(Target::RecordConfirmNo).is_empty());
        assert_eq!(m.record_confirm, None);

        // Esc closes only the card; a second Esc closes the switcher as before.
        let (_, _, rects) = compute_switcher_layout(&m, 1.0);
        m.activate_target(Target::SwitcherRecordSafe(0));
        assert!(m.handle(key_event(VK_ESCAPE), &rects).is_empty());
        assert_eq!(m.record_confirm, None);
        assert_eq!(
            m.handle(key_event(VK_ESCAPE), &rects),
            vec![UiCommand::CloseSwitcher]
        );
    }

    #[test]
    fn click_outside_the_card_cancels_it() {
        let mut m = record_two_rows();
        m.record_status = recording(101);
        m.activate_target(Target::SwitcherRecordSafe(0));
        let rects = [LayoutRect {
            target: Target::SwitcherRecordSafe(1),
            rect: core_domain::RectF {
                x: 0.0,
                y: 0.0,
                width: 40.0,
                height: 40.0,
            },
            focusable: true,
        }];
        m.handle(UiEvent::MouseDown(10.0, 10.0), &rects);
        assert!(m.handle(UiEvent::MouseUp(10.0, 10.0), &rects).is_empty());
        assert_eq!(m.record_confirm, None);
    }

    #[test]
    fn click_on_the_card_body_keeps_it_and_outside_cancels() {
        let mut m = record_two_rows();
        m.record_status = recording(101);
        m.activate_target(Target::SwitcherRecordSafe(0));
        let (w, h, rects) = compute_switcher_layout(&m, 1.0);
        let card = crate::layout::record_confirm_card_rect(w, h);
        // The card's text area: inside the card, above its buttons.
        let (bx, by) = (card.x + 30.0, card.y + 20.0);
        assert_eq!(
            crate::layout::hit_test(&rects, bx, by),
            Some(Target::RecordConfirmCard)
        );
        assert!(m.handle(UiEvent::MouseDown(bx, by), &rects).is_empty());
        assert!(m.handle(UiEvent::MouseUp(bx, by), &rects).is_empty());
        assert_eq!(m.record_confirm, Some(RecordConfirm::Stop));
        // Pressed on the body, released outside (or the other way round): still open.
        m.handle(UiEvent::MouseDown(bx, by), &rects);
        m.handle(UiEvent::MouseUp(4.0, 4.0), &rects);
        assert_eq!(m.record_confirm, Some(RecordConfirm::Stop));
        m.handle(UiEvent::MouseDown(4.0, 4.0), &rects);
        m.handle(UiEvent::MouseUp(bx, by), &rects);
        assert_eq!(m.record_confirm, Some(RecordConfirm::Stop));
        // The body does nothing when activated directly either.
        assert!(m.activate_target(Target::RecordConfirmCard).is_empty());
        assert_eq!(m.record_confirm, Some(RecordConfirm::Stop));
        // A click on the dimmed area outside the card (here: a row behind it) cancels.
        let row = rects
            .iter()
            .find(|r| r.target == Target::SwitcherSelectSafe(1))
            .unwrap()
            .rect;
        let (ox, oy) = (row.x + 4.0, row.y + 4.0);
        assert!(ox < card.x || oy > card.y + card.height || oy < card.y);
        m.handle(UiEvent::MouseDown(ox, oy), &rects);
        assert!(m.handle(UiEvent::MouseUp(ox, oy), &rects).is_empty());
        assert_eq!(m.record_confirm, None);
    }

    #[test]
    fn enter_confirms_the_card() {
        let mut m = record_two_rows();
        m.record_status = recording(101);
        let (_, _, rects) = compute_switcher_layout(&m, 1.0);
        m.activate_target(Target::SwitcherRecordSafe(0));
        assert_eq!(
            m.handle(key_event(VK_RETURN), &rects),
            vec![UiCommand::StopRecording]
        );
        assert_eq!(m.record_confirm, None);
    }

    #[test]
    fn card_is_modal() {
        let mut m = record_two_rows();
        m.record_status = recording(101);
        m.activate_target(Target::SwitcherRecordSafe(0));
        for t in [
            Target::SwitcherRecordSafe(1),
            Target::SwitcherTabPresent,
            Target::SwitcherToggleMic,
            Target::SwitcherToggleChain,
            Target::SwitcherHeaderStopRecord,
            Target::SwitcherHeaderPauseRecord,
            Target::PillRecordPause,
        ] {
            assert!(m.activate_target(t).is_empty());
            assert_eq!(m.record_confirm, Some(RecordConfirm::Stop));
        }
        assert_eq!(m.switcher_mode, SwitcherMode::Record);
    }

    #[test]
    fn bar_stop_opens_the_switcher_with_the_card() {
        let mut m = record_two_rows();
        m.switcher_mode = SwitcherMode::Present;
        m.record_status = recording(101);
        let cmds = m.activate_target(Target::PillRecordStop);
        assert_eq!(m.switcher_mode, SwitcherMode::Record);
        assert!(cmds.contains(&UiCommand::OpenRecordSwitcher));
        assert!(!cmds.contains(&UiCommand::StopRecording));
        assert_eq!(m.record_confirm, Some(RecordConfirm::Stop));
    }

    #[test]
    fn stale_card_is_dropped_when_recording_ends() {
        let mut m = record_two_rows();
        m.record_status = recording(101);
        let (_, _, rects) = compute_switcher_layout(&m, 1.0);
        m.activate_target(Target::SwitcherRecordSafe(0));
        assert!(!m.drop_stale_record_confirm());
        assert!(m.record_confirm.is_some());
        m.record_status = RecordUiStatus::Finalizing;
        assert!(m.drop_stale_record_confirm());
        assert_eq!(m.record_confirm, None);
        assert!(!m.drop_stale_record_confirm());
        assert!(m.handle(key_event(VK_RETURN), &rects).is_empty());
    }

    #[test]
    fn closing_the_switcher_clears_the_card() {
        let mut m = record_two_rows();
        m.record_status = recording(101);
        m.activate_target(Target::SwitcherRecordSafe(0));
        let mut cmds = Vec::new();
        m.close_switcher(&mut cmds);
        assert_eq!(m.record_confirm, None);
    }

    #[test]
    fn chain_on_join_switches_without_confirm() {
        let mut m = record_two_rows();
        m.config.recording.chain_mode = true;
        m.record_status = recording(101);
        let cmds = m.activate_target(Target::SwitcherRecordSafe(1));
        assert_eq!(
            cmds,
            vec![UiCommand::SwitchRecordTarget {
                hwnd: WindowId(102),
                process_name: "chrome.exe".to_string(),
                title: "Slides".to_string(),
            }]
        );
        assert_eq!(m.record_confirm, None);
    }

    #[test]
    fn join_grants_the_unlocked_window_before_switching() {
        let mut m = UiModel::new_for_test();
        unlock_zalo(&mut m);
        m.busy_keys.clear();
        m.switcher_mode = SwitcherMode::Record;
        m.config.recording.chain_mode = true;
        let row = zalo_row(&m);
        let other = m
            .filtered_safe_windows()
            .iter()
            .position(|e| e.info.id != WindowId(103))
            .expect("another safe row");
        let other_id = m.filtered_safe_windows()[other].info.id;
        m.record_status = recording(other_id.0);
        let cmds = m.activate_target(Target::SwitcherRecordSafe(row));
        assert!(matches!(
            cmds.as_slice(),
            [
                UiCommand::GrantRecordUnlock {
                    hwnd: WindowId(103),
                    ..
                },
                UiCommand::SwitchRecordTarget {
                    hwnd: WindowId(103),
                    ..
                }
            ]
        ));
    }

    #[test]
    fn chain_off_record_on_other_row_asks_then_replaces() {
        let mut m = record_two_rows();
        m.record_status = recording(101);
        assert!(m.activate_target(Target::SwitcherRecordSafe(1)).is_empty());
        assert!(matches!(
            m.record_confirm,
            Some(RecordConfirm::Replace {
                hwnd: WindowId(102),
                ..
            })
        ));
        assert_eq!(
            m.activate_target(Target::RecordConfirmYes),
            vec![UiCommand::StartRecording {
                hwnd: WindowId(102),
                process_name: "chrome.exe".to_string(),
                title: "Slides".to_string(),
            }]
        );
        assert_eq!(m.record_confirm, None);
    }

    #[test]
    fn enter_and_digits_follow_the_row_button_rules() {
        let mut m = record_two_rows();
        m.config.recording.chain_mode = true;
        m.record_status = recording(101);
        let (_, _, rects) = compute_switcher_layout(&m, 1.0);
        m.switcher_search.focused = false;
        let join = m.handle(key_event(0x32), &rects);
        assert!(matches!(
            join.as_slice(),
            [UiCommand::SwitchRecordTarget {
                hwnd: WindowId(102),
                ..
            }]
        ));
        assert!(m.handle(key_event(0x31), &rects).is_empty());
        assert_eq!(m.record_confirm, Some(RecordConfirm::Stop));
    }

    #[test]
    fn chain_toggle_saves_and_is_blocked_while_finalizing() {
        let mut m = record_two_rows();
        assert!(!m.config.recording.chain_mode);
        let cmds = m.activate_target(Target::SwitcherToggleChain);
        assert!(m.config.recording.chain_mode);
        assert_eq!(cmds, vec![UiCommand::SaveConfig(m.config.clone())]);
        m.busy_keys.clear();
        m.record_status = recording(101);
        assert_eq!(m.activate_target(Target::SwitcherToggleChain).len(), 1);
        assert!(!m.config.recording.chain_mode);
        m.busy_keys.clear();
        m.record_status = RecordUiStatus::Finalizing;
        assert!(m.activate_target(Target::SwitcherToggleChain).is_empty());
        assert!(!m.config.recording.chain_mode);
    }

    #[test]
    fn open_saved_folder_from_the_tab() {
        let mut m = record_two_rows();
        assert!(m
            .activate_target(Target::SwitcherOpenSavedFolder)
            .is_empty());
        m.last_saved_path = Some(PathBuf::from("demo.mp4"));
        assert_eq!(
            m.activate_target(Target::SwitcherOpenSavedFolder),
            vec![UiCommand::OpenSavedRecordingFolder]
        );
    }

    #[test]
    fn record_row_buttons_do_nothing_while_the_file_is_saving() {
        let mut m = record_two_rows();
        m.record_status = RecordUiStatus::Finalizing;
        assert!(m.activate_target(Target::SwitcherRecordSafe(0)).is_empty());
        assert_eq!(m.record_confirm, None);
        let (_, _, rects) = compute_switcher_layout(&m, 1.0);
        assert!(m.handle(key_event(VK_RETURN), &rects).is_empty());
        assert!(m.handle(key_event(0x31), &rects).is_empty());
        m.config.recording.chain_mode = true;
        assert!(m.activate_target(Target::SwitcherRecordSafe(1)).is_empty());
    }

    #[test]
    fn controls_behind_the_confirm_card_get_no_hover() {
        let mut m = record_two_rows();
        m.record_status = recording(101);
        m.activate_target(Target::SwitcherRecordSafe(0));
        assert_eq!(m.record_confirm, Some(RecordConfirm::Stop));
        let rects = [
            LayoutRect {
                target: Target::SwitcherToggleChain,
                rect: core_domain::RectF {
                    x: 0.0,
                    y: 0.0,
                    width: 40.0,
                    height: 40.0,
                },
                focusable: true,
            },
            LayoutRect {
                target: Target::RecordConfirmYes,
                rect: core_domain::RectF {
                    x: 100.0,
                    y: 0.0,
                    width: 40.0,
                    height: 40.0,
                },
                focusable: true,
            },
        ];
        m.handle(UiEvent::MouseMove(10.0, 10.0), &rects);
        assert_eq!(m.hover, None);
        m.handle(UiEvent::MouseMove(110.0, 10.0), &rects);
        assert_eq!(m.hover, Some(Target::RecordConfirmYes));
    }

    #[test]
    fn hidden_switcher_drops_the_card_and_enter_cannot_stop() {
        let mut m = record_two_rows();
        m.record_status = recording(101);
        m.activate_target(Target::SwitcherRecordSafe(0));
        m.on_switcher_hidden();
        assert_eq!(m.record_confirm, None);
        m.switcher_mode = SwitcherMode::Record;
        let (_, _, rects) = compute_switcher_layout(&m, 1.0);
        assert!(!m
            .handle(key_event(VK_RETURN), &rects)
            .contains(&UiCommand::StopRecording));
        // A card left over in another tab can never be confirmed.
        m.record_confirm = Some(RecordConfirm::Stop);
        m.switcher_mode = SwitcherMode::Present;
        assert!(m.handle(key_event(VK_RETURN), &rects).is_empty());
    }

    #[test]
    fn unlock_blocked_in_record_mode_follows_the_row_rules() {
        let fresh = |chain: bool, status: RecordUiStatus| {
            let mut m = UiModel::new_for_test();
            m.busy_keys.clear();
            m.switcher_mode = SwitcherMode::Record;
            m.config.recording.chain_mode = chain;
            m.record_status = status;
            m
        };
        let no_close = |c: &[UiCommand]| !c.contains(&UiCommand::CloseSwitcher);
        // Recording that very window: stop card.
        let mut m = fresh(false, recording(103));
        let cmds = m.activate_target(Target::SwitcherUnlockBlocked(0));
        assert!(no_close(&cmds));
        assert!(!cmds.contains(&UiCommand::StopRecording));
        assert_eq!(m.record_confirm, Some(RecordConfirm::Stop));
        // Another window recording, chain on: grant then switch.
        let mut m = fresh(true, recording(101));
        let cmds = m.activate_target(Target::SwitcherUnlockBlocked(0));
        let g = cmds
            .iter()
            .position(|c| matches!(c, UiCommand::GrantRecordUnlock { .. }))
            .expect("grant");
        let sw = cmds
            .iter()
            .position(|c| matches!(c, UiCommand::SwitchRecordTarget { .. }))
            .expect("switch");
        assert!(g < sw && no_close(&cmds));
        assert!(!cmds.iter().any(|c| matches!(
            c,
            UiCommand::StartRecording { .. } | UiCommand::StopRecording
        )));
        // Chain off: replace card, nothing started.
        let mut m = fresh(false, recording(101));
        let cmds = m.activate_target(Target::SwitcherUnlockBlocked(0));
        assert!(!cmds.iter().any(|c| matches!(
            c,
            UiCommand::StartRecording { .. } | UiCommand::StopRecording
        )));
        assert!(matches!(
            m.record_confirm,
            Some(RecordConfirm::Replace { .. })
        ));
        // Idle: grant + start, switcher stays open.
        let mut m = fresh(false, RecordUiStatus::Idle);
        let cmds = m.activate_target(Target::SwitcherUnlockBlocked(0));
        let g = cmds
            .iter()
            .position(|c| matches!(c, UiCommand::GrantRecordUnlock { .. }))
            .expect("grant");
        let st = cmds
            .iter()
            .position(|c| matches!(c, UiCommand::StartRecording { .. }))
            .expect("start");
        assert!(g < st && no_close(&cmds));
    }

    #[test]
    fn replace_yes_for_a_gone_window_keeps_recording() {
        let mut m = record_two_rows();
        m.record_status = recording(101);
        m.activate_target(Target::SwitcherRecordSafe(1));
        m.windows.retain(|e| e.info.id != WindowId(102));
        assert!(m.activate_target(Target::RecordConfirmYes).is_empty());
        assert_eq!(m.record_confirm, None);
    }

    #[test]
    fn card_keyboard_tab_enter_and_text_input() {
        let mut m = record_two_rows();
        m.record_status = recording(101);
        let (_, _, rects) = compute_switcher_layout(&m, 1.0);
        m.activate_target(Target::SwitcherRecordSafe(0));
        m.switcher_search.focused = true;
        m.handle(UiEvent::Char('x'), &rects);
        m.handle(UiEvent::Paste("abc".to_string()), &rects);
        assert_eq!(m.switcher_search.value, "");
        // Tab to "keep recording", Enter cancels.
        let tab = UiEvent::KeyDown {
            vk: VK_TAB,
            shift: false,
            ctrl: false,
            is_repeat: false,
        };
        m.handle(tab.clone(), &rects);
        assert_eq!(m.keyboard_focus, Some(Target::RecordConfirmYes));
        m.handle(tab, &rects);
        assert_eq!(m.keyboard_focus, Some(Target::RecordConfirmNo));
        assert!(m.handle(key_event(VK_RETURN), &rects).is_empty());
        assert_eq!(m.record_confirm, None);
        assert_eq!(m.keyboard_focus, None);
    }

    #[test]
    fn drag_from_a_card_button_to_outside_keeps_the_card() {
        let mut m = record_two_rows();
        m.record_status = recording(101);
        m.activate_target(Target::SwitcherRecordSafe(0));
        let rects = [LayoutRect {
            target: Target::RecordConfirmYes,
            rect: core_domain::RectF {
                x: 0.0,
                y: 0.0,
                width: 40.0,
                height: 40.0,
            },
            focusable: true,
        }];
        m.handle(UiEvent::MouseDown(10.0, 10.0), &rects);
        assert!(m.handle(UiEvent::MouseUp(200.0, 200.0), &rects).is_empty());
        assert_eq!(m.record_confirm, Some(RecordConfirm::Stop));
    }

    #[test]
    fn pause_buttons_toggle_the_user_pause_without_closing_or_confirming() {
        for t in [Target::PillRecordPause, Target::SwitcherHeaderPauseRecord] {
            let mut m = record_two_rows();
            m.record_status = recording(101);
            assert_eq!(m.activate_target(t), vec![UiCommand::SetRecordPaused(true)]);
            m.record_user_paused = true;
            assert_eq!(
                m.activate_target(t),
                vec![UiCommand::SetRecordPaused(false)]
            );
            assert_eq!(m.record_confirm, None);
            m.record_status = RecordUiStatus::AutoPausedPrivacy {
                hwnd: WindowId(101),
                title: "Excel".to_string(),
                elapsed_ms: 5_000,
                rule_label: String::new(),
            };
            assert_eq!(
                m.activate_target(t),
                vec![UiCommand::SetRecordPaused(false)]
            );
            m.record_status = RecordUiStatus::Finalizing;
            assert!(m.activate_target(t).is_empty());
            m.record_status = RecordUiStatus::Idle;
            assert!(m.activate_target(t).is_empty());
        }
    }

    #[test]
    fn stop_button_still_asks_while_paused() {
        for t in [Target::PillRecordStop, Target::SwitcherHeaderStopRecord] {
            let mut m = record_two_rows();
            m.record_status = recording(101);
            m.record_user_paused = true;
            let cmds = m.activate_target(t);
            assert!(!cmds.contains(&UiCommand::StopRecording));
            assert_eq!(m.record_confirm, Some(RecordConfirm::Stop));
        }
    }

    #[test]
    fn pause_tooltip_follows_the_pause_state() {
        let mut m = record_two_rows();
        m.record_status = recording(101);
        m.hover = Some(Target::PillRecordPause);
        // Language-independent: the tip is the pause copy in some language, never the resume one.
        let pause_tip = m.pill_tooltip().expect("pause tip");
        assert!(strings::Lang::ALL
            .iter()
            .any(|l| pause_tip == strings::TIP_RECORD_PAUSE.in_lang(*l)));
        m.record_user_paused = true;
        let resume_tip = m.pill_tooltip().expect("resume tip");
        assert!(strings::Lang::ALL
            .iter()
            .any(|l| resume_tip == strings::TIP_RECORD_RESUME.in_lang(*l)));
    }

    #[test]
    fn recording_status_text_and_chip_tip_follow_the_user_pause() {
        let mut m = record_two_rows();
        m.record_status = recording(101);
        let live = m.recording_status_text().expect("text");
        assert!(strings::Lang::ALL.iter().any(|l| live
            == strings::PILL_RECORDING_TEMPLATE
                .in_lang(*l)
                .replace("{title}", "Excel")));
        m.record_user_paused = true;
        let paused = m.recording_status_text().expect("text");
        assert!(strings::Lang::ALL.iter().any(|l| paused
            == strings::PILL_RECORD_PAUSED_TEMPLATE
                .in_lang(*l)
                .replace("{title}", "Excel")));
        m.hover = Some(Target::PillRecordChip);
        let tip = m.pill_tooltip().expect("tip");
        assert!(strings::Lang::ALL
            .iter()
            .any(|l| tip == strings::TIP_RECORD_USER_PAUSED.in_lang(*l)));
    }
}
