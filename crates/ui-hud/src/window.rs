use std::cell::{Cell, RefCell, UnsafeCell};
use std::collections::VecDeque;
use std::ffi::c_void;
use std::rc::Rc;

use core_domain::{RectF, StageEvent, StageState, WindowId};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, HGLOBAL, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, ClientToScreen, EndPaint, InvalidateRect, ScreenToClient, UpdateWindow, HDC,
    PAINTSTRUCT,
};
use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::GetSystemMetricsForDpi;
use windows::Win32::UI::Input::Ime::{
    ImmGetCompositionStringW, ImmGetContext, ImmReleaseContext, GCS_COMPSTR, GCS_RESULTSTR, HIMC,
    IME_COMPOSITION_STRING,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, IsWindowEnabled, ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent, TME_LEAVE,
    TRACKMOUSEEVENT, VK_CONTROL, VK_ESCAPE, VK_MENU, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyWindow, GetClientRect, GetCursorPos,
    GetLayeredWindowAttributes, GetWindow, GetWindowLongPtrW, GetWindowLongW, GetWindowRect,
    GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, PostMessageW, SendMessageW,
    SetForegroundWindow, SetLayeredWindowAttributes, SetWindowLongPtrW, SetWindowLongW,
    SetWindowPos, ShowWindow, GWLP_USERDATA, GWL_EXSTYLE, GW_OWNER, HICON, HTCAPTION, HTCLIENT,
    HWND_TOPMOST, ICON_BIG, ICON_SMALL, LAYERED_WINDOW_ATTRIBUTES_FLAGS, LWA_ALPHA, MA_NOACTIVATE,
    SC_MINIMIZE, SM_CXICON, SM_CXSMICON, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
    SWP_SHOWWINDOW, SW_HIDE, SW_RESTORE, SW_SHOW, SW_SHOWMINNOACTIVE, SW_SHOWNOACTIVATE,
    WA_INACTIVE, WINDOWPOS, WM_ACTIVATE, WM_ACTIVATEAPP, WM_APP, WM_CAPTURECHANGED, WM_CHAR,
    WM_CLOSE, WM_CONTEXTMENU, WM_DPICHANGED, WM_DWMCOLORIZATIONCOLORCHANGED, WM_ERASEBKGND,
    WM_IME_COMPOSITION, WM_IME_ENDCOMPOSITION, WM_IME_STARTCOMPOSITION, WM_KEYDOWN, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCCALCSIZE, WM_NCDESTROY,
    WM_NCHITTEST, WM_PAINT, WM_RBUTTONUP, WM_SETICON, WM_SETTINGCHANGE, WM_SHOWWINDOW, WM_SYSCHAR,
    WM_SYSCOMMAND, WM_SYSKEYDOWN, WM_WINDOWPOSCHANGING, WNDCLASS_STYLES, WS_CAPTION,
    WS_EX_APPWINDOW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_MINIMIZEBOX, WS_OVERLAPPED, WS_POPUP, WS_THICKFRAME,
};

use crate::gfx::{style_acrylic_popup, style_mica_alt_window, DibSurface};
use crate::layout::{
    compute_control_center_layout, compute_control_center_max_scroll, compute_pill_layout,
    compute_pip_layout, compute_preview_flyout_layout, compute_switcher_layout, fit_preview_flyout,
    hit_test, LayoutRect, DIALOG_ALONE_SIZE, SWITCHER_ROW_H, TITLEBAR_HEIGHT,
};
use crate::menu::{
    app_hinstance, dpi_scale_for_hwnd, lparam_xy, monitor_work_and_scale_at,
    monitor_work_and_scale_for_hwnd, primary_monitor_work_and_scale, register_class_once,
    to_wide_nul, AcrylicMenu, MenuAction, MenuItem,
};
use crate::model::{DialogState, SwitcherMode, Target, UiCommand, UiEvent, UiModel};
use crate::paint::{
    paint_dialog_alone, paint_floating_pill, paint_pip_flyout, paint_preview_flyout,
    paint_quick_switcher, paint_tooltip, tooltip_size, PipFrameRef,
};
use crate::preview::{PreviewState, RecordingPreview};
use crate::strings;
use crate::text_input::TextInputState;
use crate::theme::Theme;
use crate::thumbnail::ThumbSlot;
use crate::tray::create_sharestage_hicon;

/// Registered Win32 class name for the window that shows a question on its own; it also owns
/// the tray icon and the hotkeys.
pub const CONTROL_CENTER_CLASS: &str = "ShareStage.ControlCenter";

/// Registered Win32 class name for ShareStage Floating Control Pill (used for single-instance wake).
pub const PILL_CLASS: &str = "ShareStage.FloatingPill";
const PIP_CLASS: &str = "ShareStage.PipFlyout";
const SWITCHER_CLASS: &str = "ShareStage.QuickSwitcher";
const PREVIEW_CLASS: &str = "ShareStage.PreviewFlyout";

const WM_APP_MENU_ACTION: u32 = WM_APP + 11;

const PILL_DRAG_THRESHOLD_PX: i32 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SurfaceKind {
    /// A question shown on its own (see [`show_dialog_alone`]).
    ControlCenter,
    FloatingPill,
    PipFlyout,
    /// The main window: the Windows, Record and Settings tabs.
    QuickSwitcher,
    /// The live preview of the hovered or focused switcher row, beside the switcher.
    PreviewFlyout,
}

struct WindowSlot {
    hwnd: HWND,
    scale: f32,
    has_backdrop: bool,
    tracking: bool,
    high_surrogate: Option<u16>,
    dib: Option<DibSurface>,
}

impl WindowSlot {
    fn new(scale: f32) -> Self {
        Self {
            hwnd: HWND::default(),
            scale,
            has_backdrop: false,
            tracking: false,
            high_surrogate: None,
            dib: None,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct PillDrag {
    start_cursor_x: i32,
    start_cursor_y: i32,
    start_win_x: i32,
    start_win_y: i32,
    active: bool,
}

struct HudShared {
    model: UiModel,
    theme: Theme,
    pip_rgba: Option<Vec<u8>>,
    pending_commands: Vec<UiCommand>,
    queued_menu_actions: Rc<RefCell<VecDeque<MenuAction>>>,
    active_menu: Option<AcrylicMenu>,
    cc: WindowSlot,
    pill: WindowSlot,
    pip: WindowSlot,
    switcher: WindowSlot,
    preview: WindowSlot,
    /// The switcher row's live image in the preview flyout.
    preview_thumb: ThumbSlot,
    /// The recorded window's live image in the switcher's Record tab.
    switcher_thumb: ThumbSlot,
    /// The recorded window's live image in the bar's PiP flyout.
    pip_thumb: ThumbSlot,
    /// What the preview flyout shows: the window's title and its image's state.
    preview_content: Option<(String, PreviewState)>,
    /// The flyout's image and caption boxes (client px) as last placed: smaller than full
    /// size when there is not enough room beside the switcher.
    preview_boxes: (RectF, RectF),
    switcher_thumb_state: Option<PreviewState>,
    pip_thumb_state: Option<PreviewState>,
    /// The `(source, rect)` each slot was last asked to show; with an `Unavailable` result
    /// it stops a frequently repainted surface from re-registering on every paint.
    preview_thumb_want: Option<(HWND, RECT)>,
    switcher_thumb_want: Option<(HWND, RECT)>,
    pip_thumb_want: Option<(HWND, RECT)>,
    /// Where the bar was put (logical px, top-left; persisted as `general.pill_position`).
    /// The single source of truth for the bar's place: its on-screen origin is always derived
    /// from this, `pill_logical_w` and its current width (see `anchored_pill_origin`).
    pill_logical_pos: [i32; 2],
    /// The bar's width (logical px) when `pill_logical_pos` was recorded.
    pill_logical_w: i32,
    pill_drag: Option<PillDrag>,
    /// A question is shown on its own (see [`show_dialog_alone`]).
    cc_dialog_alone: bool,
    app_icons: Vec<HICON>,
    /// Other ShareStage windows with a taskbar button of their own (the Meet window), which
    /// carry the same icons and get them again whenever the icons are made anew.
    icon_guests: Vec<HWND>,
    suppress_syschar: bool,
    /// Wanted `WDA_EXCLUDEFROMCAPTURE` state; hidden windows pick it up when next shown.
    capture_excluded: bool,
    /// The main window is open, so the bar is out of sight: see-through, and clicks go through
    /// it (kept shown, so its taskbar button does not come and go).
    bar_hidden: bool,
    /// The bar-opacity slider is being dragged: the bar shows itself with the value meanwhile.
    opacity_preview: bool,
}

struct HudStorage {
    inner: UnsafeCell<HudShared>,
    in_mut: Cell<bool>,
}

struct WindowTag {
    storage: Rc<HudStorage>,
    kind: SurfaceKind,
}

#[derive(Default)]
struct PostActions {
    invalidate_cc: bool,
    invalidate_pill: bool,
    invalidate_pip: bool,
    invalidate_switcher: bool,
    close_control_center: bool,
    minimize_control_center: bool,
    open_control_center: bool,
    open_switcher: bool,
    open_record_switcher: bool,
    close_switcher: bool,
    show_dialog: bool,
    sync_pill_size: bool,
    sync_pip_flyout: bool,
    sync_switcher_size: bool,
    reload_icons: bool,
    reapply_theme_dwm: bool,
    set_capture: Option<HWND>,
    release_capture: bool,
    track_leave: Option<HWND>,
    open_choice_menu: Option<Target>,
}

impl PostActions {
    fn apply_commands(&mut self, cmds: &[UiCommand]) {
        for cmd in cmds {
            match cmd {
                UiCommand::CloseWindow => self.close_control_center = true,
                UiCommand::MinimizeWindow => self.minimize_control_center = true,
                UiCommand::OpenSwitcher => self.open_switcher = true,
                UiCommand::OpenRecordSwitcher => self.open_record_switcher = true,
                UiCommand::CloseSwitcher => self.close_switcher = true,
                UiCommand::OpenControlCenter => self.open_control_center = true,
                UiCommand::OpenChoiceMenu(target) => self.open_choice_menu = Some(*target),
                _ => {}
            }
        }
    }
}

impl HudStorage {
    fn with_mut<R>(&self, f: impl FnOnce(&mut HudShared) -> R) -> Option<R> {
        if self.in_mut.get() {
            return None;
        }
        self.in_mut.set(true);
        struct Reset<'a>(&'a Cell<bool>);
        impl Drop for Reset<'_> {
            fn drop(&mut self) {
                self.0.set(false);
            }
        }
        let _reset = Reset(&self.in_mut);
        let shared = unsafe { &mut *self.inner.get() };
        Some(f(shared))
    }
}

impl HudShared {
    /// The bar's top-left (physical px) for a `w × h` bar inside `work`, derived from where
    /// it was put.
    fn pill_origin(&self, w: i32, h: i32, work: (i32, i32, i32, i32)) -> (i32, i32) {
        let px = |v: i32| (v as f32 * self.pill.scale).round() as i32;
        anchored_pill_origin(
            (px(self.pill_logical_pos[0]), px(self.pill_logical_pos[1])),
            px(self.pill_logical_w),
            w,
            h,
            work,
        )
    }

    /// Records that the bar was put at top-left `(x, y)` while `w` wide (physical px at
    /// `scale`).
    fn set_pill_place(&mut self, x: i32, y: i32, w: i32, scale: f32) {
        let logical = |v: i32| (v as f32 / scale).round() as i32;
        self.pill_logical_pos = [logical(x), logical(y)];
        self.pill_logical_w = logical(w);
    }

    fn slot(&self, kind: SurfaceKind) -> &WindowSlot {
        match kind {
            SurfaceKind::ControlCenter => &self.cc,
            SurfaceKind::FloatingPill => &self.pill,
            SurfaceKind::PipFlyout => &self.pip,
            SurfaceKind::QuickSwitcher => &self.switcher,
            SurfaceKind::PreviewFlyout => &self.preview,
        }
    }

    fn slot_mut(&mut self, kind: SurfaceKind) -> &mut WindowSlot {
        match kind {
            SurfaceKind::ControlCenter => &mut self.cc,
            SurfaceKind::FloatingPill => &mut self.pill,
            SurfaceKind::PipFlyout => &mut self.pip,
            SurfaceKind::QuickSwitcher => &mut self.switcher,
            SurfaceKind::PreviewFlyout => &mut self.preview,
        }
    }

    fn layout_rects_for(&self, kind: SurfaceKind, client_w: f32, client_h: f32) -> Vec<LayoutRect> {
        let scale = self.slot(kind).scale;
        match kind {
            // Nothing but the question: once it is answered the window goes.
            SurfaceKind::ControlCenter if self.model.dialog == DialogState::None => Vec::new(),
            SurfaceKind::ControlCenter => {
                compute_control_center_layout(&self.model, client_w, client_h, scale)
            }
            SurfaceKind::FloatingPill => compute_pill_layout(&self.model, scale).2,
            SurfaceKind::QuickSwitcher => compute_switcher_layout(&self.model, scale).2,
            SurfaceKind::PipFlyout | SurfaceKind::PreviewFlyout => Vec::new(),
        }
    }

    fn layout_rects_for_hwnd(&self, kind: SurfaceKind) -> Vec<LayoutRect> {
        let hwnd = self.slot(kind).hwnd;
        let (w, h) = client_size_f32(hwnd);
        self.layout_rects_for(kind, w, h)
    }

    /// Keeps the Settings page's scroll within what the page needs.
    fn clamp_settings_scroll(&mut self) {
        if self.model.settings_open {
            let (w, h) = client_size_f32(self.switcher.hwnd);
            let max = compute_control_center_max_scroll(&self.model, w, h, self.switcher.scale);
            self.model.clamp_scroll_y(max);
        }
    }

    fn paint_surface(&mut self, kind: SurfaceKind, hdc: HDC) {
        let hwnd = self.slot(kind).hwnd;
        let (w, h) = client_size_i32(hwnd);
        if w <= 0 || h <= 0 {
            return;
        }
        let scale = self.slot(kind).scale;
        let has_backdrop = self.slot(kind).has_backdrop;
        let preview_content = match kind {
            SurfaceKind::PreviewFlyout => self.preview_content.clone(),
            _ => None,
        };
        let (preview_image, preview_caption) = self.preview_boxes;
        let (switcher_thumb_state, pip_thumb_state) =
            (self.switcher_thumb_state, self.pip_thumb_state);
        let rects = if kind != SurfaceKind::PipFlyout {
            self.layout_rects_for(kind, w as f32, h as f32)
        } else {
            Vec::new()
        };

        // Ensure DIB matches current client pixel dimensions.
        {
            let slot = self.slot_mut(kind);
            if slot
                .dib
                .as_ref()
                .is_none_or(|d| d.width() != w || d.height() != h)
            {
                slot.dib = DibSurface::new(w, h);
            }
        }

        // Borrow dib and read-only state fields separately so we never clone UiModel.
        let (model, theme, pip_bytes, slot) = match kind {
            SurfaceKind::ControlCenter => (
                &self.model,
                &self.theme,
                self.pip_rgba.as_deref(),
                &mut self.cc,
            ),
            SurfaceKind::FloatingPill => (
                &self.model,
                &self.theme,
                self.pip_rgba.as_deref(),
                &mut self.pill,
            ),
            SurfaceKind::PipFlyout => (
                &self.model,
                &self.theme,
                self.pip_rgba.as_deref(),
                &mut self.pip,
            ),
            SurfaceKind::QuickSwitcher => (
                &self.model,
                &self.theme,
                self.pip_rgba.as_deref(),
                &mut self.switcher,
            ),
            SurfaceKind::PreviewFlyout => (&self.model, &self.theme, None, &mut self.preview),
        };
        let Some(dib) = slot.dib.as_mut() else {
            return;
        };

        // Rule #3: ALWAYS clear_transparent() + full redraw before blit_to_hdc() (which swaps R<->B).
        dib.clear_transparent();
        let Some(mut pm) = dib.pixmap_mut() else {
            return;
        };

        let pip_ref = pip_bytes
            .filter(|b| b.len() == 240 * 135 * 4)
            .map(|rgba| PipFrameRef {
                width: 240,
                height: 135,
                rgba,
            });

        match kind {
            SurfaceKind::ControlCenter => {
                paint_dialog_alone(&mut pm, model, &rects, theme, scale);
            }
            SurfaceKind::FloatingPill => {
                paint_floating_pill(&mut pm, model, &rects, theme, has_backdrop, scale);
            }
            SurfaceKind::PipFlyout if !model.pip_hovered => {
                if let Some(tip) = model.pill_tooltip() {
                    paint_tooltip(&mut pm, &tip, theme, has_backdrop, scale);
                }
            }
            SurfaceKind::PipFlyout => {
                let status = match model.recording_status_text() {
                    Some(text) => text,
                    None => match (model.hdmi_enabled, model.teams_enabled) {
                        (true, true) => strings::PIP_OUTPUT_BOTH.get(),
                        (true, false) => strings::PIP_OUTPUT_HDMI.get(),
                        (false, true) => strings::PIP_OUTPUT_TEAMS.get(),
                        (false, false) => strings::PIP_OUTPUT_NONE.get(),
                    }
                    .to_string(),
                };
                paint_pip_flyout(
                    &mut pm,
                    &status,
                    pip_ref,
                    theme,
                    has_backdrop,
                    scale,
                    pip_thumb_state,
                );
            }
            SurfaceKind::QuickSwitcher => {
                paint_quick_switcher(
                    &mut pm,
                    model,
                    &rects,
                    theme,
                    has_backdrop,
                    scale,
                    switcher_thumb_state,
                );
            }
            SurfaceKind::PreviewFlyout => {
                if let Some((title, state)) = &preview_content {
                    paint_preview_flyout(
                        &mut pm,
                        title,
                        *state,
                        preview_image,
                        preview_caption,
                        theme,
                        has_backdrop,
                        scale,
                    );
                }
            }
        }

        dib.blit_to_hdc(hdc);
    }

    fn drain_queued_menu_actions(&mut self, post: &mut PostActions) {
        let actions: Vec<MenuAction> = self.queued_menu_actions.borrow_mut().drain(..).collect();
        for action in actions {
            match action {
                MenuAction::OpenControlCenter => {
                    post.open_control_center = true;
                    self.pending_commands.push(UiCommand::OpenControlCenter);
                }
                MenuAction::OpenSwitcher => {
                    self.model.switcher_mode = SwitcherMode::Present;
                    post.open_switcher = true;
                    self.pending_commands.push(UiCommand::OpenSwitcher);
                }
                MenuAction::OpenRecordSwitcher => {
                    self.model.switcher_mode = SwitcherMode::Record;
                    post.open_record_switcher = true;
                    self.pending_commands.push(UiCommand::OpenRecordSwitcher);
                }
                MenuAction::StopRecording => {
                    self.pending_commands.push(UiCommand::StopRecording);
                }
                MenuAction::ToggleFreeze => {
                    self.pending_commands
                        .push(UiCommand::Stage(StageEvent::ToggleFreeze));
                }
                MenuAction::ToggleCurtain => {
                    self.pending_commands
                        .push(UiCommand::Stage(StageEvent::ToggleCurtain));
                }
                MenuAction::ToggleHdmi => {
                    self.pending_commands.push(UiCommand::ToggleHdmi);
                }
                MenuAction::ToggleTeams => {
                    let is_live = matches!(self.model.stage_state, StageState::Live(_));
                    if self.model.teams_enabled && is_live {
                        let cmds = self
                            .model
                            .handle(UiEvent::TeamsStageCloseRequested { is_live: true }, &[]);
                        post.show_dialog = true;
                        post.apply_commands(&cmds);
                        self.pending_commands.extend(cmds);
                    } else {
                        self.pending_commands.push(UiCommand::ToggleTeams);
                    }
                }
                MenuAction::Exit => {
                    self.pending_commands.push(UiCommand::ExitApp);
                }
                MenuAction::Choose(target, index) => {
                    let cmds = self.model.apply_choice(target, usize::from(index));
                    post.invalidate_switcher = true;
                    post.apply_commands(&cmds);
                    self.pending_commands.extend(cmds);
                }
            }
        }
    }

    fn dispatch_ui_event(&mut self, kind: SurfaceKind, ev: UiEvent, post: &mut PostActions) {
        let prev_pip = self.model.pip_hovered;
        let prev_hover = self.model.hover;
        let prev_switcher_mode = self.model.switcher_mode;
        let prev_opacity_drag = self.model.pill_opacity_drag;
        let is_move = matches!(ev, UiEvent::MouseMove(..));
        let rects = self.layout_rects_for_hwnd(kind);
        let cmds = self.model.handle(ev, &rects);
        // A move inside the same target changes nothing on screen: skip the repaint, which
        // otherwise ran for every pixel the mouse crossed.
        if is_move
            && cmds.is_empty()
            && self.model.hover == prev_hover
            && self.model.pip_hovered == prev_pip
            && self.model.pill_opacity_drag == prev_opacity_drag
            && self.model.switcher_mode == prev_switcher_mode
        {
            return;
        }
        post.apply_commands(&cmds);
        self.pending_commands.extend(cmds);

        if self.model.switcher_mode != prev_switcher_mode
            && !self.switcher.hwnd.is_invalid()
            && unsafe { IsWindowVisible(self.switcher.hwnd).as_bool() }
        {
            post.sync_switcher_size = true;
            post.invalidate_switcher = true;
        }

        match kind {
            SurfaceKind::ControlCenter => {
                self.model.pip_hovered = prev_pip;
                post.invalidate_cc = true;
            }
            SurfaceKind::FloatingPill => {
                post.invalidate_pill = true;
                post.sync_pill_size = true;
                // The flyout also carries the icon buttons' hover hints.
                if self.model.pip_hovered != prev_pip || self.model.hover != prev_hover {
                    post.sync_pip_flyout = true;
                    post.invalidate_pip = true;
                }
            }
            SurfaceKind::QuickSwitcher => {
                self.model.pip_hovered = false;
                self.clamp_settings_scroll();
                post.invalidate_switcher = true;
                post.sync_switcher_size = true;
                // The opacity slider shows its value on the bar.
                post.sync_pill_size = true;
                if self.model.hover != prev_hover {
                    post.sync_pip_flyout = true;
                    post.invalidate_pip = true;
                }
            }
            SurfaceKind::PipFlyout => post.invalidate_pip = true,
            SurfaceKind::PreviewFlyout => {}
        }
    }
}

/// Owns the five ShareStage Win32 HUD windows: the main window with its three tabs
/// (Acrylic), the small Floating Control Pill it folds into (Acrylic), the pill's Live PiP
/// Flyout (Acrylic), the window list's Preview Flyout (Acrylic), and a window for a question
/// shown on its own (Mica Alt), which also owns the tray icon and the hotkeys.
pub struct HudWindowSet {
    storage: Rc<HudStorage>,
}

impl HudWindowSet {
    /// Creates all five ShareStage HUD windows (initially hidden) with `WDA_EXCLUDEFROMCAPTURE`
    /// and Windows 11 DWM Mica Alt / Acrylic attributes applied.
    pub fn create(model: UiModel, theme: Theme) -> windows::core::Result<Self> {
        register_class_once(CONTROL_CENTER_CLASS, WNDCLASS_STYLES(0), Some(hud_wndproc))?;
        register_class_once(PILL_CLASS, WNDCLASS_STYLES(0), Some(hud_wndproc))?;
        register_class_once(PIP_CLASS, WNDCLASS_STYLES(0), Some(hud_wndproc))?;
        register_class_once(SWITCHER_CLASS, WNDCLASS_STYLES(0), Some(hud_wndproc))?;
        register_class_once(PREVIEW_CLASS, WNDCLASS_STYLES(0), Some(hud_wndproc))?;

        let (work, scale) = primary_monitor_work_and_scale();
        let pill_logical_pos = model.config.general.pill_position;
        let queued_menu_actions = Rc::new(RefCell::new(VecDeque::new()));

        let storage = Rc::new(HudStorage {
            inner: UnsafeCell::new(HudShared {
                model,
                theme,
                pip_rgba: None,
                pending_commands: Vec::new(),
                queued_menu_actions,
                active_menu: None,
                cc: WindowSlot::new(scale),
                pill: WindowSlot::new(scale),
                pip: WindowSlot::new(scale),
                switcher: WindowSlot::new(scale),
                preview: WindowSlot::new(scale),
                preview_thumb: ThumbSlot::default(),
                switcher_thumb: ThumbSlot::default(),
                pip_thumb: ThumbSlot::default(),
                preview_content: None,
                preview_boxes: {
                    let (_, _, image, caption) = compute_preview_flyout_layout(scale);
                    (image, caption)
                },
                switcher_thumb_state: None,
                pip_thumb_state: None,
                preview_thumb_want: None,
                switcher_thumb_want: None,
                pip_thumb_want: None,
                pill_logical_pos,
                // Set below from the bar's width once it is created.
                pill_logical_w: 0,
                pill_drag: None,
                cc_dialog_alone: false,
                app_icons: Vec::new(),
                icon_guests: Vec::new(),
                suppress_syschar: false,
                capture_excluded: false,
                bar_hidden: false,
                opacity_preview: false,
            }),
            in_mut: Cell::new(false),
        });

        let mut created_hwnds: Vec<HWND> = Vec::with_capacity(5);
        let setup_res = (|| -> windows::core::Result<()> {
            let hinst = app_hinstance();
            let empty_title = to_wide_nul("");

            // 1. The window for a question on its own; MUST NOT have WS_SYSMENU.
            let work_w = (work.2 - work.0).max(1);
            let work_h = (work.3 - work.1).max(1);
            let cc_w = (DIALOG_ALONE_SIZE.0 * scale).round() as i32;
            let cc_h = (DIALOG_ALONE_SIZE.1 * scale).round() as i32;
            let cc_x = work.0 + (work_w - cc_w) / 2;
            let cc_y = work.1 + (work_h - cc_h) / 2;

            let cc_class_w = to_wide_nul(CONTROL_CENTER_CLASS);
            let cc_title_w = to_wide_nul(strings::APP_NAME.get());
            let cc_style = WS_OVERLAPPED | WS_CAPTION | WS_THICKFRAME | WS_MINIMIZEBOX;
            let cc_hwnd = unsafe {
                CreateWindowExW(
                    WS_EX_APPWINDOW,
                    PCWSTR(cc_class_w.as_ptr()),
                    PCWSTR(cc_title_w.as_ptr()),
                    cc_style,
                    cc_x,
                    cc_y,
                    cc_w,
                    cc_h,
                    None,
                    None,
                    Some(hinst),
                    None,
                )?
            };
            created_hwnds.push(cc_hwnd);
            attach_tag(cc_hwnd, Rc::clone(&storage), SurfaceKind::ControlCenter);
            let exclude_from_capture = storage
                .with_mut(|s| {
                    s.capture_excluded = s.model.config.privacy.hide_hud_from_capture;
                    s.capture_excluded
                })
                .unwrap_or(false);
            win_platform::set_exclude_from_capture(cc_hwnd.0 as isize, exclude_from_capture)?;
            let cc_scale = dpi_scale_for_hwnd(cc_hwnd);
            let cc_has_mica = style_mica_alt_window(cc_hwnd, theme.is_dark);

            // 2. Floating Control Pill: Acrylic, no-activate, always on top.
            //    Deliberately unowned: Windows hides owned popups while their owner (Control
            //    Center) is minimized and re-shows them on restore, bypassing `UiModel`.
            let (pill_w, pill_h, raw_pill_x, raw_pill_y, pill_auto) = {
                let s = unsafe { &*storage.inner.get() };
                let (pw, ph, _) = compute_pill_layout(&s.model, scale);
                (
                    pw.round() as i32,
                    ph.round() as i32,
                    (pill_logical_pos[0] as f32 * scale).round() as i32,
                    (pill_logical_pos[1] as f32 * scale).round() as i32,
                    s.model.config.general.pill_position_is_auto(),
                )
            };
            // Never placed: bottom-right corner of the primary work area (12 logical px in).
            let (pill_x, pill_y) = if pill_auto {
                let margin = (12.0 * scale).round() as i32;
                default_pill_origin(pill_w, pill_h, work, margin)
            } else {
                anchored_pill_origin((raw_pill_x, raw_pill_y), pill_w, pill_w, pill_h, work)
            };
            let pill_class_w = to_wide_nul(PILL_CLASS);
            // An app window (taskbar button) that never takes focus from the presented app.
            let pill_hwnd = unsafe {
                CreateWindowExW(
                    WS_EX_APPWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST,
                    PCWSTR(pill_class_w.as_ptr()),
                    PCWSTR(cc_title_w.as_ptr()),
                    WS_POPUP | WS_MINIMIZEBOX,
                    pill_x,
                    pill_y,
                    pill_w,
                    pill_h,
                    None,
                    None,
                    Some(hinst),
                    None,
                )?
            };
            created_hwnds.push(pill_hwnd);
            attach_tag(pill_hwnd, Rc::clone(&storage), SurfaceKind::FloatingPill);
            win_platform::set_exclude_from_capture(pill_hwnd.0 as isize, exclude_from_capture)?;
            let pill_has_acrylic = style_acrylic_popup(pill_hwnd, theme.is_dark);

            // 3. PiP Flyout: Acrylic, topmost, toolwindow, no-activate.
            let (pip_wf, pip_hf, _) = compute_pip_layout(scale);
            let pip_w = pip_wf.round() as i32;
            let pip_h = pip_hf.round() as i32;
            let (pip_x, pip_y) = clamp_rect_origin(pill_x, pill_y + pill_h + 6, pip_w, pip_h, work);
            let pip_class_w = to_wide_nul(PIP_CLASS);
            let pip_hwnd = unsafe {
                CreateWindowExW(
                    WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                    PCWSTR(pip_class_w.as_ptr()),
                    PCWSTR(empty_title.as_ptr()),
                    WS_POPUP,
                    pip_x,
                    pip_y,
                    pip_w,
                    pip_h,
                    Some(pill_hwnd),
                    None,
                    Some(hinst),
                    None,
                )?
            };
            created_hwnds.push(pip_hwnd);
            attach_tag(pip_hwnd, Rc::clone(&storage), SurfaceKind::PipFlyout);
            win_platform::set_exclude_from_capture(pip_hwnd.0 as isize, exclude_from_capture)?;
            let pip_has_acrylic = style_acrylic_popup(pip_hwnd, theme.is_dark);

            // 4. The main window: Acrylic, topmost, toolwindow (activatable for IME/typing).
            //    Unowned for the same reason as the Floating Pill.
            let (sw_w, sw_h) = {
                let s = unsafe { &*storage.inner.get() };
                let (w, h, _) = compute_switcher_layout(&s.model, scale);
                (w.round() as i32, h.round() as i32)
            };
            let sw_x = work.0 + (work_w - sw_w) / 2;
            let sw_y = work.1 + (work_h - sw_h) / 2;
            let sw_class_w = to_wide_nul(SWITCHER_CLASS);
            let sw_hwnd = unsafe {
                CreateWindowExW(
                    WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                    PCWSTR(sw_class_w.as_ptr()),
                    PCWSTR(empty_title.as_ptr()),
                    WS_POPUP,
                    sw_x,
                    sw_y,
                    sw_w,
                    sw_h,
                    None,
                    None,
                    Some(hinst),
                    None,
                )?
            };
            created_hwnds.push(sw_hwnd);
            attach_tag(sw_hwnd, Rc::clone(&storage), SurfaceKind::QuickSwitcher);
            win_platform::set_exclude_from_capture(sw_hwnd.0 as isize, exclude_from_capture)?;
            let sw_has_acrylic = style_acrylic_popup(sw_hwnd, theme.is_dark);

            // 5. Preview flyout beside the switcher: Acrylic, topmost, toolwindow; it never
            //    takes focus and the mouse goes through it (layered + transparent). Windows
            //    composes the previewed window's live image onto it. Unowned like the switcher.
            let (pv_wf, pv_hf, _, _) = compute_preview_flyout_layout(scale);
            let pv_class_w = to_wide_nul(PREVIEW_CLASS);
            let pv_hwnd = unsafe {
                CreateWindowExW(
                    WS_EX_TOPMOST
                        | WS_EX_TOOLWINDOW
                        | WS_EX_NOACTIVATE
                        | WS_EX_LAYERED
                        | WS_EX_TRANSPARENT,
                    PCWSTR(pv_class_w.as_ptr()),
                    PCWSTR(empty_title.as_ptr()),
                    WS_POPUP,
                    sw_x,
                    sw_y,
                    pv_wf.round() as i32,
                    pv_hf.round() as i32,
                    None,
                    None,
                    Some(hinst),
                    None,
                )?
            };
            created_hwnds.push(pv_hwnd);
            unsafe { SetLayeredWindowAttributes(pv_hwnd, COLORREF(0), 255, LWA_ALPHA)? };
            attach_tag(pv_hwnd, Rc::clone(&storage), SurfaceKind::PreviewFlyout);
            win_platform::set_exclude_from_capture(pv_hwnd.0 as isize, exclude_from_capture)?;
            let pv_has_acrylic = style_acrylic_popup(pv_hwnd, theme.is_dark);

            storage.with_mut(|s| {
                s.cc.hwnd = cc_hwnd;
                s.cc.scale = cc_scale;
                s.cc.has_backdrop = cc_has_mica;

                s.pill.hwnd = pill_hwnd;
                s.pill.scale = dpi_scale_for_hwnd(pill_hwnd);
                s.pill.has_backdrop = pill_has_acrylic;
                let pill_scale = s.pill.scale;
                s.set_pill_place(pill_x, pill_y, pill_w, pill_scale);

                s.pip.hwnd = pip_hwnd;
                s.pip.scale = s.pill.scale;
                s.pip.has_backdrop = pip_has_acrylic;

                s.switcher.hwnd = sw_hwnd;
                s.switcher.scale = dpi_scale_for_hwnd(sw_hwnd);
                s.switcher.has_backdrop = sw_has_acrylic;

                s.preview.hwnd = pv_hwnd;
                s.preview.scale = s.switcher.scale;
                s.preview.has_backdrop = pv_has_acrylic;
            });

            reload_control_center_icons(&storage);
            Ok(())
        })();

        if let Err(err) = setup_res {
            for hwnd in created_hwnds.into_iter().rev() {
                if unsafe { IsWindow(Some(hwnd)).as_bool() } {
                    unsafe {
                        let _ = DestroyWindow(hwnd);
                    }
                }
            }
            return Err(err);
        }

        Ok(Self { storage })
    }

    /// Returns the `HWND` that owns the tray icon and the hotkeys.
    pub fn main_hwnd(&self) -> HWND {
        unsafe { (*self.storage.inner.get()).cc.hwnd }
    }

    /// Returns all HUD window IDs so `enumerate_shareable_windows` excludes ShareStage surfaces.
    pub fn all_hwnds(&self) -> Vec<WindowId> {
        let s = unsafe { &*self.storage.inner.get() };
        let mut out = Vec::with_capacity(6);
        for hwnd in [
            s.cc.hwnd,
            s.pill.hwnd,
            s.pip.hwnd,
            s.switcher.hwnd,
            s.preview.hwnd,
            s.active_menu.as_ref().map_or(HWND::default(), |m| m.hwnd()),
        ] {
            if !hwnd.is_invalid() && unsafe { IsWindow(Some(hwnd)).as_bool() } {
                out.push(WindowId(hwnd.0 as usize as u64));
            }
        }
        out
    }

    /// Processes any queued tray menu selections and returns all pending [`UiCommand`]s.
    pub fn drain_commands(&mut self) -> Vec<UiCommand> {
        let mut post = PostActions::default();
        let cmds = self
            .storage
            .with_mut(|s| {
                s.drain_queued_menu_actions(&mut post);
                std::mem::take(&mut s.pending_commands)
            })
            .unwrap_or_default();
        apply_post_actions(&self.storage, post);
        cmds
    }

    /// Mutably borrows the underlying [`UiModel`].
    pub fn model_mut(&mut self) -> &mut UiModel {
        unsafe { &mut (*self.storage.inner.get()).model }
    }

    /// Immutably borrows the underlying [`UiModel`].
    pub fn model(&self) -> &UiModel {
        unsafe { &(*self.storage.inner.get()).model }
    }

    /// The window a system dialog (e.g. the folder picker) belongs to: the main window while it
    /// is open, so using the dialog does not count as a click outside.
    pub fn dialog_owner(&self) -> HWND {
        let s = unsafe { &*self.storage.inner.get() };
        if s.model.switcher_open {
            s.switcher.hwnd
        } else {
            s.cc.hwnd
        }
    }

    /// Opens the main window on its Settings tab, keeping any question that is open.
    pub fn show_control_center(&mut self) {
        open_main_window(&self.storage, MainTab::Settings);
    }

    /// Shows the open dialog: in the main window when that is open, otherwise alone, in a
    /// window just the card's size centred over `anchor` (the window that asked, 0 for none).
    pub fn show_dialog(&mut self, anchor: isize) {
        show_dialog_alone(&self.storage, HWND(anchor as *mut c_void));
    }

    /// Gives `hwnd` (another ShareStage window with its own taskbar button) the app icon, and
    /// keeps it up to date with it.
    pub fn share_app_icon(&mut self, hwnd: isize) {
        let hwnd = HWND(hwnd as *mut c_void);
        if hwnd.is_invalid() {
            return;
        }
        let icons = self
            .storage
            .with_mut(|s| {
                s.icon_guests.retain(|&g| is_own_window(g));
                if !s.icon_guests.contains(&hwnd) {
                    s.icon_guests.push(hwnd);
                }
                s.app_icons.clone()
            })
            .unwrap_or_default();
        // `app_icons` is `[small, big]` (see `reload_control_center_icons`).
        for (which, icon) in [ICON_SMALL, ICON_BIG].into_iter().zip(icons) {
            unsafe {
                SendMessageW(
                    hwnd,
                    WM_SETICON,
                    Some(WPARAM(which as usize)),
                    Some(LPARAM(icon.0 as isize)),
                );
            }
        }
    }

    /// `true` when the bar or the main window is on screen.
    pub fn is_shown(&self) -> bool {
        main_shown(&self.storage)
    }

    /// Hides the bar and the main window to the tray.
    pub fn hide_to_tray(&mut self) {
        hide_main(&self.storage);
    }

    /// Shows the bar (always on top) without stealing foreground focus.
    pub fn show_pill(&mut self) {
        show_pill_window(&self.storage);
    }

    /// Hides the Floating Control Pill and dismisses any open Live PiP Flyout.
    pub fn hide_pill(&mut self) {
        hide_pill_window(&self.storage);
    }

    /// Returns `true` when the Floating Control Pill is currently visible.
    pub fn is_pill_visible(&self) -> bool {
        let pill_hwnd = unsafe { (*self.storage.inner.get()).pill.hwnd };
        !pill_hwnd.is_invalid() && unsafe { IsWindowVisible(pill_hwnd).as_bool() }
    }

    /// Tray icon click: hides whatever is on screen, or opens the main window.
    pub fn toggle_main(&mut self) {
        if main_shown(&self.storage) {
            hide_main(&self.storage);
        } else {
            open_main_from_outside(&self.storage);
        }
    }

    /// Returns the remembered logical `[x, y]` screen position of the Floating Control Pill.
    pub fn pill_logical_position(&self) -> [i32; 2] {
        unsafe { (*self.storage.inner.get()).pill_logical_pos }
    }

    /// Opens the main window on its Windows tab, centred, or turns to it when it is open.
    pub fn open_switcher(&mut self) {
        self.open_switcher_in_mode(SwitcherMode::Present);
    }

    /// Opens the main window on the Windows or the Record tab, or turns to it when it is open.
    pub fn open_switcher_in_mode(&mut self, mode: SwitcherMode) {
        open_main_window(&self.storage, MainTab::List(mode));
    }

    /// Folds the main window into the bar.
    pub fn close_switcher(&mut self) {
        fold_main_window(&self.storage, true);
    }

    /// Returns `true` when the PiP Flyout is visible.
    pub fn is_pip_visible(&self) -> bool {
        let pip = unsafe { (*self.storage.inner.get()).pip.hwnd };
        !pip.is_invalid() && unsafe { IsWindowVisible(pip).as_bool() }
    }

    /// Updates the live `240x135` RGBA PiP frame and repaints the flyout while it is visible.
    pub fn set_pip_frame(&mut self, rgba: Option<Vec<u8>>) {
        let (pip_hwnd, repaint) = self
            .storage
            .with_mut(|s| {
                s.pip_rgba = rgba;
                (s.pip.hwnd, pip_frame_needs_repaint(s.pip_thumb_state))
            })
            .unwrap_or_default();
        unsafe {
            if repaint && !pip_hwnd.is_invalid() && IsWindowVisible(pip_hwnd).as_bool() {
                let _ = InvalidateRect(Some(pip_hwnd), None, false);
            }
        }
    }

    /// Invalidates all HUD surfaces so the next `WM_PAINT` redraws from the latest `UiModel`.
    pub fn invalidate_all(&self) {
        end_dialog_alone_if_closed(&self.storage);
        let (hwnds, need_pill_resize, show_flyout) = {
            let s = unsafe { &mut *self.storage.inner.get() };
            s.clamp_settings_scroll();
            let pill_tip_target_present = s.model.pill_tooltip().is_some()
                && s.model.hover.is_some_and(|target| {
                    let rects = if s.model.switcher_open {
                        compute_switcher_layout(&s.model, s.switcher.scale).2
                    } else {
                        compute_pill_layout(&s.model, s.pill.scale).2
                    };
                    rects.iter().any(|r| r.target == target)
                });
            if s.model.pill_tooltip().is_some() && !pill_tip_target_present {
                s.model.hover = None;
            }
            (
                [s.cc.hwnd, s.pill.hwnd, s.pip.hwnd, s.switcher.hwnd],
                !s.pill.hwnd.is_invalid(),
                s.model.pip_hovered || pill_tip_target_present,
            )
        };
        if need_pill_resize {
            sync_pill_size(&self.storage);
        }
        if !hwnds[3].is_invalid() && unsafe { IsWindowVisible(hwnds[3]).as_bool() } {
            sync_switcher_size(&self.storage);
        }
        // The window list or a filter may have changed which window sits in the row.
        sync_switcher_preview(&self.storage);
        if show_flyout {
            sync_pip_flyout(&self.storage);
        } else if !hwnds[2].is_invalid() && unsafe { IsWindowVisible(hwnds[2]).as_bool() } {
            unsafe {
                let _ = ShowWindow(hwnds[2], SW_HIDE);
            }
            sync_pip_thumb(&self.storage);
        }
        for hwnd in hwnds {
            if !hwnd.is_invalid() && unsafe { IsWindow(Some(hwnd)).as_bool() } {
                unsafe {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
        }
    }

    /// Updates `SetWindowDisplayAffinity` (`WDA_EXCLUDEFROMCAPTURE` vs `WDA_NONE`) across
    /// the HUD windows without restarting the app.
    ///
    /// Exclusion applies to every window at once. Lifting it applies at once only to visible
    /// windows; a hidden one is switched to `WDA_NONE` just before it is next shown
    /// (`WM_WINDOWPOSCHANGING`), because `WDA_NONE` on a hidden window with a DWM backdrop
    /// leaves a stale ghost of it on screen.
    pub fn set_exclude_from_capture(&mut self, exclude: bool) {
        let hwnds = self
            .storage
            .with_mut(|s| {
                s.capture_excluded = exclude;
                [
                    s.cc.hwnd,
                    s.pill.hwnd,
                    s.pip.hwnd,
                    s.switcher.hwnd,
                    s.preview.hwnd,
                ]
            })
            .unwrap_or_default();
        for hwnd in hwnds {
            if !hwnd.is_invalid()
                && unsafe { IsWindow(Some(hwnd)).as_bool() }
                && (exclude || unsafe { IsWindowVisible(hwnd).as_bool() })
            {
                apply_capture_affinity(hwnd, exclude);
            }
        }
    }

    /// Handles `WM_APP_TRAY` callbacks: left-click opens or hides the app, right-click opens `AcrylicMenu`.
    pub fn handle_tray_event(&mut self, lparam: isize, menu_items: Vec<MenuItem>) {
        let msg = (lparam as usize & 0xFFFF) as u32;
        match msg {
            WM_LBUTTONUP => {
                let prev_menu = self.storage.with_mut(|s| s.active_menu.take()).flatten();
                drop(prev_menu);
                self.toggle_main();
            }
            WM_RBUTTONUP | WM_CONTEXTMENU => {
                let prev_menu = self.storage.with_mut(|s| s.active_menu.take()).flatten();
                drop(prev_menu);

                let mut pt = POINT::default();
                unsafe {
                    let _ = GetCursorPos(&mut pt);
                }
                let (_, scale) = monitor_work_and_scale_at(pt);
                let (cc_hwnd, theme, exclude_from_capture, queue_rc) = {
                    let s = unsafe { &*self.storage.inner.get() };
                    (
                        s.cc.hwnd,
                        s.theme,
                        s.model.config.privacy.hide_hud_from_capture,
                        Rc::clone(&s.queued_menu_actions),
                    )
                };
                if !cc_hwnd.is_invalid() {
                    unsafe {
                        let _ = SetForegroundWindow(cc_hwnd);
                    }
                }
                let target_hwnd = cc_hwnd.0 as isize;
                let on_select: Box<dyn FnOnce(MenuAction)> = Box::new(move |action| {
                    queue_rc.borrow_mut().push_back(action);
                    if target_hwnd != 0 {
                        unsafe {
                            let _ = PostMessageW(
                                Some(HWND(target_hwnd as *mut c_void)),
                                WM_APP_MENU_ACTION,
                                WPARAM(0),
                                LPARAM(0),
                            );
                        }
                    }
                });
                if let Ok(menu) = AcrylicMenu::show_at_with_capture(
                    cc_hwnd,
                    pt.x,
                    pt.y,
                    menu_items,
                    theme,
                    scale,
                    exclude_from_capture,
                    on_select,
                ) {
                    self.storage.with_mut(|s| {
                        s.active_menu = Some(menu);
                    });
                }
            }
            _ => {}
        }
    }
}

impl Drop for HudWindowSet {
    fn drop(&mut self) {
        let (active_menu, thumbs, hwnds, icons) = self
            .storage
            .with_mut(|s| {
                (
                    s.active_menu.take(),
                    [
                        std::mem::take(&mut s.preview_thumb),
                        std::mem::take(&mut s.switcher_thumb),
                        std::mem::take(&mut s.pip_thumb),
                    ],
                    [
                        s.preview.hwnd,
                        s.pip.hwnd,
                        s.switcher.hwnd,
                        s.pill.hwnd,
                        s.cc.hwnd,
                    ],
                    std::mem::take(&mut s.app_icons),
                )
            })
            .unwrap_or_default();

        drop(active_menu);
        // Unregister every thumbnail while its destination window still exists.
        drop(thumbs);
        for hwnd in hwnds {
            if !hwnd.is_invalid() && unsafe { IsWindow(Some(hwnd)).as_bool() } {
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
            }
        }
        for icon in icons {
            if !icon.is_invalid() {
                unsafe {
                    let _ = DestroyIcon(icon);
                }
            }
        }
    }
}

fn attach_tag(hwnd: HWND, storage: Rc<HudStorage>, kind: SurfaceKind) {
    let tag = Box::new(WindowTag { storage, kind });
    let ptr = Box::into_raw(tag);
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, ptr as isize);
    }
}

fn clone_tag(hwnd: HWND) -> Option<(Rc<HudStorage>, SurfaceKind)> {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const WindowTag;
    if ptr.is_null() {
        return None;
    }
    let tag = unsafe { &*ptr };
    Some((Rc::clone(&tag.storage), tag.kind))
}

fn client_size_i32(hwnd: HWND) -> (i32, i32) {
    let mut rc = RECT::default();
    if unsafe { GetClientRect(hwnd, &mut rc) }.is_err() {
        return (0, 0);
    }
    ((rc.right - rc.left).max(0), (rc.bottom - rc.top).max(0))
}

fn client_size_f32(hwnd: HWND) -> (f32, f32) {
    let (w, h) = client_size_i32(hwnd);
    (w as f32, h as f32)
}

fn show_cc_window(hwnd: HWND) {
    if hwnd.is_invalid() {
        return;
    }
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        } else {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
        let _ = SetForegroundWindow(hwnd);
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

/// The bar's size and top-left (physical px) for its current layout, at the place it was put.
fn pill_target_rect(storage: &Rc<HudStorage>, pill_hwnd: HWND) -> (i32, i32, i32, i32) {
    let (work, _) = monitor_work_and_scale_for_hwnd(pill_hwnd);
    let s = unsafe { &*storage.inner.get() };
    let (w, h, _) = compute_pill_layout(&s.model, s.pill.scale);
    let (w, h) = (w.round() as i32, h.round() as i32);
    let (x, y) = s.pill_origin(w, h, work);
    (x, y, w, h)
}

fn show_pill_window(storage: &Rc<HudStorage>) {
    let pill_hwnd = unsafe { (*storage.inner.get()).pill.hwnd };
    if pill_hwnd.is_invalid() {
        return;
    }
    sync_pill_size(storage);
    unsafe {
        if IsIconic(pill_hwnd).as_bool() {
            let _ = ShowWindow(pill_hwnd, SW_SHOWNOACTIVATE);
        }
        // After a restore from the taskbar: derived again at the bar's monitor.
        let (x, y, w, h) = pill_target_rect(storage, pill_hwnd);
        let _ = SetWindowPos(pill_hwnd, Some(HWND_TOPMOST), x, y, w, h, SWP_NOACTIVATE);
        let _ = ShowWindow(pill_hwnd, SW_SHOWNOACTIVATE);
        let _ = InvalidateRect(Some(pill_hwnd), None, false);
    }
}

/// Shows the open dialog alone: a window the size of its card, centred over `anchor`. While
/// the main window is open the dialog shows there instead.
fn show_dialog_alone(storage: &Rc<HudStorage>, anchor: HWND) {
    let (cc, sw, pill, alone, main_open) = unsafe {
        let s = &*storage.inner.get();
        (
            s.cc.hwnd,
            s.switcher.hwnd,
            s.pill.hwnd,
            s.cc_dialog_alone,
            s.model.switcher_open,
        )
    };
    if cc.is_invalid() {
        return;
    }
    if main_open {
        storage.with_mut(|s| {
            s.model.hover = None;
            s.model.pressed = None;
            s.model.keyboard_focus = None;
        });
        unsafe {
            let _ = SetForegroundWindow(sw);
            let _ = InvalidateRect(Some(sw), None, false);
        }
        return;
    }
    if alone {
        show_cc_window(cc);
        return;
    }
    let mut around = RECT::default();
    let anchored = !anchor.is_invalid()
        && unsafe { IsWindowVisible(anchor).as_bool() }
        && unsafe { GetWindowRect(anchor, &mut around) }.is_ok();
    if !anchored {
        let (work, _) = monitor_work_and_scale_for_hwnd(pill);
        around = RECT {
            left: work.0,
            top: work.1,
            right: work.2,
            bottom: work.3,
        };
    }
    let centre = POINT {
        x: (around.left + around.right) / 2,
        y: (around.top + around.bottom) / 2,
    };
    let (work, scale) = monitor_work_and_scale_at(centre);
    let w = (DIALOG_ALONE_SIZE.0 * scale).round() as i32;
    let h = (DIALOG_ALONE_SIZE.1 * scale).round() as i32;
    let (x, y) = clamp_rect_origin(centre.x - w / 2, centre.y - h / 2, w, h, work);
    storage.with_mut(|s| {
        s.cc_dialog_alone = true;
        s.model.dialog_fills_window = true;
        s.model.hover = None;
        s.model.pressed = None;
    });
    unsafe {
        // Twice: going to a screen with another DPI makes Windows resize the window.
        for _ in 0..2 {
            let _ = SetWindowPos(cc, Some(HWND_TOPMOST), x, y, w, h, SWP_NOACTIVATE);
        }
    }
    show_cc_window(cc);
}

/// Leaves the dialog-alone form; the dialog itself stays open if it was not answered.
fn end_dialog_alone(storage: &Rc<HudStorage>) {
    let cc = storage
        .with_mut(|s| {
            std::mem::take(&mut s.cc_dialog_alone).then(|| {
                s.model.dialog_fills_window = false;
                s.cc.hwnd
            })
        })
        .flatten();
    if let Some(cc) = cc {
        unsafe {
            let _ = ShowWindow(cc, SW_HIDE);
        }
    }
}

/// Once the dialog shown alone is answered, its window goes away.
fn end_dialog_alone_if_closed(storage: &Rc<HudStorage>) {
    let closed = unsafe {
        let s = &*storage.inner.get();
        s.cc_dialog_alone && matches!(s.model.dialog, DialogState::None)
    };
    if closed {
        end_dialog_alone(storage);
    }
}

/// Dismisses the dialog shown alone as "Cancel" would.
fn cancel_dialog_alone(storage: &Rc<HudStorage>) {
    if unsafe { (*storage.inner.get()).cc_dialog_alone } {
        storage.with_mut(|s| s.model.dialog = DialogState::None);
        end_dialog_alone(storage);
    }
}

/// "—" on the bar: minimizes it to the taskbar.
fn minimize_bar(storage: &Rc<HudStorage>) {
    // A dialog shown alone is set aside (as "Cancel") with the bar.
    cancel_dialog_alone(storage);
    let (pill, pip) = storage
        .with_mut(|s| {
            s.model.pip_hovered = false;
            (s.pill.hwnd, s.pip.hwnd)
        })
        .unwrap_or_default();
    unsafe {
        if !pip.is_invalid() && IsWindowVisible(pip).as_bool() {
            let _ = ShowWindow(pip, SW_HIDE);
        }
        sync_pip_thumb(storage);
        if !pill.is_invalid() && IsWindowVisible(pill).as_bool() {
            let _ = ShowWindow(pill, SW_SHOWMINNOACTIVE);
        }
    }
}

/// `true` when the main window or the bar is on screen.
fn main_shown(storage: &Rc<HudStorage>) -> bool {
    let (open, pill) = unsafe {
        let s = &*storage.inner.get();
        (s.model.switcher_open, s.pill.hwnd)
    };
    open || (!pill.is_invalid()
        && unsafe { IsWindowVisible(pill).as_bool() && !IsIconic(pill).as_bool() })
}

/// Hides the bar and the main window to the tray.
fn hide_main(storage: &Rc<HudStorage>) {
    cancel_dialog_alone(storage);
    hide_pill_window(storage);
    fold_main_window(storage, false);
}

/// Opens the main window for someone who just opened the app (its tray icon, or starting it
/// again), and has the app list the windows anew.
fn open_main_from_outside(storage: &Rc<HudStorage>) {
    open_main_window(storage, MainTab::List(SwitcherMode::Present));
    storage.with_mut(|s| s.pending_commands.push(UiCommand::OpenSwitcher));
}

fn hide_pill_window(storage: &Rc<HudStorage>) {
    let (pill_hwnd, pip_hwnd) = storage
        .with_mut(|s| {
            s.model.pip_hovered = false;
            (s.pill.hwnd, s.pip.hwnd)
        })
        .unwrap_or_default();
    if !pip_hwnd.is_invalid() && unsafe { IsWindowVisible(pip_hwnd).as_bool() } {
        unsafe {
            let _ = ShowWindow(pip_hwnd, SW_HIDE);
        }
    }
    sync_pip_thumb(storage);
    if !pill_hwnd.is_invalid() && unsafe { IsWindowVisible(pill_hwnd).as_bool() } {
        unsafe {
            let _ = ShowWindow(pill_hwnd, SW_HIDE);
        }
    }
}

fn apply_capture_affinity(hwnd: HWND, exclude: bool) {
    if let Err(err) = win_platform::set_exclude_from_capture(hwnd.0 as isize, exclude) {
        tracing::warn!(
            hwnd = hwnd.0 as usize,
            exclude,
            error = ?err,
            "failed to update HUD display affinity"
        );
    }
}

/// What the main window opens on.
#[derive(Clone, Copy, PartialEq, Eq)]
enum MainTab {
    List(SwitcherMode),
    /// Settings; a question that is open stays open.
    Settings,
}

/// The work area and scale of the screen the main window opens on: the one with the pointer,
/// but never the projected one, where viewers would read the names of the open windows.
fn main_window_screen(storage: &Rc<HudStorage>) -> ((i32, i32, i32, i32), f32) {
    let mut pt = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut pt);
    }
    let here = monitor_work_and_scale_at(pt);
    let primary = primary_monitor_work_and_scale();
    let projecting = unsafe { (*storage.inner.get()).model.hdmi_enabled };
    if projecting && here.0 != primary.0 {
        primary
    } else {
        here
    }
}

/// Opens the main window on `tab`, centred on the screen, or turns to it when it is open.
fn open_main_window(storage: &Rc<HudStorage>, tab: MainTab) {
    let was_open = unsafe {
        let s = &*storage.inner.get();
        if s.switcher.hwnd.is_invalid() {
            return;
        }
        s.model.switcher_open
    };
    let (sw_hwnd, pip_hwnd) = storage
        .with_mut(|s| {
            let m = &mut s.model;
            m.pip_hovered = false;
            if !was_open {
                m.switcher_search = TextInputState::default();
                m.switcher_scroll = 0.0;
                m.switcher_open = true;
            }
            m.hover = None;
            m.pressed = None;
            match tab {
                MainTab::List(mode) => {
                    m.dialog = DialogState::None;
                    if mode != SwitcherMode::Record {
                        m.record_confirm = None;
                    }
                    m.leave_settings();
                    m.switcher_mode = mode;
                    m.switcher_search.focused = true;
                    m.keyboard_focus = Some(Target::SwitcherSearchInput);
                }
                MainTab::Settings => {
                    m.record_confirm = None;
                    m.enter_settings();
                    m.keyboard_focus = None;
                }
            }
            (s.switcher.hwnd, s.pip.hwnd)
        })
        .unwrap_or_default();
    // A question shown alone was dismissed, or carries on in the main window.
    end_dialog_alone(storage);
    if !pip_hwnd.is_invalid() && unsafe { IsWindowVisible(pip_hwnd).as_bool() } {
        unsafe {
            let _ = ShowWindow(pip_hwnd, SW_HIDE);
        }
    }
    sync_pip_thumb(storage);
    if sw_hwnd.is_invalid() {
        return;
    }
    if was_open {
        sync_switcher_size(storage);
    } else {
        place_main_window(storage, sw_hwnd);
    }
    unsafe {
        let _ = SetForegroundWindow(sw_hwnd);
        let _ = SetFocus(Some(sw_hwnd));
        let _ = InvalidateRect(Some(sw_hwnd), None, false);
    }
}

/// Shows the main window centred on its screen, laid out for it, then puts the bar out of
/// sight.
fn place_main_window(storage: &Rc<HudStorage>, sw_hwnd: HWND) {
    let (work, scale) = main_window_screen(storage);
    let (work_w, work_h) = ((work.2 - work.0).max(1), (work.3 - work.1).max(1));
    let (w, h) = storage
        .with_mut(|s| {
            s.model.switcher_max_h = Some(work_h as f32 / scale);
            let (w, h, _) = compute_switcher_layout(&s.model, scale);
            (
                (w.round() as i32).min(work_w),
                (h.round() as i32).min(work_h),
            )
        })
        .unwrap_or((1, 1));
    let (x, y) = (work.0 + (work_w - w) / 2, work.1 + (work_h - h) / 2);
    unsafe {
        // Moved first: going to a screen with another DPI makes Windows resize the window.
        let _ = SetWindowPos(sw_hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
        storage.with_mut(|s| {
            s.switcher.scale = scale;
            s.clamp_settings_scroll();
        });
        let _ = SetWindowPos(sw_hwnd, Some(HWND_TOPMOST), x, y, w, h, SWP_SHOWWINDOW);
        let _ = InvalidateRect(Some(sw_hwnd), None, false);
        let _ = UpdateWindow(sw_hwnd);
    }
    storage.with_mut(|s| s.bar_hidden = true);
    // Shown (see-through) even when it was in the tray: it holds the taskbar button, and the
    // main window folds back into it.
    show_pill_window(storage);
}

/// Folds the main window away: into the bar, or with `show_bar` false to the tray (the caller
/// hides the bar).
fn fold_main_window(storage: &Rc<HudStorage>, show_bar: bool) {
    let folded = storage
        .with_mut(|s| {
            if !s.model.switcher_open {
                return None;
            }
            s.model.on_switcher_hidden();
            s.model.switcher_mode = SwitcherMode::Present;
            s.model.switcher_search.focused = false;
            s.model.switcher_search.clear_ime_composition();
            s.model.keyboard_focus = None;
            s.model.dialog = DialogState::None;
            s.model.hover = None;
            s.model.pressed = None;
            s.model.switcher_open = false;
            s.bar_hidden = false;
            Some((s.switcher.hwnd, s.pill.hwnd))
        })
        .flatten();
    let Some((sw_hwnd, pill_hwnd)) = folded else {
        return;
    };
    if show_bar {
        // The bar is back before the main window goes.
        show_pill_window(storage);
        unsafe {
            let _ = UpdateWindow(pill_hwnd);
        }
    } else {
        sync_pill_size(storage);
    }
    sync_opacity_preview(storage);
    unsafe {
        let _ = ShowWindow(sw_hwnd, SW_HIDE);
    }
    // The preview flyout and the Record tab thumbnail go with the main window.
    sync_switcher_preview(storage);
    sync_record_thumb(storage);
    sync_pip_flyout(storage);
}

/// Whether the main window stays open although `other` (or, when null, another app) was
/// activated: while a question in it waits for an answer, and for its own menus and dialogs.
fn stays_open_beside(storage: &Rc<HudStorage>, other: HWND) -> bool {
    let (sw, asking) = unsafe {
        let s = &*storage.inner.get();
        (s.switcher.hwnd, s.model.dialog != DialogState::None)
    };
    asking
        // Disabled by the system dialog it opened.
        || !unsafe { IsWindowEnabled(sw).as_bool() }
        || (!other.is_invalid()
            && unsafe { GetWindow(other, GW_OWNER) }.is_ok_and(|owner| owner == sw))
}

fn sync_pill_size(storage: &Rc<HudStorage>) {
    let (hwnd, opacity) = {
        let s = unsafe { &*storage.inner.get() };
        let hidden = s.bar_hidden && s.model.pill_opacity_drag.is_none();
        (s.pill.hwnd, (!hidden).then(|| s.model.pill_opacity()))
    };
    if hwnd.is_invalid() {
        return;
    }
    match opacity {
        Some(percent) => apply_window_opacity(hwnd, percent),
        None => apply_window_alpha(hwnd, 0),
    }
    if unsafe { IsIconic(hwnd).as_bool() } {
        return;
    }
    // The bar grows and shrinks with its state (recording, a minimized source's Restore
    // button): it is laid out again from where it was put, keeping its anchored edge and
    // staying inside its monitor's work area, so it never drifts away from its place.
    let mut cur_rc = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut cur_rc) }.is_err() {
        return;
    }
    let (cur_w, cur_h) = client_size_i32(hwnd);
    let (mut nx, mut ny, target_w, target_h) = pill_target_rect(storage, hwnd);
    // Mid-drag the bar follows the pointer (the drag records the place as it goes).
    if unsafe { (*storage.inner.get()).pill_drag }.is_some_and(|d| d.active) {
        let (work, _) = monitor_work_and_scale_for_hwnd(hwnd);
        (nx, ny) = clamp_rect_origin(cur_rc.left, cur_rc.top, target_w, target_h, work);
    }
    if cur_w != target_w || cur_h != target_h || nx != cur_rc.left || ny != cur_rc.top {
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                None,
                nx,
                ny,
                target_w,
                target_h,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }
}

/// While the bar-opacity slider is dragged, the bar shows itself with the value at its own
/// place (see [`sync_pill_size`]): above the main window, in case they overlap.
fn sync_opacity_preview(storage: &Rc<HudStorage>) {
    let started = storage
        .with_mut(|s| {
            let dragging = s.model.pill_opacity_drag.is_some();
            let was = std::mem::replace(&mut s.opacity_preview, dragging);
            (dragging && !was).then_some(s.pill.hwnd)
        })
        .flatten();
    if let Some(pill) = started {
        unsafe {
            let _ = SetWindowPos(
                pill,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
            let _ = InvalidateRect(Some(pill), None, false);
        }
    }
}

/// The window alpha for an opacity setting in percent (kept between 30 % and fully opaque).
fn opacity_alpha(percent: u8) -> u8 {
    (u32::from(percent.clamp(30, 100)) * 255 / 100) as u8
}

/// Makes `hwnd` see-through at `percent` opacity (a layered window), or opaque again at 100 %.
fn apply_window_opacity(hwnd: HWND, percent: u8) {
    apply_window_alpha(hwnd, opacity_alpha(percent));
}

/// Sets `hwnd`'s alpha; at 0 clicks go through it to whatever is under it.
fn apply_window_alpha(hwnd: HWND, alpha: u8) {
    unsafe {
        let mut ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        let layered = ex & WS_EX_LAYERED.0 != 0;
        if (ex & WS_EX_TRANSPARENT.0 != 0) != (alpha == 0) {
            ex ^= WS_EX_TRANSPARENT.0;
            SetWindowLongW(hwnd, GWL_EXSTYLE, ex as i32);
        }
        if alpha == 255 {
            if layered {
                SetWindowLongW(hwnd, GWL_EXSTYLE, (ex & !WS_EX_LAYERED.0) as i32);
            }
            return;
        }
        if layered {
            // Called on every pointer move: skip when the window already has this alpha.
            let mut cur = 0u8;
            let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS(0);
            if GetLayeredWindowAttributes(hwnd, None, Some(&mut cur), Some(&mut flags)).is_ok()
                && flags.contains(LWA_ALPHA)
                && cur == alpha
            {
                return;
            }
        } else {
            SetWindowLongW(hwnd, GWL_EXSTYLE, (ex | WS_EX_LAYERED.0) as i32);
        }
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha, LWA_ALPHA);
    }
}

fn sync_switcher_size(storage: &Rc<HudStorage>) {
    let (hwnd, raw_w, raw_h) = {
        let s = unsafe { &*storage.inner.get() };
        let (w, h, _) = compute_switcher_layout(&s.model, s.switcher.scale);
        (s.switcher.hwnd, w.round() as i32, h.round() as i32)
    };
    if hwnd.is_invalid() {
        return;
    }
    let (work, _) = monitor_work_and_scale_for_hwnd(hwnd);
    let work_w = (work.2 - work.0).max(1);
    let work_h = (work.3 - work.1).max(1);
    let target_w = raw_w.min(work_w);
    let target_h = raw_h.min(work_h);

    let mut cur_rc = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut cur_rc) }.is_err() {
        return;
    }
    let cur_w = cur_rc.right - cur_rc.left;
    let cur_h = cur_rc.bottom - cur_rc.top;
    let (nx, ny) = clamp_rect_origin(cur_rc.left, cur_rc.top, target_w, target_h, work);
    if cur_rc.left != nx || cur_rc.top != ny || cur_w != target_w || cur_h != target_h {
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                None,
                nx,
                ny,
                target_w,
                target_h,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }
}

fn sync_pip_flyout(storage: &Rc<HudStorage>) {
    let (pill_hwnd, pip_hwnd, switcher_open, pip_hovered, scale, tip) = {
        let s = unsafe { &*storage.inner.get() };
        let tip = s.model.pill_tooltip().zip(s.model.hover);
        // While the main window is open hints go to its buttons, and the picture of what is on
        // stage stays away (it would cover the list).
        let open =
            !s.switcher.hwnd.is_invalid() && unsafe { IsWindowVisible(s.switcher.hwnd).as_bool() };
        let (hwnd, scale) = if open {
            (s.switcher.hwnd, s.switcher.scale)
        } else {
            (s.pill.hwnd, s.pill.scale)
        };
        (
            hwnd,
            s.pip.hwnd,
            open,
            s.model.pip_hovered && !open,
            scale,
            tip,
        )
    };
    if pip_hwnd.is_invalid() {
        return;
    }
    let pill_visible = !pill_hwnd.is_invalid() && unsafe { IsWindowVisible(pill_hwnd).as_bool() };
    let tip = if pip_hovered { None } else { tip };
    if (!pip_hovered && tip.is_none()) || !pill_visible {
        if unsafe { IsWindowVisible(pip_hwnd).as_bool() } {
            unsafe {
                let _ = ShowWindow(pip_hwnd, SW_HIDE);
            }
        }
        sync_pip_thumb(storage);
        return;
    }

    let mut pill_rc = RECT::default();
    if unsafe { GetWindowRect(pill_hwnd, &mut pill_rc) }.is_err() {
        return;
    }
    let (work, _) = monitor_work_and_scale_for_hwnd(pill_hwnd);
    let gap = (6.0 * scale).round() as i32;
    let below_or_above = |h: i32| {
        if pill_rc.bottom + gap + h <= work.3 {
            pill_rc.bottom + gap
        } else if pill_rc.top - gap - h >= work.1 {
            pill_rc.top - gap - h
        } else {
            pill_rc.bottom + gap
        }
    };

    // A hover hint: small, centered under the button it names.
    let (w, h, x, y) = if let Some((text, target)) = tip {
        let btn = {
            let s = unsafe { &*storage.inner.get() };
            let rects = if switcher_open {
                compute_switcher_layout(&s.model, scale).2
            } else {
                compute_pill_layout(&s.model, scale).2
            };
            rects
                .iter()
                .find(|r| r.target == target && r.rect.height > 0.0)
                .map(|r| r.rect)
        };
        let Some(btn) = btn else {
            storage.with_mut(|s| {
                if s.model.hover == Some(target) {
                    s.model.hover = None;
                }
            });
            if unsafe { IsWindowVisible(pip_hwnd).as_bool() } {
                unsafe {
                    let _ = ShowWindow(pip_hwnd, SW_HIDE);
                }
            }
            sync_pip_thumb(storage);
            return;
        };
        let (tw, th) = tooltip_size(&text, scale);
        let (tw, th) = (tw as i32, th as i32);
        let btn_cx = (btn.x + btn.width / 2.0).round() as i32;
        let y = if switcher_open {
            // Under the button; over it near the window's bottom edge.
            let under = pill_rc.top + (btn.y + btn.height).round() as i32 + gap / 2;
            if under + th <= pill_rc.bottom.min(work.3) {
                under
            } else {
                pill_rc.top + btn.y.round() as i32 - gap / 2 - th
            }
        } else {
            below_or_above(th)
        };
        let (x, y) = clamp_rect_origin(pill_rc.left + btn_cx - tw / 2, y, tw, th, work);
        (tw, th, x, y)
    } else {
        let (wf, hf, _) = compute_pip_layout(scale);
        let (pw, ph) = (wf.round() as i32, hf.round() as i32);
        let (x, y) = clamp_rect_origin(pill_rc.left, below_or_above(ph), pw, ph, work);
        (pw, ph, x, y)
    };

    storage.with_mut(|s| {
        s.pip.scale = scale;
    });
    unsafe {
        let _ = SetWindowPos(
            pip_hwnd,
            Some(HWND_TOPMOST),
            x,
            y,
            w,
            h,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        let _ = InvalidateRect(Some(pip_hwnd), None, false);
    }
    // A hover hint uses the same window: the recorded window's image must not cover it.
    sync_pip_thumb(storage);
}

/// `r` (physical px) as a Win32 `RECT`, rounded to whole pixels.
fn win_rect(r: RectF) -> RECT {
    RECT {
        left: r.x.round() as i32,
        top: r.y.round() as i32,
        right: (r.x + r.width).round() as i32,
        bottom: (r.y + r.height).round() as i32,
    }
}

fn window_hwnd(id: WindowId) -> HWND {
    HWND(id.0 as usize as *mut c_void)
}

/// [`ThumbSlot::sync`], except that the same `want` that last came back `Unavailable` is not
/// retried: a source DWM refuses (or one with no size) would otherwise be registered and
/// unregistered again on every repaint of a surface that repaints each output frame.
fn sync_thumb(
    slot: &mut ThumbSlot,
    last_want: &mut Option<(HWND, RECT)>,
    last_state: Option<PreviewState>,
    dest: HWND,
    want: Option<(HWND, RECT)>,
) -> Option<PreviewState> {
    if want.is_some() && want == *last_want && last_state == Some(PreviewState::Unavailable) {
        return last_state;
    }
    *last_want = want;
    slot.sync(dest, want)
}

/// Whether `listed` (the title a switcher row's privacy decision was made from) is still the
/// window's `live` title; `None` (the window is gone) never is.
fn listed_title_is_current(live: Option<&str>, listed: &str) -> bool {
    live == Some(listed)
}

/// Shows the preview flyout beside the switcher for the hovered (else keyboard-focused)
/// safe row, or hides it. Never called from inside `storage.with_mut`.
fn sync_switcher_preview(storage: &Rc<HudStorage>) {
    let (sw_hwnd, pv_hwnd, scale, entry) = {
        let s = unsafe { &*storage.inner.get() };
        let entry = s.model.switcher_preview_entry().and_then(|e| {
            let idx = s
                .model
                .filtered_safe_windows()
                .iter()
                .position(|w| w.info.id == e.info.id)?;
            let row = compute_switcher_layout(&s.model, s.switcher.scale)
                .2
                .into_iter()
                .find(|r| r.target == Target::SwitcherSelectSafe(idx))?
                .rect;
            Some((e.info.id, e.info.title.clone(), row))
        });
        (s.switcher.hwnd, s.preview.hwnd, s.switcher.scale, entry)
    };
    if pv_hwnd.is_invalid() {
        return;
    }
    // The row's privacy decision is only as fresh as the title it was made from: a window
    // whose title changed since (it may now be sensitive) is not previewed (fail closed).
    let entry = entry.filter(|(id, title, _)| {
        listed_title_is_current(win_platform::get_window_title(*id).as_deref(), title)
    });
    let switcher_open = !sw_hwnd.is_invalid() && unsafe { IsWindowVisible(sw_hwnd).as_bool() };
    let placed = entry
        .filter(|_| switcher_open)
        .and_then(|(id, title, row)| {
            let mut sw_rc = RECT::default();
            unsafe { GetWindowRect(sw_hwnd, &mut sw_rc) }.ok()?;
            let mut origin = POINT { x: 0, y: 0 };
            if !unsafe { ClientToScreen(sw_hwnd, &mut origin) }.as_bool() {
                return None;
            }
            let row_mid = origin.y + (row.y + row.height / 2.0).round() as i32;
            let (work, _) = monitor_work_and_scale_for_hwnd(sw_hwnd);
            // `None` when not even the smallest flyout fits beside the switcher: it never
            // covers the rows being read.
            let p = fit_preview_flyout(
                (sw_rc.left, sw_rc.top, sw_rc.right, sw_rc.bottom),
                row_mid,
                work,
                scale,
            )?;
            Some((
                id,
                title,
                (p.image, p.caption),
                RECT {
                    left: p.x,
                    top: p.y,
                    right: p.x + p.w,
                    bottom: p.y + p.h,
                },
            ))
        });

    let Some((id, title, boxes, at)) = placed else {
        if unsafe { IsWindowVisible(pv_hwnd).as_bool() } {
            unsafe {
                let _ = ShowWindow(pv_hwnd, SW_HIDE);
            }
        }
        storage.with_mut(|s| {
            s.preview_thumb_want = None;
            s.preview_thumb.sync(pv_hwnd, None);
            s.preview_content = None;
        });
        return;
    };

    let mut cur = RECT::default();
    let shown = unsafe { IsWindowVisible(pv_hwnd).as_bool() }
        && unsafe { GetWindowRect(pv_hwnd, &mut cur) }.is_ok()
        && cur == at;
    if !shown {
        unsafe {
            let _ = SetWindowPos(
                pv_hwnd,
                Some(HWND_TOPMOST),
                at.left,
                at.top,
                at.right - at.left,
                at.bottom - at.top,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
    }
    let changed = storage
        .with_mut(|s| {
            s.preview.scale = scale;
            let boxes_changed = s.preview_boxes != boxes;
            s.preview_boxes = boxes;
            let last = s.preview_content.as_ref().map(|(_, st)| *st);
            let state = sync_thumb(
                &mut s.preview_thumb,
                &mut s.preview_thumb_want,
                last,
                pv_hwnd,
                Some((window_hwnd(id), win_rect(boxes.0))),
            )
            .unwrap_or(PreviewState::Unavailable);
            let content = Some((title, state));
            let changed = boxes_changed || s.preview_content != content;
            s.preview_content = content;
            changed
        })
        .unwrap_or(false);
    if changed || !shown {
        unsafe {
            let _ = InvalidateRect(Some(pv_hwnd), None, false);
        }
    }
}

/// Shows the recorded window live in the switcher's Record tab (or says why not), and
/// repaints the switcher only when that changed.
fn sync_record_thumb(storage: &Rc<HudStorage>) {
    let (sw_hwnd, visible, preview, rect) = {
        let s = unsafe { &*storage.inner.get() };
        let rect = compute_switcher_layout(&s.model, s.switcher.scale)
            .2
            .into_iter()
            .find(|r| r.target == Target::SwitcherRecordPreview)
            .map(|r| win_rect(r.rect));
        (
            s.switcher.hwnd,
            s.model.record_tab_preview_visible(),
            s.model.recording_preview(),
            rect,
        )
    };
    if sw_hwnd.is_invalid() {
        return;
    }
    let visible = visible && unsafe { IsWindowVisible(sw_hwnd).as_bool() };
    let (want, paused) = match (visible, preview, rect) {
        (true, Some(RecordingPreview::Live { hwnd, .. }), Some(r)) => {
            (Some((window_hwnd(hwnd), r)), false)
        }
        (true, Some(RecordingPreview::PrivacyPaused { .. }), _) => (None, true),
        _ => (None, false),
    };
    let changed = storage
        .with_mut(|s| {
            let state = sync_thumb(
                &mut s.switcher_thumb,
                &mut s.switcher_thumb_want,
                s.switcher_thumb_state,
                sw_hwnd,
                want,
            );
            let state = if paused {
                Some(PreviewState::PrivacyPaused)
            } else {
                state
            };
            let changed = s.switcher_thumb_state != state;
            s.switcher_thumb_state = state;
            changed
        })
        .unwrap_or(false);
    if changed {
        unsafe {
            let _ = InvalidateRect(Some(sw_hwnd), None, false);
        }
    }
}

/// Whether a new output frame must repaint the bar's PiP flyout: not while the recorded
/// window's live thumbnail covers the box (the frame is kept for when it stops).
fn pip_frame_needs_repaint(pip_thumb_state: Option<PreviewState>) -> bool {
    pip_thumb_state != Some(PreviewState::Live)
}

/// Shows the recorded window live in the bar's PiP flyout while it is hovered (or says why
/// not), and repaints the flyout only when that changed.
fn sync_pip_thumb(storage: &Rc<HudStorage>) {
    let (pip_hwnd, hovered, preview, scale) = {
        let s = unsafe { &*storage.inner.get() };
        (
            s.pip.hwnd,
            s.model.pip_hovered,
            s.model.recording_preview(),
            s.pip.scale,
        )
    };
    if pip_hwnd.is_invalid() {
        return;
    }
    let active = hovered && unsafe { IsWindowVisible(pip_hwnd).as_bool() };
    let (want, paused) = match (active, preview) {
        (true, Some(RecordingPreview::Live { hwnd, .. })) => (
            Some((window_hwnd(hwnd), win_rect(compute_pip_layout(scale).2))),
            false,
        ),
        (true, Some(RecordingPreview::PrivacyPaused { .. })) => (None, true),
        _ => (None, false),
    };
    let changed = storage
        .with_mut(|s| {
            let state = sync_thumb(
                &mut s.pip_thumb,
                &mut s.pip_thumb_want,
                s.pip_thumb_state,
                pip_hwnd,
                want,
            );
            let state = if paused {
                Some(PreviewState::PrivacyPaused)
            } else {
                state
            };
            let changed = s.pip_thumb_state != state;
            s.pip_thumb_state = state;
            changed
        })
        .unwrap_or(false);
    if changed {
        unsafe {
            let _ = InvalidateRect(Some(pip_hwnd), None, false);
        }
    }
}

/// `true` for a live window of this process: a destroyed window's handle can come back as
/// another app's window, which must not get ShareStage's icon.
fn is_own_window(hwnd: HWND) -> bool {
    if hwnd.is_invalid() || !unsafe { IsWindow(Some(hwnd)).as_bool() } {
        return false;
    }
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid == std::process::id()
}

fn reload_control_center_icons(storage: &Rc<HudStorage>) {
    let (hwnd, pill, scale, guests) = {
        let s = unsafe { &*storage.inner.get() };
        (s.cc.hwnd, s.pill.hwnd, s.cc.scale, s.icon_guests.clone())
    };
    if hwnd.is_invalid() {
        return;
    }
    let dpi = (scale * 96.0).round().max(96.0) as u32;
    let mut fresh = Vec::with_capacity(2);
    for (which, metric) in [(ICON_SMALL, SM_CXSMICON), (ICON_BIG, SM_CXICON)] {
        let sz = unsafe { GetSystemMetricsForDpi(metric, dpi) }.max(16) as u32;
        if let Some(icon) = create_sharestage_hicon(sz) {
            // Both forms carry the taskbar button, so both need the icon (and so do the
            // windows with a button of their own).
            for target in [hwnd, pill].into_iter().chain(guests.iter().copied()) {
                if !is_own_window(target) {
                    continue;
                }
                unsafe {
                    SendMessageW(
                        target,
                        WM_SETICON,
                        Some(WPARAM(which as usize)),
                        Some(LPARAM(icon.0 as isize)),
                    );
                }
            }
            fresh.push(icon);
        }
    }
    let old = storage
        .with_mut(|s| std::mem::replace(&mut s.app_icons, fresh))
        .unwrap_or_default();
    for icon in old {
        if !icon.is_invalid() {
            unsafe {
                let _ = DestroyIcon(icon);
            }
        }
    }
}

fn reapply_theme_to_all_windows(storage: &Rc<HudStorage>) {
    let new_theme = Theme::from_system();
    let (cc, pill, pip, switcher, preview) = {
        let mut out = (
            HWND::default(),
            HWND::default(),
            HWND::default(),
            HWND::default(),
            HWND::default(),
        );
        storage.with_mut(|s| {
            s.theme = new_theme;
            out = (
                s.cc.hwnd,
                s.pill.hwnd,
                s.pip.hwnd,
                s.switcher.hwnd,
                s.preview.hwnd,
            );
        });
        out
    };
    let cc_mica = (!cc.is_invalid()).then(|| style_mica_alt_window(cc, new_theme.is_dark));
    let pill_ac = (!pill.is_invalid()).then(|| style_acrylic_popup(pill, new_theme.is_dark));
    let pip_ac = (!pip.is_invalid()).then(|| style_acrylic_popup(pip, new_theme.is_dark));
    let sw_ac = (!switcher.is_invalid()).then(|| style_acrylic_popup(switcher, new_theme.is_dark));
    let pv_ac = (!preview.is_invalid()).then(|| style_acrylic_popup(preview, new_theme.is_dark));

    storage.with_mut(|s| {
        if let Some(v) = cc_mica {
            s.cc.has_backdrop = v;
        }
        if let Some(v) = pill_ac {
            s.pill.has_backdrop = v;
        }
        if let Some(v) = pip_ac {
            s.pip.has_backdrop = v;
        }
        if let Some(v) = sw_ac {
            s.switcher.has_backdrop = v;
        }
        if let Some(v) = pv_ac {
            s.preview.has_backdrop = v;
        }
    });
    reload_control_center_icons(storage);

    for hwnd in [cc, pill, pip, switcher, preview] {
        if !hwnd.is_invalid() && unsafe { IsWindow(Some(hwnd)).as_bool() } {
            unsafe {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
        }
    }
}

/// Shows the pick list of `target` (a control on the Settings tab) under it, with a check on
/// the current setting.
fn show_choice_menu(storage: &Rc<HudStorage>, target: Target) {
    let prev_menu = storage.with_mut(|s| s.active_menu.take()).flatten();
    drop(prev_menu);
    let Some((cc_hwnd, sw_hwnd, anchor, theme, exclude, choices, current, queue_rc)) = storage
        .with_mut(|s| {
            let rect = s
                .layout_rects_for_hwnd(SurfaceKind::QuickSwitcher)
                .into_iter()
                .find(|r| r.target == target)?
                .rect;
            Some((
                s.cc.hwnd,
                s.switcher.hwnd,
                rect,
                s.theme,
                s.model.config.privacy.hide_hud_from_capture,
                s.model.choices_for(target),
                s.model.current_choice(target),
                Rc::clone(&s.queued_menu_actions),
            ))
        })
        .flatten()
    else {
        return;
    };
    if cc_hwnd.is_invalid() || choices.is_empty() {
        return;
    }
    let mut pt = POINT {
        x: anchor.x.round() as i32,
        y: (anchor.y + anchor.height).round() as i32 + 2,
    };
    unsafe {
        let _ = ClientToScreen(sw_hwnd, &mut pt);
    }
    let (_, scale) = monitor_work_and_scale_at(pt);

    const GLYPH_CHECK: char = '\u{E73E}';
    let items: Vec<MenuItem> = choices
        .into_iter()
        .take(u8::MAX as usize)
        .enumerate()
        .map(|(i, (value, label))| MenuItem {
            id: MenuAction::Choose(target, i as u8),
            icon: if value == current { GLYPH_CHECK } else { ' ' },
            label,
            enabled: true,
        })
        .collect();

    let target_hwnd = cc_hwnd.0 as isize;
    let on_select: Box<dyn FnOnce(MenuAction)> = Box::new(move |action| {
        queue_rc.borrow_mut().push_back(action);
        unsafe {
            let _ = PostMessageW(
                Some(HWND(target_hwnd as *mut c_void)),
                WM_APP_MENU_ACTION,
                WPARAM(0),
                LPARAM(0),
            );
        }
    });
    if let Ok(menu) = AcrylicMenu::show_at_with_capture(
        sw_hwnd, pt.x, pt.y, items, theme, scale, exclude, on_select,
    ) {
        storage.with_mut(|s| s.active_menu = Some(menu));
    }
}

fn apply_post_actions(storage: &Rc<HudStorage>, post: PostActions) {
    end_dialog_alone_if_closed(storage);
    if let Some(hwnd) = post.track_leave {
        let mut tme = TRACKMOUSEEVENT {
            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: hwnd,
            dwHoverTime: 0,
        };
        unsafe {
            let _ = TrackMouseEvent(&mut tme);
        }
    }
    if let Some(hwnd) = post.set_capture {
        unsafe {
            SetCapture(hwnd);
        }
    }
    if post.release_capture {
        unsafe {
            let _ = ReleaseCapture();
        }
    }

    // "✕" goes straight to the tray, without the bar showing in between.
    if post.close_control_center {
        hide_main(storage);
    } else if post.close_switcher {
        fold_main_window(storage, true);
    }
    if post.minimize_control_center {
        minimize_bar(storage);
    }
    if post.open_control_center {
        open_main_window(storage, MainTab::Settings);
    }
    if post.open_record_switcher {
        open_main_window(storage, MainTab::List(SwitcherMode::Record));
    } else if post.open_switcher {
        open_main_window(storage, MainTab::List(SwitcherMode::Present));
    }
    if post.show_dialog {
        show_dialog_alone(storage, HWND::default());
    }
    if let Some(target) = post.open_choice_menu {
        show_choice_menu(storage, target);
    }
    if post.sync_pill_size {
        sync_pill_size(storage);
        sync_opacity_preview(storage);
    }
    if post.sync_pip_flyout {
        sync_pip_flyout(storage);
    }
    if post.sync_switcher_size {
        sync_switcher_size(storage);
    }
    if post.reload_icons {
        reload_control_center_icons(storage);
    }
    if post.reapply_theme_dwm {
        reapply_theme_to_all_windows(storage);
    }

    let (cc, pill, pip, switcher) = {
        let s = unsafe { &*storage.inner.get() };
        (s.cc.hwnd, s.pill.hwnd, s.pip.hwnd, s.switcher.hwnd)
    };
    for (flag, hwnd) in [
        (post.invalidate_cc, cc),
        (post.invalidate_pill, pill),
        (post.invalidate_pip, pip),
        (post.invalidate_switcher, switcher),
    ] {
        if flag && !hwnd.is_invalid() && unsafe { IsWindow(Some(hwnd)).as_bool() } {
            unsafe {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
        }
    }
}

/// Where the bar starts when the user never placed it: the bottom-right corner of the work
/// area, `margin` px in from the right and bottom edges (never past the left/top edges).
fn default_pill_origin(w: i32, h: i32, work: (i32, i32, i32, i32), margin: i32) -> (i32, i32) {
    clamp_rect_origin(work.2 - w - margin, work.3 - h - margin, w, h, work)
}

/// Where the `new_w × h` bar goes, given the place it was put at: top-left `stored` while it
/// was `stored_w` wide. A bar placed in the right half of `work` keeps its right edge (so a
/// bar in the bottom-right corner stays flush there as it grows for a recording and shrinks
/// back after); otherwise it keeps its left edge. Always kept inside `work`.
fn anchored_pill_origin(
    stored: (i32, i32),
    stored_w: i32,
    new_w: i32,
    h: i32,
    work: (i32, i32, i32, i32),
) -> (i32, i32) {
    let (sx, sy) = stored;
    let in_right_half = 2 * sx + stored_w > work.0 + work.2;
    let x = if in_right_half {
        sx + stored_w - new_w
    } else {
        sx
    };
    clamp_rect_origin(x, sy, new_w, h, work)
}

/// Clamps a top-left `(x, y)` origin for a `w × h` rectangle smoothly inside `work = (left, top, right, bottom)`
/// without flipping across anchor edges.
fn clamp_rect_origin(x: i32, y: i32, w: i32, h: i32, work: (i32, i32, i32, i32)) -> (i32, i32) {
    let (left, top, right, bottom) = work;
    let max_x = (right - w.max(0)).max(left);
    let max_y = (bottom - h.max(0)).max(top);
    (x.clamp(left, max_x), y.clamp(top, max_y))
}

/// Formats a recorded hotkey chord including `Alt` (`VK_MENU`) for Control Center's recorder.
pub(crate) fn format_recorded_chord_with_alt(
    vk: u16,
    ctrl: bool,
    alt: bool,
    shift: bool,
) -> Option<String> {
    // Ignore bare modifier keys.
    if matches!(vk, 0x10..=0x12 | 0x5B..=0x5C | 0xA0..=0xA5) {
        return None;
    }
    let key_name = match vk {
        0x20 => "Space".to_string(), // VK_SPACE
        0x41..=0x5A => ((vk as u8) as char).to_string(),
        0x30..=0x39 => ((vk as u8) as char).to_string(),
        0x70..=0x7B => format!("F{}", vk - 0x70 + 1),
        _ => return None,
    };
    let is_fn_key = (0x70..=0x7B).contains(&vk);
    if !ctrl && !alt && !shift && !is_fn_key {
        return None;
    }
    let mut parts = Vec::with_capacity(4);
    if ctrl {
        parts.push("Ctrl".to_string());
    }
    if alt {
        parts.push("Alt".to_string());
    }
    if shift {
        parts.push("Shift".to_string());
    }
    parts.push(key_name);
    Some(parts.join("+"))
}

struct ImcGuard(HWND, HIMC);

impl Drop for ImcGuard {
    fn drop(&mut self) {
        if !self.1.is_invalid() {
            unsafe {
                let _ = ImmReleaseContext(self.0, self.1);
            }
        }
    }
}

fn read_ime_composition_string(himc: HIMC, flag: IME_COMPOSITION_STRING) -> Option<String> {
    let byte_len = unsafe { ImmGetCompositionStringW(himc, flag, None, 0) };
    if byte_len < 0 {
        return None;
    }
    if byte_len == 0 {
        return Some(String::new());
    }
    let u16_len = (byte_len as usize) / 2;
    let mut buf = vec![0u16; u16_len];
    let copied = unsafe {
        ImmGetCompositionStringW(
            himc,
            flag,
            Some(buf.as_mut_ptr().cast()),
            (u16_len * 2) as u32,
        )
    };
    if copied <= 0 {
        return Some(String::new());
    }
    let actual_units = ((copied as usize) / 2).min(buf.len());
    Some(String::from_utf16_lossy(&buf[..actual_units]))
}

fn read_clipboard_unicode(hwnd: HWND) -> Option<String> {
    const CF_UNICODETEXT_ID: u32 = 13;

    unsafe {
        if OpenClipboard(Some(hwnd)).is_err() {
            return None;
        }
        struct ClipGuard;
        impl Drop for ClipGuard {
            fn drop(&mut self) {
                unsafe {
                    let _ = CloseClipboard();
                }
            }
        }
        let _clip = ClipGuard;

        let handle = GetClipboardData(CF_UNICODETEXT_ID).ok()?;
        let hglobal = HGLOBAL(handle.0);
        let ptr = GlobalLock(hglobal) as *const u16;
        if ptr.is_null() {
            return None;
        }
        struct LockGuard(HGLOBAL);
        impl Drop for LockGuard {
            fn drop(&mut self) {
                unsafe {
                    let _ = GlobalUnlock(self.0);
                }
            }
        }
        let _lock = LockGuard(hglobal);

        let mut len = 0usize;
        while len < 32_768 && *ptr.add(len) != 0 {
            len += 1;
        }
        let slice = std::slice::from_raw_parts(ptr, len);
        Some(String::from_utf16_lossy(slice))
    }
}

fn decode_wm_char(slot: &mut WindowSlot, code_unit: u16) -> Option<char> {
    if (0xD800..=0xDBFF).contains(&code_unit) {
        slot.high_surrogate = Some(code_unit);
        return None;
    }
    if (0xDC00..=0xDFFF).contains(&code_unit) {
        if let Some(hi) = slot.high_surrogate.take() {
            return char::decode_utf16([hi, code_unit]).next()?.ok();
        }
        return None;
    }
    slot.high_surrogate = None;
    char::from_u32(code_unit as u32)
}

unsafe extern "system" fn hud_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_NCDESTROY {
        let ptr = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) as *mut WindowTag;
        if !ptr.is_null() {
            drop(Box::from_raw(ptr));
        }
        return DefWindowProcW(hwnd, msg, wp, lp);
    }

    let Some((storage, kind)) = clone_tag(hwnd) else {
        return DefWindowProcW(hwnd, msg, wp, lp);
    };

    // The app was started again: it opens as on a first start.
    if kind == SurfaceKind::FloatingPill && msg != 0 && msg == win_platform::wake_message() {
        open_main_from_outside(&storage);
        return LRESULT(0);
    }

    match msg {
        WM_NCCALCSIZE if kind == SurfaceKind::ControlCenter && wp.0 != 0 => LRESULT(0),
        WM_NCHITTEST
            if matches!(
                kind,
                SurfaceKind::ControlCenter | SurfaceKind::QuickSwitcher
            ) =>
        {
            let (sx, sy) = lparam_xy(lp);
            let mut pt = POINT { x: sx, y: sy };
            let _ = ScreenToClient(hwnd, &mut pt);
            let (x, y) = (pt.x as f32, pt.y as f32);
            let drags = storage
                .with_mut(|s| {
                    // A question on its own drags anywhere but its buttons; the main window
                    // by the empty space of its title row.
                    let may_drag = kind == SurfaceKind::ControlCenter
                        || (s.model.dialog == DialogState::None
                            && s.model.record_confirm.is_none()
                            && y < (TITLEBAR_HEIGHT * s.switcher.scale).round());
                    may_drag && hit_test(&s.layout_rects_for_hwnd(kind), x, y).is_none()
                })
                .unwrap_or(false);
            LRESULT(if drags { HTCAPTION } else { HTCLIENT } as isize)
        }
        WM_MOUSEACTIVATE
            if matches!(
                kind,
                SurfaceKind::FloatingPill | SurfaceKind::PipFlyout | SurfaceKind::PreviewFlyout
            ) =>
        {
            LRESULT(MA_NOACTIVATE as isize)
        }
        WM_ERASEBKGND => LRESULT(1),
        crate::tray::WM_APP_TRAY if kind == SurfaceKind::ControlCenter => {
            // Explorer delivers tray callbacks as sent (non-queued) messages that never
            // surface from `GetMessageW`. Re-queue them so the runtime pump can route them
            // with full runtime state (tray menu items, quit handling). The copy uses a distinct
            // message id that this arm never re-posts, so a nested modal loop cannot bounce it.
            let _ = PostMessageW(Some(hwnd), crate::tray::WM_APP_TRAY_REQUEUED, wp, lp);
            LRESULT(0)
        }
        WM_WINDOWPOSCHANGING => {
            // Apply a deferred WDA_NONE right before a hidden HUD window is shown.
            let pos = &*(lp.0 as *const WINDOWPOS);
            if pos.flags.contains(SWP_SHOWWINDOW) && !IsWindowVisible(hwnd).as_bool() {
                let exclude = (*storage.inner.get()).capture_excluded;
                apply_capture_affinity(hwnd, exclude);
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_PAINT => {
            // The thumbnail states this surface paints are brought up to date first (outside
            // `with_mut`), so the paint below already shows them: a change invalidates the
            // window, which BeginPaint validates again, so it never loops.
            match kind {
                SurfaceKind::QuickSwitcher => sync_record_thumb(&storage),
                SurfaceKind::PipFlyout => sync_pip_thumb(&storage),
                _ => {}
            }
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            storage.with_mut(|s| s.paint_surface(kind, hdc));
            let _ = EndPaint(hwnd, &ps);
            if kind == SurfaceKind::QuickSwitcher {
                sync_switcher_preview(&storage);
            }
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let dpi = (wp.0 & 0xFFFF) as u32;
            let new_scale = (dpi as f32 / 96.0).max(1.0);
            let suggested = *(lp.0 as *const RECT);
            match kind {
                SurfaceKind::ControlCenter => {
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        suggested.left,
                        suggested.top,
                        suggested.right - suggested.left,
                        suggested.bottom - suggested.top,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                    storage.with_mut(|s| {
                        s.cc.scale = new_scale;
                        s.cc.dib = None;
                    });
                    reload_control_center_icons(&storage);
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
                SurfaceKind::FloatingPill => {
                    let (w, h) = storage
                        .with_mut(|s| {
                            s.pill.scale = new_scale;
                            s.pill.dib = None;
                            s.pip.scale = new_scale;
                            s.pip.dib = None;
                            let (wf, hf, _) = compute_pill_layout(&s.model, new_scale);
                            let (w, h) = (wf.round() as i32, hf.round() as i32);
                            s.set_pill_place(suggested.left, suggested.top, w, new_scale);
                            (w, h)
                        })
                        .unwrap_or((320, 44));
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        suggested.left,
                        suggested.top,
                        w,
                        h,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
                SurfaceKind::QuickSwitcher => {
                    let (w, h) = storage
                        .with_mut(|s| {
                            s.switcher.scale = new_scale;
                            s.switcher.dib = None;
                            let (wf, hf, _) = compute_switcher_layout(&s.model, new_scale);
                            (wf.round() as i32, hf.round() as i32)
                        })
                        .unwrap_or((760, 240));
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        suggested.left,
                        suggested.top,
                        w,
                        h,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
                SurfaceKind::PipFlyout => {
                    storage.with_mut(|s| {
                        s.pip.scale = new_scale;
                        s.pip.dib = None;
                    });
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
                // Sized and placed from the switcher's scale by `sync_switcher_preview`.
                SurfaceKind::PreviewFlyout => {
                    storage.with_mut(|s| s.preview.dib = None);
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            LRESULT(0)
        }
        WM_SETTINGCHANGE => {
            if wp.0 == 0 && lp.0 > 0xFFFF {
                let what = PCWSTR(lp.0 as *const u16);
                if !what.is_null() && what.to_string().is_ok_and(|s| s == "ImmersiveColorSet") {
                    reapply_theme_to_all_windows(&storage);
                }
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_DWMCOLORIZATIONCOLORCHANGED => {
            reapply_theme_to_all_windows(&storage);
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_APP_MENU_ACTION if kind == SurfaceKind::ControlCenter => {
            let mut post = PostActions::default();
            storage.with_mut(|s| s.drain_queued_menu_actions(&mut post));
            apply_post_actions(&storage, post);
            LRESULT(0)
        }
        // Hiding the Control Center or the switcher frees its paint surface (several MB at
        // their size); every WM_PAINT redraws fully, so the next show allocates a fresh one.
        WM_SHOWWINDOW
            if wp.0 == 0
                && matches!(
                    kind,
                    SurfaceKind::ControlCenter
                        | SurfaceKind::QuickSwitcher
                        | SurfaceKind::PreviewFlyout
                ) =>
        {
            storage.with_mut(|s| {
                s.slot_mut(kind).dib = None;
                if kind == SurfaceKind::QuickSwitcher {
                    s.model.output_notice = None;
                }
            });
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_ACTIVATE => {
            let state = (wp.0 & 0xFFFF) as u32;
            let mut post = PostActions::default();
            if kind == SurfaceKind::QuickSwitcher {
                if state != WA_INACTIVE {
                    // Settings show things other programs may have changed meanwhile.
                    storage.with_mut(|s| {
                        if s.model.settings_open {
                            s.dispatch_ui_event(kind, UiEvent::WindowActivated, &mut post);
                        }
                    });
                } else if !stays_open_beside(&storage, HWND(lp.0 as *mut c_void)) {
                    post.close_switcher = true;
                }
            }
            apply_post_actions(&storage, post);
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        // Another app was clicked while one of the main window's own menus had the focus.
        WM_ACTIVATEAPP if kind == SurfaceKind::QuickSwitcher && wp.0 == 0 => {
            if !stays_open_beside(&storage, HWND::default()) {
                fold_main_window(&storage, true);
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_SYSCOMMAND
            if kind == SurfaceKind::ControlCenter && (wp.0 & 0xFFF0) == SC_MINIMIZE as usize =>
        {
            // A question waiting for an answer is not minimized out of sight (taskbar click,
            // Win+Down): it stays until answered.
            LRESULT(0)
        }
        WM_CLOSE
            if kind == SurfaceKind::ControlCenter
                && storage.with_mut(|s| s.cc_dialog_alone).unwrap_or(false) =>
        {
            // Closing the dialog's window answers "Cancel".
            cancel_dialog_alone(&storage);
            LRESULT(0)
        }
        WM_CLOSE if kind == SurfaceKind::QuickSwitcher => {
            storage.with_mut(|s| s.pending_commands.push(UiCommand::CloseSwitcher));
            let post = PostActions {
                close_switcher: true,
                ..PostActions::default()
            };
            apply_post_actions(&storage, post);
            LRESULT(0)
        }
        // The bar too: closed from the taskbar or a dock it goes to the tray, like its X button.
        // Destroying it would leave the app running with nothing to show.
        WM_CLOSE if matches!(kind, SurfaceKind::ControlCenter | SurfaceKind::FloatingPill) => {
            let mut post = PostActions::default();
            storage.with_mut(|s| {
                s.dispatch_ui_event(kind, UiEvent::WindowCloseRequested, &mut post);
            });
            apply_post_actions(&storage, post);
            LRESULT(0)
        }
        WM_CLOSE => LRESULT(0),
        // The preview flyout is layered and mouse-transparent, so it should never get input;
        // if it does, it must not touch the switcher's hover or focus.
        WM_MOUSEMOVE
        | WM_MOUSELEAVE
        | WM_LBUTTONDOWN
        | WM_LBUTTONUP
        | WM_CAPTURECHANGED
        | WM_SYSKEYDOWN
        | WM_SYSCHAR
        | WM_KEYDOWN
        | WM_CHAR
        | WM_IME_STARTCOMPOSITION
        | WM_IME_COMPOSITION
        | WM_IME_ENDCOMPOSITION
            if kind == SurfaceKind::PreviewFlyout =>
        {
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_MOUSEMOVE => {
            if kind == SurfaceKind::PipFlyout {
                return LRESULT(0);
            }
            let (x, y) = lparam_xy(lp);
            let mut move_pill_to: Option<(i32, i32)> = None;
            let mut post = PostActions::default();

            if kind == SurfaceKind::FloatingPill {
                let mut pt = POINT::default();
                let _ = GetCursorPos(&mut pt);
                storage.with_mut(|s| {
                    if let Some(mut drag) = s.pill_drag {
                        let dx = pt.x - drag.start_cursor_x;
                        let dy = pt.y - drag.start_cursor_y;
                        if !drag.active
                            && (dx.abs() >= PILL_DRAG_THRESHOLD_PX
                                || dy.abs() >= PILL_DRAG_THRESHOLD_PX)
                        {
                            drag.active = true;
                            s.pill_drag = Some(drag);
                            s.model.pressed = None;
                            // Dragging: no preview and no hover hint follow the bar.
                            if s.model.pip_hovered || s.model.hover.is_some() {
                                s.model.pip_hovered = false;
                                s.model.hover = None;
                                post.sync_pip_flyout = true;
                            }
                            post.set_capture = Some(hwnd);
                        }
                        if drag.active {
                            let (work, scale) = monitor_work_and_scale_at(pt);
                            let (cw, ch) = client_size_i32(hwnd);
                            let (nx, ny) = clamp_rect_origin(
                                drag.start_win_x + dx,
                                drag.start_win_y + dy,
                                cw,
                                ch,
                                work,
                            );
                            s.set_pill_place(nx, ny, cw, scale);
                            s.model.config.general.pill_position = s.pill_logical_pos;
                            move_pill_to = Some((nx, ny));
                            return;
                        }
                    }

                    if !s.pill.tracking {
                        s.pill.tracking = true;
                        post.track_leave = Some(hwnd);
                    }
                    s.dispatch_ui_event(
                        SurfaceKind::FloatingPill,
                        UiEvent::MouseMove(x as f32, y as f32),
                        &mut post,
                    );
                });
            } else {
                storage.with_mut(|s| {
                    let slot = s.slot_mut(kind);
                    if !slot.tracking {
                        slot.tracking = true;
                        post.track_leave = Some(hwnd);
                    }
                    s.dispatch_ui_event(kind, UiEvent::MouseMove(x as f32, y as f32), &mut post);
                });
            }

            if let Some((nx, ny)) = move_pill_to {
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    nx,
                    ny,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            apply_post_actions(&storage, post);
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            let mut post = PostActions::default();
            storage.with_mut(|s| {
                s.slot_mut(kind).tracking = false;
                s.dispatch_ui_event(kind, UiEvent::MouseLeave, &mut post);
            });
            apply_post_actions(&storage, post);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            if kind == SurfaceKind::PipFlyout {
                return LRESULT(0);
            }
            let (x, y) = lparam_xy(lp);
            let mut post = PostActions::default();
            let mut pt = POINT::default();
            let mut win_rc = RECT::default();
            if kind == SurfaceKind::FloatingPill {
                let _ = GetCursorPos(&mut pt);
                let _ = GetWindowRect(hwnd, &mut win_rc);
            }

            storage.with_mut(|s| {
                if kind == SurfaceKind::FloatingPill {
                    let rects = s.layout_rects_for_hwnd(SurfaceKind::FloatingPill);
                    let hit = hit_test(&rects, x as f32, y as f32);
                    // Empty space (the grip) drags at once; any button drags once the
                    // pointer moves past the threshold, otherwise it is a click.
                    {
                        let immediate = hit.is_none();
                        s.pill_drag = Some(PillDrag {
                            start_cursor_x: pt.x,
                            start_cursor_y: pt.y,
                            start_win_x: win_rc.left,
                            start_win_y: win_rc.top,
                            active: immediate,
                        });
                        if immediate {
                            post.set_capture = Some(hwnd);
                            return;
                        }
                    }
                }
                s.dispatch_ui_event(kind, UiEvent::MouseDown(x as f32, y as f32), &mut post);
                if s.model.pressed.is_some() {
                    post.set_capture = Some(hwnd);
                }
            });
            apply_post_actions(&storage, post);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if kind == SurfaceKind::PipFlyout {
                return LRESULT(0);
            }
            let (x, y) = lparam_xy(lp);
            let mut post = PostActions {
                release_capture: true,
                ..Default::default()
            };
            storage.with_mut(|s| {
                if kind == SurfaceKind::FloatingPill {
                    if let Some(drag) = s.pill_drag.take() {
                        if drag.active {
                            s.model.pressed = None;
                            post.invalidate_pill = true;
                            return;
                        }
                    }
                }
                s.dispatch_ui_event(kind, UiEvent::MouseUp(x as f32, y as f32), &mut post);
            });
            apply_post_actions(&storage, post);
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            let mut post = PostActions::default();
            storage.with_mut(|s| {
                if kind == SurfaceKind::FloatingPill {
                    s.pill_drag = None;
                }
                s.dispatch_ui_event(kind, UiEvent::CaptureChanged, &mut post);
            });
            apply_post_actions(&storage, post);
            LRESULT(0)
        }
        WM_MOUSEWHEEL if kind == SurfaceKind::QuickSwitcher => {
            let raw_delta = ((wp.0 >> 16) as u16 as i16) as f32;
            // The wheel reports the pointer in screen coordinates.
            let (sx, sy) = lparam_xy(lp);
            let mut pt = POINT { x: sx, y: sy };
            let _ = ScreenToClient(hwnd, &mut pt);
            let mut post = PostActions::default();
            storage.with_mut(|s| {
                let notches = raw_delta / 120.0;
                let ev = if s.model.settings_open {
                    let (w, h) = client_size_f32(hwnd);
                    let scale = s.switcher.scale;
                    UiEvent::Scroll {
                        delta: notches * 48.0 * scale,
                        max_scroll_y: compute_control_center_max_scroll(&s.model, w, h, scale),
                    }
                } else {
                    UiEvent::SwitcherScroll(-notches * 2.0 * SWITCHER_ROW_H)
                };
                s.dispatch_ui_event(kind, ev, &mut post);
                // Something else is under the pointer now.
                s.dispatch_ui_event(
                    kind,
                    UiEvent::MouseMove(pt.x as f32, pt.y as f32),
                    &mut post,
                );
            });
            apply_post_actions(&storage, post);
            LRESULT(0)
        }
        WM_SYSKEYDOWN => {
            let vk = wp.0 as u16;
            let is_repeat = ((lp.0 >> 30) & 1) != 0;
            let recording = storage
                .with_mut(|s| s.model.recorder.action_id.is_some())
                .unwrap_or(false);
            if !recording {
                return DefWindowProcW(hwnd, msg, wp, lp);
            }
            if is_repeat {
                return LRESULT(0);
            }
            let mut post = PostActions::default();
            let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
            let alt = GetKeyState(VK_MENU.0 as i32) < 0 || ((lp.0 >> 29) & 1) != 0;
            let shift = GetKeyState(VK_SHIFT.0 as i32) < 0;

            storage.with_mut(|s| {
                s.suppress_syschar = true;
                if vk == VK_ESCAPE.0 {
                    s.model.recorder.action_id = None;
                    post.invalidate_switcher = true;
                    return;
                }
                if let Some(chord) = format_recorded_chord_with_alt(vk, ctrl, alt, shift) {
                    if let Some(action) = s.model.recorder.action_id.take() {
                        s.model.busy_keys.insert("rebind_hotkey".to_string());
                        s.pending_commands
                            .push(UiCommand::RebindHotkey { action, chord });
                    }
                    post.invalidate_switcher = true;
                }
            });
            apply_post_actions(&storage, post);
            LRESULT(0)
        }
        WM_SYSCHAR => {
            let suppress = storage
                .with_mut(|s| {
                    let was = s.suppress_syschar;
                    s.suppress_syschar = false;
                    was || s.model.recorder.action_id.is_some()
                })
                .unwrap_or(false);
            if suppress {
                LRESULT(0)
            } else {
                DefWindowProcW(hwnd, msg, wp, lp)
            }
        }
        WM_KEYDOWN => {
            if kind == SurfaceKind::PipFlyout {
                return LRESULT(0);
            }
            let vk = wp.0 as u16;
            let is_repeat = ((lp.0 >> 30) & 1) != 0;
            let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
            let alt = GetKeyState(VK_MENU.0 as i32) < 0;
            let shift = GetKeyState(VK_SHIFT.0 as i32) < 0;

            // Rule #9: Alt/Ctrl/Shift hotkey recording when recorder is active.
            let handled_recorder = storage
                .with_mut(|s| {
                    if s.model.recorder.action_id.is_none() {
                        return false;
                    }
                    if is_repeat {
                        return true;
                    }
                    if vk == VK_ESCAPE.0 {
                        s.model.recorder.action_id = None;
                        return true;
                    }
                    if let Some(chord) = format_recorded_chord_with_alt(vk, ctrl, alt, shift) {
                        if let Some(action) = s.model.recorder.action_id.take() {
                            s.model.busy_keys.insert("rebind_hotkey".to_string());
                            s.pending_commands
                                .push(UiCommand::RebindHotkey { action, chord });
                        }
                    }
                    true
                })
                .unwrap_or(false);
            if handled_recorder {
                let _ = InvalidateRect(Some(hwnd), None, false);
                return LRESULT(0);
            }

            // Ctrl+V Unicode clipboard paste.
            if ctrl && !alt && !shift && vk == b'V' as u16 && !is_repeat {
                if let Some(text) = read_clipboard_unicode(hwnd) {
                    let mut post = PostActions::default();
                    storage.with_mut(|s| {
                        s.dispatch_ui_event(kind, UiEvent::Paste(text), &mut post);
                    });
                    apply_post_actions(&storage, post);
                    return LRESULT(0);
                }
            }

            let mut post = PostActions::default();
            storage.with_mut(|s| {
                s.dispatch_ui_event(
                    kind,
                    UiEvent::KeyDown {
                        vk,
                        shift,
                        ctrl,
                        is_repeat,
                    },
                    &mut post,
                );
            });
            apply_post_actions(&storage, post);
            LRESULT(0)
        }
        WM_CHAR => {
            if kind == SurfaceKind::PipFlyout {
                return LRESULT(0);
            }
            let code_unit = (wp.0 & 0xFFFF) as u16;
            let mut post = PostActions::default();
            storage.with_mut(|s| {
                if let Some(ch) = decode_wm_char(s.slot_mut(kind), code_unit) {
                    if !ch.is_control() {
                        s.dispatch_ui_event(kind, UiEvent::Char(ch), &mut post);
                    }
                }
            });
            apply_post_actions(&storage, post);
            LRESULT(0)
        }
        WM_IME_STARTCOMPOSITION => LRESULT(0),
        WM_IME_COMPOSITION => {
            if kind == SurfaceKind::PipFlyout {
                return DefWindowProcW(hwnd, msg, wp, lp);
            }
            let flags = lp.0 as u32;
            let himc = ImmGetContext(hwnd);
            if himc.is_invalid() {
                return DefWindowProcW(hwnd, msg, wp, lp);
            }
            let _imc_guard = ImcGuard(hwnd, himc);

            let result_text = if (flags & GCS_RESULTSTR.0) != 0 {
                read_ime_composition_string(himc, GCS_RESULTSTR).filter(|s| !s.is_empty())
            } else {
                None
            };
            let comp_text = if (flags & GCS_COMPSTR.0) != 0 {
                read_ime_composition_string(himc, GCS_COMPSTR)
            } else {
                None
            };

            let mut post = PostActions::default();
            storage.with_mut(|s| {
                if let Some(text) = result_text {
                    s.dispatch_ui_event(kind, UiEvent::ImeCommit(text), &mut post);
                }
                if let Some(comp) = comp_text {
                    s.dispatch_ui_event(kind, UiEvent::ImeComposition(comp), &mut post);
                }
            });
            apply_post_actions(&storage, post);
            LRESULT(0)
        }
        WM_IME_ENDCOMPOSITION => {
            let mut post = PostActions::default();
            storage.with_mut(|s| {
                s.dispatch_ui_event(kind, UiEvent::ImeEnd, &mut post);
            });
            apply_post_actions(&storage, post);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bar_opacity_percent_maps_to_window_alpha() {
        assert_eq!(opacity_alpha(100), 255);
        assert_eq!(opacity_alpha(85), 216);
        assert_eq!(opacity_alpha(10), 76); // never fainter than 30 %
    }

    #[test]
    fn post_actions_opens_switcher_for_present_and_record_commands() {
        let mut post_present = PostActions::default();
        post_present.apply_commands(&[UiCommand::OpenSwitcher]);
        assert!(post_present.open_switcher);
        assert!(!post_present.open_record_switcher);

        let mut post_record = PostActions::default();
        post_record.apply_commands(&[UiCommand::OpenRecordSwitcher]);
        assert!(post_record.open_record_switcher);
        assert!(!post_record.open_switcher);
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn switcher_mode_and_floating_bar_resize_track_recording_lifecycle() {
        use crate::model::RecordUiStatus;
        use std::path::PathBuf;
        use windows::Win32::Graphics::Gdi::UpdateWindow;

        let model = UiModel::new_for_test();
        let theme = Theme::dark([0x4C, 0xC2, 0xFF, 0xFF]);
        let mut hud = HudWindowSet::create(model, theme).expect("HudWindowSet::create");
        let (cc_hwnd, pill_hwnd, sw_hwnd) = {
            let s = unsafe { &*hud.storage.inner.get() };
            (s.cc.hwnd, s.pill.hwnd, s.switcher.hwnd)
        };
        let win_w = |hwnd: HWND| -> i32 {
            let mut rc = RECT::default();
            unsafe { GetWindowRect(hwnd, &mut rc).expect("GetWindowRect") };
            rc.right - rc.left
        };

        // 1. Open switcher in Record mode, then switch back to Present, and close resets to Present.
        hud.open_switcher_in_mode(SwitcherMode::Record);
        assert_eq!(hud.model().switcher_mode, SwitcherMode::Record);
        assert!(unsafe { IsWindowVisible(sw_hwnd).as_bool() });
        unsafe {
            let _ = UpdateWindow(sw_hwnd);
        }

        // Clicking SwitcherTabPresent flips mode and keeps switcher open and repainted.
        let back_rect = {
            let s = unsafe { &*hud.storage.inner.get() };
            s.layout_rects_for_hwnd(SurfaceKind::QuickSwitcher)
                .into_iter()
                .find(|r| r.target == Target::SwitcherTabPresent)
                .expect("SwitcherTabPresent")
                .rect
        };
        let lp = LPARAM(
            (((back_rect.y + 4.0) as i32 & 0xFFFF) << 16) as isize
                | ((back_rect.x + 4.0) as i32 & 0xFFFF) as isize,
        );
        unsafe {
            SendMessageW(sw_hwnd, WM_LBUTTONDOWN, None, Some(lp));
            SendMessageW(sw_hwnd, WM_LBUTTONUP, None, Some(lp));
        }
        assert_eq!(hud.model().switcher_mode, SwitcherMode::Present);
        assert!(unsafe { IsWindowVisible(sw_hwnd).as_bool() });

        // Re-open in Record mode while already open, then close -> resets to Present.
        hud.open_switcher_in_mode(SwitcherMode::Record);
        assert_eq!(hud.model().switcher_mode, SwitcherMode::Record);
        hud.close_switcher();
        assert_eq!(hud.model().switcher_mode, SwitcherMode::Present);

        // 2. MenuAction::OpenRecordSwitcher and MenuAction::StopRecording queue expected actions/commands.
        unsafe {
            let s = &*hud.storage.inner.get();
            s.queued_menu_actions
                .borrow_mut()
                .push_back(MenuAction::OpenRecordSwitcher);
            SendMessageW(cc_hwnd, WM_APP_MENU_ACTION, None, None);
        }
        assert_eq!(hud.model().switcher_mode, SwitcherMode::Record);
        assert!(unsafe { IsWindowVisible(sw_hwnd).as_bool() });
        assert!(hud
            .drain_commands()
            .contains(&UiCommand::OpenRecordSwitcher));
        hud.close_switcher();

        unsafe {
            let s = &*hud.storage.inner.get();
            s.queued_menu_actions
                .borrow_mut()
                .push_back(MenuAction::StopRecording);
            SendMessageW(cc_hwnd, WM_APP_MENU_ACTION, None, None);
        }
        assert!(hud.drain_commands().contains(&UiCommand::StopRecording));

        // 3. Floating bar HWND grows/shrinks seamlessly across Idle -> Recording -> Saved -> Idle.
        hud.show_pill();
        let w_idle = win_w(pill_hwnd);
        hud.model_mut().record_status = RecordUiStatus::Recording {
            hwnd: WindowId(101),
            title: "Excel".to_string(),
            elapsed_ms: 42_000,
        };
        hud.invalidate_all();
        let w_recording = win_w(pill_hwnd);
        assert!(w_recording > w_idle, "{w_recording} > {w_idle}");

        hud.model_mut().record_status = RecordUiStatus::Saved {
            path: PathBuf::from(r"C:\Videos\ShareStage\demo.mp4"),
        };
        hud.invalidate_all();
        // "Saved" lives in the Record tab: the bar is as wide as Idle.
        assert_eq!(win_w(pill_hwnd), w_idle);

        hud.model_mut().record_status = RecordUiStatus::Idle;
        hud.invalidate_all();
        assert_eq!(win_w(pill_hwnd), w_idle);
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn sync_ignores_minimized_windows_and_hides_stale_recording_tooltip() {
        use crate::model::RecordUiStatus;
        use std::path::PathBuf;

        let mut model = UiModel::new_for_test();
        model.record_status = RecordUiStatus::Recording {
            hwnd: WindowId(101),
            title: "Excel".to_string(),
            elapsed_ms: 15_000,
        };
        let theme = Theme::dark([0x4C, 0xC2, 0xFF, 0xFF]);
        let mut hud = HudWindowSet::create(model, theme).expect("HudWindowSet::create");
        let (pill_hwnd, pip_hwnd) = {
            let s = unsafe { &*hud.storage.inner.get() };
            (s.pill.hwnd, s.pip.hwnd)
        };
        let rect_of = |hwnd: HWND| {
            let mut rc = RECT::default();
            unsafe { GetWindowRect(hwnd, &mut rc).expect("GetWindowRect") };
            rc
        };

        // 1. A minimized bar keeps its iconic bounds when the recording status changes.
        hud.show_pill();
        unsafe {
            let _ = ShowWindow(pill_hwnd, SW_SHOWMINNOACTIVE);
        }
        assert!(unsafe { IsIconic(pill_hwnd).as_bool() });
        let pill_iconic_rc = rect_of(pill_hwnd);
        hud.model_mut().record_status = RecordUiStatus::Idle;
        hud.invalidate_all();
        assert_eq!(rect_of(pill_hwnd), pill_iconic_rc);
        hud.model_mut().record_status = RecordUiStatus::Recording {
            hwnd: WindowId(101),
            title: "Excel".to_string(),
            elapsed_ms: 25_000,
        };
        hud.invalidate_all();
        assert!(unsafe { IsIconic(pill_hwnd).as_bool() });
        assert_eq!(rect_of(pill_hwnd), pill_iconic_rc);

        // 2. Tooltip on PillRecordStop hides cleanly when PillRecordStop disappears.
        hud.show_pill();
        let stop_rect = {
            let s = unsafe { &*hud.storage.inner.get() };
            s.layout_rects_for_hwnd(SurfaceKind::FloatingPill)
                .into_iter()
                .find(|r| r.target == Target::PillRecordStop)
                .expect("PillRecordStop")
                .rect
        };
        let lp = |x: f32, y: f32| {
            LPARAM((((y as i32) & 0xFFFF) << 16) as isize | ((x as i32) & 0xFFFF) as isize)
        };
        unsafe {
            SendMessageW(
                pill_hwnd,
                WM_MOUSEMOVE,
                None,
                Some(lp(
                    stop_rect.x + stop_rect.width * 0.5,
                    stop_rect.y + stop_rect.height * 0.5,
                )),
            );
        }
        assert_eq!(hud.model().hover, Some(Target::PillRecordStop));
        assert!(hud.is_pip_visible());
        assert!(unsafe { IsWindowVisible(pip_hwnd).as_bool() });

        hud.model_mut().record_status = RecordUiStatus::Saved {
            path: PathBuf::from(r"C:\Videos\ShareStage\demo.mp4"),
        };
        hud.invalidate_all();
        assert_eq!(hud.model().hover, None);
        assert!(!hud.is_pip_visible());
        assert!(
            !unsafe { IsWindowVisible(pip_hwnd).as_bool() },
            "stale PillRecordStop tooltip must hide when switching to Saved"
        );

        // Saved has no recording buttons on the bar (it lays out like Idle).
        {
            let s = unsafe { &*hud.storage.inner.get() };
            assert!(!s
                .layout_rects_for_hwnd(SurfaceKind::FloatingPill)
                .iter()
                .any(|r| matches!(
                    r.target,
                    Target::PillRecordChip | Target::PillRecordMic | Target::PillRecordStop
                )));
        }

        // Also verify hovering the mic -> Idle hides tooltip, and calling sync_pip_flyout
        // directly with a stale missing target hides pip_hwnd rather than x=0.
        hud.model_mut().record_status = RecordUiStatus::Recording {
            hwnd: WindowId(101),
            title: "Excel".to_string(),
            elapsed_ms: 26_000,
        };
        hud.invalidate_all();
        let mic_rect = {
            let s = unsafe { &*hud.storage.inner.get() };
            s.layout_rects_for_hwnd(SurfaceKind::FloatingPill)
                .into_iter()
                .find(|r| r.target == Target::PillRecordMic)
                .expect("PillRecordMic")
                .rect
        };
        unsafe {
            SendMessageW(
                pill_hwnd,
                WM_MOUSEMOVE,
                None,
                Some(lp(
                    mic_rect.x + mic_rect.width * 0.5,
                    mic_rect.y + mic_rect.height * 0.5,
                )),
            );
        }
        assert!(hud.is_pip_visible());

        hud.model_mut().record_status = RecordUiStatus::Idle;
        // Direct sync_pip_flyout with stale hover must hide pip_hwnd cleanly and clear hover.
        sync_pip_flyout(&hud.storage);
        assert_eq!(hud.model().hover, None);
        assert!(!hud.is_pip_visible());
        assert!(!unsafe { IsWindowVisible(pip_hwnd).as_bool() });

        // Show tooltip on PillSettings, then switch hover to a stale recording target and verify invalidate_all hides it.
        let gear_rect = {
            let s = unsafe { &*hud.storage.inner.get() };
            s.layout_rects_for_hwnd(SurfaceKind::FloatingPill)
                .into_iter()
                .find(|r| r.target == Target::PillSettings)
                .expect("PillSettings")
                .rect
        };
        unsafe {
            SendMessageW(
                pill_hwnd,
                WM_MOUSEMOVE,
                None,
                Some(lp(
                    gear_rect.x + gear_rect.width * 0.5,
                    gear_rect.y + gear_rect.height * 0.5,
                )),
            );
        }
        assert!(hud.is_pip_visible());
        hud.model_mut().hover = Some(Target::PillRecordStop);
        hud.invalidate_all();
        assert_eq!(hud.model().hover, None);
        assert!(!hud.is_pip_visible());
        assert!(!unsafe { IsWindowVisible(pip_hwnd).as_bool() });
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn the_bar_keeps_its_place_and_the_app_hides_to_the_tray() {
        use windows::Win32::UI::WindowsAndMessaging::{
            GetWindow, PeekMessageW, GW_OWNER, MSG, PM_REMOVE,
        };

        let model = UiModel::new_for_test();
        let theme = Theme::dark([0x4C, 0xC2, 0xFF, 0xFF]);
        let mut hud = HudWindowSet::create(model, theme).expect("HudWindowSet::create");
        let cc_hwnd = hud.main_hwnd();
        let (pill_hwnd, switcher_hwnd) = {
            let s = unsafe { &*hud.storage.inner.get() };
            (s.pill.hwnd, s.switcher.hwnd)
        };
        let rect = |h: HWND| {
            let mut rc = RECT::default();
            unsafe { GetWindowRect(h, &mut rc).expect("GetWindowRect") };
            rc
        };
        let visible = |h: HWND| unsafe { IsWindowVisible(h).as_bool() };

        // The HUD windows must not be owned by one another: Windows hides owned
        // popups while their owner is minimized and re-shows them on restore, bypassing UiModel.
        for popup in [pill_hwnd, switcher_hwnd] {
            let owner = unsafe { GetWindow(popup, GW_OWNER) }.unwrap_or_default();
            assert_ne!(
                owner, cc_hwnd,
                "HUD popup must not be owned by the tray owner"
            );
        }
        // One taskbar button for the app: the bar's.
        let ex = |h: HWND| unsafe { GetWindowLongW(h, GWL_EXSTYLE) } as u32;
        assert_ne!(ex(pill_hwnd) & WS_EX_APPWINDOW.0, 0, "taskbar button");
        assert_eq!(ex(pill_hwnd) & WS_EX_TOOLWINDOW.0, 0, "not a tool window");
        assert_ne!(ex(switcher_hwnd) & WS_EX_TOOLWINDOW.0, 0);

        // The bar in the bottom-right corner.
        hud.show_pill();
        let (work, _) = monitor_work_and_scale_for_hwnd(pill_hwnd);
        let bar = rect(pill_hwnd);
        let (bw, bh) = (bar.right - bar.left, bar.bottom - bar.top);
        let (cx, cy) = default_pill_origin(bw, bh, work, 12);
        hud.storage.with_mut(|s| {
            let scale = s.pill.scale;
            s.set_pill_place(cx, cy, bw, scale);
        });
        sync_pill_size(&hud.storage);
        let corner = rect(pill_hwnd);
        hud.show_control_center();
        hud.close_switcher();
        let back = rect(pill_hwnd);
        assert_eq!((back.left, back.top), (corner.left, corner.top));

        // Recording widens the bar in the corner: it stays flush right, and after Stop it is
        // back exactly in the corner; opening the main window and folding it leaves it there.
        hud.model_mut().record_status = crate::model::RecordUiStatus::Recording {
            hwnd: WindowId(101),
            title: "Excel".to_string(),
            elapsed_ms: 42_000,
        };
        hud.invalidate_all();
        let rec = rect(pill_hwnd);
        assert!(
            rec.right - rec.left > back.right - back.left,
            "wider while recording"
        );
        assert_eq!(
            (rec.right, rec.top),
            (back.right, back.top),
            "flush right while recording"
        );
        hud.model_mut().record_status = crate::model::RecordUiStatus::Idle;
        hud.invalidate_all();
        let idle = rect(pill_hwnd);
        assert_eq!(
            (idle.left, idle.top, idle.right),
            (back.left, back.top, back.right),
            "back in the corner after Stop"
        );
        hud.show_control_center();
        hud.close_switcher();
        let again = rect(pill_hwnd);
        assert_eq!(
            (again.left, again.top),
            (idle.left, idle.top),
            "opening and folding keeps the bar's place"
        );

        // The tray icon hides whatever is on screen, and opens the main window from there.
        hud.toggle_main();
        assert!(!hud.is_shown() && !visible(pill_hwnd));
        hud.drain_commands();
        hud.toggle_main();
        assert!(visible(switcher_hwnd) && hud.is_shown());
        assert!(!hud.model().settings_open);
        assert_eq!(
            hud.drain_commands(),
            vec![UiCommand::OpenSwitcher],
            "the app lists the windows anew"
        );
        hud.toggle_main();
        assert!(!visible(switcher_hwnd) && !visible(pill_hwnd) && !hud.is_shown());

        // "—" minimizes the bar to the taskbar; folding the main window brings it back.
        hud.show_pill();
        let mut post = PostActions::default();
        post.apply_commands(&[UiCommand::MinimizeWindow]);
        apply_post_actions(&hud.storage, post);
        assert!(unsafe { IsIconic(pill_hwnd).as_bool() }, "bar minimized");
        assert!(!hud.is_shown());
        hud.toggle_main();
        assert!(visible(switcher_hwnd));
        hud.close_switcher();
        assert!(visible(pill_hwnd) && unsafe { !IsIconic(pill_hwnd).as_bool() });
        let restored = rect(pill_hwnd);
        assert_eq!((restored.left, restored.top), (corner.left, corner.top));

        // "✕" on the main window hides the app to the tray, not into the bar.
        hud.show_control_center();
        let mut post = PostActions::default();
        post.apply_commands(&[UiCommand::CloseSwitcher, UiCommand::CloseWindow]);
        apply_post_actions(&hud.storage, post);
        assert!(!visible(switcher_hwnd) && !visible(pill_hwnd));

        // Explorer delivers tray callbacks as *sent* messages that never reach GetMessageW;
        // the owner window's wndproc must re-queue them so the runtime pump can route them.
        let cc_raw = cc_hwnd.0 as isize;
        std::thread::spawn(move || unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::SendNotifyMessageW(
                HWND(cc_raw as *mut c_void),
                crate::tray::WM_APP_TRAY,
                WPARAM(1),
                LPARAM(WM_LBUTTONUP as isize),
            );
        })
        .join()
        .expect("sender thread");
        let mut msg = MSG::default();
        let mut requeued = false;
        for _ in 0..50 {
            // PeekMessageW first dispatches pending cross-thread sent messages to the wndproc.
            requeued = unsafe {
                PeekMessageW(
                    &mut msg,
                    Some(cc_hwnd),
                    crate::tray::WM_APP_TRAY_REQUEUED,
                    crate::tray::WM_APP_TRAY_REQUEUED,
                    PM_REMOVE,
                )
            }
            .as_bool();
            if requeued {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(
            requeued,
            "sent WM_APP_TRAY must be re-posted as WM_APP_TRAY_REQUEUED"
        );
        assert_eq!(msg.lParam.0 & 0xFFFF, WM_LBUTTONUP as isize);

        drop(hud);
    }

    #[test]
    fn default_bar_sits_in_the_bottom_right_corner_of_the_work_area() {
        let work = (0, 0, 1920, 1032);
        assert_eq!(
            default_pill_origin(580, 44, work, 12),
            (1920 - 580 - 12, 1032 - 44 - 12)
        );
        let right_mon = (1920, 0, 3840, 1040);
        assert_eq!(
            default_pill_origin(580, 44, right_mon, 18),
            (3840 - 580 - 18, 1040 - 44 - 18)
        );
        // A bar wider than the work area still starts at the left edge.
        assert_eq!(default_pill_origin(2000, 44, work, 12).0, 0);
    }

    #[test]
    fn a_bar_in_the_right_half_keeps_its_right_edge_as_it_grows_and_shrinks() {
        let work = (0, 0, 1920, 1032);
        let (idle_w, rec_w, h) = (580, 744, 44);
        let corner = default_pill_origin(idle_w, h, work, 12);
        let right = corner.0 + idle_w;

        // Wider while recording: still flush with the same right edge, same height.
        let grown = anchored_pill_origin(corner, idle_w, rec_w, h, work);
        assert_eq!(grown, (right - rec_w, corner.1));
        // Back to idle: exactly where it was placed.
        assert_eq!(
            anchored_pill_origin(corner, idle_w, idle_w, h, work),
            corner
        );
        // Placed while wide, shown narrow: the right edge still holds.
        assert_eq!(
            anchored_pill_origin(grown, rec_w, idle_w, h, work),
            corner,
            "stored while recording"
        );
        // Flush against the right edge: never pushed past it.
        let flush = (1920 - idle_w, 300);
        assert_eq!(
            anchored_pill_origin(flush, idle_w, rec_w, h, work),
            (1920 - rec_w, 300)
        );
        // Wider than the work area: starts at the left edge.
        assert_eq!(anchored_pill_origin(corner, idle_w, 2500, h, work).0, 0);

        // On a monitor to the right, halves are measured within that work area.
        let right_mon = (1920, 0, 3840, 1040);
        let at = (3840 - idle_w - 18, 600);
        assert_eq!(
            anchored_pill_origin(at, idle_w, rec_w, h, right_mon),
            (3840 - 18 - rec_w, 600)
        );
    }

    #[test]
    fn a_bar_in_the_left_half_keeps_its_left_edge_and_stays_on_screen() {
        let work = (0, 0, 1920, 1032);
        let (idle_w, rec_w, h) = (580, 744, 44);
        assert_eq!(
            anchored_pill_origin((100, 40), idle_w, rec_w, h, work),
            (100, 40)
        );
        assert_eq!(
            anchored_pill_origin((100, 40), rec_w, idle_w, h, work),
            (100, 40)
        );
        // A stored place partly off screen (e.g. a smaller monitor now) is clamped.
        assert_eq!(
            anchored_pill_origin((-50, 2000), idle_w, idle_w, h, work),
            (0, 1032 - h)
        );
        let right_mon = (1920, 0, 3840, 1040);
        assert_eq!(
            anchored_pill_origin((1950, 20), idle_w, rec_w, h, right_mon),
            (1950, 20)
        );
    }

    #[test]
    fn clamp_rect_origin_clamps_smoothly_without_flipping() {
        let work = (0, 0, 1920, 1032);
        let (pw, ph) = (580, 44);

        // Dragging past right/bottom edges must clamp flush with (right - w, bottom - h), NOT flip!
        assert_eq!(clamp_rect_origin(1500, 1000, pw, ph, work), (1340, 988));
        assert_eq!(clamp_rect_origin(2000, 1200, pw, ph, work), (1340, 988));

        // Dragging past left/top edges clamps to (left, top).
        assert_eq!(clamp_rect_origin(-40, -10, pw, ph, work), (0, 0));

        // Dragging onto an adjacent monitor clamps cleanly within that monitor's work area.
        let right_mon = (1920, 0, 3840, 1040);
        assert_eq!(
            clamp_rect_origin(3400, 1010, pw, ph, right_mon),
            (3260, 996)
        );

        // Oversized rect clamps cleanly to (left, top) without panicking.
        assert_eq!(
            clamp_rect_origin(500, 400, 2500, 1500, (100, 50, 1920, 1032)),
            (100, 50)
        );
    }

    #[test]
    fn alt_chord_formatter_formats_ctrl_alt_and_rejects_bare_modifiers() {
        assert_eq!(
            format_recorded_chord_with_alt(b'F' as u16, true, true, false).as_deref(),
            Some("Ctrl+Alt+F")
        );
        assert_eq!(
            format_recorded_chord_with_alt(0x20, true, true, false).as_deref(),
            Some("Ctrl+Alt+Space")
        );
        assert_eq!(
            format_recorded_chord_with_alt(b'B' as u16, false, true, true).as_deref(),
            Some("Alt+Shift+B")
        );
        assert_eq!(
            format_recorded_chord_with_alt(0x78, false, false, false).as_deref(),
            Some("F9")
        );
        // Bare modifiers and unmodified non-function keys must be ignored.
        assert!(format_recorded_chord_with_alt(VK_MENU.0, false, true, false).is_none());
        assert!(format_recorded_chord_with_alt(b'A' as u16, false, false, false).is_none());
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn a_dialog_with_the_window_hidden_shows_alone_and_goes_away_when_answered() {
        use crate::thumbnail::tests::{dpi_aware_thread, solid_window};
        use windows::Win32::Foundation::COLORREF;
        use windows::Win32::UI::WindowsAndMessaging::WINDOW_EX_STYLE;

        dpi_aware_thread();
        let rect_of = |h: HWND| {
            let mut rc = RECT::default();
            unsafe { GetWindowRect(h, &mut rc) }.expect("GetWindowRect");
            rc
        };
        let model = UiModel::new_for_test();
        let theme = Theme::dark([0x4C, 0xC2, 0xFF, 0xFF]);
        let mut hud = HudWindowSet::create(model, theme).expect("HudWindowSet::create");
        let cc = hud.main_hwnd();
        hud.show_pill();
        let meet = solid_window(COLORREF(0x202020), 200, 150, 900, 600, WINDOW_EX_STYLE(0));

        hud.model_mut().dialog = DialogState::CloseTeamsConfirm;
        hud.show_dialog(meet.hwnd.0 as isize);
        hud.invalidate_all();

        let scale = dpi_scale_for_hwnd(cc);
        let alone = rect_of(cc);
        assert!(unsafe { IsWindowVisible(cc).as_bool() });
        assert!(!hud.model().switcher_open, "the bar stays the bar");
        assert!(hud.model().dialog_fills_window);
        assert_eq!(alone.right - alone.left, (460.0 * scale).round() as i32);
        assert_eq!(alone.bottom - alone.top, (220.0 * scale).round() as i32);
        let (mid_x, mid_y) = (
            (alone.left + alone.right) / 2,
            (alone.top + alone.bottom) / 2,
        );
        assert!(
            (mid_x - 650).abs() <= 2 && (mid_y - 450).abs() <= 2,
            "centred on Meet"
        );
        assert!(!hud.is_pip_visible(), "no preview under a lone dialog");

        // Its buttons are clickable, the rest of the card drags it.
        let rects =
            unsafe { &*hud.storage.inner.get() }.layout_rects_for_hwnd(SurfaceKind::ControlCenter);
        let cancel = rects
            .iter()
            .find(|r| r.target == Target::DialogCancel)
            .expect("Cancel")
            .rect;
        let screen_lp = |x: i32, y: i32| LPARAM((((y & 0xFFFF) << 16) | (x & 0xFFFF)) as isize);
        let hit = |x: i32, y: i32| unsafe {
            SendMessageW(cc, WM_NCHITTEST, None, Some(screen_lp(x, y))).0
        };
        let (cx, cy) = (
            alone.left + (cancel.x + cancel.width * 0.5) as i32,
            alone.top + (cancel.y + cancel.height * 0.5) as i32,
        );
        assert_eq!(hit(cx, cy), HTCLIENT as isize);
        assert_eq!(hit(alone.left + 20, alone.top + 20), HTCAPTION as isize);
        assert_eq!(
            hit(alone.left + 1, alone.top + 80),
            HTCAPTION as isize,
            "no resizing"
        );

        // Cancel answers it: the window goes away.
        let client_lp = |x: f32, y: f32| {
            LPARAM((((y as i32) & 0xFFFF) << 16) as isize | ((x as i32) & 0xFFFF) as isize)
        };
        let at = client_lp(
            cancel.x + cancel.width * 0.5,
            cancel.y + cancel.height * 0.5,
        );
        unsafe {
            SendMessageW(cc, WM_MOUSEMOVE, None, Some(at));
            SendMessageW(cc, WM_LBUTTONDOWN, None, Some(at));
            SendMessageW(cc, WM_LBUTTONUP, None, Some(at));
        }
        assert!(matches!(hud.model().dialog, DialogState::None));
        assert!(!hud.model().dialog_fills_window);
        assert!(!unsafe { IsWindowVisible(cc).as_bool() });

        // Asked again, then closed from the taskbar (WM_CLOSE): that is "Cancel" too.
        hud.model_mut().dialog = DialogState::CloseTeamsConfirm;
        hud.show_dialog(meet.hwnd.0 as isize);
        unsafe {
            SendMessageW(cc, WM_CLOSE, None, None);
        }
        assert!(matches!(hud.model().dialog, DialogState::None));
        assert!(!unsafe { IsWindowVisible(cc).as_bool() });

        // Win+Down or a taskbar click does not minimize the question out of sight.
        hud.model_mut().dialog = DialogState::CloseTeamsConfirm;
        hud.show_dialog(meet.hwnd.0 as isize);
        unsafe {
            SendMessageW(
                cc,
                WM_SYSCOMMAND,
                Some(WPARAM(SC_MINIMIZE as usize)),
                Some(LPARAM(0)),
            );
        }
        assert!(!unsafe { IsIconic(cc).as_bool() });
        assert!(unsafe { IsWindowVisible(cc).as_bool() });

        // Opening the switcher dismisses it, and its window goes away at once.
        hud.open_switcher();
        assert!(matches!(hud.model().dialog, DialogState::None));
        assert!(!unsafe { IsWindowVisible(cc).as_bool() });
        hud.close_switcher();

        // The bar's buttons act on the bar, not on the lone dialog.
        let click_bar = |hud: &HudWindowSet, target: Target| {
            let pill = unsafe { &*hud.storage.inner.get() }.pill.hwnd;
            let r = unsafe { &*hud.storage.inner.get() }
                .layout_rects_for_hwnd(SurfaceKind::FloatingPill)
                .into_iter()
                .find(|r| r.target == target)
                .expect("bar button")
                .rect;
            let at = client_lp(r.x + r.width * 0.5, r.y + r.height * 0.5);
            unsafe {
                SendMessageW(pill, WM_MOUSEMOVE, None, Some(at));
                SendMessageW(pill, WM_LBUTTONDOWN, None, Some(at));
                SendMessageW(pill, WM_LBUTTONUP, None, Some(at));
            }
        };
        // "—" sets the question aside (Cancel) and minimizes the bar.
        hud.model_mut().dialog = DialogState::CloseTeamsConfirm;
        hud.show_dialog(meet.hwnd.0 as isize);
        click_bar(&hud, Target::PillCollapse);
        assert!(matches!(hud.model().dialog, DialogState::None));
        assert!(!unsafe { IsWindowVisible(cc).as_bool() });
        hud.show_pill();
        let pill = unsafe { &*hud.storage.inner.get() }.pill.hwnd;
        unsafe {
            let _ = ShowWindow(pill, SW_RESTORE);
        }

        // The gear opens the main window, where the question carries on.
        let switcher = unsafe { &*hud.storage.inner.get() }.switcher.hwnd;
        hud.model_mut().dialog = DialogState::CloseTeamsConfirm;
        hud.show_dialog(meet.hwnd.0 as isize);
        click_bar(&hud, Target::PillSettings);
        assert!(unsafe { IsWindowVisible(switcher).as_bool() });
        assert!(hud.model().settings_open);
        assert!(!unsafe { IsWindowVisible(cc).as_bool() }, "one window");
        assert!(matches!(hud.model().dialog, DialogState::CloseTeamsConfirm));
        assert!(!hud.model().dialog_fills_window);

        // With the main window open, a question shows there.
        hud.show_dialog(meet.hwnd.0 as isize);
        assert!(!hud.model().dialog_fills_window);
        assert!(!unsafe { IsWindowVisible(cc).as_bool() });
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn a_window_sharing_the_app_icon_shows_it() {
        use crate::thumbnail::tests::solid_window;
        use windows::Win32::Foundation::COLORREF;
        use windows::Win32::UI::WindowsAndMessaging::{WINDOW_EX_STYLE, WM_GETICON};

        let model = UiModel::new_for_test();
        let theme = Theme::dark([0x4C, 0xC2, 0xFF, 0xFF]);
        let mut hud = HudWindowSet::create(model, theme).expect("HudWindowSet::create");
        let stage = solid_window(COLORREF(0x202020), 100, 100, 320, 180, WINDOW_EX_STYLE(0));
        let icon = |which: u32| unsafe {
            SendMessageW(stage.hwnd, WM_GETICON, Some(WPARAM(which as usize)), None).0
        };
        assert_eq!(icon(ICON_BIG), 0);

        hud.share_app_icon(stage.hwnd.0 as isize);
        assert_ne!(icon(ICON_BIG), 0, "big icon");
        assert_ne!(icon(ICON_SMALL), 0, "small icon");

        // Icons made anew (DPI or theme change) reach it too, never a destroyed one.
        let before = icon(ICON_BIG);
        reload_control_center_icons(&hud.storage);
        let after = icon(ICON_BIG);
        assert_ne!(after, 0);
        assert_ne!(after, before);
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn mouse_moves_inside_one_target_do_not_repaint() {
        use windows::Win32::Graphics::Gdi::{GetUpdateRect, ValidateRect};

        let model = UiModel::new_for_test();
        let theme = Theme::dark([0x4C, 0xC2, 0xFF, 0xFF]);
        let mut hud = HudWindowSet::create(model, theme).expect("HudWindowSet::create");
        hud.show_pill();
        let pill = unsafe { &*hud.storage.inner.get() }.pill.hwnd;
        let rects =
            unsafe { &*hud.storage.inner.get() }.layout_rects_for_hwnd(SurfaceKind::FloatingPill);
        let a = rects
            .iter()
            .find(|r| r.target == Target::PillSettings)
            .expect("settings button")
            .rect;
        let b = rects
            .iter()
            .find(|r| r.target == Target::PillCollapse)
            .expect("minimize button")
            .rect;
        let lp = |x: f32, y: f32| {
            LPARAM((((y as i32) & 0xFFFF) << 16) as isize | ((x as i32) & 0xFFFF) as isize)
        };
        let move_to = |x: f32, y: f32| unsafe {
            let _ = ValidateRect(Some(pill), None);
            SendMessageW(pill, WM_MOUSEMOVE, None, Some(lp(x, y)));
            GetUpdateRect(pill, None, false).as_bool()
        };

        assert!(
            move_to(a.x + 3.0, a.y + 3.0),
            "entering a button repaints its hover"
        );
        assert_eq!(hud.model().hover, Some(Target::PillSettings));
        assert!(
            !move_to(a.x + 6.0, a.y + 5.0),
            "moving within the same button changes nothing on screen"
        );
        assert!(move_to(b.x + 3.0, b.y + 3.0), "a new button repaints");
        assert_eq!(hud.model().hover, Some(Target::PillCollapse));
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn hidden_windows_free_their_paint_surfaces() {
        use windows::Win32::Graphics::Gdi::UpdateWindow;

        let model = UiModel::new_for_test();
        let theme = Theme::dark([0x4C, 0xC2, 0xFF, 0xFF]);
        let mut hud = HudWindowSet::create(model, theme).expect("HudWindowSet::create");
        let (cc, sw) = {
            let s = unsafe { &*hud.storage.inner.get() };
            (s.cc.hwnd, s.switcher.hwnd)
        };
        let has_dib = |hud: &HudWindowSet, kind: SurfaceKind| {
            let s = unsafe { &*hud.storage.inner.get() };
            s.slot(kind).dib.is_some()
        };

        hud.model_mut().dialog = DialogState::CloseTeamsConfirm;
        hud.show_dialog(0);
        unsafe {
            let _ = UpdateWindow(cc);
        }
        assert!(has_dib(&hud, SurfaceKind::ControlCenter));
        cancel_dialog_alone(&hud.storage);
        assert!(!has_dib(&hud, SurfaceKind::ControlCenter));

        hud.open_switcher();
        unsafe {
            let _ = UpdateWindow(sw);
        }
        assert!(has_dib(&hud, SurfaceKind::QuickSwitcher));
        hud.close_switcher();
        assert!(!has_dib(&hud, SurfaceKind::QuickSwitcher));

        // Showing again paints into a fresh surface.
        hud.open_switcher();
        unsafe {
            let _ = UpdateWindow(sw);
        }
        assert!(has_dib(&hud, SurfaceKind::QuickSwitcher));
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn a_bar_that_grows_at_the_screen_edge_stays_on_screen() {
        let model = UiModel::new_for_test();
        let theme = Theme::dark([0x4C, 0xC2, 0xFF, 0xFF]);
        let hud = HudWindowSet::create(model, theme).expect("HudWindowSet::create");
        let pill = unsafe { (*hud.storage.inner.get()).pill.hwnd };
        let (work, _) = monitor_work_and_scale_for_hwnd(pill);
        let mut rc = RECT::default();
        unsafe { GetWindowRect(pill, &mut rc) }.expect("GetWindowRect");
        let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
        // As if the bar was put where half of it hangs off the right edge (the bar's place is
        // where it was put; its window follows that place).
        unsafe {
            SetWindowPos(
                pill,
                None,
                work.2 - w / 2,
                work.1 + 20,
                w,
                h,
                SWP_NOZORDER | SWP_NOACTIVATE,
            )
            .expect("SetWindowPos");
        }
        hud.storage.with_mut(|s| {
            let scale = s.pill.scale;
            s.set_pill_place(work.2 - w / 2, work.1 + 20, w, scale);
        });

        sync_pill_size(&hud.storage);

        unsafe { GetWindowRect(pill, &mut rc) }.expect("GetWindowRect");
        assert!(
            rc.right <= work.2,
            "bar right {} past work right {}",
            rc.right,
            work.2
        );
        assert!(rc.left >= work.0);
        assert_eq!(rc.top, work.1 + 20, "only the overflowing direction moves");
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn closing_a_window_from_outside_never_destroys_it() {
        // The taskbar, a dock or Alt+F4 send WM_CLOSE. Destroying the bar left the app running
        // with nothing to show, also when it was started again.
        let model = UiModel::new_for_test();
        let theme = Theme::dark([0x4C, 0xC2, 0xFF, 0xFF]);
        let mut hud = HudWindowSet::create(model, theme).expect("HudWindowSet::create");
        let hwnds = |hud: &HudWindowSet| unsafe {
            let s = &*hud.storage.inner.get();
            [
                s.pill.hwnd,
                s.pip.hwnd,
                s.preview.hwnd,
                s.switcher.hwnd,
                s.cc.hwnd,
            ]
        };
        let [pill, .., switcher, _] = hwnds(&hud);
        hud.show_pill();
        hud.open_switcher();
        hud.drain_commands();
        unsafe { SendMessageW(switcher, WM_CLOSE, None, None) };
        assert!(!unsafe { IsWindowVisible(switcher).as_bool() });
        hud.drain_commands();

        unsafe { SendMessageW(pill, WM_CLOSE, None, None) };
        assert_eq!(
            hud.drain_commands(),
            vec![UiCommand::CloseWindow],
            "to the tray, like the X button"
        );
        for hwnd in hwnds(&hud) {
            unsafe {
                SendMessageW(hwnd, WM_CLOSE, None, None);
                assert!(IsWindow(Some(hwnd)).as_bool());
            }
        }
        hud.show_pill();
        assert!(unsafe { IsWindowVisible(pill).as_bool() });
    }

    #[cfg(feature = "win-integration")]
    fn window_rect(hwnd: HWND) -> RECT {
        let mut rc = RECT::default();
        unsafe { GetWindowRect(hwnd, &mut rc) }.expect("GetWindowRect");
        rc
    }

    /// The bar's window alpha (255 when it is not layered).
    #[cfg(feature = "win-integration")]
    fn window_alpha(hwnd: HWND) -> u8 {
        let mut alpha = 255u8;
        let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS(0);
        unsafe {
            let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            if ex & WS_EX_LAYERED.0 != 0 {
                GetLayeredWindowAttributes(hwnd, None, Some(&mut alpha), Some(&mut flags))
                    .expect("GetLayeredWindowAttributes");
            }
        }
        alpha
    }

    /// A HUD with the bar shown at a corner of its work area.
    #[cfg(feature = "win-integration")]
    fn hud_with_bar_at(right: bool, bottom: bool) -> (HudWindowSet, HWND, HWND) {
        let model = UiModel::new_for_test();
        let theme = Theme::dark([0x4C, 0xC2, 0xFF, 0xFF]);
        let mut hud = HudWindowSet::create(model, theme).expect("HudWindowSet::create");
        let (pill, switcher) = {
            let s = unsafe { &*hud.storage.inner.get() };
            (s.pill.hwnd, s.switcher.hwnd)
        };
        hud.show_pill();
        let (work, _) = monitor_work_and_scale_for_hwnd(pill);
        let (w, h) = client_size_i32(pill);
        hud.storage.with_mut(|s| {
            let scale = s.pill.scale;
            let x = if right { work.2 - w - 40 } else { work.0 + 40 };
            let y = if bottom { work.3 - h - 40 } else { work.1 + 40 };
            s.set_pill_place(x, y, w, scale);
        });
        sync_pill_size(&hud.storage);
        (hud, pill, switcher)
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn the_main_window_opens_centred_and_folds_back_into_the_bar() {
        let through =
            |h: HWND| unsafe { GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TRANSPARENT.0 != 0 };
        for (right, bottom) in [(false, false), (true, true)] {
            let (mut hud, pill, switcher) = hud_with_bar_at(right, bottom);
            let bar = window_rect(pill);
            for settings in [false, true] {
                let at = format!("right={right} bottom={bottom} settings={settings}");
                if settings {
                    hud.show_control_center();
                } else {
                    hud.open_switcher();
                }
                assert_eq!(hud.model().settings_open, settings);
                let (work, scale) = main_window_screen(&hud.storage);
                let rc = window_rect(switcher);
                let (cx, cy) = ((work.0 + work.2) / 2, (work.1 + work.3) / 2);
                assert!(((rc.left + rc.right) / 2 - cx).abs() <= 1, "{at}: {rc:?}");
                assert!(((rc.top + rc.bottom) / 2 - cy).abs() <= 1, "{at}: {rc:?}");
                assert!(rc.top >= work.1 && rc.bottom <= work.3, "{at}");
                assert_eq!(unsafe { (*hud.storage.inner.get()).switcher.scale }, scale);

                // One window to look at: the bar is see-through and lets clicks through, but
                // stays shown (its taskbar button does not flicker).
                assert!(unsafe { IsWindowVisible(pill) }.as_bool());
                assert_eq!(window_alpha(pill), 0, "{at}");
                assert!(through(pill), "{at}");
                hud.invalidate_all();
                assert_eq!(
                    window_alpha(pill),
                    0,
                    "a refresh keeps the bar out of sight"
                );

                // Turning to another tab moves nothing.
                hud.open_switcher_in_mode(SwitcherMode::Record);
                assert_eq!(window_rect(switcher), rc, "{at}");

                hud.close_switcher();
                assert!(!unsafe { IsWindowVisible(switcher) }.as_bool());
                assert!(!hud.model().switcher_open && !hud.model().settings_open);
                assert_eq!(window_rect(pill), bar, "{at}");
                assert_eq!(
                    window_alpha(pill),
                    opacity_alpha(hud.model().pill_opacity()),
                    "{at}"
                );
                assert!(!through(pill), "{at}");
            }
        }
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn a_click_outside_folds_the_main_window_but_its_own_popups_do_not() {
        use crate::thumbnail::tests::solid_window;
        use windows::Win32::UI::WindowsAndMessaging::{GWLP_HWNDPARENT, WINDOW_EX_STYLE};

        let (mut hud, pill, switcher) = hud_with_bar_at(false, false);
        let other = solid_window(COLORREF(0x202020), 100, 100, 320, 180, WINDOW_EX_STYLE(0));
        let popup = solid_window(COLORREF(0x202020), 100, 100, 320, 180, WINDOW_EX_STYLE(0));
        unsafe {
            SetWindowLongPtrW(popup.hwnd, GWLP_HWNDPARENT, switcher.0 as isize);
        }
        let deactivate = |by: HWND| unsafe {
            SendMessageW(
                switcher,
                WM_ACTIVATE,
                Some(WPARAM(WA_INACTIVE as usize)),
                Some(LPARAM(by.0 as isize)),
            );
        };
        let app_left = || unsafe {
            SendMessageW(switcher, WM_ACTIVATEAPP, Some(WPARAM(0)), Some(LPARAM(0)));
        };
        let open = || unsafe { IsWindowVisible(switcher) }.as_bool();
        let turn_to = |hud: &mut HudWindowSet, tab: usize| match tab {
            0 => hud.open_switcher(),
            1 => hud.open_switcher_in_mode(SwitcherMode::Record),
            _ => hud.show_control_center(),
        };
        for tab in 0..3 {
            // Another window of any app, the desktop (no window), and another app after one of
            // the main window's menus had the focus.
            for by in [Some(other.hwnd), Some(HWND::default()), None] {
                turn_to(&mut hud, tab);
                assert!(open());
                match by {
                    Some(by) => deactivate(by),
                    None => app_left(),
                }
                assert!(!open(), "tab {tab}: folded by a click outside");
                assert_eq!(
                    window_alpha(pill),
                    opacity_alpha(hud.model().pill_opacity()),
                    "the bar is back"
                );
            }

            // Its own menu or dialog.
            turn_to(&mut hud, tab);
            deactivate(popup.hwnd);
            assert!(open(), "tab {tab}: its own popup");

            // A question that waits for an answer.
            hud.model_mut().dialog = DialogState::CloseTeamsConfirm;
            deactivate(other.hwnd);
            app_left();
            assert!(open(), "tab {tab}: a question is open");
            hud.close_switcher();
        }
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn the_main_window_opens_on_the_primary_screen_while_projecting() {
        let (mut hud, _, _) = hud_with_bar_at(false, false);
        hud.model_mut().hdmi_enabled = true;
        assert_eq!(
            main_window_screen(&hud.storage).0,
            primary_monitor_work_and_scale().0
        );
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn starting_the_app_again_opens_the_main_window() {
        let (mut hud, pill, switcher) = hud_with_bar_at(false, false);
        hud.hide_to_tray();
        hud.drain_commands();
        unsafe {
            SendMessageW(pill, win_platform::wake_message(), None, None);
        }
        assert!(unsafe { IsWindowVisible(switcher) }.as_bool());
        assert_eq!(hud.drain_commands(), vec![UiCommand::OpenSwitcher]);
        hud.close_switcher();
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn the_title_row_drags_the_main_window_and_the_bar_stays() {
        let (mut hud, pill, switcher) = hud_with_bar_at(false, false);
        hud.open_switcher();
        let rc = window_rect(switcher);
        // The empty part of the title row drags the window; a tab and the list do not.
        let hit = |x: i32, y: i32| unsafe {
            let at = LPARAM((((y & 0xFFFF) << 16) | (x & 0xFFFF)) as isize);
            SendMessageW(switcher, WM_NCHITTEST, None, Some(at)).0
        };
        let scale = unsafe { (*hud.storage.inner.get()).switcher.scale };
        let px = |v: f32| (v * scale) as i32;
        let bar = window_rect(pill);
        assert_eq!(
            hit(rc.left + px(6.0), rc.top + px(22.0)),
            HTCAPTION as isize
        );
        assert_eq!(
            hit(rc.left + px(380.0), rc.top + px(22.0)),
            HTCAPTION as isize
        );
        assert_eq!(
            hit(rc.left + px(60.0), rc.top + px(22.0)),
            HTCLIENT as isize
        );
        assert_eq!(
            hit(rc.left + px(60.0), rc.top + px(300.0)),
            HTCLIENT as isize
        );

        unsafe {
            SetWindowPos(
                switcher,
                None,
                rc.left + 60,
                rc.top + 24,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            )
            .expect("SetWindowPos");
        }
        // It stays where it was put while open; the bar has its own place.
        hud.invalidate_all();
        let moved = window_rect(switcher);
        assert_eq!((moved.left, moved.top), (rc.left + 60, rc.top + 24));
        hud.close_switcher();
        assert_eq!(window_rect(pill), bar);
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn the_wheel_scrolls_the_switcher_list() {
        let (mut hud, _, switcher) = hud_with_bar_at(false, false);
        let entry = hud.model().windows[0].clone();
        hud.model_mut().windows = (0..40)
            .map(|i| {
                let mut e = entry.clone();
                e.info.id = core_domain::WindowId(5000 + i);
                e
            })
            .collect();
        hud.open_switcher();
        let wheel = |notches: i16| unsafe {
            let delta = WPARAM(((notches * 120) as u16 as usize) << 16);
            SendMessageW(switcher, WM_MOUSEWHEEL, Some(delta), Some(LPARAM(0)));
        };
        wheel(-1);
        assert_eq!(hud.model().switcher_scroll, 2.0 * SWITCHER_ROW_H);
        wheel(1);
        assert_eq!(hud.model().switcher_scroll, 0.0);
        wheel(-1);
        hud.close_switcher();
        hud.open_switcher();
        assert_eq!(hud.model().switcher_scroll, 0.0, "opens at the top");

        // On the Settings tab it scrolls the page, and stops at its end.
        hud.show_control_center();
        hud.model_mut().tab = crate::model::ControlCenterTab::Settings;
        let max = {
            let s = unsafe { &*hud.storage.inner.get() };
            let (w, h) = client_size_f32(switcher);
            compute_control_center_max_scroll(&s.model, w, h, s.switcher.scale)
        };
        assert!(max > 0.0);
        wheel(-1);
        assert!(hud.model().scroll_y > 0.0);
        wheel(-50);
        assert_eq!(hud.model().scroll_y, max);
        wheel(50);
        assert_eq!(hud.model().scroll_y, 0.0);
        hud.close_switcher();
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn the_main_window_opened_from_the_tray_folds_into_the_bar() {
        let (mut hud, pill, switcher) = hud_with_bar_at(true, true);
        hud.hide_to_tray();
        hud.open_switcher();
        assert!(unsafe { IsWindowVisible(switcher) }.as_bool());
        assert_eq!(window_alpha(pill), 0);
        hud.close_switcher();
        assert!(unsafe { IsWindowVisible(pill) }.as_bool());
        assert_eq!(
            window_alpha(pill),
            opacity_alpha(hud.model().pill_opacity())
        );
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn the_switcher_opens_with_an_empty_search() {
        let model = UiModel::new_for_test();
        let theme = Theme::dark([0x4C, 0xC2, 0xFF, 0xFF]);
        let mut hud = HudWindowSet::create(model, theme).expect("HudWindowSet::create");
        hud.open_switcher();
        hud.model_mut().switcher_search.paste("Report");
        // Already open (the hotkey again, or the other mode): what was typed stays.
        hud.open_switcher();
        assert_eq!(hud.model_mut().switcher_search.value, "Report");

        hud.close_switcher();
        hud.open_switcher();
        // Left there, the next name typed was added to it and matched no window.
        assert_eq!(hud.model_mut().switcher_search.value, "");
        assert!(hud.model_mut().switcher_search.focused);
        hud.close_switcher();
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn a_waiting_for_display_hint_shows_in_the_switcher_until_it_closes() {
        use windows::Win32::Graphics::Gdi::UpdateWindow;

        let model = UiModel::new_for_test();
        let theme = Theme::dark([0x4C, 0xC2, 0xFF, 0xFF]);
        let mut hud = HudWindowSet::create(model, theme).expect("HudWindowSet::create");
        let sw = unsafe { (*hud.storage.inner.get()).switcher.hwnd };
        let notice =
            |hud: &HudWindowSet| unsafe { (*hud.storage.inner.get()).model.output_notice.clone() };

        hud.open_switcher();
        hud.model_mut().output_notice = Some(strings::NOTICE_HDMI_WAITING.get().to_string());
        hud.invalidate_all();
        unsafe {
            let _ = UpdateWindow(sw);
        }
        assert!(
            notice(&hud).is_some(),
            "the hint stays while the switcher is open"
        );

        hud.close_switcher();
        assert_eq!(notice(&hud), None, "closing the switcher clears the hint");
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn clicking_a_pick_list_opens_its_list_and_a_pick_saves_it() {
        let model = UiModel::new_for_test();
        let theme = Theme::dark([0x4C, 0xC2, 0xFF, 0xFF]);
        let mut hud = HudWindowSet::create(model, theme).expect("HudWindowSet::create");
        hud.show_control_center();
        hud.model_mut().tab = crate::model::ControlCenterTab::Display;
        let (cc_hwnd, sw_hwnd, btn) = {
            let s = unsafe { &*hud.storage.inner.get() };
            let btn = s
                .layout_rects_for_hwnd(SurfaceKind::QuickSwitcher)
                .into_iter()
                .find(|r| r.target == Target::DisplayChooseCurtainStyle)
                .expect("curtain style pick list")
                .rect;
            (s.cc.hwnd, s.switcher.hwnd, btn)
        };
        let lp = LPARAM(
            (((btn.y + 4.0) as i32 & 0xFFFF) << 16) as isize
                | ((btn.x + 4.0) as i32 & 0xFFFF) as isize,
        );
        unsafe {
            SendMessageW(sw_hwnd, WM_LBUTTONDOWN, None, Some(lp));
            SendMessageW(sw_hwnd, WM_LBUTTONUP, None, Some(lp));
        }
        let open = unsafe { (*hud.storage.inner.get()).active_menu.is_some() };
        assert!(open, "the list opens");
        assert!(
            unsafe { IsWindowVisible(sw_hwnd) }.as_bool(),
            "the window stays open under its list"
        );
        // Picking "Pure black" (third option) saves it.
        unsafe {
            let s = &*hud.storage.inner.get();
            s.queued_menu_actions
                .borrow_mut()
                .push_back(MenuAction::Choose(Target::DisplayChooseCurtainStyle, 2));
            SendMessageW(cc_hwnd, WM_APP_MENU_ACTION, None, None);
        }
        let saved = hud.drain_commands().into_iter().any(|c| {
            matches!(c, crate::model::UiCommand::SaveConfig(cfg) if cfg.stage.curtain_style == "pure_black")
        });
        assert!(saved, "the pick is saved");
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn hovering_a_bar_icon_shows_its_hint_under_it() {
        let mut model = UiModel::new_for_test();
        model.config.hotkeys.toggle_curtain = "Ctrl+Alt+B".into();
        let theme = Theme::dark([0x4C, 0xC2, 0xFF, 0xFF]);
        let mut hud = HudWindowSet::create(model, theme).expect("HudWindowSet::create");
        hud.show_pill();
        let (pill, pip, cover) = {
            let s = unsafe { &*hud.storage.inner.get() };
            let cover = s
                .layout_rects_for_hwnd(SurfaceKind::FloatingPill)
                .into_iter()
                .find(|r| r.target == Target::PillCurtain)
                .expect("cover button")
                .rect;
            (s.pill.hwnd, s.pip.hwnd, cover)
        };
        let lp = |x: f32, y: f32| {
            LPARAM((((y as i32) & 0xFFFF) << 16) as isize | ((x as i32) & 0xFFFF) as isize)
        };
        unsafe {
            SendMessageW(
                pill,
                WM_MOUSEMOVE,
                None,
                Some(lp(
                    cover.x + cover.width / 2.0,
                    cover.y + cover.height / 2.0,
                )),
            );
        }
        let tip = hud.model().pill_tooltip().expect("a hint");
        assert!(tip.contains("Ctrl+Alt+B"), "{tip}");
        assert!(unsafe { IsWindowVisible(pip).as_bool() }, "the hint shows");
        let (mut bar, mut hint) = (RECT::default(), RECT::default());
        unsafe {
            let _ = GetWindowRect(pill, &mut bar);
            let _ = GetWindowRect(pip, &mut hint);
        }
        let hint_cx = (hint.left + hint.right) / 2;
        let btn_cx = bar.left + (cover.x + cover.width / 2.0) as i32;
        assert!((hint_cx - btn_cx).abs() <= 2, "centered under the button");
        assert!(hint.bottom - hint.top < 60, "a small hint, not the preview");

        // Off the icons (on the grip), the hint goes away.
        unsafe {
            SendMessageW(pill, WM_MOUSEMOVE, None, Some(lp(6.0, cover.y + 4.0)));
        }
        assert!(!unsafe { IsWindowVisible(pip).as_bool() }, "the hint hides");
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn clicking_the_bar_gear_opens_the_settings_window() {
        let model = UiModel::new_for_test();
        let theme = Theme::dark([0x4C, 0xC2, 0xFF, 0xFF]);
        let mut hud = HudWindowSet::create(model, theme).expect("HudWindowSet::create");
        hud.show_pill();
        let (pill, switcher, gear) = {
            let s = unsafe { &*hud.storage.inner.get() };
            let gear = s
                .layout_rects_for_hwnd(SurfaceKind::FloatingPill)
                .into_iter()
                .find(|r| r.target == Target::PillSettings)
                .expect("gear")
                .rect;
            (s.pill.hwnd, s.switcher.hwnd, gear)
        };
        let lp = LPARAM(
            (((gear.y + gear.height / 2.0) as i32 & 0xFFFF) << 16) as isize
                | ((gear.x + gear.width / 2.0) as i32 & 0xFFFF) as isize,
        );
        unsafe {
            SendMessageW(pill, WM_LBUTTONDOWN, None, Some(lp));
            SendMessageW(pill, WM_LBUTTONUP, None, Some(lp));
        }
        let cmds = hud.drain_commands();
        assert!(cmds.contains(&UiCommand::OpenControlCenter), "{cmds:?}");
        assert!(unsafe { IsWindowVisible(switcher) }.as_bool());
        assert!(hud.model().settings_open);
        assert_eq!(window_alpha(pill), 0, "the bar gives way");
    }

    #[cfg(feature = "win-integration")]
    #[test]
    #[ignore = "manual: moves the real mouse and clicks"]
    fn a_real_click_on_the_bar_gear_leaves_the_settings_window_open() {
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            SendInput, INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
            MOUSEINPUT,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            DispatchMessageW, PeekMessageW, SetCursorPos, TranslateMessage, MSG, PM_REMOVE,
        };
        let pump = |ms: u64| {
            let end = std::time::Instant::now() + std::time::Duration::from_millis(ms);
            while std::time::Instant::now() < end {
                let mut msg = MSG::default();
                unsafe {
                    while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };
        let mut model = UiModel::new_for_test();
        // As in the live app: see-through.
        model.config.general.pill_opacity = 85;
        let theme = Theme::dark([0x4C, 0xC2, 0xFF, 0xFF]);
        let mut hud = HudWindowSet::create(model, theme).expect("HudWindowSet::create");
        hud.show_pill();
        pump(300);
        let (pill, switcher, gear) = {
            let s = unsafe { &*hud.storage.inner.get() };
            let gear = s
                .layout_rects_for_hwnd(SurfaceKind::FloatingPill)
                .into_iter()
                .find(|r| r.target == Target::PillSettings)
                .expect("gear")
                .rect;
            (s.pill.hwnd, s.switcher.hwnd, gear)
        };
        let mut rc = RECT::default();
        unsafe { GetWindowRect(pill, &mut rc) }.expect("GetWindowRect");
        let x = rc.left + (gear.x + gear.width / 2.0) as i32;
        let y = rc.top + (gear.y + gear.height / 2.0) as i32;
        let click = |flags| INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dwFlags: flags,
                    ..Default::default()
                },
            },
        };
        unsafe {
            SetCursorPos(x, y).expect("SetCursorPos");
        }
        pump(150);
        // A hand-speed click: the button stays down for a moment.
        unsafe {
            SendInput(
                &[click(MOUSEEVENTF_LEFTDOWN)],
                std::mem::size_of::<INPUT>() as i32,
            );
        }
        pump(80);
        unsafe {
            SendInput(
                &[click(MOUSEEVENTF_LEFTUP)],
                std::mem::size_of::<INPUT>() as i32,
            );
        }
        pump(600);
        let cmds = hud.drain_commands();
        eprintln!("commands after one real click: {cmds:?}");
        assert!(
            unsafe { IsWindowVisible(switcher) }.as_bool() && hud.model().settings_open,
            "the settings stay open: {cmds:?}"
        );
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn dragging_the_opacity_slider_previews_it_on_the_bar() {
        let (mut hud, pill, switcher) = hud_with_bar_at(false, false);
        let bar = window_rect(pill);
        hud.show_control_center();
        hud.model_mut().tab = crate::model::ControlCenterTab::Display;
        let slider = unsafe { &*hud.storage.inner.get() }
            .layout_rects_for_hwnd(SurfaceKind::QuickSwitcher)
            .into_iter()
            .find(|r| r.target == Target::DisplayPillOpacitySlider)
            .expect("opacity slider rect")
            .rect;
        let send = |msg: u32, x: f32| unsafe {
            let (x, y) = (x as i32, (slider.y + slider.height / 2.0) as i32);
            let at = LPARAM(((y & 0xFFFF) << 16) as isize | (x & 0xFFFF) as isize);
            SendMessageW(switcher, msg, None, Some(at));
        };
        assert_eq!(window_alpha(pill), 0);
        send(WM_LBUTTONDOWN, slider.x + 1.0);
        assert_eq!(
            window_alpha(pill),
            opacity_alpha(30),
            "the bar shows the value at once"
        );
        assert_eq!(window_rect(pill), bar, "at its own place");
        assert_eq!(window_alpha(switcher), 255, "the settings stay solid");
        send(WM_MOUSEMOVE, slider.x + slider.width / 2.0);
        let mid = window_alpha(pill);
        assert!(
            mid > opacity_alpha(30) && mid < 255,
            "follows the pointer: {mid}"
        );
        send(WM_LBUTTONUP, slider.x + slider.width / 2.0);
        assert_eq!(window_alpha(pill), 0, "out of sight again");
        let saved = hud.drain_commands().into_iter().any(|c| {
            matches!(c, UiCommand::SaveConfig(cfg) if opacity_alpha(cfg.general.pill_opacity) == mid)
        });
        assert!(saved, "the value is saved");
        hud.close_switcher();
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn pip_flyout_stays_hidden_while_switcher_is_open() {
        let model = UiModel::new_for_test();
        let theme = Theme::dark([0x4C, 0xC2, 0xFF, 0xFF]);
        let mut hud = HudWindowSet::create(model, theme).expect("HudWindowSet::create");
        let (pill_hwnd, pip_hwnd) = {
            let s = unsafe { &*hud.storage.inner.get() };
            (s.pill.hwnd, s.pip.hwnd)
        };
        hud.show_pill();
        let dot = {
            let s = unsafe { &*hud.storage.inner.get() };
            s.layout_rects_for_hwnd(SurfaceKind::FloatingPill)
                .into_iter()
                .find(|r| r.target == Target::PillStatusDot)
                .expect("pill status dot rect")
        };
        let (x, y) = (
            (dot.rect.x + dot.rect.width / 2.0) as i32,
            (dot.rect.y + dot.rect.height / 2.0) as i32,
        );
        let hover_dot = || unsafe {
            SendMessageW(
                pill_hwnd,
                WM_MOUSEMOVE,
                None,
                Some(LPARAM(
                    ((y & 0xFFFF) << 16) as isize | (x & 0xFFFF) as isize,
                )),
            );
        };
        let pip_visible = || unsafe { IsWindowVisible(pip_hwnd).as_bool() };

        // The pointer stays on the pill's status dot after "Chọn cửa sổ…" opens the switcher:
        // the next mouse move must not bring the PiP flyout back over the search box.
        hud.open_switcher();
        hover_dot();
        assert!(
            !pip_visible(),
            "PiP flyout shown over the open Quick Switcher"
        );

        // Once the switcher is closed, hovering the dot shows the flyout again.
        hud.close_switcher();
        hover_dot();
        assert!(pip_visible());
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn hud_windows_enable_dwm_and_exclude_from_capture() {
        use windows::Win32::Graphics::Dwm::{
            DwmGetWindowAttribute, DWMSBT_MAINWINDOW, DWMSBT_TABBEDWINDOW, DWMSBT_TRANSIENTWINDOW,
            DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
            DWM_SYSTEMBACKDROP_TYPE, DWM_WINDOW_CORNER_PREFERENCE,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            GetWindowDisplayAffinity, GetWindowLongW, IsWindow, GWL_STYLE, WDA_EXCLUDEFROMCAPTURE,
            WS_SYSMENU,
        };

        let model = UiModel::new_for_test();
        let theme = Theme::dark([0x4C, 0xC2, 0xFF, 0xFF]);
        let mut hud = HudWindowSet::create(model, theme).expect("HudWindowSet::create");

        let cc_hwnd = hud.main_hwnd();
        let hwnds: Vec<HWND> = hud
            .all_hwnds()
            .into_iter()
            .map(|id| HWND(id.0 as usize as *mut c_void))
            .collect();
        assert!(hwnds.len() >= 5, "expected at least 5 HUD windows");
        assert!(hwnds.contains(&cc_hwnd));

        // Every HUD window must enforce WDA_EXCLUDEFROMCAPTURE.
        for &hwnd in &hwnds {
            let mut affinity = 0u32;
            unsafe {
                GetWindowDisplayAffinity(hwnd, &mut affinity).expect("GetWindowDisplayAffinity");
            }
            assert_eq!(affinity, WDA_EXCLUDEFROMCAPTURE.0);
        }

        // Control Center must NOT have WS_SYSMENU.
        let style = unsafe { GetWindowLongW(cc_hwnd, GWL_STYLE) as u32 };
        assert_eq!(style & WS_SYSMENU.0, 0);

        // Verify DWM corner preference and backdrop attributes.
        let mut corner = DWM_WINDOW_CORNER_PREFERENCE::default();
        unsafe {
            DwmGetWindowAttribute(
                cc_hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&raw mut corner).cast(),
                std::mem::size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32,
            )
            .expect("DWMWA_WINDOW_CORNER_PREFERENCE");
        }
        assert_eq!(corner, DWMWCP_ROUND);

        let mut sb = DWM_SYSTEMBACKDROP_TYPE::default();
        if unsafe {
            DwmGetWindowAttribute(
                cc_hwnd,
                DWMWA_SYSTEMBACKDROP_TYPE,
                (&raw mut sb).cast(),
                std::mem::size_of::<DWM_SYSTEMBACKDROP_TYPE>() as u32,
            )
        }
        .is_ok()
        {
            assert!(sb == DWMSBT_TABBEDWINDOW || sb == DWMSBT_MAINWINDOW);
        }

        for &hwnd in &hwnds {
            if hwnd != cc_hwnd {
                let mut popup_sb = DWM_SYSTEMBACKDROP_TYPE::default();
                if unsafe {
                    DwmGetWindowAttribute(
                        hwnd,
                        DWMWA_SYSTEMBACKDROP_TYPE,
                        (&raw mut popup_sb).cast(),
                        std::mem::size_of::<DWM_SYSTEMBACKDROP_TYPE>() as u32,
                    )
                }
                .is_ok()
                {
                    assert_eq!(popup_sb, DWMSBT_TRANSIENTWINDOW);
                }
            }
        }

        // Exercise PiP visibility, pill position, show/hide, and real WM_PAINT + Alt-chord recording.
        assert!(!hud.is_pip_visible());
        let pos = hud.pill_logical_position();
        assert!(pos[0] >= 0 && pos[1] >= 0);
        hud.show_pill();
        hud.show_control_center();
        assert!(!hud.is_pip_visible());
        hud.set_pip_frame(Some(vec![128u8; 240 * 135 * 4]));

        // Trigger real WM_PAINT on every window (verifies DibSurface clear + redraw + blit).
        unsafe {
            use windows::Win32::Graphics::Gdi::UpdateWindow;
            for &hwnd in &hwnds {
                let _ = UpdateWindow(hwnd);
            }
        }

        // Verify Alt-chord recording via WM_SYSKEYDOWN emits UiCommand::RebindHotkey.
        let switcher_hwnd = unsafe { &*hud.storage.inner.get() }.switcher.hwnd;
        let _ = hud.drain_commands();
        hud.model_mut().recorder.action_id = Some("toggle_freeze".to_string());
        let syskey_lp = LPARAM(1 << 29); // Alt context bit
        unsafe {
            SendMessageW(
                switcher_hwnd,
                WM_SYSKEYDOWN,
                Some(WPARAM(b'F' as usize)),
                Some(syskey_lp),
            );
        }
        let cmds = hud.drain_commands();
        assert_eq!(
            cmds,
            vec![UiCommand::RebindHotkey {
                action: "toggle_freeze".to_string(),
                chord: "Alt+F".to_string(),
            }]
        );
        assert!(hud.model().recorder.action_id.is_none());

        hud.model_mut().dialog = DialogState::CloseTeamsConfirm;
        hud.open_switcher();
        assert!(matches!(hud.model().dialog, DialogState::None));
        hud.invalidate_all();
        hud.close_switcher();
        assert!(!hud.is_pip_visible());

        // The bar is always on top.
        let pill_hwnd = unsafe { &*hud.storage.inner.get() }.pill.hwnd;
        assert!(hud.is_pill_visible());
        let ex = unsafe { GetWindowLongW(pill_hwnd, GWL_EXSTYLE) as u32 };
        assert_ne!(ex & WS_EX_TOPMOST.0, 0);
        hud.hide_pill();
        assert!(!hud.is_pill_visible());

        // set_exclude_from_capture(false) switches visible HUD windows to WDA_NONE at once but
        // defers hidden ones until they are next shown: re-applying WDA_NONE to a hidden window
        // that carries a DWM backdrop makes DWM paint a stale "ghost" of it on screen.
        // set_exclude_from_capture(true) applies WDA_EXCLUDEFROMCAPTURE immediately everywhere.
        let affinity_of = |hwnd: HWND| -> u32 {
            let mut affinity: u32 = 99;
            unsafe {
                GetWindowDisplayAffinity(hwnd, &mut affinity).expect("GetWindowDisplayAffinity");
            }
            affinity
        };
        hud.set_exclude_from_capture(true);
        for &hwnd in &hwnds {
            assert_eq!(affinity_of(hwnd), WDA_EXCLUDEFROMCAPTURE.0);
        }
        hud.set_exclude_from_capture(false);
        for &hwnd in &hwnds {
            if unsafe { IsWindowVisible(hwnd).as_bool() } {
                assert_eq!(
                    affinity_of(hwnd),
                    0,
                    "visible HUD window must switch to WDA_NONE"
                );
            } else {
                assert_eq!(
                    affinity_of(hwnd),
                    WDA_EXCLUDEFROMCAPTURE.0,
                    "hidden HUD window must keep its affinity until shown"
                );
            }
        }
        assert!(!unsafe { IsWindowVisible(cc_hwnd).as_bool() });
        hud.model_mut().dialog = DialogState::CloseTeamsConfirm;
        hud.show_dialog(0);
        assert_eq!(
            affinity_of(cc_hwnd),
            0,
            "deferred WDA_NONE must be applied when the window is shown"
        );
        cancel_dialog_alone(&hud.storage);
        hud.set_exclude_from_capture(true);
        for &hwnd in &hwnds {
            assert_eq!(affinity_of(hwnd), WDA_EXCLUDEFROMCAPTURE.0);
        }

        // Dropping HudWindowSet must cleanly destroy every HWND with zero leaks.
        drop(hud);
        for hwnd in hwnds {
            assert!(!unsafe { IsWindow(Some(hwnd)).as_bool() });
        }
    }

    /// A HUD whose window list is one window — a real red popup — with `decision`. The HUD
    /// windows may be screen-sampled (not excluded from capture).
    #[cfg(feature = "win-integration")]
    fn preview_hud(
        decision: core_domain::PrivacyDecision,
    ) -> (HudWindowSet, crate::thumbnail::tests::SolidWindow) {
        use crate::model::PickerWindowEntry;
        use crate::thumbnail::tests::{dpi_aware_thread, solid_window, RED};
        use core_domain::WindowInfo;
        use windows::Win32::UI::WindowsAndMessaging::WINDOW_EX_STYLE;

        dpi_aware_thread();
        let source = solid_window(RED, 40, 40, 300, 200, WINDOW_EX_STYLE(0));
        // The flyout checks the listed title against the live one.
        set_window_title(source.hwnd, "Red test window");
        let blocked_ignoring_grants =
            matches!(decision, core_domain::PrivacyDecision::Blocked { .. });
        let mut model = UiModel::new_for_test();
        model.config.privacy.hide_hud_from_capture = false;
        model.config.privacy.switcher_show_blocked = true;
        model.windows = vec![PickerWindowEntry {
            info: WindowInfo {
                id: WindowId(source.hwnd.0 as usize as u64),
                title: "Red test window".to_string(),
                process_name: "redtest.exe".to_string(),
                class_name: "TestClass".to_string(),
                width: 300,
                height: 200,
                is_minimized: false,
            },
            decision,
            blocked_ignoring_grants,
            is_active_primary: false,
            is_active_secondary: false,
        }];
        let theme = Theme::dark([0x4C, 0xC2, 0xFF, 0xFF]);
        let hud = HudWindowSet::create(model, theme).expect("HudWindowSet::create");
        (hud, source)
    }

    #[cfg(feature = "win-integration")]
    fn set_window_title(hwnd: HWND, title: &str) {
        use windows::Win32::UI::WindowsAndMessaging::SetWindowTextW;
        let wide = to_wide_nul(title);
        unsafe { SetWindowTextW(hwnd, PCWSTR(wide.as_ptr())).expect("SetWindowTextW") };
    }

    #[test]
    fn a_listed_title_is_current_only_while_it_equals_the_live_title() {
        assert!(listed_title_is_current(Some("Notes"), "Notes"));
        assert!(!listed_title_is_current(Some("OTP 123456"), "Notes"));
        assert!(!listed_title_is_current(None, "Notes"));
        assert!(listed_title_is_current(Some(""), ""));
    }

    #[test]
    fn output_frames_repaint_the_pip_unless_the_live_thumbnail_covers_it() {
        assert!(!pip_frame_needs_repaint(Some(PreviewState::Live)));
        assert!(pip_frame_needs_repaint(None));
        assert!(pip_frame_needs_repaint(Some(PreviewState::Unavailable)));
        assert!(pip_frame_needs_repaint(Some(PreviewState::PrivacyPaused)));
    }

    /// Samples a screen point until `ok` holds or a second passes, without pumping messages:
    /// a pump would let a real mouse move or another test's window (taking the foreground,
    /// which closes the switcher) change what the test set up.
    #[cfg(feature = "win-integration")]
    fn wait_for_pixel_unpumped(x: i32, y: i32, ok: impl Fn((u8, u8, u8)) -> bool) -> (u8, u8, u8) {
        use std::time::{Duration, Instant};
        let until = Instant::now() + Duration::from_secs(1);
        loop {
            let px = crate::thumbnail::tests::screen_pixel(x, y);
            if ok(px) || Instant::now() >= until {
                return px;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    #[cfg(feature = "win-integration")]
    fn preview_state_of(hud: &HudWindowSet) -> (HWND, bool, bool, Option<(String, PreviewState)>) {
        let s = unsafe { &*hud.storage.inner.get() };
        (
            s.preview.hwnd,
            unsafe { IsWindowVisible(s.preview.hwnd).as_bool() },
            s.preview_thumb.is_registered(),
            s.preview_content.clone(),
        )
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn hovering_a_switcher_row_shows_the_preview_flyout_beside_the_switcher() {
        use crate::layout::{compute_preview_flyout_layout, PREVIEW_GAP};
        use crate::thumbnail::tests::screen_lock;
        use windows::Win32::Graphics::Gdi::UpdateWindow;
        use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

        let _screen = screen_lock();
        let (mut hud, source) = preview_hud(core_domain::PrivacyDecision::Allowed);
        hud.open_switcher_in_mode(SwitcherMode::Present);
        let (preview_hwnd, visible, registered, _) = preview_state_of(&hud);
        assert!(!visible, "no row hovered or focused yet: no flyout");
        assert!(!registered);

        hud.model_mut().hover = Some(Target::SwitcherSelectSafe(0));
        hud.invalidate_all();
        sync_switcher_preview(&hud.storage);

        // Where it must go: beside the switcher, centred on the hovered row, inside the work
        // area, shrunk when needed, never over the switcher.
        let (sw_hwnd, scale, row) = {
            let s = unsafe { &*hud.storage.inner.get() };
            let row = compute_switcher_layout(&s.model, s.switcher.scale)
                .2
                .into_iter()
                .find(|r| r.target == Target::SwitcherSelectSafe(0))
                .expect("row 0")
                .rect;
            (s.switcher.hwnd, s.switcher.scale, row)
        };
        let rect_of = |h: HWND| {
            let mut rc = RECT::default();
            unsafe { GetWindowRect(h, &mut rc).expect("GetWindowRect") };
            rc
        };
        let sw = rect_of(sw_hwnd);
        let (work, _) = monitor_work_and_scale_for_hwnd(sw_hwnd);
        let row_mid = sw.top + (row.y + row.height / 2.0).round() as i32;
        let Some(expected) =
            fit_preview_flyout((sw.left, sw.top, sw.right, sw.bottom), row_mid, work, scale)
        else {
            // A screen too narrow for even the smallest flyout beside the switcher.
            let (_, visible, registered, _) = preview_state_of(&hud);
            assert!(!visible, "no room beside the switcher: no flyout");
            assert!(!registered);
            return;
        };

        let (_, visible, registered, content) = preview_state_of(&hud);
        assert!(visible, "hovering a safe row shows the flyout");
        assert!(registered, "the flyout carries the window's thumbnail");
        assert_eq!(
            content,
            Some(("Red test window".to_string(), PreviewState::Live))
        );
        let pv = rect_of(preview_hwnd);
        assert_eq!(
            (pv.left, pv.top, pv.right - pv.left, pv.bottom - pv.top),
            (expected.x, expected.y, expected.w, expected.h)
        );
        assert!(
            pv.left >= sw.right || pv.right <= sw.left,
            "the flyout never covers the switcher: {pv:?} vs {sw:?}"
        );
        let (full_w, _, _, _) = compute_preview_flyout_layout(scale);
        let gap = (PREVIEW_GAP * scale).round() as i32;
        if sw.right + gap + full_w as i32 <= work.2 {
            assert_eq!(
                pv.left,
                sw.right + gap,
                "right of the switcher when it fits"
            );
        }
        let image = {
            let s = unsafe { &*hud.storage.inner.get() };
            assert_eq!(s.preview_boxes, (expected.image, expected.caption));
            expected.image
        };

        // It never takes focus or the mouse.
        let ex = unsafe { GetWindowLongW(preview_hwnd, GWL_EXSTYLE) } as u32;
        assert_ne!(ex & WS_EX_NOACTIVATE.0, 0);
        assert_ne!(ex & WS_EX_TRANSPARENT.0, 0);
        assert_ne!(unsafe { GetForegroundWindow() }, preview_hwnd);

        // Windows composes the red window onto the (acrylic) flyout's image box.
        let (cx, cy) = (
            pv.left + (image.x + image.width / 2.0).round() as i32,
            pv.top + (image.y + image.height / 2.0).round() as i32,
        );
        let src = rect_of(source.hwnd);
        assert!(
            !(src.left..src.right).contains(&cx) || !(src.top..src.bottom).contains(&cy),
            "the sample point must not be on the red source itself"
        );
        unsafe {
            let _ = UpdateWindow(preview_hwnd);
        }
        let (r, g, b) = wait_for_pixel_unpumped(cx, cy, |(r, g, b)| r > 200 && g < 60 && b < 60);
        assert!(
            r > 200 && g < 60 && b < 60,
            "thumbnail not composed on the acrylic flyout: {r},{g},{b}"
        );

        hud.model_mut().hover = None;
        hud.invalidate_all();
        let (_, visible, registered, content) = preview_state_of(&hud);
        assert!(!visible, "no hovered row: flyout hidden");
        assert!(!registered);
        assert_eq!(content, None);
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn locked_rows_never_show_the_preview_flyout() {
        let (mut hud, _source) = preview_hud(core_domain::PrivacyDecision::Blocked {
            rule_id: core_domain::RuleId::Process(0),
            label: "redtest.exe".to_string(),
        });
        hud.open_switcher_in_mode(SwitcherMode::Present);
        {
            let s = unsafe { &*hud.storage.inner.get() };
            assert!(compute_switcher_layout(&s.model, s.switcher.scale)
                .2
                .iter()
                .any(|r| r.target == Target::SwitcherUnlockBlocked(0)));
        }

        hud.model_mut().hover = Some(Target::SwitcherUnlockBlocked(0));
        hud.invalidate_all();
        sync_switcher_preview(&hud.storage);
        let (_, visible, registered, content) = preview_state_of(&hud);
        assert!(!visible, "a locked row is never previewed");
        assert!(!registered);
        assert_eq!(content, None);
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn a_row_whose_window_title_changed_since_listing_is_not_previewed() {
        let (mut hud, source) = preview_hud(core_domain::PrivacyDecision::Allowed);
        hud.open_switcher_in_mode(SwitcherMode::Present);
        hud.model_mut().hover = Some(Target::SwitcherSelectSafe(0));
        hud.invalidate_all();
        sync_switcher_preview(&hud.storage);
        let (sw, scale) = {
            let s = unsafe { &*hud.storage.inner.get() };
            (s.switcher.hwnd, s.switcher.scale)
        };
        let mut rc = RECT::default();
        unsafe { GetWindowRect(sw, &mut rc).expect("GetWindowRect") };
        let (work, _) = monitor_work_and_scale_for_hwnd(sw);
        let fits = fit_preview_flyout((rc.left, rc.top, rc.right, rc.bottom), rc.top, work, scale)
            .is_some();
        let (_, visible, registered, _) = preview_state_of(&hud);
        if fits {
            assert!(visible && registered, "an unchanged title is previewed");
        }

        // The title turns sensitive while the switcher is open; the list is not rebuilt.
        set_window_title(source.hwnd, "OTP 123456");
        hud.invalidate_all();
        sync_switcher_preview(&hud.storage);
        let (_, visible, registered, content) = preview_state_of(&hud);
        assert!(!visible, "a changed title is never previewed");
        assert!(!registered);
        assert_eq!(content, None);
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn closing_the_switcher_hides_the_preview_flyout() {
        let (mut hud, _source) = preview_hud(core_domain::PrivacyDecision::Allowed);
        hud.open_switcher_in_mode(SwitcherMode::Present);
        hud.model_mut().keyboard_focus = Some(Target::SwitcherSelectSafe(0));
        hud.invalidate_all();
        let (_, visible, registered, _) = preview_state_of(&hud);
        if !visible {
            // Only a screen with no room beside the switcher may skip the flyout.
            let sw = unsafe { (*hud.storage.inner.get()).switcher.hwnd };
            let mut rc = RECT::default();
            unsafe { GetWindowRect(sw, &mut rc).expect("GetWindowRect") };
            let (work, _) = monitor_work_and_scale_for_hwnd(sw);
            let scale = unsafe { (*hud.storage.inner.get()).switcher.scale };
            assert_eq!(
                fit_preview_flyout((rc.left, rc.top, rc.right, rc.bottom), rc.top, work, scale),
                None,
                "the keyboard-focused row is previewed"
            );
            return;
        }
        assert!(registered);

        hud.close_switcher();
        let (_, visible, registered, content) = preview_state_of(&hud);
        assert!(!visible, "the flyout hides with the switcher");
        assert!(!registered);
        assert_eq!(content, None);
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn record_tab_thumbnail_unregisters_while_the_stop_confirm_card_is_open() {
        use crate::model::{RecordConfirm, RecordUiStatus};
        use windows::Win32::Graphics::Gdi::UpdateWindow;

        let (mut hud, source) = preview_hud(core_domain::PrivacyDecision::Allowed);
        let source_id = WindowId(source.hwnd.0 as usize as u64);
        hud.model_mut().record_status = RecordUiStatus::Recording {
            hwnd: source_id,
            title: "Red test window".to_string(),
            elapsed_ms: 1_000,
        };
        hud.open_switcher_in_mode(SwitcherMode::Record);
        let sw_hwnd = unsafe { (*hud.storage.inner.get()).switcher.hwnd };
        let thumb = |hud: &HudWindowSet| {
            let s = unsafe { &*hud.storage.inner.get() };
            (s.switcher_thumb.is_registered(), s.switcher_thumb_state)
        };
        let repaint = |hud: &HudWindowSet| {
            hud.invalidate_all();
            unsafe {
                let _ = UpdateWindow(sw_hwnd);
            }
        };

        repaint(&hud);
        assert_eq!(thumb(&hud), (true, Some(PreviewState::Live)));

        hud.model_mut().record_confirm = Some(RecordConfirm::Stop);
        repaint(&hud);
        assert_eq!(thumb(&hud), (false, None), "the card must not be covered");

        hud.model_mut().record_confirm = None;
        repaint(&hud);
        assert_eq!(thumb(&hud), (true, Some(PreviewState::Live)));

        // Auto-paused for privacy: no live image, only the paused state.
        hud.model_mut().record_status = RecordUiStatus::AutoPausedPrivacy {
            hwnd: source_id,
            title: "Red test window".to_string(),
            elapsed_ms: 2_000,
            rule_label: "redtest.exe".to_string(),
        };
        repaint(&hud);
        assert_eq!(thumb(&hud), (false, Some(PreviewState::PrivacyPaused)));

        hud.close_switcher();
        assert_eq!(thumb(&hud), (false, None));
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn pip_flyout_shows_the_recorded_window_only_while_hovered() {
        use crate::model::RecordUiStatus;
        use windows::Win32::Graphics::Gdi::{GetUpdateRect, UpdateWindow};

        let (mut hud, source) = preview_hud(core_domain::PrivacyDecision::Allowed);
        hud.model_mut().record_status = RecordUiStatus::Recording {
            hwnd: WindowId(source.hwnd.0 as usize as u64),
            title: "Red test window".to_string(),
            elapsed_ms: 1_000,
        };
        hud.show_pill();
        let pip_hwnd = unsafe { (*hud.storage.inner.get()).pip.hwnd };
        let thumb = |hud: &HudWindowSet| {
            let s = unsafe { &*hud.storage.inner.get() };
            (s.pip_thumb.is_registered(), s.pip_thumb_state)
        };

        hud.model_mut().pip_hovered = true;
        hud.invalidate_all();
        unsafe {
            let _ = UpdateWindow(pip_hwnd);
        }
        assert!(unsafe { IsWindowVisible(pip_hwnd).as_bool() });
        assert_eq!(thumb(&hud), (true, Some(PreviewState::Live)));

        // New output frames are kept but do not repaint the flyout the live thumbnail
        // covers; the registration stays the same.
        hud.set_pip_frame(Some(vec![0u8; 240 * 135 * 4]));
        assert!(
            !unsafe { GetUpdateRect(pip_hwnd, None, false) }.as_bool(),
            "a frame must not invalidate the PiP while the live thumbnail covers it"
        );
        assert!(unsafe { (*hud.storage.inner.get()).pip_rgba.is_some() });
        unsafe {
            let _ = UpdateWindow(pip_hwnd);
        }
        assert_eq!(thumb(&hud), (true, Some(PreviewState::Live)));

        hud.model_mut().pip_hovered = false;
        hud.invalidate_all();
        assert!(!unsafe { IsWindowVisible(pip_hwnd).as_bool() });
        assert_eq!(thumb(&hud), (false, None));
    }
}
