use std::cell::{Cell, RefCell, UnsafeCell};
use std::collections::VecDeque;
use std::ffi::c_void;
use std::rc::Rc;

use core_domain::{RectF, StageEvent, StageState, WindowId};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, HGLOBAL, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, ClientToScreen, CombineRgn, CreateRectRgn, DeleteObject, EndPaint, GetMonitorInfoW,
    InvalidateRect, MonitorFromWindow, ScreenToClient, SetWindowRgn, UpdateWindow, HDC,
    MONITORINFO, MONITOR_DEFAULTTONEAREST, PAINTSTRUCT, RGN_DIFF,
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
    GetKeyState, ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
    VK_CONTROL, VK_ESCAPE, VK_MENU, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyWindow, GetClientRect, GetCursorPos,
    GetLayeredWindowAttributes, GetWindow, GetWindowLongPtrW, GetWindowLongW, GetWindowRect,
    GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, IsZoomed, PostMessageW,
    SendMessageW, SetForegroundWindow, SetLayeredWindowAttributes, SetWindowLongPtrW,
    SetWindowLongW, SetWindowPos, ShowWindow, GWLP_USERDATA, GWL_EXSTYLE, GW_HWNDPREV, HICON,
    HTCAPTION, HTCLIENT, HWND_NOTOPMOST, HWND_TOP, HWND_TOPMOST, ICON_BIG, ICON_SMALL,
    LAYERED_WINDOW_ATTRIBUTES_FLAGS, LWA_ALPHA, MA_NOACTIVATE, MINMAXINFO, NCCALCSIZE_PARAMS,
    SC_MINIMIZE, SIZE_MAXIMIZED, SM_CXICON, SM_CXSMICON, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_NOZORDER, SWP_SHOWWINDOW, SW_HIDE, SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE, SW_SHOW,
    SW_SHOWMINNOACTIVE, SW_SHOWNOACTIVATE, WA_INACTIVE, WINDOWPOS, WM_ACTIVATE, WM_APP,
    WM_CAPTURECHANGED, WM_CHAR, WM_CLOSE, WM_CONTEXTMENU, WM_DPICHANGED,
    WM_DWMCOLORIZATIONCOLORCHANGED, WM_ERASEBKGND, WM_EXITSIZEMOVE, WM_GETMINMAXINFO,
    WM_IME_COMPOSITION, WM_IME_ENDCOMPOSITION, WM_IME_STARTCOMPOSITION, WM_KEYDOWN, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCCALCSIZE, WM_NCDESTROY,
    WM_NCHITTEST, WM_PAINT, WM_RBUTTONUP, WM_SETICON, WM_SETTINGCHANGE, WM_SHOWWINDOW, WM_SIZE,
    WM_SYSCHAR, WM_SYSCOMMAND, WM_SYSKEYDOWN, WM_WINDOWPOSCHANGING, WNDCLASS_STYLES, WS_CAPTION,
    WS_EX_APPWINDOW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_MINIMIZEBOX, WS_OVERLAPPED, WS_POPUP, WS_THICKFRAME,
};

use crate::gfx::{style_acrylic_popup, style_mica_alt_window, DibSurface};
use crate::layout::{
    compute_control_center_layout, compute_control_center_max_scroll, compute_pill_layout,
    compute_pip_layout, compute_preview_flyout_layout, compute_switcher_layout,
    control_center_logical_width, fit_preview_flyout, hit_test, LayoutRect, DIALOG_ALONE_SIZE,
    PILL_COMPACT_HEIGHT, SWITCHER_ROW_H, TITLEBAR_HEIGHT,
};
use crate::menu::{
    app_hinstance, dpi_scale_for_hwnd, lparam_xy, monitor_work_and_scale_at,
    monitor_work_and_scale_for_hwnd, primary_monitor_work_and_scale, register_class_once,
    to_wide_nul, AcrylicMenu, MenuAction, MenuItem,
};
use crate::model::{
    ControlCenterTab, DialogState, SwitcherMode, Target, UiCommand, UiEvent, UiModel,
};
use crate::paint::{
    paint_control_center, paint_floating_pill, paint_pip_flyout, paint_preview_flyout,
    paint_quick_switcher, paint_tooltip, tooltip_size, PipFrameRef,
};
use crate::preview::{PreviewState, RecordingPreview};
use crate::strings;
use crate::text_input::TextInputState;
use crate::theme::Theme;
use crate::thumbnail::ThumbSlot;
use crate::tray::create_sharestage_hicon;

/// Registered Win32 class name for ShareStage Control Center.
pub const CONTROL_CENTER_CLASS: &str = "ShareStage.ControlCenter";

/// Registered Win32 class name for ShareStage Floating Control Pill (used for single-instance wake).
pub const PILL_CLASS: &str = "ShareStage.FloatingPill";
const PIP_CLASS: &str = "ShareStage.PipFlyout";
const SWITCHER_CLASS: &str = "ShareStage.QuickSwitcher";
const PREVIEW_CLASS: &str = "ShareStage.PreviewFlyout";

const WM_APP_MENU_ACTION: u32 = WM_APP + 11;

const CC_INITIAL_LOGICAL_H: f32 = 640.0;
/// Fallback width before the window is tagged (the real width is the header's).
const CC_MIN_LOGICAL_W: f32 = 640.0;
const CC_MIN_LOGICAL_H: f32 = 400.0;
const PILL_DRAG_THRESHOLD_PX: i32 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SurfaceKind {
    ControlCenter,
    FloatingPill,
    PipFlyout,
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
    /// The window is in its expanded form (the bar plus settings); remembered while it is
    /// hidden in the tray so the tray icon brings back the same form.
    expanded: bool,
    /// The expanded window is showing a dialog alone (see [`show_dialog_alone`]): the place
    /// and size it had before, to restore when the dialog closes.
    cc_dialog_alone: Option<RECT>,
    app_icons: Vec<HICON>,
    /// Other ShareStage windows with a taskbar button of their own (the Meet window), which
    /// carry the same icons and get them again whenever the icons are made anew.
    icon_guests: Vec<HWND>,
    suppress_syschar: bool,
    /// Wanted `WDA_EXCLUDEFROMCAPTURE` state; hidden windows pick it up when next shown.
    capture_excluded: bool,
    /// The bar-opacity slider is being dragged in the expanded window: the real bar is laid
    /// over the window's header (cut out of the window) so only the bar shows the value.
    opacity_preview: bool,
    /// The open switcher lies over the bar, which is see-through until it closes (kept shown,
    /// so its taskbar button does not come and go).
    switcher_covers_bar: bool,
    /// The open switcher keeps its right edge as its width changes (the bar's anchored edge).
    switcher_right_anchored: bool,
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
    toggle_maximize_cc: bool,
    open_control_center: bool,
    open_switcher: bool,
    open_record_switcher: bool,
    close_switcher: bool,
    toggle_pill: bool,
    toggle_expanded: bool,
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
                UiCommand::MaximizeOrRestore => self.toggle_maximize_cc = true,
                UiCommand::OpenSwitcher => self.open_switcher = true,
                UiCommand::OpenRecordSwitcher => self.open_record_switcher = true,
                UiCommand::CloseSwitcher => self.close_switcher = true,
                UiCommand::OpenControlCenter => self.open_control_center = true,
                UiCommand::ToggleExpanded => self.toggle_expanded = true,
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
                paint_control_center(&mut pm, model, &rects, theme, pip_ref, has_backdrop, scale);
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
                MenuAction::TogglePill => {
                    post.toggle_pill = true;
                }
                MenuAction::TogglePinPill => {
                    if !self.model.is_busy() {
                        let cmds = self.model.toggle_pill_pinned();
                        post.apply_commands(&cmds);
                        self.pending_commands.extend(cmds);
                    }
                }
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
                        post.open_control_center = true;
                        post.invalidate_cc = true;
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
                    post.invalidate_cc = true;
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
                // The header's status chip is the bar's; only the bar shows the PiP flyout.
                self.model.pip_hovered = prev_pip;
                post.sync_pill_size = true;
                let (cw, ch) = client_size_f32(self.cc.hwnd);
                let max_scroll =
                    compute_control_center_max_scroll(&self.model, cw, ch, self.cc.scale);
                self.model.clamp_scroll_y(max_scroll);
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
                post.invalidate_switcher = true;
                post.sync_switcher_size = true;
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

/// Owns the five ShareStage Win32 HUD windows:
/// Control Center (Mica Alt), Floating Control Pill (Acrylic),
/// Live PiP Flyout (Acrylic), Spotlight Quick Switcher (Acrylic), and the switcher's
/// window Preview Flyout (Acrylic).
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
                expanded: false,
                cc_dialog_alone: None,
                app_icons: Vec::new(),
                icon_guests: Vec::new(),
                suppress_syschar: false,
                capture_excluded: false,
                opacity_preview: false,
                switcher_covers_bar: false,
                switcher_right_anchored: false,
            }),
            in_mut: Cell::new(false),
        });

        let mut created_hwnds: Vec<HWND> = Vec::with_capacity(5);
        let setup_res = (|| -> windows::core::Result<()> {
            let hinst = app_hinstance();
            let empty_title = to_wide_nul("");

            // 1. Control Center: custom 32 px titlebar, MUST NOT have WS_SYSMENU.
            let work_w = (work.2 - work.0).max(1);
            let work_h = (work.3 - work.1).max(1);
            let cc_logical_w = {
                let s = unsafe { &*storage.inner.get() };
                control_center_logical_width(&s.model)
            };
            let cc_w = ((cc_logical_w * scale).round() as i32).min(work_w);
            let cc_h = ((CC_INITIAL_LOGICAL_H * scale).round() as i32).min(work_h);
            let cc_x = work.0 + (work_w - cc_w) / 2;
            let cc_y = work.1 + (work_h - cc_h) / 2;

            let cc_class_w = to_wide_nul(CONTROL_CENTER_CLASS);
            let cc_title_w = to_wide_nul(strings::APP_NAME.get());
            // A taskbar window: "—" minimizes it there, "✕" hides it to the tray. No maximize.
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

            // 2. Floating Control Pill: Acrylic, toolwindow, no-activate, topmost when pinned.
            //    Deliberately unowned: Windows hides owned popups while their owner (Control
            //    Center) is minimized and re-shows them on restore, bypassing `UiModel`.
            let (pill_w, pill_h, raw_pill_x, raw_pill_y, pill_pinned, pill_auto) = {
                let s = unsafe { &*storage.inner.get() };
                let (pw, ph, _) = compute_pill_layout(&s.model, scale);
                (
                    pw.round() as i32,
                    ph.round() as i32,
                    (pill_logical_pos[0] as f32 * scale).round() as i32,
                    (pill_logical_pos[1] as f32 * scale).round() as i32,
                    s.model.config.general.pill_pinned,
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
            let mut pill_ex = WS_EX_APPWINDOW | WS_EX_NOACTIVATE;
            if pill_pinned {
                pill_ex |= WS_EX_TOPMOST;
            }
            let pill_hwnd = unsafe {
                CreateWindowExW(
                    pill_ex,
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

            // 4. Spotlight Quick Switcher: Acrylic, topmost, toolwindow (activatable for IME/typing).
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

    /// Returns the Control Center `HWND` (owner for tray icon, hotkeys, and single-instance wake).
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

    /// Expands into the full window (the bar plus settings), in place of the bar.
    pub fn show_control_center(&mut self) {
        expand_to_cc(&self.storage);
    }

    /// Shows the open dialog: in the expanded window when that is on screen, otherwise alone,
    /// in a window just the card's size centred over `anchor` (the window that asked), so
    /// answering it leaves nothing to collapse afterwards.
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

    /// Collapses the full window back into the floating bar, where the window was.
    pub fn collapse_to_pill(&mut self) {
        collapse_to_pill(&self.storage);
    }

    /// `true` while the window is in its expanded form (shown or hidden in the tray).
    pub fn is_expanded(&self) -> bool {
        unsafe { (*self.storage.inner.get()).expanded }
    }

    /// `true` when the bar or the expanded window is on screen.
    pub fn is_shown(&self) -> bool {
        main_shown(&self.storage)
    }

    /// Hides the bar and the expanded window to the tray, remembering which form was shown.
    pub fn hide_to_tray(&mut self) {
        hide_main(&self.storage);
    }

    /// Hides the Control Center window without exiting the app.
    pub fn hide_control_center(&mut self) {
        let hwnd = self.main_hwnd();
        if !hwnd.is_invalid() {
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
        }
    }

    /// Shows the Floating Control Pill without stealing foreground focus, honoring `pill_pinned`.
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

    /// Updates whether the Floating Control Pill stays always-on-top (`HWND_TOPMOST` vs `HWND_NOTOPMOST`).
    pub fn set_pill_pinned(&mut self, pinned: bool) {
        let (pill_hwnd, cc_hwnd) = unsafe {
            let s = &*self.storage.inner.get();
            (s.pill.hwnd, s.cc.hwnd)
        };
        let z = if pinned { HWND_TOPMOST } else { HWND_NOTOPMOST };
        for hwnd in [pill_hwnd, cc_hwnd] {
            if hwnd.is_invalid() {
                continue;
            }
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
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
        }
    }

    /// Quickly toggles or raises the Floating Control Pill (used by System Tray left-click):
    /// shows if hidden, raises to front if unpinned and covered, or hides if already visible on top.
    pub fn toggle_or_raise_pill(&mut self) {
        let (pill_hwnd, pill_pinned) = {
            let s = unsafe { &*self.storage.inner.get() };
            (s.pill.hwnd, s.model.config.general.pill_pinned)
        };
        if pill_hwnd.is_invalid() {
            return;
        }
        let _ = pill_hwnd;
        let shown_hwnd = main_shown_hwnd(&self.storage);
        let raise = match shown_hwnd {
            None => true,
            Some(h) => !pill_pinned && is_window_occluded(h),
        };
        if raise {
            show_main(&self.storage);
        } else {
            hide_main(&self.storage);
        }
    }

    /// Returns the remembered logical `[x, y]` screen position of the Floating Control Pill.
    pub fn pill_logical_position(&self) -> [i32; 2] {
        unsafe { (*self.storage.inner.get()).pill_logical_pos }
    }

    /// Opens and focuses the Spotlight Quick Switcher in `Present` mode centered on the primary monitor work area.
    pub fn open_switcher(&mut self) {
        self.open_switcher_in_mode(SwitcherMode::Present);
    }

    /// Opens and focuses the Spotlight Quick Switcher in `mode`
    /// (resizing and repainting immediately if it is already open).
    pub fn open_switcher_in_mode(&mut self, mode: SwitcherMode) {
        open_switcher_in_mode_storage(&self.storage, mode);
    }

    /// Closes the Spotlight Quick Switcher and clears its search focus and IME buffer.
    pub fn close_switcher(&mut self) {
        close_switcher_window(&self.storage);
    }

    /// Returns `true` when either the PiP Flyout is visible or Control Center is visible on `Present`.
    pub fn is_pip_visible(&self) -> bool {
        let s = unsafe { &*self.storage.inner.get() };
        let pip_open = !s.pip.hwnd.is_invalid() && unsafe { IsWindowVisible(s.pip.hwnd).as_bool() };
        let cc_present = s.model.tab == ControlCenterTab::Present
            && s.cc_dialog_alone.is_none()
            && cc_on_screen(s.cc.hwnd);
        pip_open || cc_present
    }

    /// Updates the live `240x135` RGBA PiP frame and repaints visible PiP surfaces.
    pub fn set_pip_frame(&mut self, rgba: Option<Vec<u8>>) {
        let (cc_hwnd, pip_hwnd, tab_is_present, pip_repaint) = {
            let mut cc_h = HWND::default();
            let mut pip_h = HWND::default();
            let mut present = false;
            let mut repaint = true;
            self.storage.with_mut(|s| {
                s.pip_rgba = rgba;
                cc_h = s.cc.hwnd;
                pip_h = s.pip.hwnd;
                // A dialog shown alone has no preview under it.
                present = s.model.tab == ControlCenterTab::Present && s.cc_dialog_alone.is_none();
                repaint = pip_frame_needs_repaint(s.pip_thumb_state);
            });
            (cc_h, pip_h, present, repaint)
        };
        unsafe {
            if pip_repaint && !pip_hwnd.is_invalid() && IsWindowVisible(pip_hwnd).as_bool() {
                let _ = InvalidateRect(Some(pip_hwnd), None, false);
            }
            if tab_is_present && cc_on_screen(cc_hwnd) {
                let _ = InvalidateRect(Some(cc_hwnd), None, false);
            }
        }
    }

    /// Invalidates all HUD surfaces so the next `WM_PAINT` redraws from the latest `UiModel`.
    pub fn invalidate_all(&self) {
        end_dialog_alone_if_closed(&self.storage);
        let (hwnds, need_pill_resize, show_flyout) = {
            let s = unsafe { &mut *self.storage.inner.get() };
            let (cw, ch) = client_size_f32(s.cc.hwnd);
            let max_scroll = compute_control_center_max_scroll(&s.model, cw, ch, s.cc.scale);
            s.model.clamp_scroll_y(max_scroll);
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

    /// Handles `WM_APP_TRAY` callbacks: left-click toggles/raises Floating Pill, right-click opens `AcrylicMenu`.
    pub fn handle_tray_event(&mut self, lparam: isize, menu_items: Vec<MenuItem>) {
        let msg = (lparam as usize & 0xFFFF) as u32;
        match msg {
            WM_LBUTTONUP => {
                let prev_menu = self.storage.with_mut(|s| s.active_menu.take()).flatten();
                drop(prev_menu);
                self.toggle_or_raise_pill();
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

/// `true` when the Control Center can be seen. A minimized window still counts as visible
/// to `IsWindowVisible`, which kept the PiP preview rendering and repainting it every tick.
/// `true` when the expanded window is on screen in its own form, not cut down to a dialog
/// shown alone.
fn cc_expanded_on_screen(storage: &Rc<HudStorage>) -> bool {
    let (cc, alone) = unsafe {
        let s = &*storage.inner.get();
        (s.cc.hwnd, s.cc_dialog_alone.is_some())
    };
    !alone && cc_on_screen(cc)
}

fn cc_on_screen(hwnd: HWND) -> bool {
    !hwnd.is_invalid() && unsafe { IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool() }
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
    let (pill_hwnd, pill_pinned) = {
        let s = unsafe { &*storage.inner.get() };
        (s.pill.hwnd, s.model.config.general.pill_pinned)
    };
    if pill_hwnd.is_invalid() {
        return;
    }
    sync_pill_size(storage);
    let z = if pill_pinned { HWND_TOPMOST } else { HWND_TOP };
    unsafe {
        if IsIconic(pill_hwnd).as_bool() {
            let _ = ShowWindow(pill_hwnd, SW_SHOWNOACTIVATE);
        }
        // After a restore from the taskbar: derived again at the bar's monitor.
        let (x, y, w, h) = pill_target_rect(storage, pill_hwnd);
        let _ = SetWindowPos(pill_hwnd, Some(z), x, y, w, h, SWP_NOACTIVATE);
        let _ = ShowWindow(pill_hwnd, SW_SHOWNOACTIVATE);
        let _ = InvalidateRect(Some(pill_hwnd), None, false);
    }
}

/// The z-order for the bar and the expanded window: on top of everything when pinned.
fn main_z(storage: &Rc<HudStorage>) -> HWND {
    if unsafe { (*storage.inner.get()).model.config.general.pill_pinned } {
        HWND_TOPMOST
    } else {
        HWND_TOP
    }
}

/// Expands the bar into the full window at the bar's place (kept inside the work area). The
/// bar's place is derived from where it was put, exactly as collapsing puts it back.
fn expand_to_cc(storage: &Rc<HudStorage>) {
    let (cc, pill) = unsafe {
        let s = &*storage.inner.get();
        (s.cc.hwnd, s.pill.hwnd)
    };
    if cc.is_invalid() {
        return;
    }
    // A dialog shown alone carries on in the full window, at the window's own place.
    end_dialog_alone(storage, false);
    sync_cc_width(storage);
    let bar_shown = !pill.is_invalid() && unsafe { IsWindowVisible(pill).as_bool() };
    let mut pos: Option<(i32, i32)> = None;
    if bar_shown && !cc_on_screen(cc) {
        let mut cc_rc = RECT::default();
        unsafe {
            if IsIconic(cc).as_bool() {
                let _ = ShowWindow(cc, SW_RESTORE);
                let _ = ShowWindow(cc, SW_HIDE);
            }
            if GetWindowRect(cc, &mut cc_rc).is_ok() {
                let (work, _) = monitor_work_and_scale_for_hwnd(pill);
                let (bar_x, bar_y, _, _) = pill_target_rect(storage, pill);
                pos = Some(clamp_rect_origin(
                    bar_x,
                    bar_y,
                    cc_rc.right - cc_rc.left,
                    cc_rc.bottom - cc_rc.top,
                    work,
                ));
            }
        }
    }
    let z = main_z(storage);
    unsafe {
        let (x, y) = pos.unwrap_or((0, 0));
        let flags = if pos.is_some() {
            SWP_NOSIZE | SWP_NOACTIVATE
        } else {
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE
        };
        let _ = SetWindowPos(cc, Some(z), x, y, 0, 0, flags);
    }
    storage.with_mut(|s| s.expanded = true);
    hide_pill_window(storage);
    show_cc_window(cc);
}

/// Shows the open dialog alone: the expanded window, cut down to the card and centred over
/// `anchor`, with nothing under the card. When the expanded window is already on screen, the
/// dialog shows there instead.
fn show_dialog_alone(storage: &Rc<HudStorage>, anchor: HWND) {
    let (cc, alone) = unsafe {
        let s = &*storage.inner.get();
        (s.cc.hwnd, s.cc_dialog_alone.is_some())
    };
    if cc.is_invalid() {
        return;
    }
    if alone || cc_on_screen(cc) {
        show_cc_window(cc);
        return;
    }
    let mut saved = RECT::default();
    unsafe {
        if IsIconic(cc).as_bool() {
            let _ = ShowWindow(cc, SW_RESTORE);
            let _ = ShowWindow(cc, SW_HIDE);
        }
        if GetWindowRect(cc, &mut saved).is_err() {
            return;
        }
    }
    let mut around = RECT::default();
    let anchored = !anchor.is_invalid()
        && unsafe { IsWindowVisible(anchor).as_bool() }
        && unsafe { GetWindowRect(anchor, &mut around) }.is_ok();
    if !anchored {
        around = saved;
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
        s.cc_dialog_alone = Some(saved);
        s.model.dialog_fills_window = true;
        s.model.hover = None;
        s.model.pressed = None;
    });
    unsafe {
        let _ = SetWindowPos(cc, Some(HWND_TOP), x, y, w, h, SWP_NOACTIVATE);
    }
    show_cc_window(cc);
}

/// Leaves the dialog-alone form: the window gets back its place and size (hidden first when
/// `hide`). Returns `false` when the dialog was not shown alone.
fn end_dialog_alone(storage: &Rc<HudStorage>, hide: bool) -> bool {
    let (cc, saved) = storage
        .with_mut(|s| {
            let saved = s.cc_dialog_alone.take();
            if saved.is_some() {
                s.model.dialog_fills_window = false;
            }
            (s.cc.hwnd, saved)
        })
        .unwrap_or_default();
    let Some(rc) = saved else {
        return false;
    };
    if !cc.is_invalid() {
        unsafe {
            if hide {
                let _ = ShowWindow(cc, SW_HIDE);
            }
            let _ = SetWindowPos(
                cc,
                None,
                rc.left,
                rc.top,
                rc.right - rc.left,
                rc.bottom - rc.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            let _ = InvalidateRect(Some(cc), None, false);
        }
    }
    true
}

/// Once the dialog shown alone is answered, its window goes away.
fn end_dialog_alone_if_closed(storage: &Rc<HudStorage>) {
    let closed = unsafe {
        let s = &*storage.inner.get();
        s.cc_dialog_alone.is_some() && matches!(s.model.dialog, DialogState::None)
    };
    if closed {
        end_dialog_alone(storage, true);
    }
}

/// Dismisses the dialog shown alone as "Cancel" would.
fn cancel_dialog_alone(storage: &Rc<HudStorage>) {
    let alone = unsafe { (*storage.inner.get()).cc_dialog_alone.is_some() };
    if alone {
        storage.with_mut(|s| s.model.dialog = DialogState::None);
        end_dialog_alone(storage, true);
    }
}

/// Collapses the full window back into the bar, which returns to the place it had before
/// expanding (derived from `pill_logical_pos`, which is not touched: the expanded window may
/// have been pushed up/left to fit the work area).
fn collapse_to_pill(storage: &Rc<HudStorage>) {
    cancel_dialog_alone(storage);
    let cc = unsafe { (*storage.inner.get()).cc.hwnd };
    storage.with_mut(|s| s.expanded = false);
    if !cc.is_invalid() {
        unsafe {
            let _ = ShowWindow(cc, SW_HIDE);
        }
    }
    show_pill_window(storage);
}

/// "—": minimizes whichever form is shown to the taskbar.
fn minimize_main(storage: &Rc<HudStorage>) {
    // A dialog shown alone is set aside (as "Cancel") with the bar, not minimized in its place.
    cancel_dialog_alone(storage);
    let (cc, pill, pip) = storage
        .with_mut(|s| {
            s.model.pip_hovered = false;
            (s.cc.hwnd, s.pill.hwnd, s.pip.hwnd)
        })
        .unwrap_or_default();
    unsafe {
        if !pip.is_invalid() && IsWindowVisible(pip).as_bool() {
            let _ = ShowWindow(pip, SW_HIDE);
        }
        sync_pip_thumb(storage);
        if cc_on_screen(cc) {
            let _ = ShowWindow(cc, SW_MINIMIZE);
        } else if !pill.is_invalid() && IsWindowVisible(pill).as_bool() {
            let _ = ShowWindow(pill, SW_SHOWMINNOACTIVE);
        }
    }
}

/// The bar or the expanded window, whichever is on screen.
fn main_shown_hwnd(storage: &Rc<HudStorage>) -> Option<HWND> {
    let (cc, pill) = unsafe {
        let s = &*storage.inner.get();
        (s.cc.hwnd, s.pill.hwnd)
    };
    if cc_expanded_on_screen(storage) {
        Some(cc)
    } else if !pill.is_invalid()
        && unsafe { IsWindowVisible(pill).as_bool() && !IsIconic(pill).as_bool() }
    {
        Some(pill)
    } else {
        None
    }
}

fn main_shown(storage: &Rc<HudStorage>) -> bool {
    main_shown_hwnd(storage).is_some()
}

/// Hides the bar and the expanded window to the tray (the expanded form is remembered).
fn hide_main(storage: &Rc<HudStorage>) {
    cancel_dialog_alone(storage);
    hide_pill_window(storage);
    let cc = unsafe { (*storage.inner.get()).cc.hwnd };
    if !cc.is_invalid() && unsafe { IsWindowVisible(cc).as_bool() } {
        unsafe {
            let _ = ShowWindow(cc, SW_HIDE);
        }
    }
}

/// Brings back from the tray whichever form was last shown.
fn show_main(storage: &Rc<HudStorage>) {
    if unsafe { (*storage.inner.get()).expanded } {
        let cc = unsafe { (*storage.inner.get()).cc.hwnd };
        let z = main_z(storage);
        unsafe {
            let _ = SetWindowPos(
                cc,
                Some(z),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
        show_cc_window(cc);
    } else {
        show_pill_window(storage);
    }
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

fn is_window_occluded(hwnd: HWND) -> bool {
    let mut self_rc = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut self_rc) }.is_err() {
        return false;
    }
    let mut cur = unsafe { GetWindow(hwnd, GW_HWNDPREV) };
    let mut steps = 0usize;
    while let Ok(prev) = cur {
        if prev.is_invalid() || steps >= 64 {
            break;
        }
        steps += 1;
        if unsafe { IsWindowVisible(prev).as_bool() } {
            let ex = unsafe { GetWindowLongW(prev, GWL_EXSTYLE) as u32 };
            let is_transparent = (ex & WS_EX_TRANSPARENT.0) != 0;
            if !is_transparent {
                let mut rc = RECT::default();
                if unsafe { GetWindowRect(prev, &mut rc) }.is_ok() {
                    let non_empty = rc.right > rc.left && rc.bottom > rc.top;
                    let intersects = rc.left < self_rc.right
                        && rc.right > self_rc.left
                        && rc.top < self_rc.bottom
                        && rc.bottom > self_rc.top;
                    if non_empty && intersects {
                        let mut cloaked: u32 = 0;
                        let _ = unsafe {
                            DwmGetWindowAttribute(
                                prev,
                                DWMWA_CLOAKED,
                                (&raw mut cloaked).cast(),
                                std::mem::size_of::<u32>() as u32,
                            )
                        };
                        if cloaked == 0 {
                            return true;
                        }
                    }
                }
            }
        }
        cur = unsafe { GetWindow(prev, GW_HWNDPREV) };
    }
    false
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

fn open_switcher_in_mode_storage(storage: &Rc<HudStorage>, mode: SwitcherMode) {
    storage.with_mut(|s| {
        s.model.switcher_mode = mode;
    });
    open_switcher_window(storage);
}

/// Where the switcher opens: over the bar's row, unfolding from it.
struct SwitcherPlace {
    /// The bar's row on screen (physical px).
    bar: RECT,
    work: (i32, i32, i32, i32),
    scale: f32,
    /// The bar itself is there (not in the tray, minimized or replaced by the full window).
    covers_bar: bool,
}

fn switcher_place(storage: &Rc<HudStorage>) -> SwitcherPlace {
    let (pill, cc, projecting) = unsafe {
        let s = &*storage.inner.get();
        (s.pill.hwnd, s.cc.hwnd, s.model.hdmi_enabled)
    };
    let from_window = cc_expanded_on_screen(storage);
    let (bar, host) = if from_window {
        // The full window's header is the bar's row.
        let mut rc = RECT::default();
        let _ = unsafe { GetWindowRect(cc, &mut rc) };
        (rc, cc)
    } else {
        let (x, y, w, h) = pill_target_rect(storage, pill);
        let rc = RECT {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        (rc, pill)
    };
    let (work, scale) = monitor_work_and_scale_for_hwnd(host);
    let (main_work, main_scale) = primary_monitor_work_and_scale();
    // Viewers would read the names of the open windows off the projected screen.
    if projecting && work != main_work {
        return SwitcherPlace {
            bar: RECT::default(),
            work: main_work,
            scale: main_scale,
            covers_bar: false,
        };
    }
    let covers_bar =
        !from_window && unsafe { IsWindowVisible(pill).as_bool() && !IsIconic(pill).as_bool() };
    SwitcherPlace {
        bar: RECT {
            bottom: bar.top + (PILL_COMPACT_HEIGHT * scale).round() as i32,
            ..bar
        },
        work,
        scale,
        covers_bar,
    }
}

/// Whether a switcher `full_h` tall opens upwards from a bar row spanning `top..bottom`, and
/// the room it has there: downwards unless it only fits (or fits better) the other way.
fn switcher_direction(
    full_h: i32,
    (top, bottom): (i32, i32),
    work: (i32, i32, i32, i32),
) -> (bool, i32) {
    let (below, above) = (work.3 - top, bottom - work.1);
    if full_h <= below || below >= above {
        (false, below)
    } else {
        (true, above)
    }
}

fn open_switcher_window(storage: &Rc<HudStorage>) {
    let was_open = unsafe {
        let s = &*storage.inner.get();
        if s.switcher.hwnd.is_invalid() {
            return;
        }
        IsWindowVisible(s.switcher.hwnd).as_bool()
    };
    let place = (!was_open).then(|| switcher_place(storage));
    let (sw_hwnd, pip_hwnd) = storage
        .with_mut(|s| {
            s.model.dialog = DialogState::None;
            if s.model.switcher_mode != SwitcherMode::Record {
                s.model.on_switcher_hidden();
            }
            s.model.pip_hovered = false;
            if !was_open {
                s.model.switcher_search = TextInputState::default();
                s.model.switcher_scroll = 0.0;
                s.model.switcher_open = true;
            }
            s.model.switcher_search.focused = true;
            s.model.privacy_add_input.focused = false;
            s.model.curtain_msg_input.focused = false;
            s.model.keyboard_focus = Some(Target::SwitcherSearchInput);
            s.model.hover = None;
            s.model.pressed = None;
            (s.switcher.hwnd, s.pip.hwnd)
        })
        .unwrap_or_default();
    // The switcher dismissed any dialog: one shown alone goes away with it.
    end_dialog_alone_if_closed(storage);
    if !pip_hwnd.is_invalid() && unsafe { IsWindowVisible(pip_hwnd).as_bool() } {
        unsafe {
            let _ = ShowWindow(pip_hwnd, SW_HIDE);
        }
    }
    sync_pip_thumb(storage);
    if sw_hwnd.is_invalid() {
        return;
    }
    match &place {
        Some(place) => place_switcher(storage, sw_hwnd, place),
        None => sync_switcher_size(storage),
    }
    unsafe {
        let _ = SetForegroundWindow(sw_hwnd);
        let _ = SetFocus(Some(sw_hwnd));
        let _ = InvalidateRect(Some(sw_hwnd), None, false);
    }
}

/// Shows the switcher at `place`, laid out for that screen.
fn place_switcher(storage: &Rc<HudStorage>, sw_hwnd: HWND, place: &SwitcherPlace) {
    let SwitcherPlace {
        bar, work, scale, ..
    } = *place;
    let centred = bar.right <= bar.left;
    let (x, y, w, h) = storage
        .with_mut(|s| {
            s.model.switcher_max_h = None;
            s.model.switcher_bar_bottom = false;
            let (_, full_h, _) = compute_switcher_layout(&s.model, scale);
            let (up, room) = if centred {
                (false, work.3 - work.1)
            } else {
                switcher_direction(full_h.round() as i32, (bar.top, bar.bottom), work)
            };
            s.model.switcher_bar_bottom = up;
            s.model.switcher_max_h = Some(room as f32 / scale);
            s.switcher_right_anchored = !centred && bar.left + bar.right > work.0 + work.2;
            let (w, h, _) = compute_switcher_layout(&s.model, scale);
            let w = (w.round() as i32).min((work.2 - work.0).max(1));
            let h = (h.round() as i32).min((work.3 - work.1).max(1));
            let (x, y) = if centred {
                ((work.0 + work.2 - w) / 2, (work.1 + work.3 - h) / 2)
            } else {
                (
                    if s.switcher_right_anchored {
                        bar.right - w
                    } else {
                        bar.left
                    },
                    if up { bar.bottom - h } else { bar.top },
                )
            };
            let (x, y) = clamp_rect_origin(x, y, w, h, work);
            (x, y, w, h)
        })
        .unwrap_or_default();
    unsafe {
        // Moved first: going to a screen with another DPI makes Windows resize the window.
        let _ = SetWindowPos(sw_hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
        storage.with_mut(|s| s.switcher.scale = scale);
        let _ = SetWindowPos(sw_hwnd, Some(HWND_TOPMOST), x, y, w, h, SWP_SHOWWINDOW);
        let _ = InvalidateRect(Some(sw_hwnd), None, false);
        let _ = UpdateWindow(sw_hwnd);
    }
    // Painted: the bar under it can go without the screen showing a gap.
    storage.with_mut(|s| s.switcher_covers_bar = place.covers_bar);
    sync_pill_size(storage);
}

/// After the open switcher was dragged by its grip, the bar under it is there too.
fn carry_bar_with_switcher(storage: &Rc<HudStorage>) {
    let (sw, pill, covers, from_right, from_bottom) = {
        let s = unsafe { &*storage.inner.get() };
        (
            s.switcher.hwnd,
            s.pill.hwnd,
            s.switcher_covers_bar,
            s.switcher_right_anchored,
            s.model.switcher_bar_bottom,
        )
    };
    let mut rc = RECT::default();
    if !covers || unsafe { GetWindowRect(sw, &mut rc) }.is_err() {
        return;
    }
    let at = |w: i32, h: i32| {
        let x = if from_right { rc.right - w } else { rc.left };
        let y = if from_bottom { rc.bottom - h } else { rc.top };
        let (work, _) = monitor_work_and_scale_for_hwnd(sw);
        clamp_rect_origin(x, y, w, h, work)
    };
    let (w, h) = client_size_i32(pill);
    let (x, y) = at(w, h);
    unsafe {
        // Going to a screen with another DPI resizes the bar.
        let flags = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
        let _ = SetWindowPos(pill, None, x, y, 0, 0, flags);
    }
    let (w, h) = client_size_i32(pill);
    let (x, y) = at(w, h);
    storage.with_mut(|s| {
        let scale = s.pill.scale;
        s.set_pill_place(x, y, w, scale);
        s.model.config.general.pill_position = s.pill_logical_pos;
    });
    sync_pill_size(storage);
}

fn close_switcher_window(storage: &Rc<HudStorage>) {
    let (sw_hwnd, pill_hwnd, covered) = storage
        .with_mut(|s| {
            let covered = s.switcher_covers_bar;
            s.model.on_switcher_hidden();
            s.model.switcher_mode = SwitcherMode::Present;
            s.model.switcher_search.focused = false;
            s.model.switcher_search.clear_ime_composition();
            s.model.keyboard_focus = None;
            s.model.dialog = DialogState::None;
            s.model.hover = None;
            s.model.pressed = None;
            s.model.switcher_open = false;
            s.switcher_covers_bar = false;
            (s.switcher.hwnd, s.pill.hwnd, covered)
        })
        .unwrap_or_default();
    if covered {
        // The bar is back before the switcher over it goes.
        sync_pill_size(storage);
        unsafe {
            let _ = InvalidateRect(Some(pill_hwnd), None, false);
            let _ = UpdateWindow(pill_hwnd);
        }
    }
    if !sw_hwnd.is_invalid() && unsafe { IsWindowVisible(sw_hwnd).as_bool() } {
        unsafe {
            let _ = ShowWindow(sw_hwnd, SW_HIDE);
        }
    }
    // The preview flyout and the Record tab thumbnail go with the switcher.
    sync_switcher_preview(storage);
    sync_record_thumb(storage);
    // The flyout was held back while the switcher was open; show it now if the pointer
    // still rests on the pill's status dot.
    sync_pip_flyout(storage);
}

/// Keeps the expanded window exactly as wide as its header (the bar row grows when, say,
/// a Resume or recording button appears).
fn sync_cc_width(storage: &Rc<HudStorage>) {
    let (hwnd, target_w, alone) = {
        let s = unsafe { &*storage.inner.get() };
        let w = (control_center_logical_width(&s.model) * s.cc.scale).round() as i32;
        (s.cc.hwnd, w, s.cc_dialog_alone.is_some())
    };
    if alone || hwnd.is_invalid() || unsafe { IsZoomed(hwnd).as_bool() || IsIconic(hwnd).as_bool() }
    {
        return;
    }
    let mut rc = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut rc) }.is_err() {
        return;
    }
    let (work, _) = monitor_work_and_scale_for_hwnd(hwnd);
    let cur_h = rc.bottom - rc.top;
    let (nx, ny) = clamp_rect_origin(rc.left, rc.top, target_w, cur_h, work);
    if rc.right - rc.left != target_w || nx != rc.left || ny != rc.top {
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                None,
                nx,
                ny,
                target_w,
                cur_h,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }
}

fn sync_pill_size(storage: &Rc<HudStorage>) {
    sync_cc_width(storage);
    let (hwnd, opacity) = {
        let s = unsafe { &*storage.inner.get() };
        let opacity = (!s.switcher_covers_bar).then(|| s.model.pill_opacity());
        (s.pill.hwnd, opacity)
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

/// While the bar-opacity slider is dragged in the expanded window, shows the value on the
/// bar only: the real (compact) bar, at the dragged opacity, is laid over the start of the
/// window's header and exactly that spot is cut out of the window. Undone on release.
fn sync_opacity_preview(storage: &Rc<HudStorage>) {
    let (cc, pill, dragging, active, cc_scale) = {
        let s = unsafe { &*storage.inner.get() };
        (
            s.cc.hwnd,
            s.pill.hwnd,
            s.model.pill_opacity_drag.is_some(),
            s.opacity_preview,
            s.cc.scale,
        )
    };
    if cc.is_invalid() || pill.is_invalid() {
        return;
    }
    let want = dragging && unsafe { IsWindowVisible(cc) }.as_bool();
    if want == active {
        return;
    }
    storage.with_mut(|s| s.opacity_preview = want);
    unsafe {
        if want {
            let mut win = RECT::default();
            let mut bar = RECT::default();
            let mut origin = POINT { x: 0, y: 0 };
            if GetWindowRect(cc, &mut win).is_err()
                || GetWindowRect(pill, &mut bar).is_err()
                || !ClientToScreen(cc, &mut origin).as_bool()
            {
                return;
            }
            let (bar_w, bar_h) = (bar.right - bar.left, bar.bottom - bar.top);
            let header_h = (TITLEBAR_HEIGHT * cc_scale).round() as i32;
            // The bar sits at the header's start, centered on its height.
            let bar_x = origin.x;
            let bar_y = origin.y + ((header_h - bar_h) / 2).max(0);
            // Keep the whole window but the bar's spot; the region is in window coordinates.
            let rgn = CreateRectRgn(0, 0, win.right - win.left, win.bottom - win.top);
            let hole = CreateRectRgn(
                bar_x - win.left,
                bar_y - win.top,
                bar_x - win.left + bar_w,
                bar_y - win.top + bar_h,
            );
            let _ = CombineRgn(Some(rgn), Some(rgn), Some(hole), RGN_DIFF);
            let _ = DeleteObject(hole.into());
            let _ = SetWindowRgn(cc, Some(rgn), true);
            let _ = SetWindowPos(
                pill,
                Some(HWND_TOP),
                bar_x,
                bar_y,
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            let _ = InvalidateRect(Some(pill), None, false);
        } else {
            let _ = ShowWindow(pill, SW_HIDE);
            let _ = SetWindowRgn(cc, None, true);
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

fn apply_window_alpha(hwnd: HWND, alpha: u8) {
    unsafe {
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        let layered = ex & WS_EX_LAYERED.0 != 0;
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
    // The bar's row keeps its place: the window grows and shrinks away from it.
    let (from_right, from_bottom) = {
        let s = unsafe { &*storage.inner.get() };
        (s.switcher_right_anchored, s.model.switcher_bar_bottom)
    };
    let x = if from_right {
        cur_rc.right - target_w
    } else {
        cur_rc.left
    };
    let y = if from_bottom {
        cur_rc.bottom - target_h
    } else {
        cur_rc.top
    };
    let (nx, ny) = clamp_rect_origin(x, y, target_w, target_h, work);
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
        // While the switcher is open it is the bar: hints go to its buttons, and the picture
        // of what is on stage stays away (it would cover the list).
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
            // Under the button; over it for the bottom row of an upward-opened switcher.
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

/// Shows the language list under `target` (a control of the expanded window): "Automatic"
/// and every UI language by its own name, with a check on the current setting.
fn show_choice_menu(storage: &Rc<HudStorage>, target: Target) {
    let prev_menu = storage.with_mut(|s| s.active_menu.take()).flatten();
    drop(prev_menu);
    let Some((cc_hwnd, anchor, theme, exclude, choices, current, queue_rc)) = storage
        .with_mut(|s| {
            let rect = s
                .layout_rects_for_hwnd(SurfaceKind::ControlCenter)
                .into_iter()
                .find(|r| r.target == target)?
                .rect;
            Some((
                s.cc.hwnd,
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
        let _ = ClientToScreen(cc_hwnd, &mut pt);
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
        cc_hwnd, pt.x, pt.y, items, theme, scale, exclude, on_select,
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

    // First: a button of the unfolded bar folds it before the window changes form.
    if post.close_switcher {
        close_switcher_window(storage);
    }
    if post.close_control_center {
        hide_main(storage);
    }
    if post.minimize_control_center {
        minimize_main(storage);
    }
    if post.toggle_maximize_cc {
        let cc = unsafe { (*storage.inner.get()).cc.hwnd };
        if !cc.is_invalid() {
            unsafe {
                let cmd = if IsZoomed(cc).as_bool() {
                    SW_RESTORE
                } else {
                    SW_MAXIMIZE
                };
                let _ = ShowWindow(cc, cmd);
            }
        }
    }
    if post.open_control_center {
        expand_to_cc(storage);
    }
    if post.toggle_expanded {
        // From a dialog shown alone, the gear opens the full window (the dialog carries on there).
        if cc_expanded_on_screen(storage) {
            collapse_to_pill(storage);
        } else {
            expand_to_cc(storage);
        }
    }

    if post.open_record_switcher {
        open_switcher_in_mode_storage(storage, SwitcherMode::Record);
    } else if post.open_switcher {
        open_switcher_in_mode_storage(storage, SwitcherMode::Present);
    }
    if let Some(target) = post.open_choice_menu {
        show_choice_menu(storage, target);
    }
    if post.toggle_pill {
        if main_shown(storage) {
            hide_main(storage);
        } else {
            show_main(storage);
        }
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
        if msg == WM_GETMINMAXINFO {
            let scale = dpi_scale_for_hwnd(hwnd);
            let mmi = &mut *(lp.0 as *mut MINMAXINFO);
            mmi.ptMinTrackSize.x = mmi
                .ptMinTrackSize
                .x
                .max((CC_MIN_LOGICAL_W * scale).round() as i32);
            mmi.ptMinTrackSize.y = mmi
                .ptMinTrackSize
                .y
                .max((CC_MIN_LOGICAL_H * scale).round() as i32);
            return LRESULT(0);
        }
        return DefWindowProcW(hwnd, msg, wp, lp);
    };

    match msg {
        WM_NCCALCSIZE if kind == SurfaceKind::ControlCenter && wp.0 != 0 => {
            if IsZoomed(hwnd).as_bool() {
                let hm = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
                let mut mi = MONITORINFO {
                    cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                if GetMonitorInfoW(hm, &mut mi).as_bool() {
                    let params = &mut *(lp.0 as *mut NCCALCSIZE_PARAMS);
                    params.rgrc[0] = mi.rcWork;
                }
            }
            LRESULT(0)
        }
        WM_NCHITTEST if kind == SurfaceKind::ControlCenter => {
            let (sx, sy) = lparam_xy(lp);
            let mut pt = POINT { x: sx, y: sy };
            let _ = ScreenToClient(hwnd, &mut pt);
            // A dialog shown alone is not resized; outside its buttons it drags.
            let alone_hit = storage
                .with_mut(|s| {
                    s.cc_dialog_alone.is_some().then(|| {
                        let rects = s.layout_rects_for_hwnd(SurfaceKind::ControlCenter);
                        hit_test(&rects, pt.x as f32, pt.y as f32).is_none()
                    })
                })
                .flatten();
            if let Some(on_card) = alone_hit {
                return LRESULT(if on_card { HTCAPTION } else { HTCLIENT } as isize);
            }
            let def = DefWindowProcW(hwnd, msg, wp, lp);
            if def.0 != HTCLIENT as isize {
                return def;
            }
            let (sx, sy) = lparam_xy(lp);
            let mut pt = POINT { x: sx, y: sy };
            let _ = ScreenToClient(hwnd, &mut pt);
            let is_caption = storage
                .with_mut(|s| {
                    if !matches!(s.model.dialog, DialogState::None) {
                        return false;
                    }
                    let title_h = (TITLEBAR_HEIGHT * s.cc.scale).round();
                    if (pt.y as f32) >= title_h {
                        return false;
                    }
                    // Empty header space (and the logo) drags the window.
                    let rects = s.layout_rects_for_hwnd(SurfaceKind::ControlCenter);
                    hit_test(&rects, pt.x as f32, pt.y as f32).is_none()
                })
                .unwrap_or(false);
            LRESULT(if is_caption { HTCAPTION } else { HTCLIENT } as isize)
        }
        // The bar's row in the open switcher: its empty space (the grip) drags the window.
        WM_NCHITTEST if kind == SurfaceKind::QuickSwitcher => {
            let (sx, sy) = lparam_xy(lp);
            let mut pt = POINT { x: sx, y: sy };
            let _ = ScreenToClient(hwnd, &mut pt);
            let on_grip = storage
                .with_mut(|s| {
                    if s.model.dialog != DialogState::None || s.model.record_confirm.is_some() {
                        return false;
                    }
                    let (_, h) = client_size_f32(hwnd);
                    let row_h = PILL_COMPACT_HEIGHT * s.switcher.scale;
                    let y = pt.y as f32;
                    let in_row = if s.model.switcher_bar_bottom {
                        y >= h - row_h
                    } else {
                        y < row_h
                    };
                    in_row && {
                        let rects = s.layout_rects_for_hwnd(SurfaceKind::QuickSwitcher);
                        hit_test(&rects, pt.x as f32, y).is_none()
                    }
                })
                .unwrap_or(false);
            LRESULT(if on_grip { HTCAPTION } else { HTCLIENT } as isize)
        }
        WM_EXITSIZEMOVE if kind == SurfaceKind::QuickSwitcher => {
            carry_bar_with_switcher(&storage);
            LRESULT(0)
        }
        WM_GETMINMAXINFO
            if kind == SurfaceKind::ControlCenter
                && storage
                    .with_mut(|s| s.cc_dialog_alone.is_some())
                    .unwrap_or(false) =>
        {
            // The dialog shown alone is the card's size, below the full window's minimum.
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_GETMINMAXINFO if kind == SurfaceKind::ControlCenter => {
            let (scale, logical_w) = storage
                .with_mut(|s| (s.cc.scale, control_center_logical_width(&s.model)))
                .unwrap_or_else(|| (dpi_scale_for_hwnd(hwnd), CC_MIN_LOGICAL_W));
            let mmi = &mut *(lp.0 as *mut MINMAXINFO);
            // The width is always the header's: only the height can be dragged.
            let fixed_w = (logical_w * scale).round() as i32;
            mmi.ptMinTrackSize.x = fixed_w;
            mmi.ptMaxTrackSize.x = fixed_w;
            mmi.ptMinTrackSize.y = mmi
                .ptMinTrackSize
                .y
                .max((CC_MIN_LOGICAL_H * scale).round() as i32);
            LRESULT(0)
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
        WM_SIZE if kind == SurfaceKind::ControlCenter => {
            let max_flag = wp.0 as u32 == SIZE_MAXIMIZED;
            let (cw, ch) = client_size_f32(hwnd);
            storage.with_mut(|s| {
                s.model.maximized = max_flag;
                let max_scroll = compute_control_center_max_scroll(&s.model, cw, ch, s.cc.scale);
                s.model.clamp_scroll_y(max_scroll);
            });
            let _ = InvalidateRect(Some(hwnd), None, false);
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_EXITSIZEMOVE if kind == SurfaceKind::ControlCenter => {
            storage.with_mut(|s| {
                s.pending_commands.push(UiCommand::ReloadRealState);
            });
            DefWindowProcW(hwnd, msg, wp, lp)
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
                    let (cw, ch) = client_size_f32(hwnd);
                    storage.with_mut(|s| {
                        s.cc.scale = new_scale;
                        s.cc.dib = None;
                        let max_scroll =
                            compute_control_center_max_scroll(&s.model, cw, ch, new_scale);
                        s.model.clamp_scroll_y(max_scroll);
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
            if kind == SurfaceKind::ControlCenter && state != WA_INACTIVE {
                storage.with_mut(|s| {
                    s.dispatch_ui_event(
                        SurfaceKind::ControlCenter,
                        UiEvent::WindowActivated,
                        &mut post,
                    );
                });
            } else if kind == SurfaceKind::QuickSwitcher && state == WA_INACTIVE {
                post.close_switcher = true;
                storage.with_mut(|s| {
                    if IsWindowVisible(hwnd).as_bool() {
                        s.pending_commands.push(UiCommand::CloseSwitcher);
                    }
                });
            }
            apply_post_actions(&storage, post);
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_SYSCOMMAND
            if kind == SurfaceKind::ControlCenter
                && (wp.0 & 0xFFF0) == SC_MINIMIZE as usize
                && storage
                    .with_mut(|s| s.cc_dialog_alone.is_some())
                    .unwrap_or(false) =>
        {
            // A question waiting for an answer is not minimized out of sight (taskbar click,
            // Win+Down): it stays until answered.
            LRESULT(0)
        }
        WM_CLOSE
            if kind == SurfaceKind::ControlCenter
                && storage
                    .with_mut(|s| s.cc_dialog_alone.is_some())
                    .unwrap_or(false) =>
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
                s.dispatch_ui_event(
                    SurfaceKind::ControlCenter,
                    UiEvent::WindowCloseRequested,
                    &mut post,
                );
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
        WM_MOUSEWHEEL if kind == SurfaceKind::ControlCenter => {
            let raw_delta = ((wp.0 >> 16) as u16 as i16) as f32;
            let (cw, ch) = client_size_f32(hwnd);
            let mut post = PostActions::default();
            storage.with_mut(|s| {
                let max_scroll_y = compute_control_center_max_scroll(&s.model, cw, ch, s.cc.scale);
                let delta = (raw_delta / 120.0) * 48.0 * s.cc.scale;
                s.dispatch_ui_event(
                    kind,
                    UiEvent::Scroll {
                        delta,
                        max_scroll_y,
                    },
                    &mut post,
                );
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
                let delta = -(raw_delta / 120.0) * 2.0 * SWITCHER_ROW_H;
                s.dispatch_ui_event(kind, UiEvent::SwitcherScroll(delta), &mut post);
                // Another row is under the pointer now.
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
                    post.invalidate_cc = true;
                    return;
                }
                if let Some(chord) = format_recorded_chord_with_alt(vk, ctrl, alt, shift) {
                    if let Some(action) = s.model.recorder.action_id.take() {
                        s.model.busy_keys.insert("rebind_hotkey".to_string());
                        s.pending_commands
                            .push(UiCommand::RebindHotkey { action, chord });
                    }
                    post.invalidate_cc = true;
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
        let (cc_hwnd, pill_hwnd, pip_hwnd) = {
            let s = unsafe { &*hud.storage.inner.get() };
            (s.cc.hwnd, s.pill.hwnd, s.pip.hwnd)
        };
        let rect_of = |hwnd: HWND| {
            let mut rc = RECT::default();
            unsafe { GetWindowRect(hwnd, &mut rc).expect("GetWindowRect") };
            rc
        };

        // 1. Minimized Control Center keeps its iconic bounds when recording status widens header.
        hud.show_control_center();
        unsafe {
            let _ = ShowWindow(cc_hwnd, SW_MINIMIZE);
        }
        assert!(unsafe { IsIconic(cc_hwnd).as_bool() });
        let cc_iconic_rc = rect_of(cc_hwnd);
        hud.model_mut().record_status = RecordUiStatus::Idle;
        hud.invalidate_all();
        assert!(unsafe { IsIconic(cc_hwnd).as_bool() });
        assert_eq!(rect_of(cc_hwnd), cc_iconic_rc);

        // 2. Minimized Floating Pill keeps its iconic bounds when recording status changes.
        hud.collapse_to_pill();
        unsafe {
            let _ = ShowWindow(pill_hwnd, SW_SHOWMINNOACTIVE);
        }
        assert!(unsafe { IsIconic(pill_hwnd).as_bool() });
        let pill_iconic_rc = rect_of(pill_hwnd);
        hud.model_mut().record_status = RecordUiStatus::Recording {
            hwnd: WindowId(101),
            title: "Excel".to_string(),
            elapsed_ms: 25_000,
        };
        hud.invalidate_all();
        assert!(unsafe { IsIconic(pill_hwnd).as_bool() });
        assert_eq!(rect_of(pill_hwnd), pill_iconic_rc);

        // 3. Tooltip on PillRecordStop hides cleanly when PillRecordStop disappears.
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

        // Show tooltip on PillPin, then switch hover to a stale recording target and verify invalidate_all hides it.
        let pin_rect = {
            let s = unsafe { &*hud.storage.inner.get() };
            s.layout_rects_for_hwnd(SurfaceKind::FloatingPill)
                .into_iter()
                .find(|r| r.target == Target::PillPin)
                .expect("PillPin")
                .rect
        };
        unsafe {
            SendMessageW(
                pill_hwnd,
                WM_MOUSEMOVE,
                None,
                Some(lp(
                    pin_rect.x + pin_rect.width * 0.5,
                    pin_rect.y + pin_rect.height * 0.5,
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
    fn bar_and_settings_are_one_window_that_hides_to_the_tray() {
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

        // Floating HUD popups must not be owned by the Control Center: Windows hides owned
        // popups while their owner is minimized and re-shows them on restore, bypassing UiModel.
        for popup in [pill_hwnd, switcher_hwnd] {
            let owner = unsafe { GetWindow(popup, GW_OWNER) }.unwrap_or_default();
            assert_ne!(
                owner, cc_hwnd,
                "HUD popup must not be owned by Control Center"
            );
        }
        // Both forms are app windows with a taskbar button.
        for h in [cc_hwnd, pill_hwnd] {
            let ex = unsafe { GetWindowLongW(h, GWL_EXSTYLE) } as u32;
            assert_ne!(ex & WS_EX_APPWINDOW.0, 0, "taskbar button");
            assert_eq!(ex & WS_EX_TOOLWINDOW.0, 0, "not a tool window");
        }

        // The gear expands the bar in place: the window opens where the bar was.
        hud.show_pill();
        let bar = rect(pill_hwnd);
        let cc_size = {
            let rc = rect(cc_hwnd);
            (rc.right - rc.left, rc.bottom - rc.top)
        };
        hud.show_control_center();
        assert!(hud.is_expanded());
        assert!(
            visible(cc_hwnd) && !visible(pill_hwnd),
            "one window at a time"
        );
        let (work, _) = monitor_work_and_scale_for_hwnd(pill_hwnd);
        let want = clamp_rect_origin(bar.left, bar.top, cc_size.0, cc_size.1, work);
        let got = rect(cc_hwnd);
        assert_eq!((got.left, got.top), want, "expanded where the bar was");

        // "✕"/"—" hide to the tray; the tray icon brings back the expanded form.
        hud.hide_to_tray();
        assert!(!hud.is_shown());
        hud.toggle_or_raise_pill();
        assert!(visible(cc_hwnd) && !visible(pill_hwnd));
        hud.toggle_or_raise_pill();
        assert!(!hud.is_shown(), "a second tray click hides it again");
        hud.toggle_or_raise_pill();

        // Collapsing returns the bar to where it was before expanding, even when the window
        // was moved meanwhile.
        let before = rect(pill_hwnd);
        unsafe {
            let _ = SetWindowPos(
                cc_hwnd,
                None,
                work.0 + 40,
                work.1 + 30,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        hud.collapse_to_pill();
        assert!(!hud.is_expanded());
        assert!(visible(pill_hwnd) && !visible(cc_hwnd));
        let bar = rect(pill_hwnd);
        assert_eq!((bar.left, bar.top), (before.left, before.top));

        // Bottom-right corner: expanding pushes the window up/left to fit, collapsing must
        // still put the bar back exactly where it was.
        let (bw, bh) = (bar.right - bar.left, bar.bottom - bar.top);
        let (cx, cy) = default_pill_origin(bw, bh, work, 12);
        unsafe {
            let _ = SetWindowPos(
                pill_hwnd,
                None,
                cx,
                cy,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        hud.storage.with_mut(|s| {
            s.pill_logical_pos = [
                (cx as f32 / s.pill.scale).round() as i32,
                (cy as f32 / s.pill.scale).round() as i32,
            ];
        });
        let corner = rect(pill_hwnd);
        hud.show_control_center();
        let pushed = rect(cc_hwnd);
        assert!(
            (pushed.left, pushed.top) != (corner.left, corner.top),
            "the expanded window is pushed away from the corner"
        );
        hud.collapse_to_pill();
        let back = rect(pill_hwnd);
        assert_eq!((back.left, back.top), (corner.left, corner.top));

        // Recording widens the bar in the corner: it stays flush right, and after Stop it is
        // back exactly in the corner; then expand → collapse leaves it there.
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
        hud.collapse_to_pill();
        let again = rect(pill_hwnd);
        assert_eq!(
            (again.left, again.top),
            (idle.left, idle.top),
            "expand then collapse keeps the bar's place"
        );

        // From the tray, the collapsed form comes back as the bar.
        hud.hide_to_tray();
        hud.toggle_or_raise_pill();
        assert!(visible(pill_hwnd) && !visible(cc_hwnd));

        // "—" minimizes whichever form is shown to the taskbar; the tray icon restores it.
        let mut post = PostActions::default();
        post.apply_commands(&[UiCommand::MinimizeWindow]);
        apply_post_actions(&hud.storage, post);
        assert!(unsafe { IsIconic(pill_hwnd).as_bool() }, "bar minimized");
        assert!(!hud.is_shown());
        hud.toggle_or_raise_pill();
        assert!(visible(pill_hwnd) && unsafe { !IsIconic(pill_hwnd).as_bool() });

        hud.show_control_center();
        let mut post = PostActions::default();
        post.apply_commands(&[UiCommand::MinimizeWindow]);
        apply_post_actions(&hud.storage, post);
        assert!(
            unsafe { IsIconic(cc_hwnd).as_bool() },
            "expanded window minimized"
        );
        hud.toggle_or_raise_pill();
        assert!(visible(cc_hwnd) && unsafe { !IsIconic(cc_hwnd).as_bool() });

        // "✕" hides to the tray, not the taskbar.
        let mut post = PostActions::default();
        post.apply_commands(&[UiCommand::CloseWindow]);
        apply_post_actions(&hud.storage, post);
        assert!(!visible(cc_hwnd) && !visible(pill_hwnd));
        hud.collapse_to_pill();

        // Explorer delivers tray callbacks as *sent* messages that never reach GetMessageW;
        // the Control Center wndproc must re-queue them so the runtime pump can route them.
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
        let full_rc = rect_of(cc);
        let meet = solid_window(COLORREF(0x202020), 200, 150, 900, 600, WINDOW_EX_STYLE(0));

        hud.model_mut().dialog = DialogState::CloseTeamsConfirm;
        hud.show_dialog(meet.hwnd.0 as isize);
        hud.invalidate_all();

        let scale = dpi_scale_for_hwnd(cc);
        let alone = rect_of(cc);
        assert!(unsafe { IsWindowVisible(cc).as_bool() });
        assert!(!hud.is_expanded(), "the bar stays the bar");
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

        // Cancel answers it: the window goes away and gets back its own place and size.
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
        assert_eq!(rect_of(cc), full_rc);

        // Asked again, then closed from the taskbar (WM_CLOSE): that is "Cancel" too.
        hud.model_mut().dialog = DialogState::CloseTeamsConfirm;
        hud.show_dialog(meet.hwnd.0 as isize);
        unsafe {
            SendMessageW(cc, WM_CLOSE, None, None);
        }
        assert!(matches!(hud.model().dialog, DialogState::None));
        assert!(!unsafe { IsWindowVisible(cc).as_bool() });
        assert_eq!(rect_of(cc), full_rc);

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
        assert_eq!(rect_of(cc), full_rc);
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
        assert_eq!(rect_of(cc), full_rc);
        hud.show_pill();
        let pill = unsafe { &*hud.storage.inner.get() }.pill.hwnd;
        unsafe {
            let _ = ShowWindow(pill, SW_RESTORE);
        }

        // The gear opens the full window, where the question carries on.
        hud.model_mut().dialog = DialogState::CloseTeamsConfirm;
        hud.show_dialog(meet.hwnd.0 as isize);
        click_bar(&hud, Target::PillSettings);
        assert!(hud.is_expanded(), "the gear expands");
        assert!(unsafe { IsWindowVisible(cc).as_bool() });
        assert!(matches!(hud.model().dialog, DialogState::CloseTeamsConfirm));
        assert!(!hud.model().dialog_fills_window);
        let rc = rect_of(cc);
        assert_eq!(
            (rc.right - rc.left, rc.bottom - rc.top),
            (full_rc.right - full_rc.left, full_rc.bottom - full_rc.top),
            "the full window's own size"
        );

        // With the full window on screen, the dialog shows there, as before.
        let expanded_rc = rect_of(cc);
        hud.show_dialog(meet.hwnd.0 as isize);
        assert!(!hud.model().dialog_fills_window);
        assert_eq!(rect_of(cc), expanded_rc);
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
            .find(|r| r.target == Target::PillPin)
            .expect("pin button")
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
        assert_eq!(hud.model().hover, Some(Target::PillPin));
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn minimized_control_center_gets_no_pip_preview_or_repaints() {
        use windows::Win32::Graphics::Gdi::{GetUpdateRect, ValidateRect};
        use windows::Win32::UI::WindowsAndMessaging::{SW_MINIMIZE, SW_RESTORE};

        let model = UiModel::new_for_test();
        let theme = Theme::dark([0x4C, 0xC2, 0xFF, 0xFF]);
        let mut hud = HudWindowSet::create(model, theme).expect("HudWindowSet::create");
        let cc = hud.main_hwnd();
        hud.model_mut().tab = ControlCenterTab::Present;
        hud.show_control_center();
        assert!(
            hud.is_pip_visible(),
            "Present tab on screen shows the preview"
        );

        unsafe {
            let _ = ShowWindow(cc, SW_MINIMIZE);
        }
        assert!(
            !hud.is_pip_visible(),
            "a minimized Control Center needs no PiP preview"
        );
        let needs_paint = |hud: &mut HudWindowSet| unsafe {
            let _ = ValidateRect(Some(cc), None);
            hud.set_pip_frame(Some(vec![0u8; 240 * 135 * 4]));
            GetUpdateRect(cc, None, false).as_bool()
        };
        assert!(
            !needs_paint(&mut hud),
            "a new PiP frame must not repaint a minimized Control Center"
        );

        unsafe {
            let _ = ShowWindow(cc, SW_RESTORE);
        }
        assert!(hud.is_pip_visible());
        assert!(needs_paint(&mut hud));
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn hidden_control_center_and_switcher_free_their_paint_surfaces() {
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

        hud.show_control_center();
        unsafe {
            let _ = UpdateWindow(cc);
        }
        assert!(has_dib(&hud, SurfaceKind::ControlCenter));
        hud.hide_control_center();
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

    #[test]
    fn the_switcher_opens_to_the_side_that_has_room() {
        let work = (0, 0, 1920, 1032);
        // Down when it fits, whatever is above.
        assert_eq!(switcher_direction(600, (300, 336), work), (false, 732));
        // At the bottom of the screen: up.
        assert_eq!(switcher_direction(600, (980, 1016), work), (true, 1016));
        // Fits neither way: the roomier side, and the list shrinks to it.
        assert_eq!(switcher_direction(900, (400, 436), work), (false, 632));
        assert_eq!(switcher_direction(900, (600, 636), work), (true, 636));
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

    /// Puts the bar at a corner of its work area and opens the switcher from it.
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
    fn the_switcher_unfolds_from_the_bar_and_folds_back_into_it() {
        for (right, bottom) in [(false, false), (true, false), (false, true), (true, true)] {
            let (mut hud, pill, switcher) = hud_with_bar_at(right, bottom);
            let bar = window_rect(pill);
            hud.open_switcher();
            let open = window_rect(switcher);
            let at = format!("right={right} bottom={bottom}");
            assert_eq!(hud.model().switcher_bar_bottom, bottom, "{at}");
            if right {
                assert_eq!(open.right, bar.right, "{at}");
            } else {
                assert_eq!(open.left, bar.left, "{at}");
            }
            if bottom {
                assert_eq!(open.bottom, bar.bottom, "{at}");
            } else {
                assert_eq!(open.top, bar.top, "{at}");
            }
            // One window to look at; the bar stays shown (its taskbar button does not flicker).
            assert_eq!(window_alpha(pill), 0, "{at}");
            assert!(unsafe { IsWindowVisible(pill) }.as_bool());

            // Shorter in the other tab or taller again: the bar's row does not move.
            hud.model_mut().config.privacy.switcher_show_blocked = false;
            hud.invalidate_all();
            let shorter = window_rect(switcher);
            if bottom {
                assert_eq!(shorter.bottom, bar.bottom, "{at}");
            } else {
                assert_eq!(shorter.top, bar.top, "{at}");
            }
            assert_eq!(
                window_alpha(pill),
                0,
                "a refresh keeps the bar out of sight"
            );

            hud.close_switcher();
            assert!(!unsafe { IsWindowVisible(switcher) }.as_bool());
            assert_eq!(window_rect(pill), bar, "{at}");
            assert_eq!(
                window_alpha(pill),
                opacity_alpha(hud.model().pill_opacity()),
                "{at}"
            );
            assert!(!hud.model().switcher_open);
        }
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn dragging_the_open_switcher_takes_the_bar_along() {
        let (mut hud, pill, switcher) = hud_with_bar_at(false, false);
        hud.open_switcher();
        let rc = window_rect(switcher);
        // The grip drags the window; a button and the list do not.
        let hit = |x: i32, y: i32| unsafe {
            let at = LPARAM((((y & 0xFFFF) << 16) | (x & 0xFFFF)) as isize);
            SendMessageW(switcher, WM_NCHITTEST, None, Some(at)).0
        };
        let scale = unsafe { (*hud.storage.inner.get()).switcher.scale };
        let px = |v: f32| (v * scale) as i32;
        assert_eq!(
            hit(rc.left + px(6.0), rc.top + px(18.0)),
            HTCAPTION as isize
        );
        assert_eq!(
            hit(rc.left + px(60.0), rc.top + px(18.0)),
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
            SendMessageW(switcher, WM_EXITSIZEMOVE, None, None);
        }
        hud.close_switcher();
        let bar = window_rect(pill);
        // The bar's place is kept in logical units: a physical pixel may be rounded off.
        assert!((bar.left - rc.left - 60).abs() <= 1 && (bar.top - rc.top - 24).abs() <= 1);
        assert_eq!(
            hud.model().config.general.pill_position,
            hud.pill_logical_position()
        );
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
        hud.close_switcher();
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn the_switcher_stays_whole_with_the_bar_in_the_tray() {
        let (mut hud, pill, switcher) = hud_with_bar_at(true, true);
        hud.hide_to_tray();
        hud.open_switcher();
        assert!(unsafe { IsWindowVisible(switcher) }.as_bool());
        assert!(!unsafe { IsWindowVisible(pill) }.as_bool());
        hud.close_switcher();
        assert!(
            !unsafe { IsWindowVisible(pill) }.as_bool(),
            "back to the tray, as before"
        );
        hud.show_pill();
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
        let (cc_hwnd, btn) = {
            let s = unsafe { &*hud.storage.inner.get() };
            let btn = s
                .layout_rects_for_hwnd(SurfaceKind::ControlCenter)
                .into_iter()
                .find(|r| r.target == Target::DisplayChooseCurtainStyle)
                .expect("curtain style pick list")
                .rect;
            (s.cc.hwnd, btn)
        };
        let lp = LPARAM(
            (((btn.y + 4.0) as i32 & 0xFFFF) << 16) as isize
                | ((btn.x + 4.0) as i32 & 0xFFFF) as isize,
        );
        unsafe {
            SendMessageW(cc_hwnd, WM_LBUTTONDOWN, None, Some(lp));
            SendMessageW(cc_hwnd, WM_LBUTTONUP, None, Some(lp));
        }
        let open = unsafe { (*hud.storage.inner.get()).active_menu.is_some() };
        assert!(open, "the list opens");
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
        let (pill, cc, gear) = {
            let s = unsafe { &*hud.storage.inner.get() };
            let gear = s
                .layout_rects_for_hwnd(SurfaceKind::FloatingPill)
                .into_iter()
                .find(|r| r.target == Target::PillSettings)
                .expect("gear")
                .rect;
            (s.pill.hwnd, s.cc.hwnd, gear)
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
        assert!(
            cmds.contains(&UiCommand::ToggleExpanded),
            "the gear asks to expand: {cmds:?}"
        );
        assert!(cc_on_screen(cc), "the settings window is shown");
        assert!(
            !unsafe { IsWindowVisible(pill).as_bool() },
            "the bar gives way"
        );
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
        // As in the live app: pinned and see-through.
        model.config.general.pill_pinned = true;
        model.config.general.pill_opacity = 85;
        let theme = Theme::dark([0x4C, 0xC2, 0xFF, 0xFF]);
        let mut hud = HudWindowSet::create(model, theme).expect("HudWindowSet::create");
        hud.show_pill();
        hud.set_pill_pinned(true);
        pump(300);
        let (pill, cc, gear) = {
            let s = unsafe { &*hud.storage.inner.get() };
            let gear = s
                .layout_rects_for_hwnd(SurfaceKind::FloatingPill)
                .into_iter()
                .find(|r| r.target == Target::PillSettings)
                .expect("gear")
                .rect;
            (s.pill.hwnd, s.cc.hwnd, gear)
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
        assert!(cc_on_screen(cc), "the settings window stays open: {cmds:?}");
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn dragging_the_opacity_slider_previews_it_on_the_bar_only() {
        fn hud_cc_scale(hud: &HudWindowSet) -> f32 {
            unsafe { (*hud.storage.inner.get()).cc.scale }
        }
        use windows::Win32::Graphics::Gdi::{CreateRectRgn, DeleteObject, GetWindowRgn, ERROR};
        let model = UiModel::new_for_test();
        let theme = Theme::dark([0x4C, 0xC2, 0xFF, 0xFF]);
        let mut hud = HudWindowSet::create(model, theme).expect("HudWindowSet::create");
        hud.show_control_center();
        hud.model_mut().tab = crate::model::ControlCenterTab::Display;
        let (cc_hwnd, pill_hwnd, slider) = {
            let s = unsafe { &*hud.storage.inner.get() };
            let slider = s
                .layout_rects_for_hwnd(SurfaceKind::ControlCenter)
                .into_iter()
                .find(|r| r.target == Target::DisplayPillOpacitySlider)
                .expect("opacity slider rect");
            (s.cc.hwnd, s.pill.hwnd, slider.rect)
        };
        let lp = |x: f32, y: f32| {
            let (x, y) = (x as i32, y as i32);
            LPARAM(((y & 0xFFFF) << 16) as isize | (x & 0xFFFF) as isize)
        };
        let alpha = |hwnd: HWND| unsafe {
            let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            if ex & WS_EX_LAYERED.0 == 0 {
                return 255u8;
            }
            let mut a = 0u8;
            let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS(0);
            let _ = GetLayeredWindowAttributes(hwnd, None, Some(&mut a), Some(&mut flags));
            a
        };
        let has_region = |hwnd: HWND| unsafe {
            let probe = CreateRectRgn(0, 0, 0, 0);
            let kind = GetWindowRgn(hwnd, probe);
            let _ = DeleteObject(probe.into());
            kind.0 != ERROR
        };
        assert!(!unsafe { IsWindowVisible(pill_hwnd) }.as_bool());
        let y = slider.y + slider.height / 2.0;
        unsafe {
            SendMessageW(cc_hwnd, WM_LBUTTONDOWN, None, Some(lp(slider.x + 1.0, y)));
        }
        // The real bar sits over the header at the dragged value; the settings stay solid.
        unsafe {
            assert!(IsWindowVisible(pill_hwnd).as_bool(), "the bar is shown");
            let mut bar = RECT::default();
            let _ = GetWindowRect(pill_hwnd, &mut bar);
            let mut origin = POINT { x: 0, y: 0 };
            let _ = ClientToScreen(cc_hwnd, &mut origin);
            let header_h = (TITLEBAR_HEIGHT * hud_cc_scale(&hud)).round() as i32;
            assert_eq!(bar.left, origin.x, "at the header's start");
            assert!(
                bar.top >= origin.y && bar.bottom <= origin.y + header_h,
                "within the header: bar {}..{}, header {}..{}",
                bar.top,
                bar.bottom,
                origin.y,
                origin.y + header_h
            );
        }
        assert_eq!(
            alpha(pill_hwnd),
            opacity_alpha(30),
            "the bar shows the value at once"
        );
        assert_eq!(alpha(cc_hwnd), 255, "the settings stay solid");
        assert!(has_region(cc_hwnd), "the header is cut out of the window");
        unsafe {
            SendMessageW(
                cc_hwnd,
                WM_MOUSEMOVE,
                None,
                Some(lp(slider.x + slider.width / 2.0, y)),
            );
        }
        let mid = alpha(pill_hwnd);
        assert!(
            mid > opacity_alpha(30) && mid < 255,
            "follows the pointer: {mid}"
        );
        unsafe {
            SendMessageW(
                cc_hwnd,
                WM_LBUTTONUP,
                None,
                Some(lp(slider.x + slider.width / 2.0, y)),
            );
        }
        assert!(
            !unsafe { IsWindowVisible(pill_hwnd) }.as_bool(),
            "back to one window"
        );
        assert!(!has_region(cc_hwnd), "the header is back");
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

        // Exercise PiP visibility, pill position, show/hide, and real WM_PAINT + WM_GETMINMAXINFO + Alt-chord recording.
        assert!(!hud.is_pip_visible());
        let pos = hud.pill_logical_position();
        assert!(pos[0] >= 0 && pos[1] >= 0);
        hud.show_pill();
        hud.show_control_center();
        assert!(hud.is_pip_visible());
        hud.set_pip_frame(Some(vec![128u8; 240 * 135 * 4]));

        // Trigger real WM_PAINT on Control Center & Pill (verifies DibSurface clear + redraw + blit).
        unsafe {
            use windows::Win32::Graphics::Gdi::UpdateWindow;
            let _ = UpdateWindow(cc_hwnd);
            let pill_hwnd = hwnds.iter().copied().find(|&h| h != cc_hwnd).unwrap();
            let _ = UpdateWindow(pill_hwnd);
        }

        // Verify WM_GETMINMAXINFO enforces at least 480x400 logical px scaled by DPI.
        let mut mmi = MINMAXINFO::default();
        unsafe {
            SendMessageW(
                cc_hwnd,
                WM_GETMINMAXINFO,
                None,
                Some(LPARAM(&raw mut mmi as isize)),
            );
        }
        let scale = dpi_scale_for_hwnd(cc_hwnd);
        // Width is pinned to the bar's; only the height can be dragged.
        let bar_w = (control_center_logical_width(hud.model()) * scale).round() as i32;
        assert_eq!(mmi.ptMinTrackSize.x, bar_w);
        assert_eq!(mmi.ptMaxTrackSize.x, bar_w);
        assert!(mmi.ptMinTrackSize.y >= (400.0 * scale).round() as i32);

        // Verify WM_NCHITTEST returns HTCAPTION in titlebar drag region and HTCLIENT on Close button.
        let mut cc_rc = RECT::default();
        unsafe {
            GetWindowRect(cc_hwnd, &mut cc_rc).expect("GetWindowRect");
        }
        let header_y = cc_rc.top + (22.0 * scale).round() as i32;
        let drag_lparam =
            LPARAM(((header_y & 0xFFFF) << 16) as isize | ((cc_rc.right - 40) & 0xFFFF) as isize);
        let drag_hit = unsafe { SendMessageW(cc_hwnd, WM_NCHITTEST, None, Some(drag_lparam)) };
        assert_eq!(drag_hit.0, HTCAPTION as isize, "empty header space drags");
        let chip_x = cc_rc.left + (100.0 * scale).round() as i32;
        let chip_lparam = LPARAM(((header_y & 0xFFFF) << 16) as isize | (chip_x & 0xFFFF) as isize);
        let chip_hit = unsafe { SendMessageW(cc_hwnd, WM_NCHITTEST, None, Some(chip_lparam)) };
        assert_eq!(
            chip_hit.0, HTCLIENT as isize,
            "header buttons are clickable"
        );

        // Verify Alt-chord recording via WM_SYSKEYDOWN emits UiCommand::RebindHotkey.
        let _ = hud.drain_commands();
        hud.model_mut().recorder.action_id = Some("toggle_freeze".to_string());
        let syskey_lp = LPARAM(1 << 29); // Alt context bit
        unsafe {
            SendMessageW(
                cc_hwnd,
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
        hud.hide_control_center();
        assert!(!hud.is_pip_visible());

        // Pin/unpin toggles WS_EX_TOPMOST on Floating Pill, and hide_pill/toggle_or_raise_pill toggle visibility.
        let pill_hwnd = hwnds.iter().copied().find(|&h| h != cc_hwnd).unwrap();
        // The window was expanded above; collapse it so the tray brings back the bar.
        hud.collapse_to_pill();
        assert!(hud.is_pill_visible());
        hud.set_pill_pinned(false);
        let ex_unpinned = unsafe { GetWindowLongW(pill_hwnd, GWL_EXSTYLE) as u32 };
        assert_eq!(ex_unpinned & WS_EX_TOPMOST.0, 0);
        hud.set_pill_pinned(true);
        let ex_pinned = unsafe { GetWindowLongW(pill_hwnd, GWL_EXSTYLE) as u32 };
        assert_ne!(ex_pinned & WS_EX_TOPMOST.0, 0);

        hud.hide_pill();
        assert!(!hud.is_pill_visible());
        hud.toggle_or_raise_pill();
        assert!(hud.is_pill_visible());
        hud.toggle_or_raise_pill();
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
        hud.show_control_center();
        assert_eq!(
            affinity_of(cc_hwnd),
            0,
            "deferred WDA_NONE must be applied when the window is shown"
        );
        hud.hide_control_center();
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
