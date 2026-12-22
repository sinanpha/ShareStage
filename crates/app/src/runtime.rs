use crate::logging::log_pii_safe_window;
use crate::panic_hook::{register_sink_hwnd, unregister_sink_hwnd};
use crate::worker::{is_autostart_enabled, BackgroundWorker, WorkerCommand, WorkerResult};
use capture_wgc::{CapturedFrame, WgcCaptureManager, WgcError};
use core_domain::{
    load_config_or_default, save_config_atomic, AppConfig, LiveLayout, MonitorInfo,
    PiiSafeWindowLog, PrivacyDecision, PrivacyRuleEngine, RecordEffect, RecordEvent, RecordMachine,
    RecordState, RecordTarget, RectF, SlotFeed, SlotId, SlotState, StageEffect, StageEvent,
    StageMachine, StageState, WindowId,
};
use crossbeam_channel::Receiver;
use parking_lot::Mutex;
use record_mf::{
    allocate_recording_paths, query_qpc_100ns, resolve_output_dir, ActiveRecorder,
    AudioWarningKind, RecordError, RecordGate, RecorderEvent, RecorderOptions,
};
use render_d3d11::{
    clamp_stage_resolution, focus_next_app_window, CurtainStyle, D3d11Context, HdmiSink,
    PipDownsampler, RenderError, RenderMode, RenderPlan, StageCompositor, TeamsStageSink,
};
use std::collections::HashSet;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use tiny_skia::{Color, Pixmap};
use ui_hud::{
    draw_glyph_centered, draw_text_centered, fill_circle, fill_rounded_rect, strings,
    stroke_rounded_rect_inset, wrap_text, DialogState, FontFace, HotkeyAction, HotkeyConflict,
    HotkeyManager, HudWindowSet, MenuAction, MenuItem, PickerWindowEntry, RecordUiStatus,
    SwitcherMode, Theme, TrayController, UiCommand, UiEvent, UiModel, WM_APP_TRAY,
    WM_APP_TRAY_REQUEUED,
};
use win_platform::{
    apply_exclude_from_capture, connected_display_count, enumerate_monitors, extend_displays,
    get_window_pid, get_window_title, is_app_window, is_window_hidden, is_window_minimized,
    move_window_between_monitors, park_minimized_window, pick_folder_dialog, pick_hdmi_monitor,
    release_left_parked_windows, restore_window, restore_window_no_activate, window_spot,
    CursorFence, ParkedWindow, SmartCursorGuard, TitleWatchdog, TrackedHwndFilter, WatchedWindow,
    WinEventHooks, WinHookEvent, WindowSpot,
};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{
    GetLastError, ERROR_CLASS_ALREADY_EXISTS, HWND, LPARAM, LRESULT, WPARAM,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    GetWindowLongPtrW, IsWindow, KillTimer, PostMessageW, PostQuitMessage, RegisterClassExW,
    RegisterWindowMessageW, SetTimer, SetWindowLongPtrW, SetWindowPos, TranslateMessage,
    CREATESTRUCTW, GWLP_USERDATA, HWND_NOTOPMOST, HWND_TOPMOST, MSG, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SW_SHOWNORMAL, WM_APP, WM_DISPLAYCHANGE, WM_ENDSESSION, WM_NCCREATE, WM_NCDESTROY,
    WM_TIMER, WNDCLASSEXW, WS_EX_TOOLWINDOW, WS_OVERLAPPED,
};

pub const WM_APP_FRAME_READY: u32 = WM_APP + 20;
pub const WM_APP_ITEM_CLOSED: u32 = WM_APP + 21;
pub const WM_APP_WIN_HOOK: u32 = WM_APP + 22;
pub const WM_APP_TEAMS_CLOSE_REQ: u32 = WM_APP + 23;
pub const WM_APP_WORKER_DONE: u32 = WM_APP + 24;
const WM_APP_DISPLAY_CHANGE: u32 = WM_APP + 25;
const WM_APP_TASKBAR_CREATED: u32 = WM_APP + 26;
const WM_APP_RECORD_EVENT: u32 = WM_APP + 27;

const CONTROLLER_CLASS: &str = "ShareStage.RuntimeController";
const TIMER_ID: usize = 1;
const TIMER_LIVE_MS: u32 = 33;
const TIMER_IDLE_MS: u32 = 250;
const TIMER_RECOVERY_MS: u32 = 100;
const RECORD_POLL_INTERVAL: Duration = Duration::from_millis(250);
const SAVED_RECORDING_BANNER_TTL: Duration = Duration::from_secs(8);
const RECORD_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(3);

const RECOVERY_DELAYS_MS: [u64; 5] = [100, 500, 1000, 1000, 1000];

static CONTROLLER_CLASS_ONCE: OnceLock<Result<(), String>> = OnceLock::new();

#[derive(Debug, thiserror::Error)]
pub enum RuntimeError {
    #[error("controller window creation failed: {0}")]
    ControllerWindow(String),
    #[error("win32 UI initialization failed: {0}")]
    UiInit(String),
    #[error("D3D11 initialization failed: {0}")]
    RenderInit(#[from] RenderError),
    #[error("WGC initialization failed: {0}")]
    CaptureInit(#[from] WgcError),
    #[error("worker initialization failed: {0}")]
    WorkerInit(#[from] std::io::Error),
}

/// How long Standby keeps an unused GPU pipeline before releasing it.
const GPU_IDLE_RELEASE: Duration = Duration::from_secs(30);

/// Adds ShareStage's tray icon on `owner`; `None` (logged) when the shell refuses it.
fn create_tray(owner: HWND) -> Option<TrayController> {
    match TrayController::create(owner, strings::TRAY_TOOLTIP.get(), Default::default()) {
        Ok(tray) => Some(tray),
        Err(err) => {
            tracing::warn!(error = %err, "tray_icon_create_failed");
            None
        }
    }
}

/// How long to wait before trying again to add the tray icon after Windows refused it
/// (e.g. the shell was still starting or had just restarted).
const TRAY_RETRY_EVERY: Duration = Duration::from_secs(2);

/// Whether a missing tray icon should be (re)tried now: at once if never tried, then every
/// [`TRAY_RETRY_EVERY`].
/// The 30 Hz tick (frame pickup backup, pointer hiding over private windows) matters only
/// while a picture is shown somewhere: on HDMI, in the Meet window or in the preview. Live
/// with no output yet ticks at the idle rate; the title watchdog keeps its own 250 ms poll.
fn live_needs_fast_ticks(live: bool, has_output: bool, preview_visible: bool) -> bool {
    preview_visible || (live && has_output)
}

fn tray_retry_due(last_attempt: Option<Instant>, now: Instant) -> bool {
    last_attempt.is_none_or(|at| now.saturating_duration_since(at) >= TRAY_RETRY_EVERY)
}

/// Advances the GPU idle clock. Returns the new idle start and whether the pipeline
/// should be released now. `needed` resets the clock.
fn gpu_idle_step(
    needed: bool,
    idle_since: Option<Instant>,
    now: Instant,
) -> (Option<Instant>, bool) {
    if needed {
        return (None, false);
    }
    let since = idle_since.unwrap_or(now);
    if now.saturating_duration_since(since) >= GPU_IDLE_RELEASE {
        (None, true)
    } else {
        (Some(since), false)
    }
}

/// `true` when the stage state holds captures or freeze textures on the GPU. Standby and a
/// curtain with nothing behind it (left after the presented window closed) hold none.
fn stage_needs_gpu(state: &StageState) -> bool {
    !matches!(
        state,
        StageState::Standby | StageState::Curtain { previous: None }
    )
}

#[derive(Debug, Clone)]
struct DeviceRecoveryBackoff {
    attempt: usize,
}

impl DeviceRecoveryBackoff {
    fn new() -> Self {
        Self { attempt: 0 }
    }

    fn next_delay(&mut self) -> Option<Duration> {
        let delay = RECOVERY_DELAYS_MS.get(self.attempt).copied()?;
        self.attempt += 1;
        Some(Duration::from_millis(delay))
    }

    fn attempts_used(&self) -> usize {
        self.attempt
    }
}

struct DeviceRecoveryState {
    backoff: DeviceRecoveryBackoff,
    next_retry_at: Instant,
    want_hdmi: bool,
    want_teams: bool,
}

struct ControllerState {
    taskbar_created_msg: u32,
}

struct ControllerWindow {
    hwnd: HWND,
    timer_interval_ms: u32,
}

impl ControllerWindow {
    fn create() -> Result<Self, RuntimeError> {
        let class_wide = to_wide_nul(CONTROLLER_CLASS);
        let hinstance = unsafe { GetModuleHandleW(None) }
            .map_err(|e| RuntimeError::ControllerWindow(format!("GetModuleHandleW: {e}")))?;

        let reg = CONTROLLER_CLASS_ONCE.get_or_init(|| {
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(controller_wndproc),
                hInstance: hinstance.into(),
                lpszClassName: PCWSTR(class_wide.as_ptr()),
                ..Default::default()
            };
            let atom = unsafe { RegisterClassExW(&wc) };
            if atom == 0 {
                let err = unsafe { GetLastError() };
                if err != ERROR_CLASS_ALREADY_EXISTS {
                    return Err(format!("RegisterClassExW failed: {err:?}"));
                }
            }
            Ok(())
        });
        if let Err(err) = reg {
            return Err(RuntimeError::ControllerWindow(err.clone()));
        }

        let taskbar_created_msg = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
        let mut pending = Some(Box::new(ControllerState {
            taskbar_created_msg,
        }));
        let empty = to_wide_nul("");

        // Top-level 0x0 hidden toolwindow (NOT HWND_MESSAGE) so WM_DISPLAYCHANGE and TaskbarCreated arrive.
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                PCWSTR(class_wide.as_ptr()),
                PCWSTR(empty.as_ptr()),
                WS_OVERLAPPED,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(hinstance.into()),
                Some((&raw mut pending).cast::<c_void>()),
            )
        }
        .map_err(|e| RuntimeError::ControllerWindow(format!("CreateWindowExW: {e}")))?;

        let _ = apply_exclude_from_capture(hwnd.0 as isize);
        unsafe {
            let _ = SetTimer(Some(hwnd), TIMER_ID, TIMER_IDLE_MS, None);
        }

        Ok(Self {
            hwnd,
            timer_interval_ms: TIMER_IDLE_MS,
        })
    }

    fn hwnd_raw(&self) -> isize {
        self.hwnd.0 as isize
    }

    fn set_timer_interval(&mut self, interval_ms: u32) {
        if self.timer_interval_ms != interval_ms && !self.hwnd.is_invalid() {
            self.timer_interval_ms = interval_ms;
            unsafe {
                let _ = SetTimer(Some(self.hwnd), TIMER_ID, interval_ms, None);
            }
        }
    }
}

impl Drop for ControllerWindow {
    fn drop(&mut self) {
        if !self.hwnd.is_invalid() && unsafe { IsWindow(Some(self.hwnd)).as_bool() } {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_ID);
                let _ = DestroyWindow(self.hwnd);
            }
        }
        self.hwnd = HWND::default();
    }
}

unsafe extern "system" fn controller_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_NCCREATE {
        if lparam.0 != 0 {
            let cs = &*(lparam.0 as *const CREATESTRUCTW);
            if !cs.lpCreateParams.is_null() {
                let slot = &mut *cs.lpCreateParams.cast::<Option<Box<ControllerState>>>();
                if let Some(boxed) = slot.take() {
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(boxed) as isize);
                }
            }
        }
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    if msg == WM_NCDESTROY {
        let ptr = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) as *mut ControllerState;
        if !ptr.is_null() {
            drop(Box::from_raw(ptr));
        }
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }

    let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const ControllerState;
    if !state_ptr.is_null() {
        let state = &*state_ptr;
        if state.taskbar_created_msg != 0 && msg == state.taskbar_created_msg {
            let _ = PostMessageW(Some(hwnd), WM_APP_TASKBAR_CREATED, WPARAM(0), LPARAM(0));
            return LRESULT(0);
        }
    }

    match msg {
        WM_DISPLAYCHANGE => {
            let _ = PostMessageW(Some(hwnd), WM_APP_DISPLAY_CHANGE, WPARAM(0), LPARAM(0));
            LRESULT(0)
        }
        WM_ENDSESSION if wparam.0 != 0 => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

struct GpuPipeline {
    d3d: D3d11Context,
    compositor: StageCompositor,
    pip: PipDownsampler,
    wgc: WgcCaptureManager,
    hdmi_sink: Option<HdmiSink>,
    hdmi_monitor: Option<MonitorInfo>,
    teams_sink: Option<TeamsStageSink>,
    latest_frames: [Option<CapturedFrame>; 2],
}

impl GpuPipeline {
    fn new(controller_hwnd: isize) -> Result<Self, RuntimeError> {
        let d3d = D3d11Context::new(cfg!(debug_assertions))?;
        let compositor = StageCompositor::new(&d3d)?;
        let pip = PipDownsampler::new(&d3d)?;
        let wgc = WgcCaptureManager::new(
            d3d.device().clone(),
            controller_hwnd,
            WM_APP_FRAME_READY,
            WM_APP_ITEM_CLOSED,
        )?;
        Ok(Self {
            d3d,
            compositor,
            pip,
            wgc,
            hdmi_sink: None,
            hdmi_monitor: None,
            teams_sink: None,
            latest_frames: [None, None],
        })
    }
}

/// Top-level ShareStage application runtime wiring capture, D3D11 compositor, sinks, privacy, and HUD.
pub struct ShareStageRuntime {
    config_path: PathBuf,
    log_dir: PathBuf,
    config: AppConfig,
    last_disk_config: AppConfig,
    /// The config file on disk could not be read and a copy of it was kept; cleared once
    /// it reads again, so a later breakage is kept too.
    kept_unreadable_config: bool,
    hdmi_topmost: bool,
    monitors: Vec<MonitorInfo>,
    stage: StageMachine,
    record_machine: RecordMachine,
    privacy_engine: PrivacyRuleEngine,
    watchdog: TitleWatchdog,
    cursor_guard: SmartCursorGuard,
    // Drop-order invariant: active_recorder, tray, hooks, worker, GPU/sinks, and hotkeys
    // MUST tear down while `hud` (`cc_hwnd`) and `controller` (`controller.hwnd`) are still alive.
    active_recorder: Option<ActiveRecorder>,
    record_gate: Option<Arc<RecordGate>>,
    record_auto_resume_safe_since: Option<Instant>,
    record_last_title_poll: Option<Instant>,
    pending_record_start: Option<RecordTarget>,
    saved_banner_expires_at: Option<Instant>,
    last_saved_recording: Option<PathBuf>,
    /// Which window the recorder really sits on, and the switches it has not answered yet.
    switch_book: SwitchBook,
    tray: Option<TrayController>,
    /// When adding the tray icon last failed; `None` once it is up. Retried from the timer.
    tray_last_attempt: Option<Instant>,
    hook_filter: TrackedHwndFilter,
    win_hooks: Option<WinEventHooks>,
    win_hook_rx: Receiver<WinHookEvent>,
    worker: Option<BackgroundWorker>,
    gpu: Option<GpuPipeline>,
    hotkeys: HotkeyManager,
    hud: HudWindowSet,
    controller: ControllerWindow,
    recovery: Option<DeviceRecoveryState>,
    /// When the GPU pipeline last became unused in Standby (see `release_gpu_if_idle`).
    gpu_idle_since: Option<Instant>,
    sink_hwnds: Arc<Mutex<Vec<isize>>>,
    auto_resume_safe_since: Option<Instant>,
    last_nonlive_title_poll: Option<Instant>,
    /// Sources the user minimized while an output is on, kept playing at a screen corner.
    parked_sources: Vec<ParkedWindow>,
    /// Where each source window last was on screen.
    source_spots: Vec<(WindowId, WindowSpot)>,
    /// How steadily each source window's picture changes, to tell a playing video.
    source_motion: Vec<(WindowId, Motion)>,
    /// Minimized sources that were playing: the ones worth parking.
    playing_minimized: Vec<WindowId>,
    /// Sources that do not stay parked, such as Word.
    unparkable: Vec<WindowId>,
    last_foreground: Option<WindowId>,
    /// Since when `last_foreground` is minimized or closed, as of the last tick.
    foreground_gone_since: Option<Instant>,
    /// When `last_foreground` became active, for the first second.
    foreground_new_since: Option<Instant>,
    cursor_fence: CursorFence,
    hidden_sources: HiddenSources,
    /// HDMI is on but its display is not there yet.
    hdmi_wait: Option<HdmiWait>,
    last_teams_native_size: Option<(u32, u32)>,
    last_teams_native_hwnd: Option<WindowId>,
    last_teams_native_resize_at: Option<Instant>,
    last_tray_status: String,
    quit_requested: bool,
}

impl ShareStageRuntime {
    /// Initializes all ShareStage subsystems on the Main STA thread.
    pub fn initialize(
        config_path: PathBuf,
        log_dir: PathBuf,
        sink_hwnds: Arc<Mutex<Vec<isize>>>,
        start_minimized: bool,
    ) -> Result<Self, RuntimeError> {
        let (mut config, config_warn) = load_config_or_default(&config_path);
        let last_disk_config = config.clone();
        if let Some(ref warn) = config_warn {
            // The next save writes defaults over the file: keep what the user had.
            let kept = core_domain::preserve_unreadable_config(&config_path);
            tracing::warn!(reason = %warn, kept = ?kept, "config_load_fallback_to_defaults");
        }

        let real_autostart = is_autostart_enabled();
        config.general.start_with_windows = real_autostart;

        let (privacy_engine, rule_warnings) = PrivacyRuleEngine::from_config(&config.privacy);
        for warn in &rule_warnings {
            tracing::warn!(
                rule_index = warn.index,
                error = %warn.error,
                "privacy_regex_compile_skipped"
            );
        }

        let monitors = enumerate_monitors();
        strings::set_language(strings::resolve_language(&config.general.language));
        let mut model = UiModel::new(config.clone());
        model.monitors = monitors.clone();
        if config_warn.is_some() {
            model.status_banner = Some(strings::NOTICE_CONFIG_INVALID.get().to_string());
        } else if !rule_warnings.is_empty() {
            model.status_banner = Some(strings::NOTICE_REGEX_SKIPPED.get().to_string());
        }

        let controller = ControllerWindow::create()?;
        let controller_hwnd = controller.hwnd_raw();

        let mut hotkeys = HotkeyManager::new()
            .map_err(|e| RuntimeError::UiInit(format!("HotkeyManager::new: {e}")))?;
        let conflicts = hotkeys.register_from_config(&config.hotkeys);
        model.hotkey_conflicts = format_hotkey_conflicts(&conflicts);

        let theme = Theme::from_system();
        let hud = HudWindowSet::create(model, theme)
            .map_err(|e| RuntimeError::UiInit(format!("HudWindowSet::create: {e}")))?;

        let tray = create_tray(hud.main_hwnd());
        let tray_last_attempt = tray.is_none().then(Instant::now);

        let (hook_tx, win_hook_rx) = crossbeam_channel::bounded::<WinHookEvent>(128);
        let hook_filter = TrackedHwndFilter::new();
        let win_hooks = match WinEventHooks::install_filtered(
            hook_tx,
            controller_hwnd,
            WM_APP_WIN_HOOK,
            hook_filter.clone(),
        ) {
            Ok(h) => Some(h),
            Err(err) => {
                tracing::warn!(error = %err, "win_event_hooks_install_failed");
                None
            }
        };

        let worker = BackgroundWorker::spawn(controller_hwnd, WM_APP_WORKER_DONE)?;
        // No GPU pipeline in Standby: the D3D11 device and driver cost ~30 MB of RAM.
        // `ensure_gpu` creates it when a pick, a sink or the PiP preview needs it.

        let mut runtime = Self {
            config_path,
            log_dir,
            config,
            last_disk_config,
            kept_unreadable_config: config_warn.is_some(),
            hdmi_topmost: true,
            monitors,
            stage: StageMachine::new(),
            record_machine: RecordMachine::new(),
            privacy_engine,
            watchdog: TitleWatchdog::new(),
            cursor_guard: SmartCursorGuard::new(),
            active_recorder: None,
            record_gate: None,
            record_auto_resume_safe_since: None,
            record_last_title_poll: None,
            pending_record_start: None,
            saved_banner_expires_at: None,
            last_saved_recording: None,
            switch_book: SwitchBook::default(),
            tray,
            tray_last_attempt,
            hook_filter,
            win_hooks,
            win_hook_rx,
            worker: Some(worker),
            gpu: None,
            hotkeys,
            hud,
            controller,
            recovery: None,
            gpu_idle_since: None,
            sink_hwnds,
            auto_resume_safe_since: None,
            last_nonlive_title_poll: None,
            parked_sources: Vec::new(),
            source_spots: Vec::new(),
            source_motion: Vec::new(),
            playing_minimized: Vec::new(),
            unparkable: Vec::new(),
            last_foreground: None,
            foreground_gone_since: None,
            foreground_new_since: None,
            cursor_fence: CursorFence::default(),
            hidden_sources: HiddenSources::default(),
            hdmi_wait: None,
            last_teams_native_size: None,
            last_teams_native_hwnd: None,
            last_teams_native_resize_at: None,
            last_tray_status: String::new(),
            quit_requested: false,
        };

        runtime.sync_curtain_overlay();

        let released = release_left_parked_windows();
        if released > 0 {
            tracing::warn!(released, "windows_left_parked_released");
        }

        if runtime.config.general.auto_attach_hdmi {
            if let Some(hdmi_mon) = pick_hdmi_monitor(
                &runtime.monitors,
                &runtime.config.general.preferred_hdmi_device,
            )
            .cloned()
            {
                runtime.attach_hdmi_to_monitor(&hdmi_mon);
            }
        }

        if !start_minimized || runtime.config.general.pill_pinned {
            runtime.hud.show_pill();
        }
        runtime.request_window_list_refresh();
        runtime.present_active_sinks(false);
        runtime.sync_tray_tooltip();

        tracing::info!(
            monitor_count = runtime.monitors.len(),
            hdmi_attached = runtime.hud.model().hdmi_enabled,
            start_minimized,
            "sharestage_runtime_initialized"
        );

        Ok(runtime)
    }

    /// Runs the main Win32 STA message pump until exit.
    pub fn run(&mut self) {
        let mut msg = MSG::default();
        loop {
            let ret = unsafe { GetMessageW(&mut msg, None, 0, 0) };
            if ret.0 <= 0 {
                break;
            }

            if (msg.message == WM_APP_TRAY || msg.message == WM_APP_TRAY_REQUEUED)
                && msg.hwnd == self.hud.main_hwnd()
            {
                let items = self.build_tray_menu_items();
                self.hud.handle_tray_event(msg.lParam.0, items);
                self.drain_hud_commands();
                self.poll_hotkeys();
                if self.quit_requested {
                    break;
                }
                continue;
            }

            if msg.message == WM_APP_RECORD_EVENT
                && (msg.hwnd == self.hud.main_hwnd() || msg.hwnd == self.controller.hwnd)
            {
                self.handle_record_events();
                if self.quit_requested {
                    break;
                }
                continue;
            }

            if msg.message == WM_ENDSESSION && msg.wParam.0 != 0 {
                self.shutdown_active_recorder();
                self.persist_pill_position_if_changed();
                self.quit_requested = true;
                unsafe {
                    PostQuitMessage(0);
                }
                break;
            }

            if msg.hwnd == self.controller.hwnd {
                match msg.message {
                    WM_APP_FRAME_READY => {
                        self.handle_frame_ready();
                        continue;
                    }
                    WM_APP_ITEM_CLOSED => {
                        self.handle_item_closed(msg.wParam.0, msg.lParam.0);
                        continue;
                    }
                    WM_APP_WIN_HOOK => {
                        self.handle_win_hooks();
                        continue;
                    }
                    WM_APP_TEAMS_CLOSE_REQ => {
                        self.handle_teams_close_requested();
                        continue;
                    }
                    WM_APP_WORKER_DONE => {
                        self.handle_worker_done();
                        continue;
                    }
                    WM_APP_DISPLAY_CHANGE => {
                        self.handle_display_change();
                        continue;
                    }
                    WM_APP_TASKBAR_CREATED => {
                        // The shell (re)started: put the icon back, or retry soon.
                        let restored = self.tray.as_ref().is_some_and(|t| t.re_add());
                        if !restored {
                            self.tray = None;
                            self.tray_last_attempt = None;
                            self.ensure_tray(Instant::now());
                        }
                        continue;
                    }
                    WM_TIMER => {
                        self.handle_timer_tick();
                        if self.quit_requested {
                            break;
                        }
                        continue;
                    }
                    _ => {}
                }
            }

            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            self.drain_hud_commands();
            self.poll_hotkeys();
            if self.quit_requested {
                break;
            }
        }

        self.shutdown_active_recorder();
        self.persist_pill_position_if_changed();
    }

    fn drain_hud_commands(&mut self) {
        let cmds = self.hud.drain_commands();
        if !cmds.is_empty() {
            self.execute_ui_commands(cmds);
        }
    }

    fn execute_ui_commands(&mut self, cmds: Vec<UiCommand>) {
        for cmd in cmds {
            match cmd {
                // "✕": to the tray, the app keeps running.
                UiCommand::CloseWindow => {
                    self.persist_pill_position_if_changed();
                    self.hud.hide_to_tray();
                }
                // "—": to the taskbar (the window layer minimizes it).
                UiCommand::MinimizeWindow => {
                    self.persist_pill_position_if_changed();
                }
                // The window layer shows these lists itself.
                UiCommand::MaximizeOrRestore | UiCommand::OpenChoiceMenu(_) => {}
                UiCommand::OpenSwitcher => {
                    self.hud.open_switcher();
                    self.request_window_list_refresh();
                }
                UiCommand::OpenRecordSwitcher => {
                    self.hud.open_switcher_in_mode(SwitcherMode::Record);
                    self.request_window_list_refresh();
                }
                UiCommand::CloseSwitcher => {
                    self.hud.close_switcher();
                }
                UiCommand::OpenControlCenter => {
                    self.hud.show_control_center();
                    self.reconcile_real_state(true);
                }
                UiCommand::OpenConfigFile => {
                    if !self.config_path.exists() {
                        if let Err(err) = save_config_atomic(&self.config_path, &self.config) {
                            tracing::warn!(error = %err, "failed_to_seed_config_before_open");
                        }
                    }
                    shell_open(&self.config_path, self.hud.main_hwnd());
                }
                UiCommand::OpenLogsDir => {
                    let _ = std::fs::create_dir_all(&self.log_dir);
                    shell_open(&self.log_dir, self.hud.main_hwnd());
                }
                UiCommand::ExitApp => {
                    self.shutdown_active_recorder();
                    self.persist_pill_position_if_changed();
                    self.quit_requested = true;
                    unsafe {
                        PostQuitMessage(0);
                    }
                }
                UiCommand::Stage(stage_event) => {
                    let hidden_hwnd = match &stage_event {
                        StageEvent::HideWindow(hwnd) => Some(*hwnd),
                        _ => None,
                    };
                    self.handle_stage_event(stage_event);
                    if let Some(hwnd) = hidden_hwnd {
                        self.handle_record_hide_window(hwnd);
                    }
                }
                UiCommand::StartRecording {
                    hwnd,
                    process_name,
                    title,
                } => {
                    self.handle_start_recording(RecordTarget {
                        hwnd,
                        process_name,
                        title,
                    });
                }
                UiCommand::StopRecording => {
                    self.stop_recording_requested();
                }
                UiCommand::SetRecordPaused(paused) => {
                    self.handle_record_event(RecordEvent::SetUserPaused(paused));
                }
                UiCommand::SwitchRecordTarget {
                    hwnd,
                    process_name,
                    title,
                } => {
                    self.handle_switch_record_target(RecordTarget {
                        hwnd,
                        process_name,
                        title,
                    });
                }
                UiCommand::GrantRecordUnlock { hwnd, rule_id } => {
                    let _ = self.record_machine.handle(
                        RecordEvent::GrantTemporaryUnlock { hwnd, rule_id },
                        &self.privacy_engine,
                        self.config.privacy.auto_shield_on_title_change,
                    );
                }
                UiCommand::OpenSavedRecordingFolder => {
                    let saved = self
                        .hud
                        .model_mut()
                        .last_saved_path
                        .clone()
                        .or_else(|| self.last_saved_recording.clone());
                    if let Some(path) = saved.as_ref().filter(|p| p.exists()) {
                        shell_select_in_explorer(path, self.hud.main_hwnd());
                    } else {
                        let dir = resolve_output_dir(&self.config.recording.output_dir);
                        let _ = std::fs::create_dir_all(&dir);
                        shell_open(&dir, self.hud.main_hwnd());
                    }
                    self.saved_banner_expires_at = None;
                    self.last_saved_recording = None;
                    self.sync_ui_record_state();
                    self.hud.invalidate_all();
                }
                UiCommand::PickRecordOutputDir => {
                    let initial = resolve_output_dir(&self.config.recording.output_dir);
                    if let Some(dir) =
                        pick_folder_dialog(self.hud.main_hwnd().0 as isize, Some(&initial))
                    {
                        let mut next_cfg = self.config.clone();
                        next_cfg.recording.output_dir = dir.to_string_lossy().into_owned();
                        self.hud
                            .model_mut()
                            .busy_keys
                            .insert("save_config".to_string());
                        self.hud.invalidate_all();
                        self.dispatch_save_config(next_cfg, "save_config");
                    }
                    self.handle_win_hooks();
                    self.handle_record_events();
                }
                UiCommand::OpenRecordOutputDir => {
                    let dir = resolve_output_dir(&self.config.recording.output_dir);
                    let _ = std::fs::create_dir_all(&dir);
                    shell_open(&dir, self.hud.main_hwnd());
                }
                UiCommand::ToggleHdmi => {
                    self.toggle_hdmi();
                }
                UiCommand::SetHdmiTopmost(topmost) => {
                    self.set_hdmi_topmost(topmost);
                }
                UiCommand::ToggleTeams => {
                    self.toggle_teams();
                }
                UiCommand::ToggleExpanded => {
                    if self.hud.is_expanded() {
                        self.reconcile_real_state(true);
                    } else {
                        self.persist_pill_position_if_changed();
                    }
                }
                UiCommand::TuckTeams => {
                    if let Some(gpu) = &self.gpu {
                        if let Some(teams) = &gpu.teams_sink {
                            teams.tuck_behind();
                        }
                    }
                }
                UiCommand::SaveConfig(next_cfg) => {
                    forward_mic_before_save(self.active_recorder.as_ref(), &next_cfg);
                    self.dispatch_save_config(next_cfg, "save_config");
                }
                UiCommand::SetAutostart(enabled) => {
                    self.dispatch_set_autostart(enabled);
                }
                UiCommand::RebindHotkey { action, chord } => {
                    self.rebind_hotkey(&action, &chord);
                }
                UiCommand::ReloadRealState => {
                    self.drain_worker_results();
                    self.handle_win_hooks();
                    self.handle_record_events();
                    self.reconcile_real_state(false);
                }
                UiCommand::RestoreMinimizedWindow(hwnd) => {
                    win_platform::restore_window(hwnd);
                }
            }
        }
    }

    fn handle_frame_ready(&mut self) {
        let state_snapshot = self.stage.state().clone();
        let StageState::Live(layout) = state_snapshot else {
            // Fail-closed: drain any queued frames without keeping or displaying them when not Live.
            if let Some(gpu) = &mut self.gpu {
                let _ = gpu.wgc.frame_slot(SlotId::A).take_latest();
                let _ = gpu.wgc.frame_slot(SlotId::B).take_latest();
            }
            return;
        };

        let Some(gpu) = &mut self.gpu else {
            return;
        };

        let live_hwnd = |s: &SlotState| (s.feed == SlotFeed::Live).then_some(s.hwnd);
        let (a_live, b_live) = match &layout {
            LiveLayout::Single(a) => (live_hwnd(a), None),
            LiveLayout::Split { a, b, .. } => (live_hwnd(a), live_hwnd(b)),
        };

        let now = Instant::now();
        let mut got_new_frame = false;
        if let Some(frame_a) = gpu.wgc.frame_slot(SlotId::A).take_latest() {
            if let Some(hwnd) = a_live {
                if frame_a.large_change {
                    note_motion(&mut self.source_motion, hwnd, now);
                }
                gpu.latest_frames[0] = Some(frame_a);
                got_new_frame = true;
            }
        }
        if let Some(frame_b) = gpu.wgc.frame_slot(SlotId::B).take_latest() {
            if let Some(hwnd) = b_live {
                if frame_b.large_change {
                    note_motion(&mut self.source_motion, hwnd, now);
                }
                gpu.latest_frames[1] = Some(frame_b);
                got_new_frame = true;
            }
        }

        if got_new_frame {
            self.sync_teams_native_size_if_needed();
            self.present_active_sinks(false);
            self.refresh_pip_preview();
        }
    }

    fn handle_item_closed(&mut self, slot_idx: usize, closed_hwnd_raw: isize) {
        let Some(closed_hwnd) =
            should_accept_item_closed(self.stage.state(), slot_idx, closed_hwnd_raw)
        else {
            tracing::debug!(
                slot_idx,
                closed_hwnd = closed_hwnd_raw as usize as u64,
                "ignored_stale_wgc_item_closed"
            );
            return;
        };

        tracing::info!(slot_idx, hwnd = closed_hwnd.0, "wgc_capture_item_closed");
        self.handle_stage_event(StageEvent::WindowClosed(closed_hwnd));
    }

    fn handle_win_hooks(&mut self) {
        let mut events = Vec::new();
        while let Ok(ev) = self.win_hook_rx.try_recv() {
            events.push(ev);
        }

        for ev in events {
            match ev {
                WinHookEvent::NameChanged(hwnd) => {
                    self.check_title_now_if_watched(hwnd);
                    self.check_record_title_now(hwnd);
                }
                WinHookEvent::ForegroundChanged(hwnd) => {
                    let previous = self.last_foreground.replace(hwnd);
                    self.handle_parked_source_activated(hwnd, previous);
                    self.foreground_gone_since = None;
                    self.foreground_new_since = Some(Instant::now());
                    self.keep_active_window_off_projector();
                    self.sync_cursor_fence();
                    self.force_update_cursor_guard();
                }
                lifecycle_ev => {
                    if let WinHookEvent::Destroyed(hwnd) = lifecycle_ev {
                        if self.record_machine.active_hwnd() == Some(hwnd) {
                            self.handle_record_event(RecordEvent::WindowClosed(hwnd));
                        }
                    }
                    if let Some(stage_ev) =
                        filter_tracked_win_hook_event(self.stage.state(), lifecycle_ev)
                    {
                        self.handle_stage_event(stage_ev);
                    }
                }
            }
        }
    }

    fn check_title_now_if_watched(&mut self, hwnd: WindowId) {
        let Some(watched) = self
            .tracked_watched_windows()
            .into_iter()
            .find(|w| w.hwnd == hwnd)
        else {
            return;
        };

        if matches!(self.stage.state(), StageState::Live(_))
            && self.config.privacy.auto_shield_on_title_change
        {
            let gate_a = self.gpu.as_ref().map(|g| g.wgc.gate(SlotId::A));
            let gate_b = self.gpu.as_ref().map(|g| g.wgc.gate(SlotId::B));
            let trigger = self.watchdog.check_window_now(
                &watched,
                &self.privacy_engine,
                self.stage.grants(),
                || {
                    if let Some(g) = &gate_a {
                        g.set_accepting(false);
                    }
                    if let Some(g) = &gate_b {
                        g.set_accepting(false);
                    }
                },
            );
            if let Some(trigger) = trigger {
                self.process_watchdog_trigger(&watched.process_name, trigger);
                return;
            }
        }

        if let Some(new_title) = get_window_title(hwnd) {
            if stored_slot_title(self.stage.state(), hwnd).as_deref() != Some(new_title.as_str()) {
                self.handle_stage_event(StageEvent::TitleChanged { hwnd, new_title });
            }
        }
    }

    fn process_watchdog_trigger(
        &mut self,
        process_name: &str,
        trigger: win_platform::WatchdogTrigger,
    ) {
        let matched_rule = match trigger.decision {
            PrivacyDecision::Blocked { rule_id, .. } => Some(rule_id),
            PrivacyDecision::Allowed => None,
        };
        let safe = PiiSafeWindowLog::from_window(
            trigger.hwnd,
            process_name,
            &trigger.new_title,
            matched_rule,
        );
        log_pii_safe_window("title_watchdog_auto_shield", &safe);

        self.auto_resume_safe_since = None;
        self.handle_stage_event(StageEvent::TitleChanged {
            hwnd: trigger.hwnd,
            new_title: trigger.new_title,
        });
    }

    fn handle_teams_close_requested(&mut self) {
        let is_live = matches!(self.stage.state(), StageState::Live(_));
        let cmds = self
            .hud
            .model_mut()
            .handle(UiEvent::TeamsStageCloseRequested { is_live }, &[]);
        if is_live && matches!(self.hud.model().dialog, DialogState::CloseTeamsConfirm) {
            // Just the question, over the Meet window: no full window to collapse afterwards.
            let anchor = self
                .gpu
                .as_ref()
                .and_then(|g| g.teams_sink.as_ref())
                .map_or(0, |t| t.hwnd());
            self.hud.show_dialog(anchor);
            self.hud.invalidate_all();
        }
        if !cmds.is_empty() {
            self.execute_ui_commands(cmds);
        }
    }

    fn handle_worker_done(&mut self) {
        if self.drain_worker_results() {
            self.hud.invalidate_all();
        }
    }

    fn drain_worker_results(&mut self) -> bool {
        let mut results = Vec::new();
        if let Some(worker) = &self.worker {
            while let Ok(res) = worker.try_recv() {
                results.push(res);
            }
        }
        if results.is_empty() {
            return false;
        }

        for res in results {
            match res {
                WorkerResult::ConfigSaved { key, result } => match result {
                    Ok(saved_cfg) => {
                        self.apply_config_update(saved_cfg, true);
                        let cmds = self.hud.model_mut().handle(
                            UiEvent::WorkerCompleted {
                                key,
                                ok: true,
                                message: None,
                            },
                            &[],
                        );
                        self.execute_ui_commands(cmds);
                    }
                    Err(err) => {
                        tracing::error!(key = %key, error = %err, "worker_save_config_failed");
                        let cmds = self.hud.model_mut().handle(
                            UiEvent::WorkerCompleted {
                                key,
                                ok: false,
                                message: Some(err),
                            },
                            &[],
                        );
                        self.execute_ui_commands(cmds);
                    }
                },
                WorkerResult::AutostartUpdated {
                    enabled,
                    config,
                    error,
                } => {
                    if let Some(cfg) = config {
                        self.apply_config_update(cfg, true);
                    } else {
                        self.config.general.start_with_windows = enabled;
                        self.hud.model_mut().config.general.start_with_windows = enabled;
                    }
                    let ok = error.is_none();
                    if let Some(ref err) = error {
                        tracing::error!(error = %err, "worker_set_autostart_failed");
                    }
                    let cmds = self.hud.model_mut().handle(
                        UiEvent::WorkerCompleted {
                            key: "autostart".to_string(),
                            ok,
                            message: error,
                        },
                        &[],
                    );
                    self.execute_ui_commands(cmds);
                }
                WorkerResult::WindowListRefreshed(entries) => {
                    self.apply_refreshed_window_list(entries);
                }
            }
        }
        true
    }

    fn handle_display_change(&mut self) {
        self.monitors = enumerate_monitors();
        self.hud.model_mut().monitors = self.monitors.clone();

        let target_monitor =
            pick_hdmi_monitor(&self.monitors, &self.config.general.preferred_hdmi_device).cloned();

        let current_hdmi_mon = self.gpu.as_ref().and_then(|g| g.hdmi_monitor.clone());
        if let Some(current_mon) = current_hdmi_mon {
            match target_monitor {
                None => {
                    tracing::info!("hdmi_monitor_disconnected_detaching_sink");
                    self.detach_hdmi();
                }
                Some(mon) if !same_hdmi_geometry(&current_mon, &mon) => {
                    tracing::info!(
                        device = %mon.device_name,
                        width = mon.width,
                        height = mon.height,
                        "hdmi_monitor_changed_reattaching_sink"
                    );
                    self.attach_hdmi_to_monitor(&mon);
                }
                Some(_) => {}
            }
        } else if self.config.general.auto_attach_hdmi || self.hdmi_wait.is_some() {
            if let Some(mon) = target_monitor {
                tracing::info!(
                    device = %mon.device_name,
                    width = mon.width,
                    height = mon.height,
                    "hdmi_monitor_hotplugged_attaching_sink"
                );
                self.attach_hdmi_to_monitor(&mon);
            }
        }

        // The corners a parked source may use changed with the displays.
        self.parked_sources.retain_mut(|parked| {
            let still_parked = parked.park();
            if !still_parked {
                parked.put_away();
            }
            still_parked
        });
        self.hud.invalidate_all();
    }

    fn handle_timer_tick(&mut self) {
        let now = Instant::now();
        self.ensure_tray(now);

        if self.drain_worker_results() {
            self.hud.invalidate_all();
        }
        self.handle_win_hooks();
        self.handle_record_events();
        if self.quit_requested {
            return;
        }

        if self.recovery.is_some() {
            self.tick_recording(now);
            self.tick_device_recovery(now);
            self.sync_timer_interval();
            return;
        }

        self.poll_hotkeys();
        if self.quit_requested {
            return;
        }

        if matches!(self.stage.state(), StageState::Live(_)) {
            self.handle_frame_ready();
        }

        if let Some(new_vis) = self.cursor_guard.poll_if_due(
            now,
            self.config.stage.show_cursor_when_live,
            self.config.stage.smart_cursor_privacy,
            &self.stage.active_live_hwnds(),
        ) {
            self.apply_cursor_to_wgc(new_vis);
        }

        let watched = self.tracked_watched_windows();
        if !watched.is_empty() {
            if matches!(self.stage.state(), StageState::Live(_))
                && self.config.privacy.auto_shield_on_title_change
            {
                let gate_a = self.gpu.as_ref().map(|g| g.wgc.gate(SlotId::A));
                let gate_b = self.gpu.as_ref().map(|g| g.wgc.gate(SlotId::B));
                let triggers = self.watchdog.poll_fallback_if_due(
                    now,
                    &watched,
                    &self.privacy_engine,
                    self.stage.grants(),
                    |_id| {
                        if let Some(g) = &gate_a {
                            g.set_accepting(false);
                        }
                        if let Some(g) = &gate_b {
                            g.set_accepting(false);
                        }
                    },
                );
                for trigger in triggers {
                    let proc_name = watched
                        .iter()
                        .find(|w| w.hwnd == trigger.hwnd)
                        .map(|w| w.process_name.as_str())
                        .unwrap_or("");
                    self.process_watchdog_trigger(proc_name, trigger);
                }
            }

            let due_sync = self.last_nonlive_title_poll.is_none_or(|prev| {
                now.saturating_duration_since(prev) >= Duration::from_millis(250)
            });
            if due_sync {
                self.last_nonlive_title_poll = Some(now);
                for item in &watched {
                    if let Some(new_title) = get_window_title(item.hwnd) {
                        if stored_slot_title(self.stage.state(), item.hwnd).as_deref()
                            != Some(new_title.as_str())
                        {
                            self.handle_stage_event(StageEvent::TitleChanged {
                                hwnd: item.hwnd,
                                new_title,
                            });
                        }
                    }
                }
            }
        }

        // Catch dead captured windows even if WGC/WinEvent missed an abnormal exit.
        let mut dead_hwnds = Vec::new();
        for hwnd in self.tracked_stage_hwnds() {
            if !is_window_alive(hwnd) {
                dead_hwnds.push(hwnd);
            }
        }
        for hwnd in dead_hwnds {
            self.handle_stage_event(StageEvent::WindowClosed(hwnd));
        }

        self.sync_hidden_sources(now);
        self.sync_parked_sources();
        // A window reopened from minimized becomes active before it is back on its display.
        if let Some(since) = self.foreground_new_since {
            self.keep_active_window_off_projector();
            if now.saturating_duration_since(since) > Duration::from_secs(1) {
                self.foreground_new_since = None;
            }
        }
        self.sync_cursor_fence();
        self.check_hdmi_wait(now);
        self.check_auto_resume_after_shield(now);
        self.tick_recording(now);
        self.refresh_pip_preview();
        self.release_gpu_if_idle(now);
        self.sync_timer_interval();
    }

    /// Creates the GPU pipeline on first need and returns whether one exists. Fails (and
    /// leaves the caller's GPU work skipped) while a device recovery is in progress.
    fn ensure_gpu(&mut self) -> bool {
        if self.gpu.is_some() {
            return true;
        }
        if self.recovery.is_some() {
            return false;
        }
        let started = Instant::now();
        match GpuPipeline::new(self.controller.hwnd_raw()) {
            Ok(gpu) => {
                self.gpu = Some(gpu);
                self.gpu_idle_since = None;
                self.sync_curtain_overlay();
                tracing::info!(
                    elapsed_ms = started.elapsed().as_millis() as u64,
                    "gpu_pipeline_created"
                );
                self.gpu.is_some()
            }
            Err(err) => {
                tracing::error!(error = %err, "gpu_pipeline_create_failed");
                false
            }
        }
    }

    /// Drops the GPU pipeline after `GPU_IDLE_RELEASE` in Standby with no sink and no
    /// PiP preview, so an idle ShareStage holds no D3D11 device.
    fn release_gpu_if_idle(&mut self, now: Instant) {
        let Some(gpu) = &self.gpu else {
            self.gpu_idle_since = None;
            return;
        };
        let needed = self.recovery.is_some()
            || stage_needs_gpu(self.stage.state())
            || gpu.hdmi_sink.is_some()
            || gpu.teams_sink.is_some()
            || self.hud.is_pip_visible();
        let (since, release) = gpu_idle_step(needed, self.gpu_idle_since, now);
        self.gpu_idle_since = since;
        if release {
            self.gpu = None;
            tracing::info!("gpu_pipeline_released_idle");
        }
    }

    fn poll_hotkeys(&mut self) {
        while let Some(action) = self.hotkeys.poll_action() {
            match action {
                HotkeyAction::QuickSwitcher => {
                    self.hud.open_switcher();
                    self.request_window_list_refresh();
                }
                HotkeyAction::ToggleFreeze => {
                    self.handle_stage_event(StageEvent::ToggleFreeze);
                }
                HotkeyAction::ToggleCurtain => {
                    self.handle_stage_event(StageEvent::ToggleCurtain);
                }
                HotkeyAction::ToggleHdmi => {
                    self.toggle_hdmi();
                }
                HotkeyAction::ToggleTeamsStage => {
                    self.toggle_teams();
                }
                HotkeyAction::ToggleSplit => match self.stage.state() {
                    StageState::Live(LiveLayout::Split { .. }) => {
                        self.handle_stage_event(StageEvent::RemoveSecondary);
                    }
                    _ => {
                        self.hud.open_switcher();
                        self.request_window_list_refresh();
                    }
                },
                HotkeyAction::ResumeShield => {
                    self.handle_stage_event(StageEvent::RequestResume {
                        allow_temporary_grant: false,
                    });
                }
                HotkeyAction::ToggleRecord => {
                    match plan_toggle_record_action(self.record_machine.state()) {
                        ToggleRecordOutcome::OpenSwitcher => {
                            self.hud.open_switcher_in_mode(SwitcherMode::Record);
                            self.request_window_list_refresh();
                        }
                        ToggleRecordOutcome::StopRecording => {
                            self.stop_recording_requested();
                        }
                        ToggleRecordOutcome::IgnoreFinalizing => {}
                    }
                }
            }
        }
    }

    fn handle_stage_event(&mut self, mut event: StageEvent) {
        if let StageEvent::WindowRestored(hwnd) = event {
            if matches!(self.stage.state(), StageState::Live(_)) {
                self.check_title_now_if_watched(hwnd);
            }
        }
        sync_titles_before_stage_event(
            &mut self.stage,
            &self.privacy_engine,
            &mut event,
            get_window_title,
        );
        if let StageEvent::SelectPrimary { hwnd, .. } | StageEvent::SelectSecondary { hwnd, .. } =
            &event
        {
            self.bring_back_parked_source(*hwnd);
        }
        let minimized = match event {
            StageEvent::WindowMinimized(hwnd) => Some(hwnd),
            _ => None,
        };
        let prev_state = self.stage.state().clone();
        let is_select = matches!(
            event,
            StageEvent::SelectPrimary { .. } | StageEvent::SelectSecondary { .. }
        );
        let may_show_on_projector = is_select || matches!(event, StageEvent::WindowRestored(_));

        // Detect Slot A closing (or being hidden) in Split BEFORE mutating StageMachine so
        // freeze/frame promotion stays exact.
        let split_promotion = match (&event, self.stage.state()) {
            (
                StageEvent::WindowClosed(closed_hwnd) | StageEvent::HideWindow(closed_hwnd),
                StageState::Live(LiveLayout::Split { a, b, .. })
                | StageState::Curtain {
                    previous: Some(LiveLayout::Split { a, b, .. }),
                }
                | StageState::AutoShielded {
                    previous: LiveLayout::Split { a, b, .. },
                    ..
                },
            ) if a.hwnd == *closed_hwnd => Some((
                b.feed == SlotFeed::SoftFrozen,
                self.gpu.as_ref().and_then(|g| g.latest_frames[1].clone()),
            )),
            (
                StageEvent::WindowClosed(closed_hwnd) | StageEvent::HideWindow(closed_hwnd),
                StageState::Frozen {
                    previous: LiveLayout::Split { a, .. },
                    ..
                },
            ) if a.hwnd == *closed_hwnd => Some((
                true,
                self.gpu.as_ref().and_then(|g| g.latest_frames[1].clone()),
            )),
            _ => None,
        };

        let log_meta = stage_event_log_meta(&event);
        let effects = self.stage.handle(event, &self.privacy_engine);
        if let Some((label, hwnd, proc_name, title)) = log_meta {
            let safe = PiiSafeWindowLog::from_window(hwnd, &proc_name, &title, None);
            log_pii_safe_window(label, &safe);
        }

        let mut need_render = false;
        let mut device_removed = false;
        let mut failed_slot_a: Option<(WindowId, bool)> = None;
        let mut failed_slot_b = false;

        for effect in effects {
            match effect {
                StageEffect::StopCapture { slot } => {
                    if let Some(gpu) = &mut self.gpu {
                        gpu.wgc.stop_slot(slot);
                        gpu.latest_frames[WgcCaptureManager::slot_index(slot)] = None;
                    }
                }
                StageEffect::StartCapture { slot, hwnd } => {
                    // A window the user just picked comes to the front (restored if
                    // minimized) so they can work in it right away. The switcher is
                    // still foreground here, so Windows allows the activation.
                    if is_select {
                        restore_window(hwnd);
                        // The Meet window goes back behind it (still captured by Meet).
                        if let Some(teams) = self.gpu.as_ref().and_then(|g| g.teams_sink.as_ref()) {
                            teams.tuck_behind();
                        }
                    }
                    let cursor_on = self.cursor_enabled_for_current_state();
                    self.ensure_gpu();
                    if let Some(gpu) = &mut self.gpu {
                        let idx = WgcCaptureManager::slot_index(slot);
                        gpu.latest_frames[idx] = None;
                        if let Err(err) = gpu.wgc.start_slot(slot, hwnd, cursor_on) {
                            let elevated = matches!(err, WgcError::AccessDeniedElevated);
                            tracing::warn!(
                                slot = ?slot,
                                hwnd = hwnd.0,
                                elevated,
                                error = %err,
                                "wgc_start_slot_failed"
                            );
                            match slot {
                                SlotId::A => failed_slot_a = Some((hwnd, elevated)),
                                SlotId::B => failed_slot_b = true,
                            }
                            if elevated {
                                self.hud.model_mut().status_banner =
                                    Some(strings::ERR_ELEVATED_WINDOW.get().to_string());
                            }
                        }
                    } else if self.recovery.is_none() {
                        // No GPU could be created for this pick: roll the stage back
                        // instead of showing Live with nothing captured.
                        match slot {
                            SlotId::A => failed_slot_a = Some((hwnd, false)),
                            SlotId::B => failed_slot_b = true,
                        }
                    }
                }
                StageEffect::SetGate { slot, accepting } => {
                    if let Some(gpu) = &mut self.gpu {
                        gpu.wgc.gate(slot).set_accepting(accepting);
                    }
                }
                StageEffect::SnapshotFreeze { slot } => {
                    if let Some(gpu) = &mut self.gpu {
                        let idx = WgcCaptureManager::slot_index(slot);
                        if let Some(fresh) = gpu.wgc.frame_slot(slot).take_latest() {
                            gpu.latest_frames[idx] = Some(fresh);
                        }
                        if let Some(frame) = &gpu.latest_frames[idx] {
                            match gpu.compositor.snapshot_slot_freeze(
                                &gpu.d3d,
                                slot,
                                &frame.texture,
                                (frame.width, frame.height),
                            ) {
                                Ok(()) => {}
                                Err(RenderError::DeviceRemoved) => {
                                    device_removed = true;
                                    break;
                                }
                                Err(err) => {
                                    tracing::warn!(slot = ?slot, error = %err, "snapshot_slot_freeze_failed");
                                }
                            }
                        }
                    }
                }
                StageEffect::ClearFreezeTextures => {
                    if let Some(gpu) = &mut self.gpu {
                        gpu.compositor.clear_freeze();
                    }
                }
                StageEffect::PromptUnlockConfirm {
                    hwnd,
                    rule_id,
                    label,
                } => {
                    let app_name = self.resolve_app_name_for_dialog(hwnd, &label);
                    let resume_shield =
                        matches!(self.stage.state(), StageState::AutoShielded { .. });
                    self.hud.model_mut().dialog = DialogState::UnlockConfirm {
                        hwnd,
                        rule_id,
                        app_name,
                        rule_label: label,
                        resume_shield,
                        for_recording: false,
                    };
                    self.hud.show_control_center();
                }
                StageEffect::RenderNow => {
                    need_render = true;
                }
            }
        }

        if let Some((promoted_b_frozen, promoted_frame)) = split_promotion {
            if let Some(gpu) = &mut self.gpu {
                if promoted_b_frozen {
                    gpu.compositor.promote_freeze_b_to_a();
                } else {
                    gpu.compositor.clear_freeze();
                }
                if gpu.latest_frames[0].is_none() {
                    gpu.latest_frames[0] = promoted_frame;
                }
            }
        }

        if device_removed {
            self.begin_device_recovery();
            return;
        }

        // Fail-closed rollback if WGC rejected capture start (e.g., elevated admin target window).
        if let Some((hwnd, _)) = failed_slot_a {
            let rollback = self
                .stage
                .handle(StageEvent::WindowClosed(hwnd), &self.privacy_engine);
            self.apply_simple_rollback_effects(rollback);
            need_render = true;
        } else if failed_slot_b {
            let rollback = self
                .stage
                .handle(StageEvent::RemoveSecondary, &self.privacy_engine);
            self.apply_simple_rollback_effects(rollback);
            need_render = true;
        }

        if !matches!(self.stage.state(), StageState::AutoShielded { .. }) {
            self.auto_resume_safe_since = None;
        }

        if entered_standby_or_shield(&prev_state, self.stage.state()) {
            self.hud.set_pip_frame(None);
            if let Some(gpu) = &mut self.gpu {
                gpu.pip.reset_priming();
            }
        }

        if may_show_on_projector {
            self.keep_sources_off_projector();
        }
        if let Some(hwnd) = minimized {
            let playing = self
                .source_motion
                .iter()
                .any(|(id, motion)| *id == hwnd && motion.was_playing(Instant::now()));
            self.playing_minimized.retain(|id| *id != hwnd);
            if playing {
                self.playing_minimized.push(hwnd);
            }
            self.park_minimized_sources();
        }

        self.sync_hook_filter();
        self.sync_ui_stage_state();
        self.force_update_cursor_guard();
        self.sync_tray_tooltip();
        self.sync_timer_interval();

        if need_render {
            self.sync_teams_native_size_if_needed();
            let immediate = !matches!(self.stage.state(), StageState::Live(_));
            self.present_active_sinks(immediate);
            self.refresh_pip_preview();
        }
        self.hud.invalidate_all();
    }

    fn apply_simple_rollback_effects(&mut self, effects: Vec<StageEffect>) {
        let Some(gpu) = &mut self.gpu else {
            return;
        };
        for effect in effects {
            match effect {
                StageEffect::StopCapture { slot } => {
                    gpu.wgc.stop_slot(slot);
                    gpu.latest_frames[WgcCaptureManager::slot_index(slot)] = None;
                }
                StageEffect::SetGate { slot, accepting } => {
                    gpu.wgc.gate(slot).set_accepting(accepting);
                }
                StageEffect::ClearFreezeTextures => {
                    gpu.compositor.clear_freeze();
                }
                _ => {}
            }
        }
    }

    fn toggle_hdmi(&mut self) {
        let active = self.gpu.as_ref().is_some_and(|g| g.hdmi_sink.is_some());
        if active {
            self.detach_hdmi();
        } else if let Some(mon) =
            pick_hdmi_monitor(&self.monitors, &self.config.general.preferred_hdmi_device).cloned()
        {
            self.attach_hdmi_to_monitor(&mon);
        } else if self.hdmi_wait.take().is_some() {
            tracing::info!("hdmi_waiting_cancelled");
            self.set_hdmi_waiting(false);
        } else {
            // Not plugged in yet, or mirrored or switched off in Windows: on as soon as it shows.
            tracing::info!(
                monitor_count = self.monitors.len(),
                "hdmi_waiting_for_display"
            );
            self.hdmi_wait = Some(HdmiWait::default());
            self.set_hdmi_waiting(true);
            self.check_hdmi_wait(Instant::now());
        }
        self.hud.invalidate_all();
    }

    fn set_hdmi_waiting(&mut self, waiting: bool) {
        let model = self.hud.model_mut();
        // The switch in the UI is on or off by itself on a click: it follows what is really on.
        model.hdmi_enabled = false;
        model.hdmi_waiting = waiting;
        clear_hdmi_waiting_notice(model);
        if waiting {
            let notice = strings::NOTICE_HDMI_WAITING.get().to_string();
            model.output_notice = Some(notice.clone());
            model.status_banner = Some(notice);
        }
    }

    /// While HDMI waits for its display: Windows says nothing when a projector is plugged in and
    /// it keeps to "PC screen only" or mirrors, so look, and switch it to Extend once per plug-in.
    /// The display change that follows attaches HDMI; a display that is listed already is not
    /// left waiting for one, as it can come too early or be missed.
    fn check_hdmi_wait(&mut self, now: Instant) {
        let Some(wait) = &mut self.hdmi_wait else {
            return;
        };
        if !wait.look_is_due(now) {
            return;
        }
        let listed = pick_hdmi_monitor(
            &enumerate_monitors(),
            &self.config.general.preferred_hdmi_device,
        )
        .is_some();
        match wait.next_step(listed, connected_display_count()) {
            HdmiWaitStep::Attach => self.handle_display_change(),
            HdmiWaitStep::Extend => {
                tracing::info!("hdmi_switching_windows_to_extend");
                std::thread::spawn(extend_displays);
            }
            HdmiWaitStep::Keep => {}
        }
    }

    fn attach_hdmi_to_monitor(&mut self, monitor: &MonitorInfo) {
        self.detach_hdmi();
        match self.try_attach_hdmi_to_monitor(monitor) {
            Ok(()) => {}
            Err(RenderError::DeviceRemoved) => {
                self.begin_device_recovery();
            }
            Err(err) => {
                tracing::error!(error = %err, "hdmi_sink_create_failed");
                self.hud.model_mut().hdmi_enabled = false;
            }
        }
    }

    fn try_attach_hdmi_to_monitor(&mut self, monitor: &MonitorInfo) -> Result<(), RenderError> {
        self.ensure_gpu();
        let topmost = self.hdmi_topmost;
        let Some(gpu) = &mut self.gpu else {
            return Ok(());
        };
        let sink = HdmiSink::create(&gpu.d3d, monitor, topmost)?;
        register_sink_hwnd(&self.sink_hwnds, sink.hwnd());
        gpu.hdmi_sink = Some(sink);
        gpu.hdmi_monitor = Some(monitor.clone());
        self.hdmi_wait = None;
        let model = self.hud.model_mut();
        model.hdmi_enabled = true;
        model.hdmi_waiting = false;
        clear_hdmi_waiting_notice(model);
        model.output_notice = None;
        if !self.try_present_active_sinks(true) {
            return Err(RenderError::DeviceRemoved);
        }
        // Only now, so the audience sees the stage instead of the window leaving.
        self.keep_sources_off_projector();
        self.keep_active_window_off_projector();
        self.sync_cursor_fence();
        self.park_minimized_sources();
        Ok(())
    }

    fn has_output(&self) -> bool {
        self.gpu
            .as_ref()
            .is_some_and(|g| g.hdmi_sink.is_some() || g.teams_sink.is_some())
    }

    /// While HDMI or Meet is on, keeps videos the user minimized playing by parking their window
    /// at a screen corner. The window then counts as restored, which makes the stage live again.
    /// Any other source is left minimized: its held picture is the same one.
    fn park_minimized_sources(&mut self) {
        if !self.has_output() {
            return;
        }
        for hwnd in soft_minimized_hwnds(self.stage.state()) {
            if !is_window_minimized(hwnd) {
                continue;
            }
            if let Some(i) = self.parked_sources.iter().position(|p| p.id() == hwnd) {
                if !self.parked_sources[i].park() {
                    self.parked_sources.remove(i).put_away();
                }
                continue;
            }
            if !self.playing_minimized.contains(&hwnd) || self.unparkable.contains(&hwnd) {
                continue;
            }
            let Some((_, spot)) = self.source_spots.iter().find(|(id, _)| *id == hwnd) else {
                continue;
            };
            match park_minimized_window(hwnd, *spot) {
                Some(parked) => {
                    tracing::info!("minimized_source_parked");
                    self.parked_sources.push(parked);
                }
                None => tracing::info!("minimized_source_not_parked"),
            }
        }
    }

    /// The user went back to a parked source: return it to its place. When Windows only picked it
    /// because the active window was closed or minimized, pass the focus on instead.
    fn handle_parked_source_activated(&mut self, hwnd: WindowId, previous: Option<WindowId>) {
        if !self.parked_sources.iter().any(|p| p.id() == hwnd) {
            return;
        }
        let previous_gone = previous.is_some_and(|p| p != hwnd && is_window_gone(p));
        let picked_by_windows =
            windows_picked_next(previous_gone, self.foreground_gone_since, Instant::now());
        if picked_by_windows && focus_next_app_window(hwnd.0 as isize) {
            return;
        }
        self.bring_back_parked_source(hwnd);
    }

    fn bring_back_parked_source(&mut self, hwnd: WindowId) {
        if let Some(i) = self.parked_sources.iter().position(|p| p.id() == hwnd) {
            self.parked_sources.remove(i).bring_back();
        }
    }

    /// Treats a source its app hid (closed to the tray, or put away with the tabbed frame it is
    /// in) like a minimized one. Windows tells nobody, and its picture stands still from then on.
    fn sync_hidden_sources(&mut self, now: Instant) {
        let sources = self.tracked_stage_hwnds();
        self.hidden_sources.keep_only(&sources);
        for hwnd in sources {
            match self.hidden_sources.look(hwnd, is_window_hidden(hwnd), now) {
                Some(HiddenChange::Hidden) => {
                    tracing::info!("presented_window_hidden_by_its_app");
                    self.handle_stage_event(StageEvent::WindowMinimized(hwnd));
                }
                // Back but minimized: the event for that comes when it is restored.
                Some(HiddenChange::Shown) if !is_window_minimized(hwnd) => {
                    self.handle_stage_event(StageEvent::WindowRestored(hwnd));
                }
                _ => {}
            }
        }
    }

    /// Remembers where the sources are, and minimizes for real those parked for nothing: no
    /// output is on, they are no longer presented, or they do not stay parked.
    fn sync_parked_sources(&mut self) {
        let sources = self.tracked_stage_hwnds();
        if self.last_foreground.is_some_and(is_window_gone) {
            self.foreground_gone_since.get_or_insert_with(Instant::now);
        } else {
            self.foreground_gone_since = None;
        }
        if !self.parked_sources.is_empty() {
            let has_output = self.has_output();
            let unparkable = &mut self.unparkable;
            self.parked_sources.retain(|parked| {
                if !has_output || !sources.contains(&parked.id()) {
                    parked.put_away();
                    return false;
                }
                if !parked.has_left() {
                    return true;
                }
                // It went back by itself. Not the user: activating it takes it off this list first.
                tracing::info!("minimized_source_does_not_stay_parked");
                unparkable.push(parked.id());
                parked.put_away();
                false
            });
        }
        self.source_spots.retain(|(id, _)| sources.contains(id));
        self.source_motion.retain(|(id, _)| sources.contains(id));
        self.playing_minimized.retain(|id| sources.contains(id));
        self.unparkable.retain(|id| sources.contains(id));
        for hwnd in sources {
            if self.parked_sources.iter().any(|p| p.id() == hwnd) {
                continue;
            }
            if let Some(spot) = window_spot(hwnd) {
                self.source_spots.retain(|(id, _)| *id != hwnd);
                self.source_spots.push((hwnd, spot));
            }
        }
    }

    /// The projector while the HDMI stage covers everything on it.
    fn covered_projector(&self) -> Option<MonitorInfo> {
        if !self.hdmi_topmost {
            return None;
        }
        let gpu = self.gpu.as_ref()?;
        gpu.hdmi_sink.as_ref()?;
        gpu.hdmi_monitor.clone()
    }

    /// Holds the mouse on the user's own displays while the stage covers the projector.
    fn sync_cursor_fence(&mut self) {
        match self.covered_projector() {
            Some(projector) => self.cursor_fence.hold(&self.monitors, &projector),
            None => self.cursor_fence.release(),
        }
    }

    /// Brings the window the user switches to over from the projector, where the stage hides it
    /// and the mouse does not go.
    fn keep_active_window_off_projector(&mut self) {
        let (Some(hwnd), Some(projector)) = (self.last_foreground, self.covered_projector()) else {
            return;
        };
        let Some(main) = self.monitors.iter().find(|m| m.is_primary) else {
            return;
        };
        if is_app_window(hwnd)
            && get_window_pid(hwnd) != Some(std::process::id())
            && move_window_between_monitors(hwnd, &projector, main)
        {
            tracing::info!(hwnd = hwnd.0, "active_window_moved_off_projector");
        }
    }

    /// While HDMI is on, moves a presented window that sits on the projector to the main display:
    /// the stage covers it there, out of the user's reach.
    fn keep_sources_off_projector(&mut self) {
        let Some(projector) = self.gpu.as_ref().and_then(|g| g.hdmi_monitor.clone()) else {
            return;
        };
        let Some(main) = self.monitors.iter().find(|m| m.is_primary).cloned() else {
            return;
        };
        let (primary, secondary) = active_primary_secondary_hwnds(self.stage.state());
        let mut moved = false;
        for hwnd in [primary, secondary].into_iter().flatten() {
            moved |= move_window_between_monitors(hwnd, &projector, &main);
        }
        if moved {
            tracing::info!("presented_window_moved_off_projector");
            let notice = strings::NOTICE_SOURCE_MOVED.get().to_string();
            let model = self.hud.model_mut();
            model.output_notice = Some(notice.clone());
            model.status_banner = Some(notice);
        }
    }

    fn detach_hdmi(&mut self) {
        if let Some(gpu) = &mut self.gpu {
            gpu.hdmi_monitor = None;
            if let Some(sink) = gpu.hdmi_sink.take() {
                unregister_sink_hwnd(&self.sink_hwnds, sink.hwnd());
                drop(sink);
            }
        }
        let model = self.hud.model_mut();
        model.hdmi_enabled = false;
        clear_source_moved_notice(model);
        self.sync_cursor_fence();
    }

    fn set_hdmi_topmost(&mut self, topmost: bool) {
        self.hdmi_topmost = topmost;
        self.hud.model_mut().hdmi_topmost = topmost;
        self.sync_cursor_fence();
        if let Some(gpu) = &self.gpu {
            if let Some(sink) = &gpu.hdmi_sink {
                let hwnd = HWND(sink.hwnd() as *mut c_void);
                let z = if topmost {
                    HWND_TOPMOST
                } else {
                    HWND_NOTOPMOST
                };
                unsafe {
                    let _ = SetWindowPos(
                        hwnd,
                        Some(z),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                }
            }
        }
        self.hud.invalidate_all();
    }

    fn toggle_teams(&mut self) {
        let active = self.gpu.as_ref().is_some_and(|g| g.teams_sink.is_some());
        if active {
            self.close_teams_sink();
        } else {
            self.open_teams_sink();
        }
        self.hud.invalidate_all();
    }

    fn open_teams_sink(&mut self) {
        self.close_teams_sink();
        match self.try_open_teams_sink() {
            Ok(()) => {}
            Err(RenderError::DeviceRemoved) => {
                self.begin_device_recovery();
            }
            Err(err) => {
                tracing::error!(error = %err, "teams_stage_sink_create_failed");
                self.hud.model_mut().teams_enabled = false;
            }
        }
    }

    fn desired_teams_resolution(&self) -> (u32, u32) {
        if let Some(fixed) =
            parse_fixed_teams_resolution(&self.config.general.teams_stage_resolution)
        {
            return fixed;
        }
        if let Some(gpu) = &self.gpu {
            match self.stage.state() {
                StageState::Live(LiveLayout::Single(_)) => {
                    if let Some(frame) = &gpu.latest_frames[0] {
                        return clamp_stage_resolution(frame.width, frame.height);
                    }
                }
                StageState::Frozen {
                    previous: LiveLayout::Single(_),
                    ..
                } => {
                    if let Some((_, size)) = gpu.compositor.freeze_texture(SlotId::A) {
                        return clamp_stage_resolution(size.0, size.1);
                    }
                }
                _ => {}
            }
        }
        (1920, 1080)
    }

    fn clear_teams_native_tracking(&mut self) {
        self.last_teams_native_size = None;
        self.last_teams_native_hwnd = None;
        self.last_teams_native_resize_at = None;
    }

    fn sync_teams_native_size_if_needed(&mut self) {
        if parse_fixed_teams_resolution(&self.config.general.teams_stage_resolution).is_some() {
            return;
        }
        let has_teams = self.gpu.as_ref().is_some_and(|g| g.teams_sink.is_some());
        if !has_teams {
            return;
        }

        let now = Instant::now();
        match self.stage.state().clone() {
            StageState::Live(LiveLayout::Single(slot)) => {
                let Some(target) = self
                    .gpu
                    .as_ref()
                    .and_then(|g| g.latest_frames[0].as_ref())
                    .map(|f| clamp_stage_resolution(f.width, f.height))
                else {
                    return;
                };
                if self.last_teams_native_size == Some(target)
                    && self.last_teams_native_hwnd == Some(slot.hwnd)
                {
                    return;
                }
                let hwnd_changed = self.last_teams_native_hwnd != Some(slot.hwnd);
                let cooldown_ok = self.last_teams_native_resize_at.is_none_or(|prev| {
                    now.saturating_duration_since(prev) >= Duration::from_millis(250)
                });
                if !hwnd_changed && !cooldown_ok {
                    return;
                }
                let res = if let Some(gpu) = &mut self.gpu {
                    gpu.teams_sink
                        .as_mut()
                        .map(|t| t.set_client_size(&gpu.d3d, target.0, target.1))
                } else {
                    None
                };
                match res {
                    Some(Ok(())) => {
                        self.last_teams_native_size = Some(target);
                        self.last_teams_native_hwnd = Some(slot.hwnd);
                        self.last_teams_native_resize_at = Some(now);
                    }
                    Some(Err(RenderError::DeviceRemoved)) => {
                        self.begin_device_recovery();
                    }
                    Some(Err(err)) => {
                        tracing::warn!(error = %err, "teams_stage_native_resize_failed");
                    }
                    None => {}
                }
            }
            StageState::Live(LiveLayout::Split { .. }) if self.last_teams_native_hwnd.is_some() => {
                let target = (1920, 1080);
                if self.last_teams_native_size != Some(target) {
                    let res = if let Some(gpu) = &mut self.gpu {
                        gpu.teams_sink
                            .as_mut()
                            .map(|t| t.set_client_size(&gpu.d3d, target.0, target.1))
                    } else {
                        None
                    };
                    match res {
                        Some(Ok(())) => {
                            self.last_teams_native_size = Some(target);
                            self.last_teams_native_hwnd = None;
                            self.last_teams_native_resize_at = Some(now);
                        }
                        Some(Err(RenderError::DeviceRemoved)) => {
                            self.begin_device_recovery();
                        }
                        Some(Err(err)) => {
                            tracing::warn!(error = %err, "teams_stage_split_resize_failed");
                        }
                        None => {}
                    }
                } else {
                    self.last_teams_native_hwnd = None;
                }
            }
            _ => {}
        }
    }

    fn try_open_teams_sink(&mut self) -> Result<(), RenderError> {
        self.ensure_gpu();
        let (req_w, req_h) = self.desired_teams_resolution();
        let controller_hwnd = self.controller.hwnd_raw();
        let Some(gpu) = &mut self.gpu else {
            return Ok(());
        };
        let sink = TeamsStageSink::create(
            &gpu.d3d,
            req_w,
            req_h,
            controller_hwnd,
            WM_APP_TEAMS_CLOSE_REQ,
            strings::TEAMS_STAGE_WINDOW_TITLE.get(),
        )?;
        register_sink_hwnd(&self.sink_hwnds, sink.hwnd());
        // Its own taskbar button shows the ShareStage icon too.
        self.hud.share_app_icon(sink.hwnd());
        gpu.teams_sink = Some(sink);
        if parse_fixed_teams_resolution(&self.config.general.teams_stage_resolution).is_none() {
            self.last_teams_native_size = Some((req_w, req_h));
            self.last_teams_native_hwnd = match self.stage.state() {
                StageState::Live(LiveLayout::Single(slot)) => Some(slot.hwnd),
                _ => None,
            };
            self.last_teams_native_resize_at = Some(Instant::now());
        } else {
            self.clear_teams_native_tracking();
        }
        self.hud.model_mut().teams_enabled = true;
        if !self.try_present_active_sinks(true) {
            return Err(RenderError::DeviceRemoved);
        }
        self.park_minimized_sources();
        Ok(())
    }

    fn close_teams_sink(&mut self) {
        if let Some(gpu) = &mut self.gpu {
            if let Some(sink) = gpu.teams_sink.take() {
                unregister_sink_hwnd(&self.sink_hwnds, sink.hwnd());
                drop(sink);
            }
        }
        self.clear_teams_native_tracking();
        self.hud.model_mut().teams_enabled = false;
        self.hud.model_mut().on_teams_closed();
    }

    fn present_active_sinks(&mut self, immediate: bool) {
        if !self.try_present_active_sinks(immediate) {
            self.begin_device_recovery();
        }
    }

    fn try_present_active_sinks(&mut self, immediate: bool) -> bool {
        let curtain_style = map_curtain_style(&self.config.stage.curtain_style);
        let state_snapshot = self.stage.state().clone();

        let Some(gpu) = &mut self.gpu else {
            return true;
        };
        let plan = build_render_plan(
            &state_snapshot,
            &gpu.compositor,
            &gpu.latest_frames,
            curtain_style,
        );
        let mut removed = false;

        if let Some(hdmi) = &gpu.hdmi_sink {
            if let Err(err) = hdmi.present(&gpu.d3d, &gpu.compositor, &plan, immediate) {
                if matches!(err, RenderError::DeviceRemoved) || gpu.d3d.is_device_removed() {
                    removed = true;
                } else {
                    tracing::warn!(error = %err, "hdmi_sink_present_failed");
                }
            }
        }

        if !removed {
            if let Some(teams) = &mut gpu.teams_sink {
                if let Err(err) = teams.present(&gpu.d3d, &gpu.compositor, &plan, immediate) {
                    if matches!(err, RenderError::DeviceRemoved) || gpu.d3d.is_device_removed() {
                        removed = true;
                    } else {
                        tracing::warn!(error = %err, "teams_sink_present_failed");
                    }
                }
            }
        }
        !removed
    }

    fn refresh_pip_preview(&mut self) {
        if !self.hud.is_pip_visible() {
            self.hud.set_pip_frame(None);
            if let Some(gpu) = &mut self.gpu {
                gpu.pip.reset_priming();
            }
            return;
        }
        // Standby has nothing to preview (the flyout shows its "preview off" text), so a
        // hover alone must not bring up the GPU pipeline.
        if self.gpu.is_none() && matches!(self.stage.state(), StageState::Standby) {
            return;
        }
        if !self.ensure_gpu() {
            return;
        }

        let curtain_style = map_curtain_style(&self.config.stage.curtain_style);
        let state_snapshot = self.stage.state().clone();
        let (maybe_rgba, device_removed) = {
            let Some(gpu) = &mut self.gpu else {
                return;
            };
            let plan = build_render_plan(
                &state_snapshot,
                &gpu.compositor,
                &gpu.latest_frames,
                curtain_style,
            );
            let rgba = gpu.pip.render_and_try_read_rgba(
                &gpu.d3d,
                &gpu.compositor,
                &plan,
                true,
                Instant::now(),
            );
            (rgba, gpu.d3d.is_device_removed())
        };

        if device_removed {
            self.begin_device_recovery();
            return;
        }
        if let Some(rgba) = maybe_rgba {
            self.hud.set_pip_frame(Some(rgba));
        }
    }

    fn teardown_gpu_pipeline(&mut self) -> (bool, bool) {
        self.clear_teams_native_tracking();
        if let Some(mut gpu) = self.gpu.take() {
            let had_hdmi = gpu.hdmi_sink.is_some();
            let had_teams = gpu.teams_sink.is_some();
            if let Some(sink) = gpu.hdmi_sink.take() {
                unregister_sink_hwnd(&self.sink_hwnds, sink.hwnd());
                drop(sink);
            }
            if let Some(sink) = gpu.teams_sink.take() {
                unregister_sink_hwnd(&self.sink_hwnds, sink.hwnd());
                drop(sink);
            }
            drop(gpu);
            (had_hdmi, had_teams)
        } else {
            (
                self.hud.model().hdmi_enabled,
                self.hud.model().teams_enabled,
            )
        }
    }

    fn begin_device_recovery(&mut self) {
        if self.recovery.is_some() {
            return;
        }

        let (want_hdmi, want_teams) = self.teardown_gpu_pipeline();

        let mut backoff = DeviceRecoveryBackoff::new();
        let delay = backoff
            .next_delay()
            .unwrap_or_else(|| Duration::from_millis(100));
        self.recovery = Some(DeviceRecoveryState {
            backoff,
            next_retry_at: Instant::now() + delay,
            want_hdmi,
            want_teams,
        });
        tracing::warn!(
            want_hdmi,
            want_teams,
            delay_ms = delay.as_millis() as u64,
            "gpu_device_removed_starting_recovery"
        );
        self.sync_timer_interval();
    }

    fn tick_device_recovery(&mut self, now: Instant) {
        let Some(mut rec) = self.recovery.take() else {
            return;
        };
        if now < rec.next_retry_at {
            self.recovery = Some(rec);
            return;
        }
        let want_hdmi = rec.want_hdmi;
        let want_teams = rec.want_teams;
        let attempt_num = rec.backoff.attempts_used();

        match self.try_recover_gpu_pipeline(want_hdmi, want_teams) {
            Ok(()) => {
                tracing::info!(attempt = attempt_num, "gpu_device_recovery_succeeded");
                self.hud.invalidate_all();
            }
            Err(err) => {
                tracing::warn!(attempt = attempt_num, error = %err, "gpu_device_recovery_attempt_failed");
                self.teardown_gpu_pipeline();
                if advance_recovery_on_failure(&mut rec, now) {
                    self.recovery = Some(rec);
                } else {
                    tracing::error!("gpu_device_recovery_exhausted_5_attempts");
                    let model = self.hud.model_mut();
                    model.hdmi_enabled = false;
                    model.teams_enabled = false;
                    model.status_banner = Some(strings::ERR_GPU_RECOVERY_FAILED.get().to_string());
                    self.hud.invalidate_all();
                }
            }
        }
    }

    fn try_recover_gpu_pipeline(
        &mut self,
        want_hdmi: bool,
        want_teams: bool,
    ) -> Result<(), RuntimeError> {
        let mut gpu = GpuPipeline::new(self.controller.hwnd_raw())?;
        let (w, h, rgba) = render_curtain_banner_rgba(strings::curtain_message(
            &self.config.stage.curtain_message,
        ));
        gpu.compositor
            .set_curtain_overlay_rgba(&gpu.d3d, w, h, &rgba)?;
        self.gpu = Some(gpu);

        if want_hdmi {
            self.monitors = enumerate_monitors();
            self.hud.model_mut().monitors = self.monitors.clone();
            if let Some(mon) =
                pick_hdmi_monitor(&self.monitors, &self.config.general.preferred_hdmi_device)
                    .cloned()
            {
                if let Err(err) = self.try_attach_hdmi_to_monitor(&mon) {
                    if matches!(err, RenderError::DeviceRemoved)
                        || self.gpu.as_ref().is_some_and(|g| g.d3d.is_device_removed())
                    {
                        return Err(RuntimeError::RenderInit(RenderError::DeviceRemoved));
                    }
                    tracing::error!(error = %err, "hdmi_sink_create_failed_during_recovery");
                    self.hud.model_mut().hdmi_enabled = false;
                }
            } else {
                self.hud.model_mut().hdmi_enabled = false;
            }
        }

        if want_teams {
            if let Err(err) = self.try_open_teams_sink() {
                if matches!(err, RenderError::DeviceRemoved)
                    || self.gpu.as_ref().is_some_and(|g| g.d3d.is_device_removed())
                {
                    return Err(RuntimeError::RenderInit(RenderError::DeviceRemoved));
                }
                tracing::error!(error = %err, "teams_stage_sink_create_failed_during_recovery");
                self.hud.model_mut().teams_enabled = false;
            }
        }

        self.reconnect_live_slots_after_recovery();
        if !self.try_present_active_sinks(true) {
            return Err(RuntimeError::RenderInit(RenderError::DeviceRemoved));
        }
        Ok(())
    }

    fn reconnect_live_slots_after_recovery(&mut self) {
        for hwnd in self.tracked_stage_hwnds() {
            if !is_window_alive(hwnd) {
                self.handle_stage_event(StageEvent::WindowClosed(hwnd));
            }
        }

        let cursor_on = self.cursor_enabled_for_current_state();
        let slots = stage_slots_snapshot(self.stage.state());
        let is_stage_live = matches!(self.stage.state(), StageState::Live(_));

        if let Some(gpu) = &mut self.gpu {
            for (slot, hwnd, feed) in slots {
                if let Err(err) = gpu.wgc.start_slot(slot, hwnd, cursor_on) {
                    tracing::warn!(slot = ?slot, hwnd = hwnd.0, error = %err, "recovery_wgc_restart_failed");
                } else {
                    let accept = is_stage_live && feed == SlotFeed::Live;
                    gpu.wgc.gate(slot).set_accepting(accept);
                }
            }
        }
    }

    fn dispatch_save_config(&mut self, next_cfg: AppConfig, busy_key: &str) {
        let cmd = WorkerCommand::SaveConfig {
            path: self.config_path.clone(),
            config: next_cfg,
            busy_key: busy_key.to_string(),
        };
        let send_res = match &self.worker {
            Some(worker) => worker.try_send(cmd),
            None => Err("background worker has shut down".to_string()),
        };
        if let Err(err) = send_res {
            tracing::error!(busy_key, error = %err, "failed_to_enqueue_save_config");
            let cmds = self.hud.model_mut().handle(
                UiEvent::WorkerCompleted {
                    key: busy_key.to_string(),
                    ok: false,
                    message: Some(err),
                },
                &[],
            );
            self.execute_ui_commands(cmds);
        }
    }

    fn dispatch_set_autostart(&mut self, enabled: bool) {
        let cmd = WorkerCommand::SetAutostart {
            enabled,
            config_path: self.config_path.clone(),
            config: self.config.clone(),
        };
        let send_res = match &self.worker {
            Some(worker) => worker.try_send(cmd),
            None => Err("background worker has shut down".to_string()),
        };
        if let Err(err) = send_res {
            tracing::error!(error = %err, "failed_to_enqueue_set_autostart");
            let cmds = self.hud.model_mut().handle(
                UiEvent::WorkerCompleted {
                    key: "autostart".to_string(),
                    ok: false,
                    message: Some(err),
                },
                &[],
            );
            self.execute_ui_commands(cmds);
        }
    }

    fn rebind_hotkey(&mut self, action: &str, chord: &str) {
        let mut next_cfg = self.hud.model().config.clone();
        let assigned = match action {
            "quick_switcher" => {
                next_cfg.hotkeys.quick_switcher = chord.to_string();
                true
            }
            "toggle_freeze" => {
                next_cfg.hotkeys.toggle_freeze = chord.to_string();
                true
            }
            "toggle_curtain" => {
                next_cfg.hotkeys.toggle_curtain = chord.to_string();
                true
            }
            "toggle_hdmi" => {
                next_cfg.hotkeys.toggle_hdmi = chord.to_string();
                true
            }
            "toggle_teams_stage" => {
                next_cfg.hotkeys.toggle_teams_stage = chord.to_string();
                true
            }
            "toggle_split" => {
                next_cfg.hotkeys.toggle_split = chord.to_string();
                true
            }
            "resume_shield" => {
                next_cfg.hotkeys.resume_shield = chord.to_string();
                true
            }
            "toggle_record" => {
                next_cfg.hotkeys.toggle_record = chord.to_string();
                true
            }
            _ => false,
        };

        if !assigned {
            let cmds = self.hud.model_mut().handle(
                UiEvent::WorkerCompleted {
                    key: "rebind_hotkey".to_string(),
                    ok: false,
                    message: Some(strings::NOTICE_HOTKEY_INVALID.get().to_string()),
                },
                &[],
            );
            self.execute_ui_commands(cmds);
            return;
        }

        let conflicts = self.hotkeys.register_from_config(&next_cfg.hotkeys);
        self.hud.model_mut().hotkey_conflicts = format_hotkey_conflicts(&conflicts);
        self.dispatch_save_config(next_cfg, "rebind_hotkey");
    }

    fn apply_config_update(&mut self, mut next_cfg: AppConfig, written_to_disk: bool) {
        let prev_cfg = self.config.clone();
        next_cfg.general.start_with_windows = is_autostart_enabled();
        if written_to_disk {
            self.last_disk_config = next_cfg.clone();
        }

        let hide_hud_changed =
            next_cfg.privacy.hide_hud_from_capture != prev_cfg.privacy.hide_hud_from_capture;
        let pill_pinned_changed = next_cfg.general.pill_pinned != prev_cfg.general.pill_pinned;
        let language_changed = next_cfg.general.language != prev_cfg.general.language;
        let privacy_rules_changed = next_cfg.privacy.blocked_processes
            != prev_cfg.privacy.blocked_processes
            || next_cfg.privacy.blocked_title_regexes != prev_cfg.privacy.blocked_title_regexes
            || next_cfg.privacy.auto_shield_on_title_change
                != prev_cfg.privacy.auto_shield_on_title_change
            || next_cfg.privacy.auto_resume_after_shield
                != prev_cfg.privacy.auto_resume_after_shield
            || next_cfg.privacy.auto_resume_delay_ms != prev_cfg.privacy.auto_resume_delay_ms;
        if privacy_rules_changed {
            let (engine, warnings) = PrivacyRuleEngine::from_config(&next_cfg.privacy);
            self.privacy_engine = engine;
            for warn in &warnings {
                tracing::warn!(
                    rule_index = warn.index,
                    error = %warn.error,
                    "privacy_regex_compile_skipped"
                );
            }
            self.stage.clear_grants();
        }

        if next_cfg.hotkeys != prev_cfg.hotkeys {
            let conflicts = self.hotkeys.register_from_config(&next_cfg.hotkeys);
            self.hud.model_mut().hotkey_conflicts = format_hotkey_conflicts(&conflicts);
        }

        self.config = next_cfg.clone();
        let curtain_message_changed =
            self.config.stage.curtain_message != prev_cfg.stage.curtain_message;
        {
            let model = self.hud.model_mut();
            let model_curtain_changed =
                model.config.stage.curtain_message != next_cfg.stage.curtain_message;
            model.config = next_cfg;
            if language_changed {
                strings::set_language(strings::resolve_language(&model.config.general.language));
            }
            // The default message is shown in the UI language, so it changes with it too.
            if (model_curtain_changed || language_changed) && !model.curtain_msg_input.focused {
                let msg = strings::curtain_message(&model.config.stage.curtain_message).to_string();
                model.curtain_msg_input.cursor = msg.len();
                model.curtain_msg_input.value = msg;
                model.curtain_msg_input.selection = None;
                model.curtain_msg_input.ime_composition = None;
            }
        }

        if hide_hud_changed {
            self.hud
                .set_exclude_from_capture(self.config.privacy.hide_hud_from_capture);
        }
        if pill_pinned_changed {
            self.hud.set_pill_pinned(self.config.general.pill_pinned);
        }

        if language_changed {
            self.apply_language();
        }

        if curtain_message_changed {
            self.sync_curtain_overlay();
        }

        if privacy_rules_changed {
            for item in self.tracked_watched_windows() {
                if let Some(new_title) = get_window_title(item.hwnd) {
                    if stored_slot_title(self.stage.state(), item.hwnd).as_deref()
                        != Some(new_title.as_str())
                    {
                        self.handle_stage_event(StageEvent::TitleChanged {
                            hwnd: item.hwnd,
                            new_title,
                        });
                    }
                }
            }
            self.handle_stage_event(StageEvent::PrivacyRulesUpdated);
            if let Some(hwnd) = self.record_machine.active_hwnd() {
                let _ = self.check_record_title_now(hwnd);
            }
            // The machine drops every grant on a rules update (RuleIds may mean other rules
            // now); the book must not bring them back.
            self.switch_book.clear_grants();
            self.handle_record_event(RecordEvent::PrivacyRulesUpdated);
        }

        if let Some(rec) = &self.active_recorder {
            rec.update_cursor_policy(
                self.config.stage.show_cursor_when_live,
                self.config.stage.smart_cursor_privacy,
            );
            if let Some(on) = mic_switch_for_update(&prev_cfg, &self.config) {
                rec.set_mic_enabled(on);
            }
        }

        if self.config.general.preferred_hdmi_device != prev_cfg.general.preferred_hdmi_device {
            if let Some(mon) =
                pick_hdmi_monitor(&self.monitors, &self.config.general.preferred_hdmi_device)
                    .cloned()
            {
                if self.gpu.as_ref().is_some_and(|g| g.hdmi_sink.is_some()) {
                    self.attach_hdmi_to_monitor(&mon);
                }
            }
        }

        if self.config.general.teams_stage_resolution != prev_cfg.general.teams_stage_resolution {
            self.clear_teams_native_tracking();
            let (req_w, req_h) = self.desired_teams_resolution();
            let resize_res = if let Some(gpu) = &mut self.gpu {
                if let Some(teams) = &mut gpu.teams_sink {
                    Some(teams.set_client_size(&gpu.d3d, req_w, req_h))
                } else {
                    None
                }
            } else {
                None
            };
            match resize_res {
                Some(Err(RenderError::DeviceRemoved)) => {
                    self.begin_device_recovery();
                    return;
                }
                Some(Err(err)) => {
                    tracing::warn!(error = %err, "teams_stage_live_resize_failed");
                }
                Some(Ok(())) => {
                    if parse_fixed_teams_resolution(&self.config.general.teams_stage_resolution)
                        .is_none()
                    {
                        self.last_teams_native_size = Some((req_w, req_h));
                        self.last_teams_native_hwnd = match self.stage.state() {
                            StageState::Live(LiveLayout::Single(slot)) => Some(slot.hwnd),
                            _ => None,
                        };
                        self.last_teams_native_resize_at = Some(Instant::now());
                    }
                    self.present_active_sinks(true);
                }
                None => {}
            }
        }

        self.force_update_cursor_guard();
        if !matches!(self.stage.state(), StageState::Live(_)) {
            self.present_active_sinks(false);
        }
        self.request_window_list_refresh();
        self.hud.invalidate_all();
    }

    fn reconcile_real_state(&mut self, refresh_windows: bool) {
        let real_autostart = is_autostart_enabled();

        if !self.hud.model().is_busy() {
            let (disk_cfg, warn) = load_config_or_default(&self.config_path);
            if let Some(reason) = &warn {
                // Edited into an unreadable state while running: keep it before a save
                // writes the in-memory settings over it.
                if !self.kept_unreadable_config {
                    self.kept_unreadable_config = true;
                    let kept = core_domain::preserve_unreadable_config(&self.config_path);
                    tracing::warn!(reason = %reason, kept = ?kept, "config_unreadable_kept_copy");
                    self.hud.model_mut().status_banner =
                        Some(strings::NOTICE_CONFIG_INVALID.get().to_string());
                }
            } else {
                self.kept_unreadable_config = false;
            }
            if warn.is_none() && disk_cfg != self.last_disk_config {
                self.last_disk_config = disk_cfg.clone();
                self.apply_config_update(disk_cfg, false);
            }
        }

        self.monitors = enumerate_monitors();
        self.config.general.start_with_windows = real_autostart;

        let hdmi_active = self.gpu.as_ref().is_some_and(|g| g.hdmi_sink.is_some());
        let teams_active = self.gpu.as_ref().is_some_and(|g| g.teams_sink.is_some());
        let monitors_snapshot = self.monitors.clone();
        let hdmi_topmost = self.hdmi_topmost;
        let stage_snapshot = self.stage.state().clone();

        {
            let model = self.hud.model_mut();
            model.config.general.start_with_windows = real_autostart;
            model.hdmi_topmost = hdmi_topmost;
            model.hdmi_enabled = hdmi_active;
            model.teams_enabled = teams_active;
            model.monitors = monitors_snapshot;
            model.stage_state = stage_snapshot;
        }

        if refresh_windows {
            self.request_window_list_refresh();
        }
        let _ = self.sync_ui_record_state();
        self.sync_tray_tooltip();
        self.hud.invalidate_all();
    }

    /// ShareStage's own windows (HUD, output sinks, controller): never offered for sharing.
    fn own_window_ids(&self) -> HashSet<WindowId> {
        let mut excluded: HashSet<WindowId> = self.hud.all_hwnds().into_iter().collect();
        if let Some(gpu) = &self.gpu {
            if let Some(hdmi) = &gpu.hdmi_sink {
                excluded.insert(WindowId(hdmi.hwnd() as usize as u64));
            }
            if let Some(teams) = &gpu.teams_sink {
                excluded.insert(WindowId(teams.hwnd() as usize as u64));
            }
        }
        excluded.insert(WindowId(self.controller.hwnd_raw() as usize as u64));
        excluded
    }

    fn request_window_list_refresh(&self) {
        let excluded_hwnds: Vec<WindowId> = self.own_window_ids().into_iter().collect();
        if let Some(worker) = &self.worker {
            let _ = worker.try_send(WorkerCommand::RefreshWindowList { excluded_hwnds });
        }
    }

    fn apply_refreshed_window_list(&mut self, entries: Vec<core_domain::WindowInfo>) {
        // The list was made on the worker from the windows that were ShareStage's own when it
        // was asked for: an output window opened since (the Meet window) is dropped here, so
        // it can never be picked and show itself.
        let own = self.own_window_ids();
        let entries = without_own_windows(entries, &own);
        let (primary_hwnd, secondary_hwnd) = active_primary_secondary_hwnds(self.stage.state());
        let grants = self.stage.grants();
        let mut picker_entries = Vec::with_capacity(entries.len());
        for info in entries {
            let id = info.id;
            let decision =
                self.privacy_engine
                    .evaluate(&info.process_name, &info.title, grants, id);
            let blocked_ignoring_grants = blocked_ignoring_grants(&self.privacy_engine, &info);
            picker_entries.push(PickerWindowEntry {
                info,
                decision,
                blocked_ignoring_grants,
                is_active_primary: primary_hwnd == Some(id),
                is_active_secondary: secondary_hwnd == Some(id),
            });
        }
        self.hud
            .model_mut()
            .set_windows(picker_entries, win_platform::is_window_alive);
    }

    fn sync_ui_stage_state(&mut self) {
        let stage_snapshot = self.stage.state().clone();
        let (primary_hwnd, secondary_hwnd) = active_primary_secondary_hwnds(&stage_snapshot);
        let grants = self.stage.grants();
        let engine = &self.privacy_engine;
        let model = self.hud.model_mut();
        model.stage_state = stage_snapshot;
        for entry in &mut model.windows {
            entry.is_active_primary = primary_hwnd == Some(entry.info.id);
            entry.is_active_secondary = secondary_hwnd == Some(entry.info.id);
            entry.decision = engine.evaluate(
                &entry.info.process_name,
                &entry.info.title,
                grants,
                entry.info.id,
            );
            entry.blocked_ignoring_grants = blocked_ignoring_grants(engine, &entry.info);
        }
    }

    fn check_auto_resume_after_shield(&mut self, now: Instant) {
        let StageState::AutoShielded { previous, .. } = self.stage.state() else {
            self.auto_resume_safe_since = None;
            return;
        };
        if !self.config.privacy.auto_resume_after_shield {
            self.auto_resume_safe_since = None;
            return;
        }

        let grants = self.stage.grants();
        let all_safe = match previous {
            LiveLayout::Single(a) => self.is_slot_title_currently_safe(a, grants),
            LiveLayout::Split { a, b, .. } => {
                self.is_slot_title_currently_safe(a, grants)
                    && self.is_slot_title_currently_safe(b, grants)
            }
        };

        if !all_safe {
            self.auto_resume_safe_since = None;
            return;
        }

        let safe_since = *self.auto_resume_safe_since.get_or_insert(now);
        let delay = Duration::from_millis(self.config.privacy.auto_resume_delay_ms);
        if now.duration_since(safe_since) >= delay {
            self.auto_resume_safe_since = None;
            self.handle_stage_event(StageEvent::RequestResume {
                allow_temporary_grant: false,
            });
        }
    }

    fn is_slot_title_currently_safe(
        &self,
        slot: &SlotState,
        grants: &[core_domain::TemporaryGrant],
    ) -> bool {
        let Some(cur_title) = get_window_title(slot.hwnd) else {
            return false;
        };
        matches!(
            self.privacy_engine
                .evaluate(&slot.process_name, &cur_title, grants, slot.hwnd),
            PrivacyDecision::Allowed
        )
    }

    fn tracked_watched_windows(&self) -> Vec<WatchedWindow> {
        let layout = match self.stage.state() {
            StageState::Standby | StageState::Curtain { previous: None } => return Vec::new(),
            StageState::Live(l)
            | StageState::Frozen { previous: l, .. }
            | StageState::Curtain { previous: Some(l) }
            | StageState::AutoShielded { previous: l, .. } => l,
        };
        match layout {
            LiveLayout::Single(a) => vec![WatchedWindow {
                hwnd: a.hwnd,
                process_name: a.process_name.clone(),
            }],
            LiveLayout::Split { a, b, .. } => vec![
                WatchedWindow {
                    hwnd: a.hwnd,
                    process_name: a.process_name.clone(),
                },
                WatchedWindow {
                    hwnd: b.hwnd,
                    process_name: b.process_name.clone(),
                },
            ],
        }
    }

    fn sync_hook_filter(&self) {
        let (a, b) = active_primary_secondary_hwnds(self.stage.state());
        self.hook_filter.set_slots(a, b);
        self.hook_filter
            .set_record_slot(self.record_machine.active_hwnd());
    }

    fn sync_curtain_overlay(&mut self) {
        let (w, h, rgba) = render_curtain_banner_rgba(strings::curtain_message(
            &self.config.stage.curtain_message,
        ));
        let res = if let Some(gpu) = &mut self.gpu {
            Some(
                gpu.compositor
                    .set_curtain_overlay_rgba(&gpu.d3d, w, h, &rgba),
            )
        } else {
            None
        };
        if let Some(Err(RenderError::DeviceRemoved)) = res {
            self.begin_device_recovery();
        } else if let Some(Err(err)) = res {
            tracing::warn!(error = %err, "set_curtain_overlay_rgba_failed");
        }
    }

    fn tracked_stage_hwnds(&self) -> Vec<WindowId> {
        let slots = stage_slots_snapshot(self.stage.state());
        slots.into_iter().map(|(_, hwnd, _)| hwnd).collect()
    }

    fn cursor_enabled_for_current_state(&mut self) -> bool {
        if let Some(vis) = self.cursor_guard.force_evaluate(
            Instant::now(),
            self.config.stage.show_cursor_when_live,
            self.config.stage.smart_cursor_privacy,
            &self.stage.active_live_hwnds(),
        ) {
            vis
        } else {
            win_platform::evaluate_cursor_visibility(
                self.config.stage.show_cursor_when_live,
                self.config.stage.smart_cursor_privacy,
                win_platform::window_under_cursor_root(),
                &self.stage.active_live_hwnds(),
            )
        }
    }

    fn force_update_cursor_guard(&mut self) {
        if let Some(new_vis) = self.cursor_guard.force_evaluate(
            Instant::now(),
            self.config.stage.show_cursor_when_live,
            self.config.stage.smart_cursor_privacy,
            &self.stage.active_live_hwnds(),
        ) {
            self.apply_cursor_to_wgc(new_vis);
        }
    }

    fn apply_cursor_to_wgc(&self, enabled: bool) {
        if let Some(gpu) = &self.gpu {
            gpu.wgc.set_cursor_enabled(SlotId::A, enabled);
            gpu.wgc.set_cursor_enabled(SlotId::B, enabled);
        }
    }

    fn sync_timer_interval(&mut self) {
        let interval = desired_timer_interval_ms(
            self.recovery.is_some(),
            self.stage.state(),
            self.gpu
                .as_ref()
                .is_some_and(|g| g.hdmi_sink.is_some() || g.teams_sink.is_some()),
            self.hud.is_pip_visible(),
            self.record_machine.state(),
        );
        self.controller.set_timer_interval(interval);
    }

    /// Switches the UI to the configured language: repaints every surface, retitles the Meet
    /// window and refreshes the tray tooltip.
    fn apply_language(&mut self) {
        strings::set_language(strings::resolve_language(&self.config.general.language));
        if let Some(teams) = self.gpu.as_ref().and_then(|g| g.teams_sink.as_ref()) {
            teams.set_title(strings::TEAMS_STAGE_WINDOW_TITLE.get());
        }
        self.last_tray_status.clear();
        self.sync_tray_tooltip();
        self.sync_curtain_overlay();
        self.hud.invalidate_all();
    }

    /// Adds the tray icon if it is missing and a retry is due.
    fn ensure_tray(&mut self, now: Instant) {
        if self.tray.is_some() || !tray_retry_due(self.tray_last_attempt, now) {
            return;
        }
        self.tray = create_tray(self.hud.main_hwnd());
        if self.tray.is_some() {
            tracing::info!("tray_icon_added_on_retry");
            self.tray_last_attempt = None;
            // The tooltip shows the current status, not the startup one.
            self.last_tray_status.clear();
            self.sync_tray_tooltip();
        } else {
            self.tray_last_attempt = Some(now);
        }
    }

    fn sync_tray_tooltip(&mut self) {
        let status = format_tray_status(
            self.stage.state(),
            self.record_machine.state(),
            self.record_machine.is_user_paused(),
        );
        if status != self.last_tray_status {
            self.last_tray_status = status.clone();
            if let Some(tray) = &self.tray {
                tray.update_tooltip(&format!("{} — {}", strings::APP_NAME.get(), status));
            }
        }
    }

    fn build_tray_menu_items(&self) -> Vec<MenuItem> {
        let elapsed_ms = self
            .active_recorder
            .as_ref()
            .map_or(0, ActiveRecorder::active_elapsed_ms);
        build_tray_menu_items_for(self.stage.state(), self.record_machine.state(), elapsed_ms)
    }

    fn resolve_app_name_for_record_dialog(
        &self,
        hwnd: WindowId,
        process_name: &str,
        fallback: &str,
    ) -> String {
        if !process_name.is_empty() {
            return process_name.to_string();
        }
        self.resolve_app_name_for_dialog(hwnd, fallback)
    }

    fn handle_start_recording(&mut self, target: RecordTarget) {
        match prepare_start_or_queue_recording(
            &mut self.record_machine,
            &mut self.pending_record_start,
            &self.privacy_engine,
            self.config.privacy.auto_shield_on_title_change,
            target,
        ) {
            StartOrQueueRecord::StartNow(next) => self.start_recording_now(next),
            StartOrQueueRecord::QueuedPendingStop { stop_effects } => {
                self.execute_record_effects(stop_effects);
                self.sync_hook_filter();
                let _ = self.sync_ui_record_state();
                self.sync_tray_tooltip();
                self.hud.invalidate_all();
            }
            StartOrQueueRecord::QueuedWhileFinalizing => {}
        }
    }

    fn handle_switch_record_target(&mut self, mut target: RecordTarget) {
        if let Some(fresh) = get_window_title(target.hwnd).filter(|t| !t.trim().is_empty()) {
            target.title = fresh;
        }
        let hwnd = target.hwnd;
        let effects = self.switch_book.request(
            &mut self.record_machine,
            &self.privacy_engine,
            self.config.privacy.auto_shield_on_title_change,
            target,
        );
        if effects.is_empty() {
            return;
        }
        self.execute_record_effects(effects);
        self.apply_desired_gate();
        let _ = self.check_record_title_now(hwnd);
        self.sync_hook_filter();
        let _ = self.sync_ui_record_state();
        self.sync_tray_tooltip();
        self.hud.invalidate_all();
    }

    fn start_recording_now(&mut self, target: RecordTarget) {
        let dir = resolve_output_dir(&self.config.recording.output_dir);
        if let Err(err) = std::fs::create_dir_all(&dir) {
            tracing::warn!(kind = ?err.kind(), "record_output_dir_create_failed");
            self.hud.model_mut().status_banner =
                Some(strings::NOTICE_RECORD_FAILED.get().to_string());
            let _ = self.sync_ui_record_state();
            self.sync_tray_tooltip();
            self.hud.show_control_center();
            self.hud.invalidate_all();
            return;
        }

        let paths = allocate_recording_paths(&dir, &target.process_name, current_local_ymdh_m());
        let fresh_title = get_window_title(target.hwnd)
            .filter(|t| !t.trim().is_empty())
            .unwrap_or(target.title);

        let effects = self.record_machine.handle(
            RecordEvent::Start {
                hwnd: target.hwnd,
                process_name: target.process_name.clone(),
                title: fresh_title.clone(),
                output_path: paths.final_path.clone(),
            },
            &self.privacy_engine,
            self.config.privacy.auto_shield_on_title_change,
        );

        let mut pending_paths = Some(paths);
        for effect in effects {
            match effect {
                RecordEffect::PromptUnlockConfirm {
                    hwnd,
                    rule_id,
                    label,
                } => {
                    let app_name =
                        self.resolve_app_name_for_record_dialog(hwnd, &target.process_name, &label);
                    self.hud.model_mut().dialog = DialogState::UnlockConfirm {
                        hwnd,
                        rule_id,
                        app_name,
                        rule_label: label,
                        resume_shield: false,
                        for_recording: true,
                    };
                    self.hud.show_control_center();
                    self.hud.invalidate_all();
                }
                RecordEffect::StartRecorder { hwnd, .. } => {
                    let Some(output_paths) = pending_paths.take() else {
                        continue;
                    };
                    if is_window_minimized(hwnd) {
                        // Recording does not need the target focused; activating it would
                        // close the Quick Switcher.
                        restore_window_no_activate(hwnd);
                    }
                    let target_pid = get_window_pid(hwnd);
                    let gate = Arc::new(RecordGate::new_accepting());
                    let opts = RecorderOptions {
                        hwnd,
                        target_pid,
                        output_paths,
                        fps: self.config.recording.effective_fps(),
                        capture_app_audio: self.config.recording.capture_app_audio,
                        capture_mic: self.config.recording.capture_mic,
                        show_cursor: self.config.stage.show_cursor_when_live,
                        smart_cursor_privacy: self.config.stage.smart_cursor_privacy,
                        notify_hwnd: self.hud.main_hwnd().0 as isize,
                        notify_msg: WM_APP_RECORD_EVENT,
                    };
                    match ActiveRecorder::start(opts, Arc::clone(&gate)) {
                        Ok(rec) => {
                            self.clear_recording_status_banner();
                            self.active_recorder = Some(rec);
                            self.record_gate = Some(gate);
                            self.record_auto_resume_safe_since = None;
                            self.record_last_title_poll = Some(Instant::now());
                            self.last_saved_recording = None;
                            self.saved_banner_expires_at = None;
                            self.switch_book.clear();
                            self.switch_book.on_start(RecordTarget {
                                hwnd,
                                process_name: target.process_name.clone(),
                                title: fresh_title.clone(),
                            });
                            let model = self.hud.model_mut();
                            model.last_saved_path =
                                saved_path_after_event(&SavedPathEvent::Started);
                            let safe = PiiSafeWindowLog::from_window(
                                hwnd,
                                &target.process_name,
                                &fresh_title,
                                None,
                            );
                            log_pii_safe_window("record_started", &safe);
                            let _ = self.check_record_title_now(hwnd);
                            self.sync_hook_filter();
                            let _ = self.sync_ui_record_state();
                            self.sync_tray_tooltip();
                            self.hud.invalidate_all();
                        }
                        Err(err) => {
                            let elevated = matches!(err, RecordError::AccessDeniedElevated);
                            tracing::warn!(
                                hwnd = hwnd.0,
                                elevated,
                                error = %err,
                                "record_start_failed"
                            );
                            self.rollback_record_machine_to_idle();
                            self.last_saved_recording = None;
                            self.saved_banner_expires_at = None;
                            self.record_auto_resume_safe_since = None;
                            self.record_last_title_poll = None;
                            self.hud.model_mut().status_banner =
                                Some(notice_for_record_failure(elevated).to_string());
                            self.sync_hook_filter();
                            let _ = self.sync_ui_record_state();
                            self.sync_tray_tooltip();
                            self.hud.show_control_center();
                            self.hud.invalidate_all();
                        }
                    }
                }
                RecordEffect::StopRecorder
                | RecordEffect::SetRecorderGate { .. }
                | RecordEffect::SwitchRecorderTarget { .. } => {}
            }
        }
    }

    fn stop_recording_requested(&mut self) {
        self.pending_record_start = None;
        self.handle_record_event(RecordEvent::Stop);
    }

    fn handle_record_hide_window(&mut self, hwnd: WindowId) {
        let effects = hide_window_in_record_machine(
            &mut self.record_machine,
            &mut self.pending_record_start,
            &self.privacy_engine,
            self.config.privacy.auto_shield_on_title_change,
            hwnd,
        );
        if !effects.is_empty() {
            self.execute_record_effects(effects);
            self.apply_desired_gate();
            self.sync_hook_filter();
            let _ = self.sync_ui_record_state();
            self.sync_tray_tooltip();
            self.hud.invalidate_all();
        }
    }

    /// Gives the invariant (see `desired_gate`) the final word over the gate.
    fn apply_desired_gate(&mut self) {
        let Some(gate) = &self.record_gate else {
            return;
        };
        let state = self.record_machine.state();
        if matches!(state, RecordState::Idle | RecordState::Finalizing { .. }) {
            return;
        }
        let want = desired_gate(
            state,
            self.record_machine.is_user_paused(),
            self.switch_book.confirmed_hwnd(),
        );
        if gate.is_accepting() != want {
            gate.set_accepting(want, query_qpc_100ns());
            if !want {
                self.record_auto_resume_safe_since = None;
            }
        }
    }

    fn handle_record_event(&mut self, event: RecordEvent) {
        let effects = self.record_machine.handle(
            event,
            &self.privacy_engine,
            self.config.privacy.auto_shield_on_title_change,
        );
        self.execute_record_effects(effects);
        self.apply_desired_gate();
        if !matches!(
            self.record_machine.state(),
            RecordState::AutoPausedPrivacy { .. }
        ) {
            self.record_auto_resume_safe_since = None;
        }
        self.sync_hook_filter();
        let _ = self.sync_ui_record_state();
        self.sync_tray_tooltip();
        self.hud.invalidate_all();
    }

    fn execute_record_effects(&mut self, effects: Vec<RecordEffect>) {
        for effect in effects {
            match effect {
                RecordEffect::StopRecorder => {
                    if let Some(rec) = &self.active_recorder {
                        rec.request_stop();
                    } else {
                        let _ = self.record_machine.handle(
                            RecordEvent::Finalized,
                            &self.privacy_engine,
                            self.config.privacy.auto_shield_on_title_change,
                        );
                    }
                }
                RecordEffect::SetRecorderGate { accepting } => {
                    // Opening waits for the recorder to be on the machine's window.
                    let allowed = !accepting
                        || desired_gate(
                            self.record_machine.state(),
                            self.record_machine.is_user_paused(),
                            self.switch_book.confirmed_hwnd(),
                        );
                    if let (Some(gate), true) = (&self.record_gate, allowed) {
                        gate.set_accepting(accepting, query_qpc_100ns());
                    }
                    if !accepting {
                        self.record_auto_resume_safe_since = None;
                    }
                }
                RecordEffect::SwitchRecorderTarget { hwnd } => {
                    if let Some(rec) = &self.active_recorder {
                        if is_window_minimized(hwnd) {
                            restore_window_no_activate(hwnd);
                        }
                        rec.switch_target(hwnd, get_window_pid(hwnd));
                    }
                }
                RecordEffect::StartRecorder { .. } | RecordEffect::PromptUnlockConfirm { .. } => {}
            }
        }
    }

    fn handle_record_events(&mut self) {
        let mut events = Vec::new();
        if let Some(rec) = &self.active_recorder {
            while let Some(ev) = rec.try_recv_event() {
                events.push(ev);
            }
        }
        if events.is_empty() {
            return;
        }

        for ev in events {
            match ev {
                RecorderEvent::Started => {
                    let _ = self.sync_ui_record_state();
                    self.sync_tray_tooltip();
                    self.hud.invalidate_all();
                }
                RecorderEvent::AudioWarning { kind, reason } => {
                    tracing::warn!(?kind, %reason, "recording audio degraded");
                    self.hud.model_mut().status_banner =
                        Some(notice_for_audio_warning(kind).to_string());
                    self.hud.invalidate_all();
                }
                RecorderEvent::TargetSwitched { hwnd } => {
                    tracing::info!(?hwnd, "recording continues from another window");
                    self.switch_book.confirm(hwnd);
                    self.apply_desired_gate();
                    let model = self.hud.model_mut();
                    clear_record_switch_failed_notice(model);
                    model.status_banner = banner_after_target_switched(model.status_banner.take());
                    self.hud.invalidate_all();
                }
                RecorderEvent::SwitchFailed { hwnd, reason } => {
                    tracing::warn!(?hwnd, %reason, "recording window switch failed");
                    let restore = self.switch_book.fail(
                        hwnd,
                        &mut self.record_machine,
                        &self.privacy_engine,
                        self.config.privacy.auto_shield_on_title_change,
                        |h| get_window_title(h).filter(|t| !t.trim().is_empty()),
                    );
                    let Some(restore_effects) = restore else {
                        // A newer request superseded this one; its answer decides.
                        continue;
                    };
                    self.execute_record_effects(restore_effects);
                    self.apply_desired_gate();
                    if let Some(active) = self.record_machine.active_hwnd() {
                        let _ = self.check_record_title_now(active);
                    }
                    set_record_switch_failed_notice(self.hud.model_mut());
                    self.sync_hook_filter();
                    let _ = self.sync_ui_record_state();
                    self.sync_tray_tooltip();
                    self.hud.invalidate_all();
                }
                RecorderEvent::TargetClosed => {
                    if let Some(hwnd) = self.record_machine.active_hwnd() {
                        self.handle_record_event(RecordEvent::WindowClosed(hwnd));
                    }
                }
                RecorderEvent::Finished {
                    final_path,
                    duration_ms,
                    frame_count,
                } => {
                    tracing::info!(duration_ms, frame_count, "window recording saved");
                    drop(self.active_recorder.take());
                    self.record_gate = None;
                    self.record_auto_resume_safe_since = None;
                    self.record_last_title_poll = None;
                    self.switch_book.clear();
                    let model = self.hud.model_mut();
                    model.last_saved_path =
                        saved_path_after_event(&SavedPathEvent::Finished(final_path.clone()));

                    let next_target = finish_recording_state(
                        &mut self.record_machine,
                        &mut self.pending_record_start,
                        &mut self.last_saved_recording,
                        &mut self.saved_banner_expires_at,
                        &self.privacy_engine,
                        self.config.privacy.auto_shield_on_title_change,
                        final_path,
                        Instant::now(),
                    );
                    self.sync_hook_filter();
                    if let Some(next) = next_target {
                        self.start_recording_now(next);
                    } else {
                        let _ = self.sync_ui_record_state();
                        self.sync_tray_tooltip();
                        self.hud.invalidate_all();
                    }
                }
                RecorderEvent::Failed(reason) => {
                    tracing::warn!(%reason, "window recording failed");
                    drop(self.active_recorder.take());
                    self.record_gate = None;
                    self.record_auto_resume_safe_since = None;
                    self.record_last_title_poll = None;
                    self.pending_record_start = None;
                    self.switch_book.clear();
                    self.last_saved_recording = None;
                    self.saved_banner_expires_at = None;
                    self.rollback_record_machine_to_idle();
                    self.sync_hook_filter();

                    let lower = reason.to_ascii_lowercase();
                    let elevated = lower.contains("elevated") || lower.contains("access denied");
                    self.hud.model_mut().status_banner =
                        Some(notice_for_record_failure(elevated).to_string());
                    let _ = self.sync_ui_record_state();
                    self.sync_tray_tooltip();
                    self.hud.show_control_center();
                    self.hud.invalidate_all();
                }
            }
        }
    }

    fn rollback_record_machine_to_idle(&mut self) {
        if !matches!(
            self.record_machine.state(),
            RecordState::Idle | RecordState::Finalizing { .. }
        ) {
            let _ = self.record_machine.handle(
                RecordEvent::Stop,
                &self.privacy_engine,
                self.config.privacy.auto_shield_on_title_change,
            );
        }
        let _ = self.record_machine.handle(
            RecordEvent::Finalized,
            &self.privacy_engine,
            self.config.privacy.auto_shield_on_title_change,
        );
    }

    fn check_record_title_now(&mut self, hwnd: WindowId) -> bool {
        let settled = self.switch_book.confirmed_hwnd() == self.record_machine.active_hwnd();
        let changed = sync_record_title_with(
            &mut self.record_machine,
            if settled {
                self.record_gate.as_deref()
            } else {
                None
            },
            &mut self.record_auto_resume_safe_since,
            &self.privacy_engine,
            self.config.privacy.auto_shield_on_title_change,
            hwnd,
            get_window_title,
            query_qpc_100ns(),
        );
        self.apply_desired_gate();
        if changed {
            let _ = self.sync_ui_record_state();
            self.sync_tray_tooltip();
            self.hud.invalidate_all();
        }
        changed
    }

    fn tick_recording(&mut self, now: Instant) {
        let settled = self.switch_book.confirmed_hwnd() == self.record_machine.active_hwnd();
        if let Some(hwnd) = self.record_machine.active_hwnd() {
            if !is_window_alive(hwnd) {
                self.handle_record_event(RecordEvent::WindowClosed(hwnd));
            } else {
                let due_poll = self
                    .record_last_title_poll
                    .is_none_or(|prev| now.saturating_duration_since(prev) >= RECORD_POLL_INTERVAL);
                if due_poll {
                    self.record_last_title_poll = Some(now);
                    let _ = sync_record_title_with(
                        &mut self.record_machine,
                        if settled {
                            self.record_gate.as_deref()
                        } else {
                            None
                        },
                        &mut self.record_auto_resume_safe_since,
                        &self.privacy_engine,
                        self.config.privacy.auto_shield_on_title_change,
                        hwnd,
                        get_window_title,
                        query_qpc_100ns(),
                    );
                }
                let _ = step_record_auto_resume_with(
                    &mut self.record_machine,
                    if settled {
                        self.record_gate.as_deref()
                    } else {
                        None
                    },
                    &mut self.record_auto_resume_safe_since,
                    &self.privacy_engine,
                    &self.config.privacy,
                    now,
                    get_window_title,
                    query_qpc_100ns(),
                );
            }
        }

        self.apply_desired_gate();
        let expired = expire_saved_banner_if_due(
            &mut self.last_saved_recording,
            &mut self.saved_banner_expires_at,
            now,
        );
        let ui_changed = self.sync_ui_record_state();
        self.sync_tray_tooltip();
        if expired || ui_changed {
            self.hud.invalidate_all();
        }
    }

    fn sync_ui_record_state(&mut self) -> bool {
        let elapsed_ms = self
            .active_recorder
            .as_ref()
            .map_or(0, ActiveRecorder::active_elapsed_ms);
        let next = build_record_ui_status(
            self.record_machine.state(),
            elapsed_ms,
            self.last_saved_recording.as_ref(),
        );
        let user_paused = self.record_machine.is_user_paused();
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        // Only a live user pause blinks; a privacy pause shows no timer blink, so no repaints.
        let blink_on = record_blink_on(
            user_paused && matches!(self.record_machine.state(), RecordState::Recording { .. }),
            now_ms,
        );
        let model = self.hud.model_mut();
        let mut changed = record_ui_needs_repaint(&model.record_status, &next);
        model.record_status = next;
        if model.record_user_paused != user_paused || model.record_blink_on != blink_on {
            model.record_user_paused = user_paused;
            model.record_blink_on = blink_on;
            changed = true;
        }
        // A confirm card never outlives the recording it asks about.
        if model.drop_stale_record_confirm() {
            changed = true;
        }
        changed
    }

    fn clear_recording_status_banner(&mut self) {
        let model = self.hud.model_mut();
        clear_record_switch_failed_notice(model);
        if model
            .status_banner
            .as_deref()
            .is_some_and(is_recording_status_banner)
        {
            model.status_banner = None;
        }
    }

    fn shutdown_active_recorder(&mut self) {
        self.pending_record_start = None;
        self.record_auto_resume_safe_since = None;
        self.record_last_title_poll = None;
        if let Some(rec) = self.active_recorder.take() {
            rec.stop_and_join(RECORD_SHUTDOWN_TIMEOUT);
        }
        self.record_gate = None;
        self.rollback_record_machine_to_idle();
        self.sync_hook_filter();
    }

    fn resolve_app_name_for_dialog(&self, hwnd: WindowId, fallback: &str) -> String {
        if let Some(entry) = self.hud.model().windows.iter().find(|w| w.info.id == hwnd) {
            if !entry.info.process_name.is_empty() {
                return entry.info.process_name.clone();
            }
        }
        if let Some(proc_name) = stage_slot_process_name(self.stage.state(), hwnd) {
            if !proc_name.is_empty() {
                return proc_name.to_string();
            }
        }
        fallback.to_string()
    }

    fn persist_pill_position_if_changed(&mut self) {
        let pos = self.hud.pill_logical_position();
        if pos != self.config.general.pill_position {
            self.config.general.pill_position = pos;
            self.hud.model_mut().config.general.pill_position = pos;
            if let Err(err) = save_config_atomic(&self.config_path, &self.config) {
                tracing::warn!(error = %err, "failed_to_persist_pill_position");
            } else {
                self.last_disk_config = self.config.clone();
            }
        }
    }
}

impl Drop for ShareStageRuntime {
    fn drop(&mut self) {
        // 0. Finalize any active MP4 recording before tearing down hooks, HUD, or GPU.
        self.shutdown_active_recorder();
        self.cursor_fence.release();
        for parked in self.parked_sources.drain(..) {
            parked.put_away();
        }
        // 1. Delete tray icon while `hud.main_hwnd()` (`cc_hwnd`) is still valid.
        drop(self.tray.take());
        // 2. Unhook WinEvents and stop worker thread while `controller.hwnd` is still valid.
        drop(self.win_hooks.take());
        drop(self.worker.take());
        // 3. Unregister output sink HWNDs from panic hook and tear down GPU/WGC/sinks.
        if let Some(mut gpu) = self.gpu.take() {
            if let Some(sink) = gpu.hdmi_sink.take() {
                unregister_sink_hwnd(&self.sink_hwnds, sink.hwnd());
                drop(sink);
            }
            if let Some(sink) = gpu.teams_sink.take() {
                unregister_sink_hwnd(&self.sink_hwnds, sink.hwnd());
                drop(sink);
            }
            drop(gpu);
        }
        // Remaining fields (`hotkeys`, `hud`, `controller`) drop in field declaration order.
    }
}

fn build_render_plan<'a>(
    state: &StageState,
    compositor: &'a StageCompositor,
    latest_frames: &'a [Option<CapturedFrame>; 2],
    curtain_style: CurtainStyle,
) -> RenderPlan<'a> {
    let mode = match state {
        StageState::Standby => RenderMode::Standby,
        StageState::Curtain { .. } | StageState::AutoShielded { .. } => RenderMode::Curtain,
        StageState::Frozen { previous, .. } => match previous {
            LiveLayout::Single(_) => match compositor.freeze_texture(SlotId::A) {
                Some((tex, size)) => RenderMode::Single { tex, size },
                None => RenderMode::Curtain,
            },
            LiveLayout::Split { ratio, .. } => {
                match (
                    compositor.freeze_texture(SlotId::A),
                    compositor.freeze_texture(SlotId::B),
                ) {
                    (Some(left), Some(right)) => RenderMode::Split {
                        left,
                        right,
                        ratio: *ratio,
                    },
                    (Some((tex, size)), None) | (None, Some((tex, size))) => {
                        RenderMode::Single { tex, size }
                    }
                    (None, None) => RenderMode::Curtain,
                }
            }
        },
        StageState::Live(layout) => match layout {
            LiveLayout::Single(a) => {
                match slot_render_source(SlotId::A, a.feed, compositor, latest_frames) {
                    Some((tex, size)) => RenderMode::Single { tex, size },
                    None => RenderMode::Curtain,
                }
            }
            LiveLayout::Split { a, b, ratio } => {
                match (
                    slot_render_source(SlotId::A, a.feed, compositor, latest_frames),
                    slot_render_source(SlotId::B, b.feed, compositor, latest_frames),
                ) {
                    (Some(left), Some(right)) => RenderMode::Split {
                        left,
                        right,
                        ratio: *ratio,
                    },
                    (Some((tex, size)), None) | (None, Some((tex, size))) => {
                        RenderMode::Single { tex, size }
                    }
                    (None, None) => RenderMode::Curtain,
                }
            }
        },
    };
    RenderPlan {
        mode,
        curtain_style,
    }
}

fn slot_render_source<'a>(
    slot: SlotId,
    feed: SlotFeed,
    compositor: &'a StageCompositor,
    latest_frames: &'a [Option<CapturedFrame>; 2],
) -> Option<(
    &'a windows::Win32::Graphics::Direct3D11::ID3D11Texture2D,
    (u32, u32),
)> {
    if feed == SlotFeed::SoftFrozen {
        compositor.freeze_texture(slot)
    } else {
        let idx = WgcCaptureManager::slot_index(slot);
        latest_frames[idx]
            .as_ref()
            .map(|f| (&f.texture, (f.width, f.height)))
    }
}

fn map_curtain_style(raw: &str) -> CurtainStyle {
    match raw {
        "pure_black" | "solid_black" => CurtainStyle::PureBlack,
        "slate_text" => CurtainStyle::SlateText,
        _ => CurtainStyle::Midnight,
    }
}

fn parse_fixed_teams_resolution(raw: &str) -> Option<(u32, u32)> {
    match raw.trim() {
        "1920x1080" => Some((1920, 1080)),
        "1280x720" => Some((1280, 720)),
        _ => None,
    }
}

fn format_hotkey_conflicts(conflicts: &[HotkeyConflict]) -> Vec<(String, String)> {
    conflicts
        .iter()
        .map(|c| {
            (
                c.action.as_id().to_string(),
                format!("{}: {}", c.chord, c.reason),
            )
        })
        .collect()
}

fn should_accept_item_closed(
    state: &StageState,
    slot_idx: usize,
    closed_hwnd_raw: isize,
) -> Option<WindowId> {
    let slot = WgcCaptureManager::slot_from_index(slot_idx)?;
    let closed_hwnd = WindowId(closed_hwnd_raw as usize as u64);
    if closed_hwnd.0 == 0 {
        return None;
    }
    let current_hwnd = slot_hwnd_in_state(state, slot)?;
    if current_hwnd == closed_hwnd {
        Some(closed_hwnd)
    } else {
        None
    }
}

fn sync_titles_before_stage_event<F>(
    stage: &mut StageMachine,
    engine: &PrivacyRuleEngine,
    event: &mut StageEvent,
    read_title: F,
) where
    F: Fn(WindowId) -> Option<String>,
{
    match event {
        StageEvent::SelectPrimary { hwnd, title, .. }
        | StageEvent::SelectSecondary { hwnd, title, .. } => {
            if let Some(live_title) = read_title(*hwnd) {
                *title = live_title;
            }
        }
        StageEvent::ToggleFreeze if matches!(stage.state(), StageState::Frozen { .. }) => {
            refresh_non_live_slot_titles(stage, engine, read_title);
        }
        StageEvent::ToggleCurtain
            if matches!(stage.state(), StageState::Curtain { previous: Some(_) }) =>
        {
            refresh_non_live_slot_titles(stage, engine, read_title);
        }
        StageEvent::RequestResume { .. }
            if matches!(stage.state(), StageState::AutoShielded { .. }) =>
        {
            refresh_non_live_slot_titles(stage, engine, read_title);
        }
        StageEvent::WindowRestored(_) if !matches!(stage.state(), StageState::Live(_)) => {
            refresh_non_live_slot_titles(stage, engine, read_title);
        }
        _ => {}
    }
}

fn refresh_non_live_slot_titles<F>(
    stage: &mut StageMachine,
    engine: &PrivacyRuleEngine,
    read_title: F,
) where
    F: Fn(WindowId) -> Option<String>,
{
    let slots: Vec<(WindowId, String)> = match stage.state() {
        StageState::Standby | StageState::Live(_) | StageState::Curtain { previous: None } => {
            return
        }
        StageState::Frozen { previous: l, .. }
        | StageState::Curtain { previous: Some(l) }
        | StageState::AutoShielded { previous: l, .. } => match l {
            LiveLayout::Single(a) => vec![(a.hwnd, a.title.clone())],
            LiveLayout::Split { a, b, .. } => {
                vec![(a.hwnd, a.title.clone()), (b.hwnd, b.title.clone())]
            }
        },
    };
    for (hwnd, old_title) in slots {
        if let Some(live_title) = read_title(hwnd) {
            if live_title != old_title {
                let _ = stage.handle(
                    StageEvent::TitleChanged {
                        hwnd,
                        new_title: live_title,
                    },
                    engine,
                );
            }
        }
    }
}

fn stored_slot_title(state: &StageState, hwnd: WindowId) -> Option<String> {
    let layout = match state {
        StageState::Standby | StageState::Curtain { previous: None } => return None,
        StageState::Live(l)
        | StageState::Frozen { previous: l, .. }
        | StageState::Curtain { previous: Some(l) }
        | StageState::AutoShielded { previous: l, .. } => l,
    };
    match layout {
        LiveLayout::Single(a) => (a.hwnd == hwnd).then(|| a.title.clone()),
        LiveLayout::Split { a, b, .. } => {
            if a.hwnd == hwnd {
                Some(a.title.clone())
            } else if b.hwnd == hwnd {
                Some(b.title.clone())
            } else {
                None
            }
        }
    }
}

fn stage_slot_process_name(state: &StageState, hwnd: WindowId) -> Option<&str> {
    let layout = match state {
        StageState::Standby | StageState::Curtain { previous: None } => return None,
        StageState::Live(l)
        | StageState::Frozen { previous: l, .. }
        | StageState::Curtain { previous: Some(l) }
        | StageState::AutoShielded { previous: l, .. } => l,
    };
    match layout {
        LiveLayout::Single(a) => (a.hwnd == hwnd).then_some(a.process_name.as_str()),
        LiveLayout::Split { a, b, .. } => {
            if a.hwnd == hwnd {
                Some(a.process_name.as_str())
            } else if b.hwnd == hwnd {
                Some(b.process_name.as_str())
            } else {
                None
            }
        }
    }
}

fn entered_standby_or_shield(prev: &StageState, next: &StageState) -> bool {
    std::mem::discriminant(prev) != std::mem::discriminant(next)
        && matches!(
            next,
            StageState::Standby | StageState::Curtain { .. } | StageState::AutoShielded { .. }
        )
}

fn advance_recovery_on_failure(rec: &mut DeviceRecoveryState, now: Instant) -> bool {
    if let Some(next_delay) = rec.backoff.next_delay() {
        rec.next_retry_at = now + next_delay;
        true
    } else {
        false
    }
}

fn render_curtain_banner_rgba(message: &str) -> (u32, u32, Vec<u8>) {
    const W: u32 = 960;
    const H: u32 = 240;
    let mut pm = Pixmap::new(W, H).expect("960x240 Pixmap::new");
    pm.fill(Color::from_rgba8(15, 23, 42, 255));

    let card = RectF {
        x: 40.0,
        y: 20.0,
        width: 880.0,
        height: 200.0,
    };
    fill_rounded_rect(&mut pm.as_mut(), card, 16.0, [30, 41, 59, 255]);
    stroke_rounded_rect_inset(&mut pm.as_mut(), card, 16.0, [51, 65, 85, 255]);

    fill_circle(&mut pm.as_mut(), 480.0, 74.0, 24.0, [51, 65, 85, 255]);
    draw_glyph_centered(
        &mut pm.as_mut(),
        22.0,
        '\u{E72E}',
        480.0,
        74.0,
        [226, 232, 240, 255],
    );

    let text = if message.trim().is_empty() {
        strings::DISPLAY_CURTAIN_DEFAULT_MSG.get()
    } else {
        message.trim()
    };
    let lines = wrap_text(FontFace::Display, 28.0, text, 800.0, 2);
    if lines.len() <= 1 {
        let line = lines.first().map(String::as_str).unwrap_or(text);
        draw_text_centered(
            &mut pm.as_mut(),
            FontFace::Display,
            28.0,
            line,
            RectF {
                x: 64.0,
                y: 122.0,
                width: 832.0,
                height: 60.0,
            },
            [248, 250, 252, 255],
        );
    } else {
        draw_text_centered(
            &mut pm.as_mut(),
            FontFace::Display,
            26.0,
            &lines[0],
            RectF {
                x: 64.0,
                y: 112.0,
                width: 832.0,
                height: 40.0,
            },
            [248, 250, 252, 255],
        );
        draw_text_centered(
            &mut pm.as_mut(),
            FontFace::Display,
            26.0,
            &lines[1],
            RectF {
                x: 64.0,
                y: 152.0,
                width: 832.0,
                height: 40.0,
            },
            [248, 250, 252, 255],
        );
    }

    (W, H, pm.data().to_vec())
}

fn slot_hwnd_in_state(state: &StageState, slot: SlotId) -> Option<WindowId> {
    let layout = match state {
        StageState::Standby | StageState::Curtain { previous: None } => return None,
        StageState::Live(l)
        | StageState::Frozen { previous: l, .. }
        | StageState::Curtain { previous: Some(l) }
        | StageState::AutoShielded { previous: l, .. } => l,
    };
    match (layout, slot) {
        (LiveLayout::Single(a), SlotId::A) => Some(a.hwnd),
        (LiveLayout::Single(_), SlotId::B) => None,
        (LiveLayout::Split { a, .. }, SlotId::A) => Some(a.hwnd),
        (LiveLayout::Split { b, .. }, SlotId::B) => Some(b.hwnd),
    }
}

fn stage_slots_snapshot(state: &StageState) -> Vec<(SlotId, WindowId, SlotFeed)> {
    let layout = match state {
        StageState::Standby | StageState::Curtain { previous: None } => return Vec::new(),
        StageState::Live(l)
        | StageState::Frozen { previous: l, .. }
        | StageState::Curtain { previous: Some(l) }
        | StageState::AutoShielded { previous: l, .. } => l,
    };
    match layout {
        LiveLayout::Single(a) => vec![(SlotId::A, a.hwnd, a.feed)],
        LiveLayout::Split { a, b, .. } => {
            vec![(SlotId::A, a.hwnd, a.feed), (SlotId::B, b.hwnd, b.feed)]
        }
    }
}

fn active_primary_secondary_hwnds(state: &StageState) -> (Option<WindowId>, Option<WindowId>) {
    let layout = match state {
        StageState::Standby | StageState::Curtain { previous: None } => return (None, None),
        StageState::Live(l)
        | StageState::Frozen { previous: l, .. }
        | StageState::Curtain { previous: Some(l) }
        | StageState::AutoShielded { previous: l, .. } => l,
    };
    match layout {
        LiveLayout::Single(a) => (Some(a.hwnd), None),
        LiveLayout::Split { a, b, .. } => (Some(a.hwnd), Some(b.hwnd)),
    }
}

fn is_window_gone(hwnd: WindowId) -> bool {
    !is_window_alive(hwnd) || is_window_minimized(hwnd) || is_window_hidden(hwnd)
}

/// An app that rearranges its windows hides one for some tens of milliseconds: not a change.
const HIDDEN_FOR_GOOD: Duration = Duration::from_millis(400);

#[derive(Debug, PartialEq, Eq)]
enum HiddenChange {
    Hidden,
    Shown,
}

/// The sources that are hidden, since when, and whether that was reported.
#[derive(Default)]
struct HiddenSources(Vec<(WindowId, Instant, bool)>);

impl HiddenSources {
    fn keep_only(&mut self, sources: &[WindowId]) {
        self.0.retain(|(id, ..)| sources.contains(id));
    }

    fn look(&mut self, id: WindowId, hidden: bool, now: Instant) -> Option<HiddenChange> {
        let known = self.0.iter().position(|(known, ..)| *known == id);
        match (known, hidden) {
            (None, true) => {
                self.0.push((id, now, false));
                None
            }
            (Some(i), true) => {
                let (_, since, reported) = &mut self.0[i];
                if *reported || now.saturating_duration_since(*since) < HIDDEN_FOR_GOOD {
                    return None;
                }
                *reported = true;
                Some(HiddenChange::Hidden)
            }
            (Some(i), false) => {
                let (.., reported) = self.0.remove(i);
                reported.then_some(HiddenChange::Shown)
            }
            (None, false) => None,
        }
    }
}

/// Whether Windows, not the user, just made another window active: it does so at once when the
/// active one is closed or minimized. Later than that, it is the user's choice.
fn windows_picked_next(previous_gone: bool, gone_since: Option<Instant>, now: Instant) -> bool {
    previous_gone
        && gone_since.is_none_or(|t| now.saturating_duration_since(t) < Duration::from_millis(300))
}

/// Large picture changes of one window, counted in quarter seconds over the last second and a half.
#[derive(Debug, Clone, Copy)]
struct Motion {
    /// Start of the newest part, which is `parts[0]`.
    newest: Instant,
    last: Instant,
    parts: [u8; Self::PARTS],
}

impl Motion {
    const PART: Duration = Duration::from_millis(250);
    const PARTS: usize = 6;

    fn new(now: Instant) -> Self {
        Self {
            newest: now,
            last: now,
            parts: [0; Self::PARTS],
        }
    }

    fn note(&mut self, now: Instant) {
        let passed =
            now.saturating_duration_since(self.newest).as_millis() / Self::PART.as_millis();
        if passed >= Self::PARTS as u128 {
            *self = Self::new(now);
        } else if passed > 0 {
            let passed = passed as usize;
            self.parts.rotate_right(passed);
            self.parts[..passed].fill(0);
            self.newest += Self::PART * passed as u32;
        }
        self.parts[0] = self.parts[0].saturating_add(1);
        self.last = now;
    }

    /// Whether the picture changed steadily until just now, as a video's does. A click or a short
    /// scroll does not count. The newest part may only have begun.
    fn was_playing(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.last) <= 2 * Self::PART
            && self.parts[1..].iter().all(|n| *n >= 2)
    }
}

fn note_motion(motions: &mut Vec<(WindowId, Motion)>, hwnd: WindowId, now: Instant) {
    if let Some((_, motion)) = motions.iter_mut().find(|(id, _)| *id == hwnd) {
        motion.note(now);
    } else {
        let mut motion = Motion::new(now);
        motion.note(now);
        motions.push((hwnd, motion));
    }
}

/// The presented windows whose last frame is held because they were minimized.
fn soft_minimized_hwnds(state: &StageState) -> Vec<WindowId> {
    match state {
        StageState::Frozen {
            previous,
            soft_minimize: true,
        } => match previous {
            LiveLayout::Single(a) => vec![a.hwnd],
            LiveLayout::Split { a, b, .. } => vec![a.hwnd, b.hwnd],
        },
        StageState::Live(LiveLayout::Split { a, b, .. }) => [a, b]
            .into_iter()
            .filter(|s| s.feed == SlotFeed::SoftFrozen)
            .map(|s| s.hwnd)
            .collect(),
        _ => Vec::new(),
    }
}

fn is_tracked_stage_hwnd(state: &StageState, hwnd: WindowId) -> bool {
    hwnd.0 != 0
        && stage_slots_snapshot(state)
            .into_iter()
            .any(|(_, tracked, _)| tracked == hwnd)
}

fn filter_tracked_win_hook_event(state: &StageState, ev: WinHookEvent) -> Option<StageEvent> {
    let hwnd = match ev {
        WinHookEvent::MinimizeStart(hwnd)
        | WinHookEvent::MinimizeEnd(hwnd)
        | WinHookEvent::Destroyed(hwnd) => hwnd,
        WinHookEvent::NameChanged(_) | WinHookEvent::ForegroundChanged(_) => return None,
    };

    if !is_tracked_stage_hwnd(state, hwnd) {
        return None;
    }

    match ev {
        WinHookEvent::MinimizeStart(hwnd) => Some(StageEvent::WindowMinimized(hwnd)),
        WinHookEvent::MinimizeEnd(hwnd) => Some(StageEvent::WindowRestored(hwnd)),
        WinHookEvent::Destroyed(hwnd) => Some(StageEvent::WindowClosed(hwnd)),
        WinHookEvent::NameChanged(_) | WinHookEvent::ForegroundChanged(_) => None,
    }
}

/// `entries` without ShareStage's own windows.
fn without_own_windows(
    entries: Vec<core_domain::WindowInfo>,
    own: &HashSet<WindowId>,
) -> Vec<core_domain::WindowInfo> {
    entries
        .into_iter()
        .filter(|info| !own.contains(&info.id))
        .collect()
}

fn stage_event_log_meta(event: &StageEvent) -> Option<(&'static str, WindowId, String, String)> {
    match event {
        StageEvent::SelectPrimary {
            hwnd,
            process_name,
            title,
        } => Some(("select_primary", *hwnd, process_name.clone(), title.clone())),
        StageEvent::SelectSecondary {
            hwnd,
            process_name,
            title,
        } => Some((
            "select_secondary",
            *hwnd,
            process_name.clone(),
            title.clone(),
        )),
        _ => None,
    }
}

fn is_window_alive(id: WindowId) -> bool {
    if id.0 == 0 {
        return false;
    }
    let hwnd = HWND(id.0 as usize as *mut c_void);
    unsafe { IsWindow(Some(hwnd)).as_bool() }
}

fn shell_open(path: &Path, owner: HWND) {
    let Some(s) = path.to_str() else {
        return;
    };
    let wide = to_wide_nul(s);
    unsafe {
        let _ = ShellExecuteW(
            Some(owner),
            w!("open"),
            PCWSTR(wide.as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        );
    }
}

fn shell_select_in_explorer(path: &Path, owner: HWND) {
    let Some(s) = path.to_str() else {
        return;
    };
    let params = format!("/select,\"{s}\"");
    let wide_params = to_wide_nul(&params);
    unsafe {
        let _ = ShellExecuteW(
            Some(owner),
            w!("open"),
            w!("explorer.exe"),
            PCWSTR(wide_params.as_ptr()),
            None,
            SW_SHOWNORMAL,
        );
    }
}

fn current_local_ymdh_m() -> (i32, u32, u32, u32, u32) {
    // SAFETY: `GetLocalTime` writes the current local system time by value.
    let st = unsafe { GetLocalTime() };
    (
        i32::from(st.wYear),
        u32::from(st.wMonth),
        u32::from(st.wDay),
        u32::from(st.wHour),
        u32::from(st.wMinute),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ToggleRecordOutcome {
    OpenSwitcher,
    StopRecording,
    IgnoreFinalizing,
}

fn plan_toggle_record_action(state: &RecordState) -> ToggleRecordOutcome {
    match state {
        RecordState::Idle => ToggleRecordOutcome::OpenSwitcher,
        RecordState::Recording { .. } | RecordState::AutoPausedPrivacy { .. } => {
            ToggleRecordOutcome::StopRecording
        }
        RecordState::Finalizing { .. } => ToggleRecordOutcome::IgnoreFinalizing,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum StartOrQueueRecord {
    StartNow(RecordTarget),
    QueuedPendingStop { stop_effects: Vec<RecordEffect> },
    QueuedWhileFinalizing,
}

fn prepare_start_or_queue_recording(
    record_machine: &mut RecordMachine,
    pending_record_start: &mut Option<RecordTarget>,
    privacy_engine: &PrivacyRuleEngine,
    auto_shield_on_title_change: bool,
    target: RecordTarget,
) -> StartOrQueueRecord {
    match record_machine.state() {
        RecordState::Idle => StartOrQueueRecord::StartNow(target),
        RecordState::Recording { .. } | RecordState::AutoPausedPrivacy { .. } => {
            *pending_record_start = Some(target);
            let stop_effects = record_machine.handle(
                RecordEvent::Stop,
                privacy_engine,
                auto_shield_on_title_change,
            );
            StartOrQueueRecord::QueuedPendingStop { stop_effects }
        }
        RecordState::Finalizing { .. } => {
            *pending_record_start = Some(target);
            StartOrQueueRecord::QueuedWhileFinalizing
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn finish_recording_state(
    record_machine: &mut RecordMachine,
    pending_record_start: &mut Option<RecordTarget>,
    last_saved_recording: &mut Option<PathBuf>,
    saved_banner_expires_at: &mut Option<Instant>,
    privacy_engine: &PrivacyRuleEngine,
    auto_shield_on_title_change: bool,
    final_path: PathBuf,
    now: Instant,
) -> Option<RecordTarget> {
    if !matches!(
        record_machine.state(),
        RecordState::Idle | RecordState::Finalizing { .. }
    ) {
        let _ = record_machine.handle(
            RecordEvent::Stop,
            privacy_engine,
            auto_shield_on_title_change,
        );
    }
    let _ = record_machine.handle(
        RecordEvent::Finalized,
        privacy_engine,
        auto_shield_on_title_change,
    );
    if let Some(next) = pending_record_start.take() {
        Some(next)
    } else {
        *last_saved_recording = Some(final_path);
        *saved_banner_expires_at = Some(now + SAVED_RECORDING_BANNER_TTL);
        None
    }
}

/// Retargets a running recording to `target`; only a running (or privacy-paused) recording
/// can switch, so Idle/Finalizing yield no effects.
fn prepare_switch_recording(
    record_machine: &mut RecordMachine,
    privacy_engine: &PrivacyRuleEngine,
    auto_shield_on_title_change: bool,
    target: RecordTarget,
) -> Vec<RecordEffect> {
    record_machine.handle(
        RecordEvent::SwitchTarget {
            hwnd: target.hwnd,
            process_name: target.process_name,
            title: target.title,
        },
        privacy_engine,
        auto_shield_on_title_change,
    )
}

/// The recorder gate is open iff the machine is Recording and the recorder is confirmed to
/// sit on the machine's window (a pending switch keeps it closed).
/// A user pause keeps it closed whatever the state.
fn desired_gate(state: &RecordState, user_paused: bool, confirmed: Option<WindowId>) -> bool {
    if user_paused {
        return false;
    }
    match state {
        RecordState::Recording { target, .. } => confirmed == Some(target.hwnd),
        _ => false,
    }
}

/// The frozen timer blinks (500 ms on, 500 ms off) only while the user has paused.
fn record_blink_on(user_paused: bool, now_ms: u64) -> bool {
    !user_paused || (now_ms / 500).is_multiple_of(2)
}

/// Tracks the window the recorder really records from (`confirmed`) next to the switch
/// requests it has not answered yet, so a failed switch can put the record machine back.
#[derive(Debug, Default)]
struct SwitchBook {
    confirmed: Option<RecordTarget>,
    pending: Vec<RecordTarget>,
    /// Temporary grants of windows left by a switch (the machine revokes them on switch).
    grants: Vec<core_domain::TemporaryGrant>,
}

impl SwitchBook {
    fn clear(&mut self) {
        *self = Self::default();
    }

    fn on_start(&mut self, target: RecordTarget) {
        self.clear();
        self.confirmed = Some(target);
    }

    /// Applies a switch request to the machine and remembers it until the recorder answers.
    fn request(
        &mut self,
        machine: &mut RecordMachine,
        engine: &PrivacyRuleEngine,
        auto_shield: bool,
        target: RecordTarget,
    ) -> Vec<RecordEffect> {
        let old = machine.active_hwnd();
        let old_grants: Vec<_> = machine
            .grants()
            .iter()
            .filter(|g| Some(g.hwnd) == old)
            .copied()
            .collect();
        let effects = prepare_switch_recording(machine, engine, auto_shield, target.clone());
        if effects.is_empty() {
            return effects;
        }
        for g in old_grants {
            if !self.grants.contains(&g) {
                self.grants.push(g);
            }
        }
        self.pending.push(target);
        effects
    }

    /// The recorder is now on `hwnd`.
    fn confirm(&mut self, hwnd: WindowId) {
        if let Some(pos) = self.pending.iter().position(|t| t.hwnd == hwnd) {
            let mut done: Vec<_> = self.pending.drain(..=pos).collect();
            self.confirmed = done.pop();
            // Only the confirmed window can ever be restored to.
            self.grants.retain(|g| g.hwnd == hwnd);
        }
    }

    fn confirmed_hwnd(&self) -> Option<WindowId> {
        self.confirmed.as_ref().map(|t| t.hwnd)
    }

    /// The machine dropped its grants (rules changed); the book must forget them too.
    fn clear_grants(&mut self) {
        self.grants.clear();
    }

    /// The recorder could not switch to `hwnd`. `None` = ignore (a newer request is in
    /// flight or there is nothing to restore); otherwise the machine is back on the
    /// confirmed window and the returned effects (gate only) must be executed.
    fn fail(
        &mut self,
        hwnd: WindowId,
        machine: &mut RecordMachine,
        engine: &PrivacyRuleEngine,
        auto_shield: bool,
        fresh_title: impl Fn(WindowId) -> Option<String>,
    ) -> Option<Vec<RecordEffect>> {
        if machine.active_hwnd() != Some(hwnd) {
            self.pending.retain(|t| t.hwnd != hwnd);
            return None;
        }
        self.pending.clear();
        let mut prev = self.confirmed.clone()?;
        if let Some(title) = fresh_title(prev.hwnd) {
            prev.title = title;
        }
        for g in self.grants.iter().filter(|g| g.hwnd == prev.hwnd) {
            let _ = machine.handle(
                RecordEvent::GrantTemporaryUnlock {
                    hwnd: g.hwnd,
                    rule_id: g.rule_id,
                },
                engine,
                auto_shield,
            );
        }
        let mut effects = prepare_switch_recording(machine, engine, auto_shield, prev);
        // The recorder never left the old window.
        effects.retain(|e| !matches!(e, RecordEffect::SwitchRecorderTarget { .. }));
        Some(effects)
    }
}

/// What changes the path shown in the Record tab's "Saved" line.
#[derive(Debug, Clone, PartialEq, Eq)]
enum SavedPathEvent {
    Finished(PathBuf),
    Started,
}

/// The saved line stays until the next recording starts.
fn saved_path_after_event(ev: &SavedPathEvent) -> Option<PathBuf> {
    match ev {
        SavedPathEvent::Finished(path) => Some(path.clone()),
        SavedPathEvent::Started => None,
    }
}

/// A successful switch clears a stale "app audio unavailable" banner (and only that one).
fn banner_after_target_switched(banner: Option<String>) -> Option<String> {
    banner.filter(|b| b != strings::NOTICE_RECORD_AUDIO_UNAVAILABLE.get())
}

fn hide_window_in_record_machine(
    record_machine: &mut RecordMachine,
    pending_record_start: &mut Option<RecordTarget>,
    privacy_engine: &PrivacyRuleEngine,
    auto_shield_on_title_change: bool,
    hwnd: WindowId,
) -> Vec<RecordEffect> {
    if pending_record_start
        .as_ref()
        .is_some_and(|pending| pending.hwnd == hwnd)
    {
        *pending_record_start = None;
    }
    record_machine.handle(
        RecordEvent::HideWindow(hwnd),
        privacy_engine,
        auto_shield_on_title_change,
    )
}

fn desired_timer_interval_ms(
    has_recovery: bool,
    stage_state: &StageState,
    has_output: bool,
    preview_visible: bool,
    _record_state: &RecordState,
) -> u32 {
    if has_recovery {
        TIMER_RECOVERY_MS
    } else if live_needs_fast_ticks(
        matches!(stage_state, StageState::Live(_)),
        has_output,
        preview_visible,
    ) {
        TIMER_LIVE_MS
    } else {
        TIMER_IDLE_MS
    }
}

fn expire_saved_banner_if_due(
    last_saved: &mut Option<PathBuf>,
    expires_at: &mut Option<Instant>,
    now: Instant,
) -> bool {
    if expires_at.is_some_and(|exp| now >= exp) {
        *expires_at = None;
        *last_saved = None;
        true
    } else {
        false
    }
}

fn build_record_ui_status(
    record_state: &RecordState,
    elapsed_ms: u64,
    last_saved: Option<&PathBuf>,
) -> RecordUiStatus {
    match record_state {
        RecordState::Idle => match last_saved {
            Some(path) => RecordUiStatus::Saved { path: path.clone() },
            None => RecordUiStatus::Idle,
        },
        RecordState::Recording { target, .. } => RecordUiStatus::Recording {
            hwnd: target.hwnd,
            title: target.title.clone(),
            elapsed_ms,
        },
        RecordState::AutoPausedPrivacy {
            target, rule_label, ..
        } => RecordUiStatus::AutoPausedPrivacy {
            hwnd: target.hwnd,
            title: target.title.clone(),
            elapsed_ms,
            rule_label: rule_label.clone(),
        },
        RecordState::Finalizing { .. } => RecordUiStatus::Finalizing,
    }
}

fn record_ui_needs_repaint(prev: &RecordUiStatus, next: &RecordUiStatus) -> bool {
    match (prev, next) {
        (RecordUiStatus::Idle, RecordUiStatus::Idle)
        | (RecordUiStatus::Finalizing, RecordUiStatus::Finalizing) => false,
        (RecordUiStatus::Saved { path: p1 }, RecordUiStatus::Saved { path: p2 }) => p1 != p2,
        (
            RecordUiStatus::Recording {
                hwnd: h1,
                title: t1,
                elapsed_ms: e1,
            },
            RecordUiStatus::Recording {
                hwnd: h2,
                title: t2,
                elapsed_ms: e2,
            },
        ) => h1 != h2 || t1 != t2 || (e1 / 1000) != (e2 / 1000),
        (
            RecordUiStatus::AutoPausedPrivacy {
                hwnd: h1,
                title: t1,
                elapsed_ms: e1,
                rule_label: r1,
            },
            RecordUiStatus::AutoPausedPrivacy {
                hwnd: h2,
                title: t2,
                elapsed_ms: e2,
                rule_label: r2,
            },
        ) => h1 != h2 || t1 != t2 || r1 != r2 || (e1 / 1000) != (e2 / 1000),
        _ => true,
    }
}

#[allow(clippy::too_many_arguments)]
fn sync_record_title_with<F>(
    record_machine: &mut RecordMachine,
    record_gate: Option<&RecordGate>,
    safe_since: &mut Option<Instant>,
    privacy_engine: &PrivacyRuleEngine,
    auto_shield_on_title_change: bool,
    hwnd: WindowId,
    read_title: F,
    now_100ns: i64,
) -> bool
where
    F: FnOnce(WindowId) -> Option<String>,
{
    let (process_name, old_title, was_paused) = match record_machine.state() {
        RecordState::Recording { target, .. } if target.hwnd == hwnd => {
            (target.process_name.clone(), target.title.clone(), false)
        }
        RecordState::AutoPausedPrivacy { target, .. } if target.hwnd == hwnd => {
            (target.process_name.clone(), target.title.clone(), true)
        }
        _ => return false,
    };

    let Some(new_title) = read_title(hwnd) else {
        return false;
    };

    if auto_shield_on_title_change {
        if let PrivacyDecision::Blocked { rule_id, .. } =
            privacy_engine.evaluate(&process_name, &new_title, record_machine.grants(), hwnd)
        {
            if let Some(gate) = record_gate {
                gate.set_accepting(false, now_100ns);
            }
            *safe_since = None;
            if !was_paused {
                let safe =
                    PiiSafeWindowLog::from_window(hwnd, &process_name, &new_title, Some(rule_id));
                log_pii_safe_window("record_privacy_auto_pause", &safe);
            }
            if !was_paused || new_title != old_title {
                let _ = record_machine.handle(
                    RecordEvent::TitleChanged { hwnd, new_title },
                    privacy_engine,
                    auto_shield_on_title_change,
                );
                return true;
            }
            return false;
        }
    }

    if new_title != old_title {
        let _ = record_machine.handle(
            RecordEvent::TitleChanged { hwnd, new_title },
            privacy_engine,
            auto_shield_on_title_change,
        );
        return true;
    }
    false
}

#[allow(clippy::too_many_arguments)]
fn step_record_auto_resume_with<F>(
    record_machine: &mut RecordMachine,
    record_gate: Option<&RecordGate>,
    safe_since: &mut Option<Instant>,
    privacy_engine: &PrivacyRuleEngine,
    privacy_cfg: &core_domain::PrivacyConfig,
    now: Instant,
    mut read_title: F,
    now_100ns: i64,
) -> bool
where
    F: FnMut(WindowId) -> Option<String>,
{
    let (hwnd, process_name, stored_title) = match record_machine.state() {
        RecordState::AutoPausedPrivacy { target, .. } => (
            target.hwnd,
            target.process_name.clone(),
            target.title.clone(),
        ),
        _ => {
            *safe_since = None;
            return false;
        }
    };

    let Some(live_title) = read_title(hwnd) else {
        *safe_since = None;
        return false;
    };
    let mut changed = false;
    if live_title != stored_title {
        let _ = record_machine.handle(
            RecordEvent::TitleChanged {
                hwnd,
                new_title: live_title.clone(),
            },
            privacy_engine,
            privacy_cfg.auto_shield_on_title_change,
        );
        changed = true;
    }

    if !matches!(
        privacy_engine.evaluate(&process_name, &live_title, record_machine.grants(), hwnd),
        PrivacyDecision::Allowed
    ) {
        *safe_since = None;
        return changed;
    }

    let since = *safe_since.get_or_insert(now);
    let delay = Duration::from_millis(privacy_cfg.auto_resume_delay_ms);
    if now.duration_since(since) >= delay {
        *safe_since = None;
        let effects = record_machine.handle(
            RecordEvent::SafeTitleResumed,
            privacy_engine,
            privacy_cfg.auto_shield_on_title_change,
        );
        for effect in effects {
            if let RecordEffect::SetRecorderGate { accepting } = effect {
                if let Some(gate) = record_gate {
                    gate.set_accepting(accepting, now_100ns);
                }
                changed = true;
            }
        }
    }
    changed
}

fn notice_for_audio_warning(kind: AudioWarningKind) -> &'static str {
    match kind {
        AudioWarningKind::AppAudioUnavailable => strings::NOTICE_RECORD_AUDIO_UNAVAILABLE.get(),
        AudioWarningKind::MicUnavailable => strings::NOTICE_RECORD_MIC_UNAVAILABLE.get(),
    }
}

fn notice_for_record_failure(elevated: bool) -> &'static str {
    if elevated {
        strings::ERR_RECORD_ELEVATED_WINDOW.get()
    } else {
        strings::NOTICE_RECORD_FAILED.get()
    }
}

fn is_recording_status_banner(msg: &str) -> bool {
    msg == strings::ERR_ELEVATED_WINDOW.get()
        || msg == strings::ERR_RECORD_ELEVATED_WINDOW.get()
        || msg == strings::NOTICE_RECORD_FAILED.get()
        || msg == strings::NOTICE_RECORD_AUDIO_UNAVAILABLE.get()
        || msg == strings::NOTICE_RECORD_MIC_UNAVAILABLE.get()
        || msg == strings::NOTICE_RECORD_SWITCH_FAILED.get()
}

/// Shows a failed window switch where the user clicked (the Record tab's status line) and in the
/// Control Center banner.
fn set_record_switch_failed_notice(model: &mut UiModel) {
    let notice = strings::NOTICE_RECORD_SWITCH_FAILED.get().to_string();
    model.output_notice = Some(notice.clone());
    model.status_banner = Some(notice);
}

/// HDMI turned on before its display is there.
#[derive(Debug, Default)]
struct HdmiWait {
    last_look: Option<Instant>,
    /// Windows was asked to extend to the display plugged in now.
    extended: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum HdmiWaitStep {
    /// Windows lists a second display: put the stage on it.
    Attach,
    /// One is plugged in, but mirrored or off.
    Extend,
    Keep,
}

impl HdmiWait {
    /// Once a second is soon enough, and asking Windows can take over a millisecond.
    fn look_is_due(&mut self, now: Instant) -> bool {
        let due = self
            .last_look
            .is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_secs(1));
        if due {
            self.last_look = Some(now);
        }
        due
    }

    /// Extends only once per plug-in, so a display Windows cannot use does not make the screen
    /// flicker again and again.
    fn next_step(&mut self, listed: bool, connected_displays: usize) -> HdmiWaitStep {
        if listed {
            return HdmiWaitStep::Attach;
        }
        let plugged_in = connected_displays >= 2;
        let first = plugged_in && !self.extended;
        self.extended = plugged_in;
        if first {
            HdmiWaitStep::Extend
        } else {
            HdmiWaitStep::Keep
        }
    }
}

fn clear_hdmi_waiting_notice(model: &mut UiModel) {
    for notice in [&mut model.output_notice, &mut model.status_banner] {
        if notice.as_deref() == Some(strings::NOTICE_HDMI_WAITING.get()) {
            *notice = None;
        }
    }
}

/// Drops the "moved the window to this computer" notice once HDMI is off.
fn clear_source_moved_notice(model: &mut UiModel) {
    for notice in [&mut model.output_notice, &mut model.status_banner] {
        if notice.as_deref() == Some(strings::NOTICE_SOURCE_MOVED.get()) {
            *notice = None;
        }
    }
}

/// Drops the failed-switch notice from the Record tab (the banner is handled by
/// `is_recording_status_banner`).
fn clear_record_switch_failed_notice(model: &mut UiModel) {
    if model.output_notice.as_deref() == Some(strings::NOTICE_RECORD_SWITCH_FAILED.get()) {
        model.output_notice = None;
    }
}

/// The tray's recording suffix: a user-paused recording reads as paused, like the bar.
fn tray_record_text(record: &RecordState, user_paused: bool) -> Option<&'static strings::Text> {
    match record {
        RecordState::Idle => None,
        RecordState::Recording { .. } if user_paused => Some(&strings::PILL_RECORD_PAUSED),
        RecordState::Recording { .. } => Some(&strings::SWITCHER_BADGE_RECORDING),
        RecordState::AutoPausedPrivacy { .. } => Some(&strings::PILL_RECORD_PAUSED),
        RecordState::Finalizing { .. } => Some(&strings::PILL_RECORD_FINALIZING),
    }
}

fn format_tray_status(stage: &StageState, record: &RecordState, user_paused: bool) -> String {
    let stage_status = match stage {
        StageState::Standby => strings::PRESENT_STATUS_STANDBY.get(),
        StageState::Live(LiveLayout::Single(_)) => strings::PRESENT_STATUS_LIVE_SINGLE.get(),
        StageState::Live(LiveLayout::Split { .. }) => strings::PRESENT_STATUS_LIVE_SPLIT.get(),
        StageState::Frozen {
            soft_minimize: true,
            ..
        } => strings::PRESENT_STATUS_SOFT_MINIMIZED.get(),
        StageState::Frozen {
            soft_minimize: false,
            ..
        } => strings::PRESENT_STATUS_FROZEN.get(),
        StageState::Curtain { .. } => strings::PRESENT_STATUS_CURTAIN.get(),
        StageState::AutoShielded { .. } => strings::PRESENT_STATUS_AUTO_SHIELDED.get(),
    };
    match tray_record_text(record, user_paused).map(strings::Text::get) {
        Some(rec) => format!("{stage_status} · {rec}"),
        None => stage_status.to_string(),
    }
}

fn build_tray_menu_items_for(
    stage_state: &StageState,
    record_state: &RecordState,
    elapsed_ms: u64,
) -> Vec<MenuItem> {
    let is_frozen = matches!(stage_state, StageState::Frozen { .. });
    let can_freeze = matches!(stage_state, StageState::Live(_) | StageState::Frozen { .. });
    let is_curtain = matches!(stage_state, StageState::Curtain { .. });

    let record_item = match record_state {
        RecordState::Recording { .. } | RecordState::AutoPausedPrivacy { .. } => MenuItem {
            id: MenuAction::StopRecording,
            icon: '\u{E71A}',
            label: strings::menu_stop_record(&strings::format_elapsed_hms(elapsed_ms)),
            enabled: true,
        },
        RecordState::Idle => MenuItem {
            id: MenuAction::OpenRecordSwitcher,
            icon: '\u{E7C8}',
            label: strings::MENU_RECORD_WINDOW.get().into(),
            enabled: true,
        },
        RecordState::Finalizing { .. } => MenuItem {
            id: MenuAction::OpenRecordSwitcher,
            icon: '\u{E7C8}',
            label: strings::MENU_RECORD_WINDOW.get().into(),
            enabled: false,
        },
    };

    vec![
        MenuItem {
            id: MenuAction::OpenSwitcher,
            icon: '\u{E721}',
            label: strings::MENU_OPEN_SWITCHER.get().into(),
            enabled: true,
        },
        record_item,
        MenuItem {
            id: MenuAction::ToggleFreeze,
            icon: '\u{E769}',
            label: if is_frozen {
                strings::MENU_UNFREEZE.get()
            } else {
                strings::MENU_FREEZE.get()
            }
            .into(),
            enabled: can_freeze,
        },
        MenuItem {
            id: MenuAction::ToggleCurtain,
            icon: if is_curtain { '\u{E890}' } else { '\u{ED1A}' },
            label: if is_curtain {
                strings::MENU_CURTAIN_OFF.get()
            } else {
                strings::MENU_CURTAIN.get()
            }
            .into(),
            enabled: true,
        },
        MenuItem {
            id: MenuAction::ToggleHdmi,
            icon: '\u{E7F8}',
            label: strings::MENU_TOGGLE_HDMI.get().into(),
            enabled: true,
        },
        MenuItem {
            id: MenuAction::ToggleTeams,
            icon: '\u{E8A7}',
            label: strings::MENU_TOGGLE_TEAMS.get().into(),
            enabled: true,
        },
        MenuItem {
            id: MenuAction::OpenControlCenter,
            icon: '\u{E713}',
            label: strings::MENU_OPEN_CONTROL_CENTER.get().into(),
            enabled: true,
        },
        MenuItem {
            id: MenuAction::Exit,
            icon: '\u{E7E8}',
            label: strings::MENU_EXIT.get().into(),
            enabled: true,
        },
    ]
}

fn same_hdmi_geometry(a: &MonitorInfo, b: &MonitorInfo) -> bool {
    a.device_name == b.device_name
        && a.left == b.left
        && a.top == b.top
        && a.width == b.width
        && a.height == b.height
}

fn to_wide_nul(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tray_retry_tests {
    use super::*;

    #[test]
    fn live_ticks_fast_only_while_a_picture_is_shown() {
        assert!(live_needs_fast_ticks(true, true, false));
        assert!(live_needs_fast_ticks(false, false, true));
        assert!(!live_needs_fast_ticks(true, false, false));
        assert!(!live_needs_fast_ticks(false, true, false));
    }

    #[test]
    fn a_missing_tray_icon_is_retried_at_once_then_every_two_seconds() {
        let t0 = Instant::now();
        assert!(tray_retry_due(None, t0));
        assert!(!tray_retry_due(Some(t0), t0 + Duration::from_millis(1999)));
        assert!(tray_retry_due(Some(t0), t0 + TRAY_RETRY_EVERY));
    }
}

/// Something that captures the microphone and can be switched while it runs.
trait MicSwitch {
    fn set_mic_enabled(&self, enabled: bool);
}

impl MicSwitch for ActiveRecorder {
    fn set_mic_enabled(&self, enabled: bool) {
        ActiveRecorder::set_mic_enabled(self, enabled);
    }
}

/// Privacy: a running recording follows the mic switch carried by an outgoing `SaveConfig`
/// at once, before the file is written and whether or not the write succeeds, so the UI
/// can never show the mic off while it is still being captured. Idempotent.
fn forward_mic_before_save(rec: Option<&impl MicSwitch>, outgoing: &AppConfig) {
    if let Some(rec) = rec {
        rec.set_mic_enabled(outgoing.recording.capture_mic);
    }
}

/// The new mic state to push to a running recording, only when the setting actually changed.
fn mic_switch_for_update(prev: &AppConfig, next: &AppConfig) -> Option<bool> {
    (prev.recording.capture_mic != next.recording.capture_mic).then_some(next.recording.capture_mic)
}

/// Whether a privacy rule blocks `info` when every temporary unlock (stage grant) is
/// ignored: the switcher never previews such a window, even while a grant allows it.
fn blocked_ignoring_grants(engine: &PrivacyRuleEngine, info: &core_domain::WindowInfo) -> bool {
    matches!(
        engine.evaluate(&info.process_name, &info.title, &[], info.id),
        PrivacyDecision::Blocked { .. }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_allowed_by_a_stage_grant_is_still_blocked_ignoring_grants() {
        let (engine, _) = PrivacyRuleEngine::from_config(&sensitive_title_cfg());
        let otp = core_domain::WindowInfo {
            id: WindowId(7),
            title: "OTP 123456".to_string(),
            process_name: "chrome.exe".to_string(),
            class_name: "Chrome_WidgetWin_1".to_string(),
            width: 800,
            height: 600,
            is_minimized: false,
        };
        let PrivacyDecision::Blocked { rule_id, .. } =
            engine.evaluate(&otp.process_name, &otp.title, &[], otp.id)
        else {
            panic!("OTP title must be blocked");
        };
        let grants = [core_domain::TemporaryGrant {
            hwnd: otp.id,
            rule_id,
        }];
        assert_eq!(
            engine.evaluate(&otp.process_name, &otp.title, &grants, otp.id),
            PrivacyDecision::Allowed
        );
        assert!(blocked_ignoring_grants(&engine, &otp));
        let plain = core_domain::WindowInfo {
            title: "Notes".to_string(),
            ..otp
        };
        assert!(!blocked_ignoring_grants(&engine, &plain));
    }

    /// Title rules for the sensitive titles used in these tests (title blocking is opt-in
    /// via regex rules in `config.toml`).
    fn sensitive_title_cfg() -> core_domain::PrivacyConfig {
        core_domain::PrivacyConfig {
            blocked_title_regexes: ["Gmail", "OTP", "Messenger", "Mật khẩu", "Vietcombank"]
                .into_iter()
                .map(|w| core_domain::NamedRegexRule {
                    label: w.to_string(),
                    pattern: format!("(?i){w}"),
                })
                .collect(),
            ..core_domain::PrivacyConfig::default()
        }
    }

    #[test]
    fn tray_shows_paused_for_a_user_paused_recording_only() {
        let recording = RecordState::Recording {
            target: record_target(1, "Deck"),
            output_path: PathBuf::from("x.mp4"),
        };
        let paused = tray_record_text(&recording, true).unwrap();
        assert!(std::ptr::eq(paused, &strings::PILL_RECORD_PAUSED));
        let live = tray_record_text(&recording, false).unwrap();
        assert!(std::ptr::eq(live, &strings::SWITCHER_BADGE_RECORDING));
        assert!(tray_record_text(&RecordState::Idle, true).is_none());
        // One global read, compared against the same text in some language.
        let status = format_tray_status(&StageState::Standby, &recording, true);
        assert!(strings::Lang::ALL
            .iter()
            .any(|l| status.ends_with(&strings::PILL_RECORD_PAUSED.in_lang(*l))));
    }

    fn record_target(hwnd: u64, title: &str) -> RecordTarget {
        RecordTarget {
            hwnd: WindowId(hwnd),
            process_name: "notepad.exe".to_string(),
            title: title.to_string(),
        }
    }

    #[test]
    fn switch_is_applied_only_while_recording_or_paused() {
        let engine = PrivacyRuleEngine::from_config(&core_domain::PrivacyConfig::default()).0;
        let mut machine = RecordMachine::new();

        // Idle: nothing to switch.
        assert!(
            prepare_switch_recording(&mut machine, &engine, true, record_target(2, "B")).is_empty()
        );

        let _ = machine.handle(
            RecordEvent::Start {
                hwnd: WindowId(1),
                process_name: "notepad.exe".to_string(),
                title: "A".to_string(),
                output_path: PathBuf::from("a.mp4"),
            },
            &engine,
            true,
        );
        let effects = prepare_switch_recording(&mut machine, &engine, true, record_target(2, "B"));
        assert!(effects.contains(&RecordEffect::SwitchRecorderTarget { hwnd: WindowId(2) }));
        assert_eq!(machine.active_hwnd(), Some(WindowId(2)));

        // Finalizing: ignored.
        let _ = machine.handle(RecordEvent::Stop, &engine, true);
        assert!(
            prepare_switch_recording(&mut machine, &engine, true, record_target(3, "C")).is_empty()
        );
    }

    #[test]
    fn saved_line_shows_last_file_until_next_recording() {
        let saved = PathBuf::from("demo.mp4");
        assert_eq!(
            saved_path_after_event(&SavedPathEvent::Finished(saved.clone())),
            Some(saved)
        );
        assert_eq!(saved_path_after_event(&SavedPathEvent::Started), None);
    }

    #[test]
    fn switch_clears_only_the_app_audio_banner() {
        let app = strings::NOTICE_RECORD_AUDIO_UNAVAILABLE.get().to_string();
        let mic = strings::NOTICE_RECORD_MIC_UNAVAILABLE.get().to_string();
        assert_eq!(banner_after_target_switched(Some(app)), None);
        assert_eq!(banner_after_target_switched(Some(mic.clone())), Some(mic));
        assert_eq!(banner_after_target_switched(None), None);
    }

    fn started_book(
        engine: &PrivacyRuleEngine,
        grant_a: bool,
    ) -> (RecordMachine, SwitchBook, RecordTarget) {
        let mut machine = RecordMachine::new();
        if grant_a {
            let _ = machine.handle(
                RecordEvent::GrantTemporaryUnlock {
                    hwnd: WindowId(1),
                    rule_id: core_domain::RuleId::TitleRegex(0),
                },
                engine,
                true,
            );
        }
        let a = record_target(1, if grant_a { "Gmail inbox" } else { "A" });
        let _ = machine.handle(
            RecordEvent::Start {
                hwnd: a.hwnd,
                process_name: a.process_name.clone(),
                title: a.title.clone(),
                output_path: PathBuf::from("a.mp4"),
            },
            engine,
            true,
        );
        let mut book = SwitchBook::default();
        book.on_start(a.clone());
        (machine, book, a)
    }

    fn no_title(_: WindowId) -> Option<String> {
        None
    }

    #[test]
    fn single_failed_switch_restores_window_gate_and_grant() {
        let (engine, _) = PrivacyRuleEngine::from_config(&sensitive_title_cfg());
        let (mut m, mut book, _) = started_book(&engine, true);
        assert!(matches!(m.state(), RecordState::Recording { .. }));
        let fx = book.request(&mut m, &engine, true, record_target(2, "Messenger"));
        assert!(fx.contains(&RecordEffect::SetRecorderGate { accepting: false }));
        assert!(matches!(m.state(), RecordState::AutoPausedPrivacy { .. }));

        let restore = book
            .fail(WindowId(2), &mut m, &engine, true, no_title)
            .expect("restores");
        assert!(restore.contains(&RecordEffect::SetRecorderGate { accepting: true }));
        assert!(!restore
            .iter()
            .any(|e| matches!(e, RecordEffect::SwitchRecorderTarget { .. })));
        // The session grant for A came back: A records again, not auto-paused.
        assert!(matches!(m.state(), RecordState::Recording { .. }));
        assert_eq!(m.active_hwnd(), Some(WindowId(1)));
    }

    #[test]
    fn revoked_grant_is_not_restored_after_a_round_trip() {
        let (engine, _) = PrivacyRuleEngine::from_config(&sensitive_title_cfg());
        let (mut m, mut book, _) = started_book(&engine, true);
        book.request(&mut m, &engine, true, record_target(2, "B"));
        book.confirm(WindowId(2));
        book.request(&mut m, &engine, true, record_target(1, "Gmail inbox"));
        book.confirm(WindowId(1));
        assert!(matches!(m.state(), RecordState::AutoPausedPrivacy { .. }));
        book.request(&mut m, &engine, true, record_target(3, "C"));
        let _ = book.fail(WindowId(3), &mut m, &engine, true, no_title);
        assert_eq!(m.active_hwnd(), Some(WindowId(1)));
        assert!(matches!(m.state(), RecordState::AutoPausedPrivacy { .. }));
    }

    #[test]
    fn rules_update_forgets_snapshotted_grants() {
        let (engine, _) = PrivacyRuleEngine::from_config(&sensitive_title_cfg());
        let (mut m, mut book, _) = started_book(&engine, true);
        book.request(&mut m, &engine, true, record_target(2, "Messenger"));
        book.clear_grants();
        let _ = m.handle(RecordEvent::PrivacyRulesUpdated, &engine, true);
        let _ = book.fail(WindowId(2), &mut m, &engine, true, no_title);
        assert_eq!(m.active_hwnd(), Some(WindowId(1)));
        assert!(matches!(m.state(), RecordState::AutoPausedPrivacy { .. }));
    }

    #[test]
    fn desired_gate_stays_closed_while_user_paused() {
        let (engine, _) = PrivacyRuleEngine::from_config(&sensitive_title_cfg());
        let (m, book, _) = started_book(&engine, true);
        let st = m.state();
        let c = book.confirmed_hwnd();
        assert!(desired_gate(st, false, c));
        assert!(!desired_gate(st, true, c));
        // Any non-Recording state keeps it closed regardless.
        assert!(!desired_gate(&RecordState::Idle, false, c));
        assert!(!desired_gate(&RecordState::Idle, true, c));
        let RecordState::Recording {
            target,
            output_path,
        } = st.clone()
        else {
            panic!("started_book should be recording");
        };
        let privacy = RecordState::AutoPausedPrivacy {
            target,
            rule_id: core_domain::RuleId::TitleRegex(0),
            rule_label: "Mail".into(),
            output_path,
        };
        assert!(!desired_gate(&privacy, false, c));
        assert!(!desired_gate(&privacy, true, c));
    }

    #[test]
    fn blink_phase_alternates_every_half_second_only_while_paused() {
        assert!(record_blink_on(true, 0));
        assert!(!record_blink_on(true, 600));
        assert!(record_blink_on(true, 1100));
        for t in [0, 600, 1100] {
            assert!(record_blink_on(false, t));
        }
    }

    fn gate(m: &RecordMachine, book: &SwitchBook) -> bool {
        desired_gate(m.state(), m.is_user_paused(), book.confirmed_hwnd())
    }

    #[test]
    fn plain_recording_gate_follows_pause_and_resume() {
        let (engine, _) = PrivacyRuleEngine::from_config(&sensitive_title_cfg());
        let (mut m, book, _) = started_book(&engine, false);
        assert!(gate(&m, &book));
        let _ = m.handle(
            RecordEvent::TitleChanged {
                hwnd: WindowId(1),
                new_title: "Gmail".to_string(),
            },
            &engine,
            true,
        );
        assert!(!gate(&m, &book));
        let _ = m.handle(
            RecordEvent::TitleChanged {
                hwnd: WindowId(1),
                new_title: "A".to_string(),
            },
            &engine,
            true,
        );
        let _ = m.handle(RecordEvent::SafeTitleResumed, &engine, true);
        assert!(gate(&m, &book));
    }

    #[test]
    fn gate_stays_closed_until_the_recorder_is_on_the_active_window() {
        let (engine, _) = PrivacyRuleEngine::from_config(&sensitive_title_cfg());
        let (mut m, mut book, _) = started_book(&engine, false);
        book.request(&mut m, &engine, true, record_target(2, "Messenger"));
        assert!(!gate(&m, &book));
        book.request(&mut m, &engine, true, record_target(3, "C"));
        assert!(!gate(&m, &book));
        book.confirm(WindowId(2));
        assert!(!gate(&m, &book));
        book.confirm(WindowId(3));
        assert!(gate(&m, &book));
    }

    #[test]
    fn failed_switch_reopens_the_gate_when_the_old_window_is_allowed() {
        let (engine, _) = PrivacyRuleEngine::from_config(&sensitive_title_cfg());
        // A -> B(blocked) -> C(allowed); C fails: back on A, gate open again.
        let (mut m, mut book, _) = started_book(&engine, false);
        book.request(&mut m, &engine, true, record_target(2, "Messenger"));
        book.request(&mut m, &engine, true, record_target(3, "C"));
        let _ = book.fail(WindowId(3), &mut m, &engine, true, no_title);
        assert_eq!(m.active_hwnd(), Some(WindowId(1)));
        assert!(gate(&m, &book));
    }

    #[test]
    fn safe_title_resume_during_a_pending_switch_does_not_open() {
        let (engine, _) = PrivacyRuleEngine::from_config(&sensitive_title_cfg());
        let (mut m, mut book, _) = started_book(&engine, false);
        book.request(&mut m, &engine, true, record_target(2, "Messenger"));
        assert!(matches!(m.state(), RecordState::AutoPausedPrivacy { .. }));
        let _ = m.handle(
            RecordEvent::TitleChanged {
                hwnd: WindowId(2),
                new_title: "B".to_string(),
            },
            &engine,
            true,
        );
        let _ = m.handle(RecordEvent::SafeTitleResumed, &engine, true);
        assert!(matches!(m.state(), RecordState::Recording { .. }));
        assert!(!gate(&m, &book));
        book.confirm(WindowId(2));
        assert!(gate(&m, &book));
    }

    #[test]
    fn chained_switches_restore_to_the_last_confirmed_window() {
        let (engine, _) = PrivacyRuleEngine::from_config(&core_domain::PrivacyConfig::default());
        // B ok, then C fails: back to B.
        let (mut m, mut book, _) = started_book(&engine, false);
        book.request(&mut m, &engine, true, record_target(2, "B"));
        book.request(&mut m, &engine, true, record_target(3, "C"));
        book.confirm(WindowId(2));
        assert!(book
            .fail(WindowId(3), &mut m, &engine, true, no_title)
            .is_some());
        assert_eq!(m.active_hwnd(), Some(WindowId(2)));

        // B fails after C was requested: ignored, machine stays on C; C ok.
        let (mut m, mut book, _) = started_book(&engine, false);
        book.request(&mut m, &engine, true, record_target(2, "B"));
        book.request(&mut m, &engine, true, record_target(3, "C"));
        assert!(book
            .fail(WindowId(2), &mut m, &engine, true, no_title)
            .is_none());
        assert_eq!(m.active_hwnd(), Some(WindowId(3)));
        book.confirm(WindowId(3));
        assert_eq!(book.confirmed.as_ref().map(|t| t.hwnd), Some(WindowId(3)));
        assert!(book.pending.is_empty());

        // B ignored, then C fails: back to A (never left).
        let (mut m, mut book, _) = started_book(&engine, false);
        book.request(&mut m, &engine, true, record_target(2, "B"));
        book.request(&mut m, &engine, true, record_target(3, "C"));
        assert!(book
            .fail(WindowId(2), &mut m, &engine, true, no_title)
            .is_none());
        assert!(book
            .fail(WindowId(3), &mut m, &engine, true, no_title)
            .is_some());
        assert_eq!(m.active_hwnd(), Some(WindowId(1)));
    }

    #[test]
    fn mic_switch_is_forwarded_only_when_it_changes() {
        let mut off = AppConfig::default();
        off.recording.capture_mic = false;
        let mut on = off.clone();
        on.recording.capture_mic = true;
        assert_eq!(mic_switch_for_update(&off, &off), None);
        assert_eq!(mic_switch_for_update(&on, &on), None);
        assert_eq!(mic_switch_for_update(&off, &on), Some(true));
        assert_eq!(mic_switch_for_update(&on, &off), Some(false));
    }

    #[test]
    fn mic_switch_reaches_the_recorder_from_the_outgoing_save_whatever_the_save_result() {
        struct FakeRecorder(std::cell::RefCell<Vec<bool>>);
        impl MicSwitch for FakeRecorder {
            fn set_mic_enabled(&self, enabled: bool) {
                self.0.borrow_mut().push(enabled);
            }
        }
        let rec = FakeRecorder(std::cell::RefCell::new(Vec::new()));
        let mut outgoing = AppConfig::default();

        // Mic switched off: the recorder hears it from the SaveConfig itself — no disk
        // write and no ConfigSaved result is involved.
        outgoing.recording.capture_mic = false;
        forward_mic_before_save(Some(&rec), &outgoing);
        assert_eq!(*rec.0.borrow(), vec![false]);

        // Switched back on after a failed save (the runtime's config never changed): still
        // forwarded, decided from the outgoing config alone.
        outgoing.recording.capture_mic = true;
        forward_mic_before_save(Some(&rec), &outgoing);
        assert_eq!(*rec.0.borrow(), vec![false, true]);

        // No recording: nothing to tell.
        forward_mic_before_save(None::<&FakeRecorder>, &outgoing);
        assert_eq!(rec.0.borrow().len(), 2);
    }

    #[test]
    fn unused_gpu_is_released_after_the_idle_grace_period() {
        let t0 = Instant::now();
        // First idle tick starts the clock.
        assert_eq!(gpu_idle_step(false, None, t0), (Some(t0), false));
        // Still inside the grace period: keep the pipeline.
        let almost = t0 + GPU_IDLE_RELEASE - Duration::from_millis(1);
        assert_eq!(gpu_idle_step(false, Some(t0), almost), (Some(t0), false));
        // Grace period over: release.
        assert_eq!(
            gpu_idle_step(false, Some(t0), t0 + GPU_IDLE_RELEASE),
            (None, true)
        );
    }

    #[test]
    fn only_states_without_captures_let_the_gpu_go() {
        assert!(!stage_needs_gpu(&StageState::Standby));
        assert!(!stage_needs_gpu(&StageState::Curtain { previous: None }));
        let layout = LiveLayout::Single(SlotState {
            hwnd: WindowId(7),
            process_name: "notepad.exe".to_string(),
            title: "Doc".to_string(),
            feed: SlotFeed::Live,
        });
        assert!(stage_needs_gpu(&StageState::Live(layout.clone())));
        assert!(stage_needs_gpu(&StageState::Curtain {
            previous: Some(layout.clone())
        }));
        assert!(stage_needs_gpu(&StageState::Frozen {
            previous: layout,
            soft_minimize: false
        }));
    }

    #[test]
    fn needing_the_gpu_resets_the_idle_clock() {
        let t0 = Instant::now();
        let late = t0 + GPU_IDLE_RELEASE * 2;
        assert_eq!(gpu_idle_step(true, Some(t0), late), (None, false));
        assert_eq!(gpu_idle_step(false, None, late), (Some(late), false));
    }

    #[test]
    fn device_recovery_backoff_matches_100_500_1000_up_to_5_attempts() {
        let mut backoff = DeviceRecoveryBackoff::new();
        assert_eq!(backoff.next_delay(), Some(Duration::from_millis(100)));
        assert_eq!(backoff.next_delay(), Some(Duration::from_millis(500)));
        assert_eq!(backoff.next_delay(), Some(Duration::from_millis(1000)));
        assert_eq!(backoff.next_delay(), Some(Duration::from_millis(1000)));
        assert_eq!(backoff.next_delay(), Some(Duration::from_millis(1000)));
        assert_eq!(backoff.next_delay(), None);
        assert_eq!(backoff.attempts_used(), 5);
    }

    #[test]
    fn a_window_list_never_offers_sharestage_own_windows() {
        let info = |id: u64| core_domain::WindowInfo {
            id: WindowId(id),
            title: String::new(),
            process_name: String::new(),
            class_name: String::new(),
            width: 800,
            height: 600,
            is_minimized: false,
        };
        let own: HashSet<WindowId> = [WindowId(2)].into_iter().collect();
        let kept = without_own_windows(vec![info(1), info(2), info(3)], &own);
        let ids: Vec<u64> = kept.iter().map(|w| w.id.0).collect();
        assert_eq!(ids, vec![1, 3]);
    }

    #[test]
    fn curtain_style_and_teams_resolution_mapping_handle_variants() {
        assert_eq!(map_curtain_style("pure_black"), CurtainStyle::PureBlack);
        assert_eq!(map_curtain_style("solid_black"), CurtainStyle::PureBlack);
        assert_eq!(map_curtain_style("slate_text"), CurtainStyle::SlateText);
        assert_eq!(map_curtain_style("midnight"), CurtainStyle::Midnight);
        // The earlier gray default now shows midnight blue.
        assert_eq!(map_curtain_style("soft_gray"), CurtainStyle::Midnight);
        assert_eq!(map_curtain_style(""), CurtainStyle::Midnight);
        assert_eq!(parse_fixed_teams_resolution("native"), None);
        assert_eq!(
            parse_fixed_teams_resolution("1920x1080"),
            Some((1920, 1080))
        );
        assert_eq!(parse_fixed_teams_resolution("1280x720"), Some((1280, 720)));
    }

    #[test]
    fn win_hook_filter_ignores_unrelated_hwnds_and_forwards_tracked_stage_slots() {
        use core_domain::{RuleId, SplitRatio};

        let slot_a = SlotState {
            hwnd: WindowId(101),
            process_name: "excel.exe".to_string(),
            title: "Q4.xlsx".to_string(),
            feed: SlotFeed::Live,
        };
        let slot_b = SlotState {
            hwnd: WindowId(202),
            process_name: "code.exe".to_string(),
            title: "main.rs".to_string(),
            feed: SlotFeed::SoftFrozen,
        };
        let unrelated = WindowId(999);

        let states = [
            StageState::Live(LiveLayout::Split {
                a: slot_a.clone(),
                b: slot_b.clone(),
                ratio: SplitRatio::Even50,
            }),
            StageState::Frozen {
                previous: LiveLayout::Split {
                    a: slot_a.clone(),
                    b: slot_b.clone(),
                    ratio: SplitRatio::Left60,
                },
                soft_minimize: false,
            },
            StageState::Curtain {
                previous: Some(LiveLayout::Split {
                    a: slot_a.clone(),
                    b: slot_b.clone(),
                    ratio: SplitRatio::Left40,
                }),
            },
            StageState::AutoShielded {
                previous: LiveLayout::Split {
                    a: slot_a,
                    b: slot_b,
                    ratio: SplitRatio::Even50,
                },
                slot: SlotId::A,
                rule_id: RuleId::TitleRegex(0),
                rule_label: "Gmail".to_string(),
            },
        ];

        for state in &states {
            assert!(!is_tracked_stage_hwnd(state, WindowId(0)));
            assert!(!is_tracked_stage_hwnd(state, unrelated));
            assert!(is_tracked_stage_hwnd(state, WindowId(101)));
            assert!(is_tracked_stage_hwnd(state, WindowId(202)));

            assert_eq!(
                filter_tracked_win_hook_event(state, WinHookEvent::MinimizeStart(unrelated)),
                None
            );
            assert_eq!(
                filter_tracked_win_hook_event(state, WinHookEvent::MinimizeEnd(unrelated)),
                None
            );
            assert_eq!(
                filter_tracked_win_hook_event(state, WinHookEvent::Destroyed(unrelated)),
                None
            );

            assert_eq!(
                filter_tracked_win_hook_event(state, WinHookEvent::MinimizeStart(WindowId(101))),
                Some(StageEvent::WindowMinimized(WindowId(101)))
            );
            assert_eq!(
                filter_tracked_win_hook_event(state, WinHookEvent::MinimizeEnd(WindowId(202))),
                Some(StageEvent::WindowRestored(WindowId(202)))
            );
            assert_eq!(
                filter_tracked_win_hook_event(state, WinHookEvent::Destroyed(WindowId(101))),
                Some(StageEvent::WindowClosed(WindowId(101)))
            );
        }

        for empty_state in [StageState::Standby, StageState::Curtain { previous: None }] {
            assert!(!is_tracked_stage_hwnd(&empty_state, WindowId(101)));
            assert_eq!(
                filter_tracked_win_hook_event(&empty_state, WinHookEvent::Destroyed(WindowId(101))),
                None
            );
        }
    }

    #[test]
    fn c1_sync_titles_before_gate_opening_transitions_and_select() {
        let (engine, _) = PrivacyRuleEngine::from_config(&sensitive_title_cfg());

        // 1. Frozen -> title becomes "Inbox - Gmail" -> ToggleFreeze refreshes & fails closed into AutoShielded
        let mut m1 = StageMachine::new();
        m1.handle(
            StageEvent::SelectPrimary {
                hwnd: WindowId(1),
                process_name: "chrome.exe".to_string(),
                title: "Slides".to_string(),
            },
            &engine,
        );
        m1.handle(StageEvent::ToggleFreeze, &engine);
        assert!(matches!(m1.state(), StageState::Frozen { .. }));

        let mut ev_unfreeze = StageEvent::ToggleFreeze;
        sync_titles_before_stage_event(&mut m1, &engine, &mut ev_unfreeze, |_| {
            Some("Inbox - Gmail".to_string())
        });
        let eff_unfreeze = m1.handle(ev_unfreeze, &engine);
        assert!(!eff_unfreeze.contains(&StageEffect::SetGate {
            slot: SlotId::A,
            accepting: true,
        }));
        assert!(matches!(m1.state(), StageState::AutoShielded { .. }));

        // 2. Curtain -> title becomes "Inbox - Gmail" -> ToggleCurtain refreshes & fails closed into AutoShielded
        let mut m2 = StageMachine::new();
        m2.handle(
            StageEvent::SelectPrimary {
                hwnd: WindowId(2),
                process_name: "chrome.exe".to_string(),
                title: "Docs".to_string(),
            },
            &engine,
        );
        m2.handle(StageEvent::ToggleCurtain, &engine);
        let mut ev_uncurtain = StageEvent::ToggleCurtain;
        sync_titles_before_stage_event(&mut m2, &engine, &mut ev_uncurtain, |_| {
            Some("Inbox - Gmail".to_string())
        });
        let eff_uncurtain = m2.handle(ev_uncurtain, &engine);
        assert!(!eff_uncurtain.contains(&StageEffect::SetGate {
            slot: SlotId::A,
            accepting: true,
        }));
        assert!(matches!(m2.state(), StageState::AutoShielded { .. }));

        // 3. AutoShielded -> live title becomes "Safe Doc" -> RequestResume(false) resumes Live without PromptUnlockConfirm
        let mut ev_resume = StageEvent::RequestResume {
            allow_temporary_grant: false,
        };
        sync_titles_before_stage_event(&mut m2, &engine, &mut ev_resume, |_| {
            Some("Safe Doc".to_string())
        });
        let eff_resume = m2.handle(ev_resume, &engine);
        assert!(!eff_resume
            .iter()
            .any(|e| matches!(e, StageEffect::PromptUnlockConfirm { .. })));
        assert!(eff_resume.contains(&StageEffect::SetGate {
            slot: SlotId::A,
            accepting: true,
        }));
        assert!(matches!(m2.state(), StageState::Live(_)));

        // 4. SelectPrimary refreshes stale picker title synchronously before privacy check
        let mut ev_select = StageEvent::SelectPrimary {
            hwnd: WindowId(3),
            process_name: "chrome.exe".to_string(),
            title: "Stale Safe Picker Title".to_string(),
        };
        let mut m3 = StageMachine::new();
        sync_titles_before_stage_event(&mut m3, &engine, &mut ev_select, |_| {
            Some("Vietcombank Internet Banking".to_string())
        });
        let eff_select = m3.handle(ev_select, &engine);
        assert!(matches!(
            eff_select.as_slice(),
            [StageEffect::PromptUnlockConfirm {
                hwnd: WindowId(3),
                ..
            }]
        ));
        assert_eq!(m3.state(), &StageState::Standby);
    }

    #[test]
    fn c2_auto_shielded_split_unlock_confirm_preserves_live_split() {
        use ui_hud::{compute_control_center_layout, Target};

        let (engine, _) = PrivacyRuleEngine::from_config(&sensitive_title_cfg());
        let mut stage = StageMachine::new();
        stage.handle(
            StageEvent::SelectPrimary {
                hwnd: WindowId(10),
                process_name: "chrome.exe".to_string(),
                title: "Slides".to_string(),
            },
            &engine,
        );
        stage.handle(
            StageEvent::SelectSecondary {
                hwnd: WindowId(20),
                process_name: "code.exe".to_string(),
                title: "main.rs".to_string(),
            },
            &engine,
        );
        stage.handle(
            StageEvent::TitleChanged {
                hwnd: WindowId(10),
                new_title: "Inbox - Gmail".to_string(),
            },
            &engine,
        );
        assert!(matches!(stage.state(), StageState::AutoShielded { .. }));

        let eff = stage.handle(
            StageEvent::RequestResume {
                allow_temporary_grant: false,
            },
            &engine,
        );
        let (hwnd, rule_id, label) = match eff.as_slice() {
            [StageEffect::PromptUnlockConfirm {
                hwnd,
                rule_id,
                label,
            }] => (*hwnd, *rule_id, label.clone()),
            other => panic!("expected PromptUnlockConfirm, got {other:?}"),
        };

        let mut model = UiModel::new_for_test();
        model.windows.clear(); // Ensure confirm works even if hwnd isn't in picker cache.
        model.dialog = DialogState::UnlockConfirm {
            hwnd,
            rule_id,
            app_name: "chrome.exe".to_string(),
            rule_label: label,
            resume_shield: matches!(stage.state(), StageState::AutoShielded { .. }),
            for_recording: false,
        };
        let rects = compute_control_center_layout(&model, 960.0, 640.0, 1.0);
        let ok = rects
            .iter()
            .find(|r| r.target == Target::DialogPrimary)
            .unwrap()
            .rect;
        model.handle(UiEvent::MouseDown(ok.x + 4.0, ok.y + 4.0), &rects);
        let cmds = model.handle(UiEvent::MouseUp(ok.x + 4.0, ok.y + 4.0), &rects);

        assert_eq!(
            cmds,
            vec![UiCommand::Stage(StageEvent::RequestResume {
                allow_temporary_grant: true,
            })]
        );
        for cmd in cmds {
            if let UiCommand::Stage(ev) = cmd {
                let resume_eff = stage.handle(ev, &engine);
                assert!(resume_eff.contains(&StageEffect::SetGate {
                    slot: SlotId::A,
                    accepting: true,
                }));
                assert!(resume_eff.contains(&StageEffect::SetGate {
                    slot: SlotId::B,
                    accepting: true,
                }));
            }
        }
        assert!(matches!(
            stage.state(),
            StageState::Live(LiveLayout::Split { .. })
        ));
    }

    #[test]
    fn c3_stale_item_closed_for_demoted_window_does_not_kill_promoted_slot_a() {
        let (engine, _) = PrivacyRuleEngine::from_config(&sensitive_title_cfg());
        let mut stage = StageMachine::new();
        let win1 = WindowId(101);
        let win2 = WindowId(202);

        stage.handle(
            StageEvent::SelectPrimary {
                hwnd: win1,
                process_name: "notepad.exe".to_string(),
                title: "One.txt".to_string(),
            },
            &engine,
        );
        stage.handle(
            StageEvent::SelectSecondary {
                hwnd: win2,
                process_name: "code.exe".to_string(),
                title: "Two.rs".to_string(),
            },
            &engine,
        );

        // WinHook Destroyed(win1) promotes win2 to SlotId::A.
        stage.handle(StageEvent::WindowClosed(win1), &engine);
        assert!(matches!(
            stage.state(),
            StageState::Live(LiveLayout::Single(SlotState { hwnd, .. })) if *hwnd == win2
        ));

        // Queued WM_APP_ITEM_CLOSED(slot=0, lparam=win1) must be ignored!
        assert_eq!(
            should_accept_item_closed(stage.state(), 0, win1.0 as isize),
            None
        );
        // Only an item-closed event matching win2 is accepted on SlotId::A.
        assert_eq!(
            should_accept_item_closed(stage.state(), 0, win2.0 as isize),
            Some(win2)
        );
    }

    #[test]
    fn curtain_banner_rasterizes_vietnamese_message_and_device_recovery_exhausts_after_5_failures()
    {
        let (w, h, rgba) = render_curtain_banner_rgba("Đang chuẩn bị nội dung trình chiếu");
        assert_eq!((w, h), (960, 240));
        assert_eq!(rgba.len(), 960 * 240 * 4);
        assert_eq!(&rgba[0..4], &[15, 23, 42, 255]);
        assert!(rgba
            .as_chunks::<4>()
            .0
            .iter()
            .any(|px| px[0] > 200 && px[1] > 200 && px[2] > 200));

        let mut backoff = DeviceRecoveryBackoff::new();
        let _ = backoff.next_delay(); // initial begin_device_recovery schedules attempt 1
        let mut rec = DeviceRecoveryState {
            backoff,
            next_retry_at: Instant::now(),
            want_hdmi: true,
            want_teams: true,
        };
        for _ in 0..4 {
            assert!(advance_recovery_on_failure(&mut rec, Instant::now()));
        }
        assert!(!advance_recovery_on_failure(&mut rec, Instant::now()));
        assert_eq!(rec.backoff.attempts_used(), 5);
    }

    #[test]
    fn toggle_record_action_opens_record_switcher_when_idle_and_stops_when_recording() {
        let mut model = UiModel::new_for_test();
        assert_eq!(model.switcher_mode, SwitcherMode::Present);
        assert_eq!(
            plan_toggle_record_action(&RecordState::Idle),
            ToggleRecordOutcome::OpenSwitcher
        );
        model.switcher_mode = SwitcherMode::Record;
        assert_eq!(model.switcher_mode, SwitcherMode::Record);

        let target = RecordTarget {
            hwnd: WindowId(71),
            process_name: "code.exe".to_string(),
            title: "main.rs".to_string(),
        };
        let recording = RecordState::Recording {
            target: target.clone(),
            output_path: PathBuf::from("rec.mp4"),
        };
        assert_eq!(
            plan_toggle_record_action(&recording),
            ToggleRecordOutcome::StopRecording
        );

        let paused = RecordState::AutoPausedPrivacy {
            target,
            rule_id: core_domain::RuleId::TitleRegex(0),
            rule_label: "Gmail".to_string(),
            output_path: PathBuf::from("rec.mp4"),
        };
        assert_eq!(
            plan_toggle_record_action(&paused),
            ToggleRecordOutcome::StopRecording
        );

        let finalizing = RecordState::Finalizing {
            output_path: PathBuf::from("rec.mp4"),
        };
        assert_eq!(
            plan_toggle_record_action(&finalizing),
            ToggleRecordOutcome::IgnoreFinalizing
        );
    }

    #[test]
    fn switching_record_target_queues_pending_start_until_previous_finalizes() {
        let (engine, _) = PrivacyRuleEngine::from_config(&sensitive_title_cfg());
        let mut machine = RecordMachine::new();
        let mut pending: Option<RecordTarget> = None;
        let mut last_saved: Option<PathBuf> = None;
        let mut expires_at: Option<Instant> = None;

        let target_a = RecordTarget {
            hwnd: WindowId(101),
            process_name: "excel.exe".to_string(),
            title: "Q4.xlsx".to_string(),
        };
        let target_b = RecordTarget {
            hwnd: WindowId(202),
            process_name: "code.exe".to_string(),
            title: "runtime.rs".to_string(),
        };

        assert!(matches!(
            prepare_start_or_queue_recording(
                &mut machine,
                &mut pending,
                &engine,
                true,
                target_a.clone()
            ),
            StartOrQueueRecord::StartNow(_)
        ));
        machine.handle(
            RecordEvent::Start {
                hwnd: target_a.hwnd,
                process_name: target_a.process_name,
                title: target_a.title,
                output_path: PathBuf::from("a.mp4"),
            },
            &engine,
            true,
        );
        assert!(matches!(machine.state(), RecordState::Recording { .. }));

        // Switching to target B while recording A queues B and initiates Stop on A.
        let outcome = prepare_start_or_queue_recording(
            &mut machine,
            &mut pending,
            &engine,
            true,
            target_b.clone(),
        );
        match outcome {
            StartOrQueueRecord::QueuedPendingStop { stop_effects } => {
                assert_eq!(stop_effects, vec![RecordEffect::StopRecorder]);
            }
            other => panic!("expected QueuedPendingStop, got {other:?}"),
        }
        assert!(matches!(machine.state(), RecordState::Finalizing { .. }));
        assert_eq!(pending.as_ref(), Some(&target_b));

        // Finishing A returns the queued target B without setting the Saved banner.
        let t0 = Instant::now();
        let dequeued = finish_recording_state(
            &mut machine,
            &mut pending,
            &mut last_saved,
            &mut expires_at,
            &engine,
            true,
            PathBuf::from("a.mp4"),
            t0,
        );
        assert_eq!(dequeued, Some(target_b));
        assert_eq!(machine.state(), &RecordState::Idle);
        assert!(pending.is_none());
        assert!(last_saved.is_none());
        assert!(expires_at.is_none());
    }

    #[test]
    fn hiding_recorded_app_stops_recording_without_affecting_unrelated_stage() {
        let (engine, _) = PrivacyRuleEngine::from_config(&sensitive_title_cfg());
        let mut stage = StageMachine::new();
        let mut record = RecordMachine::new();
        let mut pending: Option<RecordTarget> = None;

        let stage_hwnd = WindowId(11);
        let record_hwnd = WindowId(22);

        stage.handle(
            StageEvent::SelectPrimary {
                hwnd: stage_hwnd,
                process_name: "powerpnt.exe".to_string(),
                title: "Slides.pptx".to_string(),
            },
            &engine,
        );
        record.handle(
            RecordEvent::Start {
                hwnd: record_hwnd,
                process_name: "chrome.exe".to_string(),
                title: "Docs".to_string(),
                output_path: PathBuf::from("docs.mp4"),
            },
            &engine,
            true,
        );

        let stage_effects = stage.handle(StageEvent::HideWindow(record_hwnd), &engine);
        assert!(stage_effects.is_empty());
        assert!(matches!(
            stage.state(),
            StageState::Live(LiveLayout::Single(SlotState { hwnd, .. })) if *hwnd == stage_hwnd
        ));

        let record_effects =
            hide_window_in_record_machine(&mut record, &mut pending, &engine, true, record_hwnd);
        assert_eq!(record_effects, vec![RecordEffect::StopRecorder]);
        assert!(matches!(record.state(), RecordState::Finalizing { .. }));
    }

    #[test]
    fn recording_alone_with_standby_stage_keeps_idle_250ms_timer() {
        let recording = RecordState::Recording {
            target: RecordTarget {
                hwnd: WindowId(33),
                process_name: "notepad.exe".to_string(),
                title: "Notes.txt".to_string(),
            },
            output_path: PathBuf::from("notes.mp4"),
        };
        assert!(!live_needs_fast_ticks(false, false, false));
        assert_eq!(
            desired_timer_interval_ms(false, &StageState::Standby, false, false, &recording),
            TIMER_IDLE_MS
        );
        assert_eq!(TIMER_IDLE_MS, 250);
    }

    #[test]
    fn saved_recording_banner_expires_after_8_seconds() {
        let (engine, _) = PrivacyRuleEngine::from_config(&sensitive_title_cfg());
        let mut machine = RecordMachine::new();
        let mut pending: Option<RecordTarget> = None;
        let mut last_saved: Option<PathBuf> = None;
        let mut expires_at: Option<Instant> = None;

        machine.handle(
            RecordEvent::Start {
                hwnd: WindowId(44),
                process_name: "code.exe".to_string(),
                title: "lib.rs".to_string(),
                output_path: PathBuf::from("saved.mp4"),
            },
            &engine,
            true,
        );
        machine.handle(RecordEvent::Stop, &engine, true);

        let t0 = Instant::now();
        let dequeued = finish_recording_state(
            &mut machine,
            &mut pending,
            &mut last_saved,
            &mut expires_at,
            &engine,
            true,
            PathBuf::from("saved.mp4"),
            t0,
        );
        assert!(dequeued.is_none());
        assert_eq!(
            build_record_ui_status(machine.state(), 0, last_saved.as_ref()),
            RecordUiStatus::Saved {
                path: PathBuf::from("saved.mp4"),
            }
        );

        assert!(!expire_saved_banner_if_due(
            &mut last_saved,
            &mut expires_at,
            t0 + Duration::from_millis(7_999)
        ));
        assert!(last_saved.is_some());

        assert!(expire_saved_banner_if_due(
            &mut last_saved,
            &mut expires_at,
            t0 + Duration::from_secs(8)
        ));
        assert!(last_saved.is_none());
        assert!(expires_at.is_none());
        assert_eq!(
            build_record_ui_status(machine.state(), 0, last_saved.as_ref()),
            RecordUiStatus::Idle
        );
    }

    #[test]
    fn record_auto_resume_ignores_auto_resume_after_shield_false() {
        let mut privacy_cfg = sensitive_title_cfg();
        privacy_cfg.auto_shield_on_title_change = true;
        privacy_cfg.auto_resume_after_shield = false;
        privacy_cfg.auto_resume_delay_ms = 1500;

        let (engine, _) = PrivacyRuleEngine::from_config(&privacy_cfg);
        let mut machine = RecordMachine::new();
        let gate = RecordGate::new_accepting();
        let mut safe_since: Option<Instant> = None;
        let hwnd = WindowId(55);

        machine.handle(
            RecordEvent::Start {
                hwnd,
                process_name: "chrome.exe".to_string(),
                title: "Docs - Chrome".to_string(),
                output_path: PathBuf::from("chrome.mp4"),
            },
            &engine,
            privacy_cfg.auto_shield_on_title_change,
        );
        assert!(gate.is_accepting());

        // Sensitive title synchronously closes gate and moves RecordMachine to AutoPausedPrivacy.
        assert!(sync_record_title_with(
            &mut machine,
            Some(&gate),
            &mut safe_since,
            &engine,
            privacy_cfg.auto_shield_on_title_change,
            hwnd,
            |_| Some("Inbox - Gmail".to_string()),
            10_000,
        ));
        assert!(!gate.is_accepting());
        assert!(matches!(
            machine.state(),
            RecordState::AutoPausedPrivacy { .. }
        ));
        assert!(safe_since.is_none());

        // Title returns to safe; even with auto_resume_after_shield == false, recording
        // auto-resumes once auto_resume_delay_ms (1500ms) elapses.
        let t0 = Instant::now();
        step_record_auto_resume_with(
            &mut machine,
            Some(&gate),
            &mut safe_since,
            &engine,
            &privacy_cfg,
            t0,
            |_| Some("Docs - Chrome".to_string()),
            20_000,
        );
        assert!(!gate.is_accepting());
        assert!(matches!(
            machine.state(),
            RecordState::AutoPausedPrivacy { .. }
        ));

        step_record_auto_resume_with(
            &mut machine,
            Some(&gate),
            &mut safe_since,
            &engine,
            &privacy_cfg,
            t0 + Duration::from_millis(1499),
            |_| Some("Docs - Chrome".to_string()),
            30_000,
        );
        assert!(!gate.is_accepting());
        assert!(matches!(
            machine.state(),
            RecordState::AutoPausedPrivacy { .. }
        ));

        step_record_auto_resume_with(
            &mut machine,
            Some(&gate),
            &mut safe_since,
            &engine,
            &privacy_cfg,
            t0 + Duration::from_millis(1500),
            |_| Some("Docs - Chrome".to_string()),
            40_000,
        );
        assert!(gate.is_accepting());
        assert!(matches!(machine.state(), RecordState::Recording { .. }));
        assert!(safe_since.is_none());
    }

    #[test]
    fn record_title_watchdog_respects_auto_shield_on_title_change_flag() {
        let mut privacy_cfg = sensitive_title_cfg();
        privacy_cfg.auto_shield_on_title_change = false;
        let (engine, _) = PrivacyRuleEngine::from_config(&privacy_cfg);
        let mut machine = RecordMachine::new();
        let gate = RecordGate::new_accepting();
        let mut safe_since: Option<Instant> = None;
        let hwnd = WindowId(66);

        machine.handle(
            RecordEvent::Start {
                hwnd,
                process_name: "chrome.exe".to_string(),
                title: "Docs - Chrome".to_string(),
                output_path: PathBuf::from("chrome.mp4"),
            },
            &engine,
            false,
        );

        assert!(sync_record_title_with(
            &mut machine,
            Some(&gate),
            &mut safe_since,
            &engine,
            false,
            hwnd,
            |_| Some("Inbox - Gmail".to_string()),
            10_000,
        ));
        assert!(gate.is_accepting());
        assert!(matches!(
            machine.state(),
            RecordState::Recording {
                target: RecordTarget { title, .. },
                ..
            } if title == "Inbox - Gmail"
        ));
    }

    #[test]
    fn tray_menu_items_and_repaint_throttling_reflect_record_state() {
        let idle_items = build_tray_menu_items_for(&StageState::Standby, &RecordState::Idle, 0);
        let rec_idle = idle_items
            .iter()
            .find(|it| it.id == MenuAction::OpenRecordSwitcher)
            .expect("idle tray record item");
        assert!(rec_idle.enabled);
        assert_eq!(rec_idle.label, strings::MENU_RECORD_WINDOW.get());

        let recording = RecordState::Recording {
            target: RecordTarget {
                hwnd: WindowId(77),
                process_name: "code.exe".to_string(),
                title: "main.rs".to_string(),
            },
            output_path: PathBuf::from("rec.mp4"),
        };
        let active_items = build_tray_menu_items_for(&StageState::Standby, &recording, 125_000);
        let stop_item = active_items
            .iter()
            .find(|it| it.id == MenuAction::StopRecording)
            .expect("active tray stop item");
        assert!(stop_item.enabled);
        assert_eq!(stop_item.label, strings::menu_stop_record("02:05"));

        let finalizing = RecordState::Finalizing {
            output_path: PathBuf::from("rec.mp4"),
        };
        let fin_items = build_tray_menu_items_for(&StageState::Standby, &finalizing, 0);
        let fin_rec = fin_items
            .iter()
            .find(|it| it.id == MenuAction::OpenRecordSwitcher)
            .expect("finalizing tray record item");
        assert!(!fin_rec.enabled);

        let s1 = RecordUiStatus::Recording {
            hwnd: WindowId(77),
            title: "main.rs".to_string(),
            elapsed_ms: 1_200,
        };
        let s1_same_sec = RecordUiStatus::Recording {
            hwnd: WindowId(77),
            title: "main.rs".to_string(),
            elapsed_ms: 1_950,
        };
        let s1_next_sec = RecordUiStatus::Recording {
            hwnd: WindowId(77),
            title: "main.rs".to_string(),
            elapsed_ms: 2_000,
        };
        assert!(!record_ui_needs_repaint(&s1, &s1_same_sec));
        assert!(record_ui_needs_repaint(&s1, &s1_next_sec));
        assert!(!record_ui_needs_repaint(
            &RecordUiStatus::Idle,
            &RecordUiStatus::Idle
        ));
    }

    #[test]
    fn recording_notices_differentiate_audio_warnings_and_elevated_failures() {
        let app_notice = notice_for_audio_warning(AudioWarningKind::AppAudioUnavailable);
        let mic_notice = notice_for_audio_warning(AudioWarningKind::MicUnavailable);
        assert_eq!(app_notice, strings::NOTICE_RECORD_AUDIO_UNAVAILABLE.get());
        assert_eq!(mic_notice, strings::NOTICE_RECORD_MIC_UNAVAILABLE.get());
        assert_ne!(app_notice, mic_notice);

        let elevated_notice = notice_for_record_failure(true);
        let generic_notice = notice_for_record_failure(false);
        assert_eq!(elevated_notice, strings::ERR_RECORD_ELEVATED_WINDOW.get());
        assert_ne!(elevated_notice, strings::ERR_ELEVATED_WINDOW.get());
        assert_eq!(generic_notice, strings::NOTICE_RECORD_FAILED.get());

        assert!(is_recording_status_banner(app_notice));
        assert!(is_recording_status_banner(mic_notice));
        assert!(is_recording_status_banner(elevated_notice));
        assert!(is_recording_status_banner(generic_notice));
        assert!(!is_recording_status_banner(
            strings::NOTICE_CONFIG_INVALID.get()
        ));
        assert!(is_recording_status_banner(
            strings::NOTICE_RECORD_SWITCH_FAILED.get()
        ));
    }

    #[test]
    fn switch_failed_notice_shows_in_record_tab_and_clears() {
        let failed = strings::NOTICE_RECORD_SWITCH_FAILED.get();
        let mut model = UiModel::new_for_test();
        set_record_switch_failed_notice(&mut model);
        assert_eq!(model.output_notice.as_deref(), Some(failed));
        assert_eq!(model.status_banner.as_deref(), Some(failed));
        clear_record_switch_failed_notice(&mut model);
        assert_eq!(model.output_notice, None);

        // Another notice (HDMI) is left alone.
        let hdmi = strings::NOTICE_HDMI_WAITING.get().to_string();
        model.output_notice = Some(hdmi.clone());
        clear_record_switch_failed_notice(&mut model);
        assert_eq!(model.output_notice, Some(hdmi));
    }

    #[test]
    fn the_moved_window_notice_goes_with_hdmi_and_leaves_others_alone() {
        let moved = strings::NOTICE_SOURCE_MOVED.get().to_string();
        let other = strings::NOTICE_CONFIG_INVALID.get().to_string();
        let mut model = UiModel::new_for_test();
        model.output_notice = Some(moved);
        model.status_banner = Some(other.clone());
        clear_source_moved_notice(&mut model);
        assert_eq!(model.output_notice, None);
        assert_eq!(model.status_banner, Some(other));
    }

    #[test]
    fn only_a_steady_picture_counts_as_playing() {
        let start = Instant::now();
        let playing = |at_ms: &[u64], now_ms: u64| {
            let mut motions = Vec::new();
            for ms in at_ms {
                note_motion(
                    &mut motions,
                    WindowId(1),
                    start + Duration::from_millis(*ms),
                );
            }
            let now = start + Duration::from_millis(now_ms);
            motions.first().is_some_and(|(_, m)| m.was_playing(now))
        };
        let video: Vec<u64> = (0..75).map(|i| i * 41).collect();
        assert!(playing(&video, 3100));
        // Whatever moment within a part it is minimized at.
        assert!((40..75).all(|n| playing(&video[..n], n as u64 * 41)));
        assert!(!playing(&video, 4000), "paused a second ago");
        assert!(!playing(&video[..20], 820), "only just started");
        assert!(!playing(&[], 0));
        let slides: Vec<u64> = (0..8).map(|i| i * 500).collect();
        assert!(!playing(&slides, 3500), "a change now and then");
        let scroll: Vec<u64> = (0..40).map(|i| 3000 + i * 16).collect();
        assert!(!playing(&scroll, 3650), "a short scroll");
        let paused_then_scrolled: Vec<u64> = video.iter().copied().chain([9000, 9016]).collect();
        assert!(!playing(&paused_then_scrolled, 9020));
    }

    #[test]
    fn waiting_hdmi_extends_windows_once_per_plug_in() {
        let mut wait = HdmiWait::default();
        let start = Instant::now();
        assert!(wait.look_is_due(start));
        assert!(!wait.look_is_due(start + Duration::from_millis(900)));
        assert!(wait.look_is_due(start + Duration::from_millis(1000)));

        use HdmiWaitStep::{Attach, Extend, Keep};
        assert_eq!(wait.next_step(false, 1), Keep, "only the laptop's display");
        assert_eq!(wait.next_step(false, 2), Extend, "mirrored or off");
        assert_eq!(wait.next_step(false, 2), Keep, "Windows was already asked");
        assert_eq!(wait.next_step(false, 1), Keep, "unplugged");
        assert_eq!(wait.next_step(false, 2), Extend, "plugged in again");
        // The display change was missed or came too early: nothing else would turn HDMI on.
        assert_eq!(wait.next_step(true, 2), Attach);
        assert_eq!(
            wait.next_step(true, 0),
            Attach,
            "even if Windows cannot count"
        );
    }

    #[test]
    fn a_source_hidden_for_good_is_told_from_one_hidden_for_a_moment() {
        let mut sources = HiddenSources::default();
        let (id, start) = (WindowId(7), Instant::now());
        let at = |ms| start + Duration::from_millis(ms);
        assert_eq!(sources.look(id, false, at(0)), None);
        // Hidden for a moment, as when tabs are switched.
        assert_eq!(sources.look(id, true, at(10)), None);
        assert_eq!(sources.look(id, true, at(300)), None);
        assert_eq!(sources.look(id, false, at(310)), None);
        // For good: told once, and once more when it is back.
        assert_eq!(sources.look(id, true, at(1000)), None);
        assert_eq!(sources.look(id, true, at(1400)), Some(HiddenChange::Hidden));
        assert_eq!(sources.look(id, true, at(1500)), None);
        assert_eq!(sources.look(id, false, at(9000)), Some(HiddenChange::Shown));
        assert_eq!(sources.look(id, false, at(9100)), None);
        // No longer presented: forgotten.
        assert_eq!(sources.look(id, true, at(10_000)), None);
        sources.keep_only(&[]);
        assert_eq!(sources.look(id, true, at(20_000)), None);
    }

    #[test]
    fn a_click_on_a_parked_source_is_told_from_windows_picking_it() {
        let now = Instant::now() + Duration::from_secs(10);
        let ago = |ms| Some(now - Duration::from_millis(ms));
        assert!(windows_picked_next(true, None, now));
        assert!(windows_picked_next(true, ago(30), now));
        // The last window was minimized a while ago: only the user can have done this.
        assert!(!windows_picked_next(true, ago(2000), now));
        assert!(!windows_picked_next(false, None, now));
    }

    #[test]
    fn only_sources_held_by_a_minimize_are_parked() {
        let slot = |id, feed| core_domain::SlotState {
            hwnd: WindowId(id),
            process_name: "app.exe".into(),
            title: "t".into(),
            feed,
        };
        let single = || LiveLayout::Single(slot(1, SlotFeed::Live));
        let ids =
            |s: &StageState| -> Vec<u64> { soft_minimized_hwnds(s).iter().map(|h| h.0).collect() };
        assert!(ids(&StageState::Standby).is_empty());
        assert!(ids(&StageState::Live(single())).is_empty());
        assert_eq!(
            ids(&StageState::Frozen {
                previous: single(),
                soft_minimize: true
            }),
            [1]
        );
        // Frozen by the user: the held picture is what they asked for.
        assert!(ids(&StageState::Frozen {
            previous: single(),
            soft_minimize: false
        })
        .is_empty());
        assert_eq!(
            ids(&StageState::Live(LiveLayout::Split {
                a: slot(1, SlotFeed::Live),
                b: slot(2, SlotFeed::SoftFrozen),
                ratio: core_domain::SplitRatio::Even50
            })),
            [2]
        );
    }
}
