use std::cell::{Cell, RefCell, UnsafeCell};
use std::collections::VecDeque;
use std::ffi::c_void;
use std::rc::Rc;
use std::time::{Duration, Instant};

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
    GetForegroundWindow, GetWindow, GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId,
    IsIconic, IsWindow, IsWindowVisible, PostMessageW, SendMessageW, SetForegroundWindow,
    SetLayeredWindowAttributes, SetWindowLongPtrW, SetWindowPos, ShowWindow, GWLP_USERDATA,
    GW_OWNER, HICON, HTCAPTION, HTCLIENT, HWND_TOPMOST, ICON_BIG, ICON_SMALL, LWA_ALPHA,
    MA_NOACTIVATE, SC_MINIMIZE, SC_RESTORE, SIZE_RESTORED, SM_CXICON, SM_CXSMICON, SWP_NOACTIVATE,
    SWP_NOZORDER, SWP_SHOWWINDOW, SW_HIDE, SW_MINIMIZE, SW_RESTORE, SW_SHOW, SW_SHOWMINNOACTIVE,
    SW_SHOWNOACTIVATE, WA_INACTIVE, WINDOWPOS, WM_ACTIVATE, WM_ACTIVATEAPP, WM_APP,
    WM_CAPTURECHANGED, WM_CHAR, WM_CLOSE, WM_CONTEXTMENU, WM_DPICHANGED,
    WM_DWMCOLORIZATIONCOLORCHANGED, WM_ERASEBKGND, WM_IME_COMPOSITION, WM_IME_ENDCOMPOSITION,
    WM_IME_STARTCOMPOSITION, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE,
    WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCCALCSIZE, WM_NCDESTROY, WM_NCHITTEST, WM_PAINT, WM_RBUTTONUP,
    WM_SETICON, WM_SETTINGCHANGE, WM_SHOWWINDOW, WM_SIZE, WM_SYSCHAR, WM_SYSCOMMAND, WM_SYSKEYDOWN,
    WM_WINDOWPOSCHANGING, WNDCLASS_STYLES, WS_CAPTION, WS_EX_APPWINDOW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_MINIMIZEBOX,
    WS_OVERLAPPED, WS_POPUP, WS_THICKFRAME,
};

use crate::gfx::{style_acrylic_popup, style_mica_alt_window, DibSurface};
use crate::layout::{
    compute_control_center_layout, compute_control_center_max_scroll,
    compute_preview_flyout_layout, compute_switcher_layout, fit_preview_flyout, hit_test,
    LayoutRect, DIALOG_ALONE_SIZE, SWITCHER_ROW_H, TITLEBAR_HEIGHT,
};
use crate::menu::{
    app_hinstance, dpi_scale_for_hwnd, lparam_xy, monitor_work_and_scale_at,
    monitor_work_and_scale_for_hwnd, primary_monitor_work_and_scale, register_class_once,
    to_wide_nul, AcrylicMenu, MenuAction, MenuItem,
};
use crate::model::{DialogState, SwitcherMode, Target, UiCommand, UiEvent, UiModel};
use crate::paint::{
    paint_dialog_alone, paint_preview_flyout, paint_quick_switcher, paint_tooltip, tooltip_size,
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

/// Registered Win32 class name for the main window (used for single-instance wake).
pub const MAIN_WINDOW_CLASS: &str = "ShareStage.QuickSwitcher";
const HINT_CLASS: &str = "ShareStage.Hint";
const PREVIEW_CLASS: &str = "ShareStage.PreviewFlyout";

const WM_APP_MENU_ACTION: u32 = WM_APP + 11;

/// A click on the app's own taskbar button or tray icon first counts as a click outside and
/// puts the open window away; the click itself, arriving within this time, must not open it
/// again.
const SAME_CLICK: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SurfaceKind {
    /// A question shown on its own (see [`show_dialog_alone`]).
    ControlCenter,
    /// The name of the icon button under the pointer.
    Hint,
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

struct HudShared {
    model: UiModel,
    theme: Theme,
    pending_commands: Vec<UiCommand>,
    queued_menu_actions: Rc<RefCell<VecDeque<MenuAction>>>,
    active_menu: Option<AcrylicMenu>,
    cc: WindowSlot,
    hint: WindowSlot,
    switcher: WindowSlot,
    preview: WindowSlot,
    /// The switcher row's live image in the preview flyout.
    preview_thumb: ThumbSlot,
    /// The recorded window's live image in the switcher's Record tab.
    switcher_thumb: ThumbSlot,
    /// What the preview flyout shows: the window's title and its image's state.
    preview_content: Option<(String, PreviewState)>,
    /// The flyout's image and caption boxes (client px) as last placed: smaller than full
    /// size when there is not enough room beside the switcher.
    preview_boxes: (RectF, RectF),
    switcher_thumb_state: Option<PreviewState>,
    /// The `(source, rect)` each slot was last asked to show; with an `Unavailable` result
    /// it stops a frequently repainted surface from re-registering on every paint.
    preview_thumb_want: Option<(HWND, RECT)>,
    switcher_thumb_want: Option<(HWND, RECT)>,
    /// A question is shown on its own (see [`show_dialog_alone`]).
    cc_dialog_alone: bool,
    app_icons: Vec<HICON>,
    /// Other ShareStage windows with a taskbar button of their own (the Meet window), which
    /// carry the same icons and get them again whenever the icons are made anew.
    icon_guests: Vec<HWND>,
    suppress_syschar: bool,
    /// Wanted `WDA_EXCLUDEFROMCAPTURE` state; hidden windows pick it up when next shown.
    capture_excluded: bool,
    /// When a click outside last put the main window away (see [`SAME_CLICK`]).
    clicked_away: Option<Instant>,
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
    invalidate_hint: bool,
    invalidate_switcher: bool,
    close_control_center: bool,
    open_control_center: bool,
    open_switcher: bool,
    open_record_switcher: bool,
    close_switcher: bool,
    /// With `close_switcher`: because something else was clicked.
    clicked_away: bool,
    show_dialog: bool,
    sync_hint: bool,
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
    fn slot(&self, kind: SurfaceKind) -> &WindowSlot {
        match kind {
            SurfaceKind::ControlCenter => &self.cc,
            SurfaceKind::Hint => &self.hint,
            SurfaceKind::QuickSwitcher => &self.switcher,
            SurfaceKind::PreviewFlyout => &self.preview,
        }
    }

    fn slot_mut(&mut self, kind: SurfaceKind) -> &mut WindowSlot {
        match kind {
            SurfaceKind::ControlCenter => &mut self.cc,
            SurfaceKind::Hint => &mut self.hint,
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
            SurfaceKind::QuickSwitcher => compute_switcher_layout(&self.model, scale).2,
            SurfaceKind::Hint | SurfaceKind::PreviewFlyout => Vec::new(),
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
        let switcher_thumb_state = self.switcher_thumb_state;
        let rects = self.layout_rects_for(kind, w as f32, h as f32);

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
        let (model, theme) = (&self.model, &self.theme);
        let slot = match kind {
            SurfaceKind::ControlCenter => &mut self.cc,
            SurfaceKind::Hint => &mut self.hint,
            SurfaceKind::QuickSwitcher => &mut self.switcher,
            SurfaceKind::PreviewFlyout => &mut self.preview,
        };
        let Some(dib) = slot.dib.as_mut() else {
            return;
        };

        // Rule #3: ALWAYS clear_transparent() + full redraw before blit_to_hdc() (which swaps R<->B).
        dib.clear_transparent();
        let Some(mut pm) = dib.pixmap_mut() else {
            return;
        };

        match kind {
            SurfaceKind::ControlCenter => {
                paint_dialog_alone(&mut pm, model, &rects, theme, scale);
            }
            SurfaceKind::Hint => {
                if let Some(tip) = model.button_hint() {
                    paint_tooltip(&mut pm, &tip, theme, has_backdrop, scale);
                }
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
        let prev_hover = self.model.hover;
        let prev_switcher_mode = self.model.switcher_mode;
        let is_move = matches!(ev, UiEvent::MouseMove(..));
        let rects = self.layout_rects_for_hwnd(kind);
        let cmds = self.model.handle(ev, &rects);
        // A move inside the same target changes nothing on screen: skip the repaint, which
        // otherwise ran for every pixel the mouse crossed.
        if is_move
            && cmds.is_empty()
            && self.model.hover == prev_hover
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
            SurfaceKind::ControlCenter => post.invalidate_cc = true,
            SurfaceKind::QuickSwitcher => {
                self.clamp_settings_scroll();
                post.invalidate_switcher = true;
                post.sync_switcher_size = true;
                if self.model.hover != prev_hover {
                    post.sync_hint = true;
                    post.invalidate_hint = true;
                }
            }
            SurfaceKind::Hint => post.invalidate_hint = true,
            SurfaceKind::PreviewFlyout => {}
        }
    }
}

/// Owns the four ShareStage Win32 HUD windows: the main window with its three tabs (Acrylic),
/// the hover hint of its icon buttons, the window list's Preview Flyout (Acrylic), and a window
/// for a question shown on its own (Mica Alt), which also owns the tray icon and the hotkeys.
pub struct HudWindowSet {
    storage: Rc<HudStorage>,
}

impl HudWindowSet {
    /// Creates all four ShareStage HUD windows (initially hidden) with `WDA_EXCLUDEFROMCAPTURE`
    /// and Windows 11 DWM Mica Alt / Acrylic attributes applied.
    pub fn create(model: UiModel, theme: Theme) -> windows::core::Result<Self> {
        register_class_once(CONTROL_CENTER_CLASS, WNDCLASS_STYLES(0), Some(hud_wndproc))?;
        register_class_once(HINT_CLASS, WNDCLASS_STYLES(0), Some(hud_wndproc))?;
        register_class_once(MAIN_WINDOW_CLASS, WNDCLASS_STYLES(0), Some(hud_wndproc))?;
        register_class_once(PREVIEW_CLASS, WNDCLASS_STYLES(0), Some(hud_wndproc))?;

        let (work, scale) = primary_monitor_work_and_scale();
        let queued_menu_actions = Rc::new(RefCell::new(VecDeque::new()));

        let storage = Rc::new(HudStorage {
            inner: UnsafeCell::new(HudShared {
                model,
                theme,
                pending_commands: Vec::new(),
                queued_menu_actions,
                active_menu: None,
                cc: WindowSlot::new(scale),
                hint: WindowSlot::new(scale),
                switcher: WindowSlot::new(scale),
                preview: WindowSlot::new(scale),
                preview_thumb: ThumbSlot::default(),
                switcher_thumb: ThumbSlot::default(),
                preview_content: None,
                preview_boxes: {
                    let (_, _, image, caption) = compute_preview_flyout_layout(scale);
                    (image, caption)
                },
                switcher_thumb_state: None,
                preview_thumb_want: None,
                switcher_thumb_want: None,
                cc_dialog_alone: false,
                app_icons: Vec::new(),
                icon_guests: Vec::new(),
                suppress_syschar: false,
                capture_excluded: false,
                clicked_away: None,
            }),
            in_mut: Cell::new(false),
        });

        let mut created_hwnds: Vec<HWND> = Vec::with_capacity(4);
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

            // 2. The hover hint: Acrylic, topmost, toolwindow, no-activate. Unowned, like the
            //    main window's preview flyout: Windows hides owned popups while their owner is
            //    minimized and re-shows them on restore, bypassing `UiModel`.
            let hint_class_w = to_wide_nul(HINT_CLASS);
            let hint_hwnd = unsafe {
                CreateWindowExW(
                    WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                    PCWSTR(hint_class_w.as_ptr()),
                    PCWSTR(empty_title.as_ptr()),
                    WS_POPUP,
                    work.0,
                    work.1,
                    1,
                    1,
                    None,
                    None,
                    Some(hinst),
                    None,
                )?
            };
            created_hwnds.push(hint_hwnd);
            attach_tag(hint_hwnd, Rc::clone(&storage), SurfaceKind::Hint);
            win_platform::set_exclude_from_capture(hint_hwnd.0 as isize, exclude_from_capture)?;
            let hint_has_acrylic = style_acrylic_popup(hint_hwnd, theme.is_dark);

            // 3. The main window: Acrylic, topmost, with the app's taskbar button. Unowned:
            //    it must not come and go with the window for a question on its own.
            let (sw_w, sw_h) = {
                let s = unsafe { &*storage.inner.get() };
                let (w, h, _) = compute_switcher_layout(&s.model, scale);
                (w.round() as i32, h.round() as i32)
            };
            let sw_x = work.0 + (work_w - sw_w) / 2;
            let sw_y = work.1 + (work_h - sw_h) / 2;
            let sw_class_w = to_wide_nul(MAIN_WINDOW_CLASS);
            let sw_hwnd = unsafe {
                CreateWindowExW(
                    WS_EX_TOPMOST | WS_EX_APPWINDOW,
                    PCWSTR(sw_class_w.as_ptr()),
                    PCWSTR(cc_title_w.as_ptr()),
                    WS_POPUP | WS_MINIMIZEBOX,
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

            // 4. Preview flyout beside the switcher: Acrylic, topmost, toolwindow; it never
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

                s.hint.hwnd = hint_hwnd;
                s.hint.has_backdrop = hint_has_acrylic;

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
        let mut out = Vec::with_capacity(5);
        for hwnd in [
            s.cc.hwnd,
            s.hint.hwnd,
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

    /// `true` when the main window is on screen.
    pub fn is_shown(&self) -> bool {
        main_shown(&self.storage)
    }

    /// Hides the main window to the tray, its taskbar button included.
    pub fn hide_to_tray(&mut self) {
        hide_main(&self.storage);
    }

    /// Tray icon click: hides the main window, or opens it.
    pub fn toggle_main(&mut self) {
        if main_shown(&self.storage) {
            hide_main(&self.storage);
        } else if !take_same_click(&self.storage) {
            open_main_from_outside(&self.storage);
        }
    }

    /// Opens the main window on its Windows tab, centred, or turns to it when it is open.
    pub fn open_switcher(&mut self) {
        self.open_switcher_in_mode(SwitcherMode::Present);
    }

    /// Opens the main window on the Windows or the Record tab, or turns to it when it is open.
    pub fn open_switcher_in_mode(&mut self, mode: SwitcherMode) {
        open_main_window(&self.storage, MainTab::List(mode));
    }

    /// Puts the main window away, down to its taskbar button.
    pub fn close_switcher(&mut self) {
        fold_main_window(&self.storage, Fold::Taskbar);
    }

    /// Invalidates all HUD surfaces so the next `WM_PAINT` redraws from the latest `UiModel`.
    pub fn invalidate_all(&self) {
        end_dialog_alone_if_closed(&self.storage);
        let (hwnds, switcher) = {
            let s = unsafe { &mut *self.storage.inner.get() };
            s.clamp_settings_scroll();
            ([s.cc.hwnd, s.hint.hwnd, s.switcher.hwnd], s.switcher.hwnd)
        };
        if on_screen(switcher) {
            sync_switcher_size(&self.storage);
        }
        // The window list or a filter may have changed which window sits in the row.
        sync_switcher_preview(&self.storage);
        // The button under the pointer may be gone, or be named differently now.
        sync_hint(&self.storage);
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
                [s.cc.hwnd, s.hint.hwnd, s.switcher.hwnd, s.preview.hwnd]
            })
            .unwrap_or_default();
        for hwnd in hwnds {
            if !hwnd.is_invalid()
                && unsafe { IsWindow(Some(hwnd)).as_bool() }
                && (exclude || on_screen(hwnd))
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
                    ],
                    [s.preview.hwnd, s.hint.hwnd, s.switcher.hwnd, s.cc.hwnd],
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

/// `true` while the user can see `hwnd` (Windows also calls a minimized window "visible").
fn on_screen(hwnd: HWND) -> bool {
    !hwnd.is_invalid() && unsafe { IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool() }
}

fn hide_window(hwnd: HWND) {
    if !hwnd.is_invalid() && unsafe { IsWindowVisible(hwnd).as_bool() } {
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    }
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

/// Shows the open dialog alone: a window the size of its card, centred over `anchor`. While
/// the main window is open the dialog shows there instead.
fn show_dialog_alone(storage: &Rc<HudStorage>, anchor: HWND) {
    let (cc, sw, alone, main_open) = unsafe {
        let s = &*storage.inner.get();
        (
            s.cc.hwnd,
            s.switcher.hwnd,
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
        let (work, _) = main_window_screen(storage);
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

/// `true` when the main window is on screen.
fn main_shown(storage: &Rc<HudStorage>) -> bool {
    unsafe { (*storage.inner.get()).model.switcher_open }
}

/// Whether the click being handled is the one that just put the main window away.
fn take_same_click(storage: &Rc<HudStorage>) -> bool {
    storage
        .with_mut(|s| s.clicked_away.take())
        .flatten()
        .is_some_and(|at| at.elapsed() < SAME_CLICK)
}

/// Hides the main window to the tray, its taskbar button included.
fn hide_main(storage: &Rc<HudStorage>) {
    cancel_dialog_alone(storage);
    fold_main_window(storage, Fold::Tray);
    // Already down at its taskbar button: that goes too.
    hide_window(unsafe { (*storage.inner.get()).switcher.hwnd });
}

/// Opens the main window for someone who just opened the app (its taskbar button, its tray
/// icon, or starting it again), and has the app list the windows anew.
fn open_main_from_outside(storage: &Rc<HudStorage>) {
    open_main_window(storage, MainTab::List(SwitcherMode::Present));
    storage.with_mut(|s| s.pending_commands.push(UiCommand::OpenSwitcher));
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
    let (sw_hwnd, hint_hwnd) = storage
        .with_mut(|s| {
            s.clicked_away = None;
            let m = &mut s.model;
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
            (s.switcher.hwnd, s.hint.hwnd)
        })
        .unwrap_or_default();
    // A question shown alone was dismissed, or carries on in the main window.
    end_dialog_alone(storage);
    hide_window(hint_hwnd);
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

/// Shows the main window centred on its screen, laid out for it.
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
        if IsIconic(sw_hwnd).as_bool() {
            apply_capture_affinity(sw_hwnd, (*storage.inner.get()).capture_excluded);
            let _ = ShowWindow(sw_hwnd, SW_SHOWNOACTIVATE);
        }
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
}

/// How the main window goes away.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fold {
    /// Asked for in the window itself: minimized, and the app under it gets the keyboard.
    Taskbar,
    /// Something else was clicked: minimized, leaving the focus where the click put it.
    ClickedAway,
    /// Hidden, its taskbar button included.
    Tray,
}

/// Puts the open main window away. Nothing of it stays on screen.
fn fold_main_window(storage: &Rc<HudStorage>, how: Fold) {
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
            s.model.output_notice = None;
            s.model.hover = None;
            s.model.pressed = None;
            s.model.switcher_open = false;
            s.clicked_away = (how == Fold::ClickedAway).then(Instant::now);
            Some(s.switcher.hwnd)
        })
        .flatten();
    let Some(sw_hwnd) = folded else {
        return;
    };
    let cmd = match how {
        Fold::Tray => SW_HIDE,
        // Minimizing the active window hands the keyboard to the app under it.
        Fold::Taskbar if unsafe { GetForegroundWindow() } == sw_hwnd => SW_MINIMIZE,
        Fold::Taskbar | Fold::ClickedAway => SW_SHOWMINNOACTIVE,
    };
    unsafe {
        let _ = ShowWindow(sw_hwnd, cmd);
    }
    // Its paint surface is several MB; every WM_PAINT redraws fully, so the next opening
    // allocates a fresh one.
    storage.with_mut(|s| s.switcher.dib = None);
    // The flyouts and the Record tab thumbnail go with the main window.
    sync_switcher_preview(storage);
    sync_record_thumb(storage);
    sync_hint(storage);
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

/// Shows the name of the icon button under the pointer beside it, or hides it.
fn sync_hint(storage: &Rc<HudStorage>) {
    let (sw_hwnd, hint_hwnd, scale, hint) = {
        let s = unsafe { &*storage.inner.get() };
        let hint = s.model.button_hint().zip(s.model.hover);
        // The button itself: it may be gone since the pointer came over it.
        let hint = hint.and_then(|(text, target)| {
            let btn = compute_switcher_layout(&s.model, s.switcher.scale)
                .2
                .into_iter()
                .find(|r| r.target == target && r.rect.height > 0.0)?;
            Some((text, btn.rect))
        });
        (s.switcher.hwnd, s.hint.hwnd, s.switcher.scale, hint)
    };
    if hint_hwnd.is_invalid() {
        return;
    }
    let mut win = RECT::default();
    let placed =
        hint.filter(|_| on_screen(sw_hwnd) && unsafe { GetWindowRect(sw_hwnd, &mut win) }.is_ok());
    let Some((text, btn)) = placed else {
        hide_window(hint_hwnd);
        return;
    };
    let (work, _) = monitor_work_and_scale_for_hwnd(sw_hwnd);
    let gap = (3.0 * scale).round() as i32;
    let (w, h) = tooltip_size(&text, scale);
    let (w, h) = (w as i32, h as i32);
    // Centred under the button; over it near the window's bottom edge.
    let under = win.top + (btn.y + btn.height).round() as i32 + gap;
    let y = if under + h <= win.bottom.min(work.3) {
        under
    } else {
        win.top + btn.y.round() as i32 - gap - h
    };
    let mid_x = win.left + (btn.x + btn.width / 2.0).round() as i32;
    let (x, y) = clamp_rect_origin(mid_x - w / 2, y, w, h, work);
    storage.with_mut(|s| s.hint.scale = scale);
    unsafe {
        let _ = SetWindowPos(
            hint_hwnd,
            Some(HWND_TOPMOST),
            x,
            y,
            w,
            h,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        let _ = InvalidateRect(Some(hint_hwnd), None, false);
    }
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
    let switcher_open = on_screen(sw_hwnd);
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
    let visible = visible && on_screen(sw_hwnd);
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
    let (hwnd, main, scale, guests) = {
        let s = unsafe { &*storage.inner.get() };
        (
            s.cc.hwnd,
            s.switcher.hwnd,
            s.cc.scale,
            s.icon_guests.clone(),
        )
    };
    if hwnd.is_invalid() {
        return;
    }
    let dpi = (scale * 96.0).round().max(96.0) as u32;
    let mut fresh = Vec::with_capacity(2);
    for (which, metric) in [(ICON_SMALL, SM_CXSMICON), (ICON_BIG, SM_CXICON)] {
        let sz = unsafe { GetSystemMetricsForDpi(metric, dpi) }.max(16) as u32;
        if let Some(icon) = create_sharestage_hicon(sz) {
            // Every window with a taskbar button of its own needs the icon.
            for target in [hwnd, main].into_iter().chain(guests.iter().copied()) {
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
    let (cc, hint, switcher, preview) = {
        let mut out = (
            HWND::default(),
            HWND::default(),
            HWND::default(),
            HWND::default(),
        );
        storage.with_mut(|s| {
            s.theme = new_theme;
            out = (s.cc.hwnd, s.hint.hwnd, s.switcher.hwnd, s.preview.hwnd);
        });
        out
    };
    let cc_mica = (!cc.is_invalid()).then(|| style_mica_alt_window(cc, new_theme.is_dark));
    let hint_ac = (!hint.is_invalid()).then(|| style_acrylic_popup(hint, new_theme.is_dark));
    let sw_ac = (!switcher.is_invalid()).then(|| style_acrylic_popup(switcher, new_theme.is_dark));
    let pv_ac = (!preview.is_invalid()).then(|| style_acrylic_popup(preview, new_theme.is_dark));

    storage.with_mut(|s| {
        if let Some(v) = cc_mica {
            s.cc.has_backdrop = v;
        }
        if let Some(v) = hint_ac {
            s.hint.has_backdrop = v;
        }
        if let Some(v) = sw_ac {
            s.switcher.has_backdrop = v;
        }
        if let Some(v) = pv_ac {
            s.preview.has_backdrop = v;
        }
    });
    reload_control_center_icons(storage);

    for hwnd in [cc, hint, switcher, preview] {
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

    // "✕" goes straight to the tray.
    if post.close_control_center {
        hide_main(storage);
    } else if post.close_switcher {
        let how = if post.clicked_away {
            Fold::ClickedAway
        } else {
            Fold::Taskbar
        };
        fold_main_window(storage, how);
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
    if post.sync_hint {
        sync_hint(storage);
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

    let (cc, hint, switcher) = {
        let s = unsafe { &*storage.inner.get() };
        (s.cc.hwnd, s.hint.hwnd, s.switcher.hwnd)
    };
    for (flag, hwnd) in [
        (post.invalidate_cc, cc),
        (post.invalidate_hint, hint),
        (post.invalidate_switcher, switcher),
    ] {
        if flag && !hwnd.is_invalid() && unsafe { IsWindow(Some(hwnd)).as_bool() } {
            unsafe {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
        }
    }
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
    if kind == SurfaceKind::QuickSwitcher && msg != 0 && msg == win_platform::wake_message() {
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
        WM_MOUSEACTIVATE if matches!(kind, SurfaceKind::Hint | SurfaceKind::PreviewFlyout) => {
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
            if kind == SurfaceKind::QuickSwitcher {
                sync_record_thumb(&storage);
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
                SurfaceKind::Hint => {
                    storage.with_mut(|s| s.hint.dib = None);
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
        // A hidden window frees its paint surface; every WM_PAINT redraws fully, so the next
        // show allocates a fresh one (the main window: see `fold_main_window`).
        WM_SHOWWINDOW
            if wp.0 == 0
                && matches!(
                    kind,
                    SurfaceKind::ControlCenter | SurfaceKind::PreviewFlyout
                ) =>
        {
            storage.with_mut(|s| s.slot_mut(kind).dib = None);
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
                    post.clicked_away = true;
                }
            }
            apply_post_actions(&storage, post);
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        // Another app was clicked while one of the main window's own menus had the focus.
        WM_ACTIVATEAPP if kind == SurfaceKind::QuickSwitcher && wp.0 == 0 => {
            if !stays_open_beside(&storage, HWND::default()) {
                fold_main_window(&storage, Fold::ClickedAway);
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
        // The taskbar button. Its click comes just after the main window went away because of
        // it: that click was meant to put it away.
        WM_SYSCOMMAND
            if kind == SurfaceKind::QuickSwitcher
                && matches!(wp.0 as u32 & 0xFFF0, SC_MINIMIZE | SC_RESTORE) =>
        {
            let open = main_shown(&storage);
            if wp.0 as u32 & 0xFFF0 == SC_MINIMIZE {
                // An open question stays until answered.
                if !stays_open_beside(&storage, HWND::default()) {
                    fold_main_window(&storage, Fold::Taskbar);
                }
            } else if !open && !take_same_click(&storage) {
                open_main_from_outside(&storage);
            }
            LRESULT(0)
        }
        // Restored without asking first (Alt+Tab, Win+D): it opens as from its taskbar button.
        WM_SIZE
            if kind == SurfaceKind::QuickSwitcher
                && wp.0 as u32 == SIZE_RESTORED
                && !main_shown(&storage)
                && on_screen(hwnd) =>
        {
            let _ = PostMessageW(Some(hwnd), win_platform::wake_message(), wp, LPARAM(0));
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_CLOSE
            if kind == SurfaceKind::ControlCenter
                && storage.with_mut(|s| s.cc_dialog_alone).unwrap_or(false) =>
        {
            // Closing the dialog's window answers "Cancel".
            cancel_dialog_alone(&storage);
            LRESULT(0)
        }
        // Closed from the taskbar or with Alt+F4: to the tray, like its X button. Destroying it
        // would leave the app running with nothing to show.
        WM_CLOSE
            if matches!(
                kind,
                SurfaceKind::ControlCenter | SurfaceKind::QuickSwitcher
            ) =>
        {
            let mut post = PostActions::default();
            storage.with_mut(|s| {
                s.dispatch_ui_event(kind, UiEvent::WindowCloseRequested, &mut post);
            });
            apply_post_actions(&storage, post);
            LRESULT(0)
        }
        WM_CLOSE => LRESULT(0),
        // The flyouts are not for clicking: input on one must not touch the main window's hover
        // or focus.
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
            if matches!(kind, SurfaceKind::Hint | SurfaceKind::PreviewFlyout) =>
        {
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_MOUSEMOVE => {
            let (x, y) = lparam_xy(lp);
            let mut post = PostActions::default();
            storage.with_mut(|s| {
                let slot = s.slot_mut(kind);
                if !slot.tracking {
                    slot.tracking = true;
                    post.track_leave = Some(hwnd);
                }
                s.dispatch_ui_event(kind, UiEvent::MouseMove(x as f32, y as f32), &mut post);
            });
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
            let (x, y) = lparam_xy(lp);
            let mut post = PostActions::default();
            storage.with_mut(|s| {
                s.dispatch_ui_event(kind, UiEvent::MouseDown(x as f32, y as f32), &mut post);
                if s.model.pressed.is_some() {
                    post.set_capture = Some(hwnd);
                }
            });
            apply_post_actions(&storage, post);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = lparam_xy(lp);
            let mut post = PostActions {
                release_capture: true,
                ..Default::default()
            };
            storage.with_mut(|s| {
                s.dispatch_ui_event(kind, UiEvent::MouseUp(x as f32, y as f32), &mut post);
            });
            apply_post_actions(&storage, post);
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            let mut post = PostActions::default();
            storage.with_mut(|s| {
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
    #[cfg(feature = "win-integration")]
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowLongW, GWL_EXSTYLE, SWP_NOSIZE};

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
    fn switcher_modes_and_tray_menu_actions_open_the_right_tab() {
        use windows::Win32::Graphics::Gdi::UpdateWindow;

        let model = UiModel::new_for_test();
        let theme = Theme::dark([0x4C, 0xC2, 0xFF, 0xFF]);
        let mut hud = HudWindowSet::create(model, theme).expect("HudWindowSet::create");
        let (cc_hwnd, sw_hwnd) = {
            let s = unsafe { &*hud.storage.inner.get() };
            (s.cc.hwnd, s.switcher.hwnd)
        };

        // 1. Open switcher in Record mode, then switch back to Present, and close resets to Present.
        hud.open_switcher_in_mode(SwitcherMode::Record);
        assert_eq!(hud.model().switcher_mode, SwitcherMode::Record);
        assert!(on_screen(sw_hwnd));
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
        assert!(on_screen(sw_hwnd));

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
        assert!(on_screen(sw_hwnd));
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
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn refreshes_leave_the_minimized_window_alone_and_a_hint_goes_with_its_button() {
        let mut model = UiModel::new_for_test();
        model.stage_state = core_domain::StageState::AutoShielded {
            previous: core_domain::LiveLayout::Single(core_domain::SlotState {
                hwnd: WindowId(1),
                process_name: "p.exe".into(),
                title: "Mail".into(),
                feed: core_domain::SlotFeed::Live,
            }),
            slot: core_domain::SlotId::A,
            rule_id: core_domain::RuleId::Process(0),
            rule_label: "p.exe".into(),
        };
        let (mut hud, switcher) = hud_with(model);
        let hint = unsafe { (*hud.storage.inner.get()).hint.hwnd };

        // Down at its taskbar button, a refresh neither moves nor sizes nor shows it.
        hud.open_switcher();
        hud.close_switcher();
        assert!(unsafe { IsIconic(switcher).as_bool() });
        let iconic = window_rect(switcher);
        hud.invalidate_all();
        assert!(unsafe { IsIconic(switcher).as_bool() });
        assert_eq!(window_rect(switcher), iconic);

        // A hint never outlives the window or its button.
        let hover = |hud: &HudWindowSet, target| {
            let at = middle_of(hud, target);
            unsafe { SendMessageW(switcher, WM_MOUSEMOVE, None, Some(at)) };
        };
        hud.open_switcher();
        hover(&hud, Target::PillFreeze);
        assert!(on_screen(hint));
        hud.close_switcher();
        assert!(!on_screen(hint), "gone with the window");
        hud.open_switcher();
        assert!(!on_screen(hint));
        hover(&hud, Target::SwitcherTogglePin(0));
        assert!(on_screen(hint));
        hud.model_mut().windows.clear();
        hud.invalidate_all();
        assert!(!on_screen(hint), "gone with the row");
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn the_app_goes_to_the_taskbar_or_the_tray() {
        use windows::Win32::UI::WindowsAndMessaging::{
            GetWindow, PeekMessageW, GW_OWNER, MSG, PM_REMOVE,
        };

        let model = UiModel::new_for_test();
        let theme = Theme::dark([0x4C, 0xC2, 0xFF, 0xFF]);
        let mut hud = HudWindowSet::create(model, theme).expect("HudWindowSet::create");
        let cc_hwnd = hud.main_hwnd();
        let (hint, preview, switcher) = {
            let s = unsafe { &*hud.storage.inner.get() };
            (s.hint.hwnd, s.preview.hwnd, s.switcher.hwnd)
        };
        // In the tray nothing is "visible", so there is no taskbar button either.
        let in_tray = |h: HWND| !unsafe { IsWindowVisible(h).as_bool() };
        let at_taskbar = |h: HWND| unsafe { IsWindowVisible(h).as_bool() && IsIconic(h).as_bool() };

        // The HUD windows must not be owned by one another: Windows hides owned
        // popups while their owner is minimized and re-shows them on restore, bypassing UiModel.
        for popup in [hint, preview, switcher] {
            let owner = unsafe { GetWindow(popup, GW_OWNER) }.unwrap_or_default();
            assert!(owner.is_invalid(), "HUD windows have no owner");
        }
        // One taskbar button for the app: the main window's.
        let ex = |h: HWND| unsafe { GetWindowLongW(h, GWL_EXSTYLE) } as u32;
        assert_ne!(ex(switcher) & WS_EX_APPWINDOW.0, 0, "taskbar button");
        assert_eq!(ex(switcher) & WS_EX_TOOLWINDOW.0, 0, "not a tool window");
        for popup in [hint, preview] {
            assert_ne!(ex(popup) & WS_EX_TOOLWINDOW.0, 0);
        }

        // Nothing shows until asked for. The tray icon opens the window and hides it again.
        assert!(!hud.is_shown() && in_tray(switcher));
        hud.toggle_main();
        assert!(hud.is_shown() && on_screen(switcher));
        assert!(!hud.model().settings_open);
        assert_eq!(
            hud.drain_commands(),
            vec![UiCommand::OpenSwitcher],
            "the app lists the windows anew"
        );
        hud.toggle_main();
        assert!(!hud.is_shown() && in_tray(switcher));

        // "—" leaves only the taskbar button; "✕" takes that away too.
        let press = |hud: &HudWindowSet, cmds: &[UiCommand]| {
            let mut post = PostActions::default();
            post.apply_commands(cmds);
            apply_post_actions(&hud.storage, post);
        };
        hud.open_switcher();
        press(&hud, &[UiCommand::CloseSwitcher]);
        assert!(!hud.is_shown() && at_taskbar(switcher));
        hud.toggle_main();
        assert!(on_screen(switcher), "the tray icon opens it from there");
        press(&hud, &[UiCommand::CloseSwitcher, UiCommand::CloseWindow]);
        assert!(!hud.is_shown() && in_tray(switcher));
        // Hiding to the tray also works from the taskbar.
        hud.open_switcher();
        hud.close_switcher();
        hud.hide_to_tray();
        assert!(in_tray(switcher));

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
        hud.open_switcher();
        hud.close_switcher();
        let meet = solid_window(COLORREF(0x202020), 200, 150, 900, 600, WINDOW_EX_STYLE(0));

        hud.model_mut().dialog = DialogState::CloseTeamsConfirm;
        hud.show_dialog(meet.hwnd.0 as isize);
        hud.invalidate_all();

        let scale = dpi_scale_for_hwnd(cc);
        let alone = rect_of(cc);
        assert!(unsafe { IsWindowVisible(cc).as_bool() });
        assert!(!hud.model().switcher_open, "the main window stays away");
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

        // Opened on the Settings tab instead, the question carries on in there.
        let switcher = unsafe { &*hud.storage.inner.get() }.switcher.hwnd;
        hud.model_mut().dialog = DialogState::CloseTeamsConfirm;
        hud.show_dialog(meet.hwnd.0 as isize);
        hud.show_control_center();
        assert!(on_screen(switcher));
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
        hud.open_switcher();
        let switcher = unsafe { &*hud.storage.inner.get() }.switcher.hwnd;
        let rects =
            unsafe { &*hud.storage.inner.get() }.layout_rects_for_hwnd(SurfaceKind::QuickSwitcher);
        let a = rects
            .iter()
            .find(|r| r.target == Target::PillCurtain)
            .expect("cover button")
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
            let _ = ValidateRect(Some(switcher), None);
            SendMessageW(switcher, WM_MOUSEMOVE, None, Some(lp(x, y)));
            GetUpdateRect(switcher, None, false).as_bool()
        };

        assert!(
            move_to(a.x + 3.0, a.y + 3.0),
            "entering a button repaints its hover"
        );
        assert_eq!(hud.model().hover, Some(Target::PillCurtain));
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
    fn closing_a_window_from_outside_never_destroys_it() {
        // The taskbar, a dock or Alt+F4 send WM_CLOSE. Destroying the main window would leave the
        // app running with nothing to show, also when it is started again.
        let (mut hud, switcher) = hud_with(UiModel::new_for_test());
        let hwnds = unsafe {
            let s = &*hud.storage.inner.get();
            [s.hint.hwnd, s.preview.hwnd, s.switcher.hwnd, s.cc.hwnd]
        };
        hud.open_switcher();
        hud.drain_commands();
        unsafe { SendMessageW(switcher, WM_CLOSE, None, None) };
        assert_eq!(
            hud.drain_commands(),
            vec![UiCommand::CloseWindow],
            "to the tray, like the X button"
        );
        for hwnd in hwnds {
            unsafe {
                SendMessageW(hwnd, WM_CLOSE, None, None);
                assert!(IsWindow(Some(hwnd)).as_bool());
            }
        }
        hud.hide_to_tray();
        hud.open_switcher();
        assert!(on_screen(switcher));
    }

    #[cfg(feature = "win-integration")]
    fn window_rect(hwnd: HWND) -> RECT {
        let mut rc = RECT::default();
        unsafe { GetWindowRect(hwnd, &mut rc) }.expect("GetWindowRect");
        rc
    }

    /// The HUD (nothing shown yet) and its main window.
    #[cfg(feature = "win-integration")]
    fn hud_with(model: UiModel) -> (HudWindowSet, HWND) {
        let theme = Theme::dark([0x4C, 0xC2, 0xFF, 0xFF]);
        let hud = HudWindowSet::create(model, theme).expect("HudWindowSet::create");
        let switcher = unsafe { (*hud.storage.inner.get()).switcher.hwnd };
        (hud, switcher)
    }

    /// The middle of a main window button, as a mouse message has it.
    #[cfg(feature = "win-integration")]
    fn middle_of(hud: &HudWindowSet, target: Target) -> LPARAM {
        let r = unsafe { &*hud.storage.inner.get() }
            .layout_rects_for_hwnd(SurfaceKind::QuickSwitcher)
            .into_iter()
            .find(|r| r.target == target)
            .expect("button")
            .rect;
        let (x, y) = ((r.x + r.width / 2.0) as i32, (r.y + r.height / 2.0) as i32);
        LPARAM(((y & 0xFFFF) << 16) as isize | (x & 0xFFFF) as isize)
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn the_main_window_opens_centred_and_leaves_nothing_on_screen() {
        let (mut hud, switcher) = hud_with(UiModel::new_for_test());
        // From the tray, then twice from the taskbar button.
        for settings in [false, true, false] {
            if settings {
                hud.show_control_center();
            } else {
                hud.open_switcher();
            }
            assert_eq!(hud.model().settings_open, settings);
            assert!(on_screen(switcher));
            let (work, scale) = main_window_screen(&hud.storage);
            let rc = window_rect(switcher);
            let (cx, cy) = ((work.0 + work.2) / 2, (work.1 + work.3) / 2);
            assert!(((rc.left + rc.right) / 2 - cx).abs() <= 1, "{rc:?}");
            assert!(((rc.top + rc.bottom) / 2 - cy).abs() <= 1, "{rc:?}");
            assert!(rc.top >= work.1 && rc.bottom <= work.3);
            assert_eq!(unsafe { (*hud.storage.inner.get()).switcher.scale }, scale);

            // Turning to another tab moves nothing.
            hud.open_switcher_in_mode(SwitcherMode::Record);
            assert_eq!(window_rect(switcher), rc);

            hud.close_switcher();
            assert!(!hud.model().switcher_open && !hud.model().settings_open);
            for id in hud.all_hwnds() {
                let hwnd = HWND(id.0 as usize as *mut c_void);
                assert!(!on_screen(hwnd), "nothing is left on screen");
            }
            assert!(unsafe { (*hud.storage.inner.get()).switcher.dib.is_none() });
        }
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn the_taskbar_button_opens_the_window_and_puts_it_away() {
        let (mut hud, switcher) = hud_with(UiModel::new_for_test());
        let button = |cmd: u32| unsafe {
            SendMessageW(
                switcher,
                WM_SYSCOMMAND,
                Some(WPARAM(cmd as usize)),
                Some(LPARAM(0)),
            );
        };
        hud.open_switcher();
        button(SC_MINIMIZE);
        assert!(!hud.is_shown() && unsafe { IsIconic(switcher).as_bool() });
        hud.drain_commands();
        button(SC_RESTORE);
        assert!(hud.is_shown() && on_screen(switcher));
        assert_eq!(
            hud.drain_commands(),
            vec![UiCommand::OpenSwitcher],
            "the app lists the windows anew"
        );

        // Clicking the button of the open window: the click first counts as one outside and
        // puts the window away, then the taskbar asks to restore it. It stays away.
        let click_away = || unsafe {
            SendMessageW(switcher, WM_ACTIVATEAPP, Some(WPARAM(0)), Some(LPARAM(0)));
        };
        click_away();
        assert!(!hud.is_shown());
        button(SC_RESTORE);
        assert!(!hud.is_shown() && !on_screen(switcher));
        // The next click opens it.
        button(SC_RESTORE);
        assert!(hud.is_shown());

        // The tray icon does the same.
        click_away();
        hud.toggle_main();
        assert!(!hud.is_shown());
        hud.toggle_main();
        assert!(hud.is_shown());

        // A later click is a new one.
        click_away();
        hud.storage
            .with_mut(|s| s.clicked_away = Instant::now().checked_sub(SAME_CLICK));
        button(SC_RESTORE);
        assert!(hud.is_shown());

        // An open question is not put out of sight.
        hud.model_mut().dialog = DialogState::CloseTeamsConfirm;
        button(SC_MINIMIZE);
        assert!(on_screen(switcher));
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn picking_a_window_to_present_leaves_the_main_window_open() {
        let (mut hud, switcher) = hud_with(UiModel::new_for_test());
        hud.open_switcher();
        for target in [Target::SwitcherSelectSafe(1), Target::SwitcherSplitSafe(0)] {
            let at = middle_of(&hud, target);
            hud.drain_commands();
            unsafe {
                SendMessageW(switcher, WM_LBUTTONDOWN, Some(WPARAM(1)), Some(at));
                SendMessageW(switcher, WM_LBUTTONUP, Some(WPARAM(0)), Some(at));
            }
            let cmds = hud.drain_commands();
            assert!(
                matches!(cmds.as_slice(), [UiCommand::Stage(_)]),
                "{target:?}: {cmds:?}"
            );
            assert!(hud.is_shown() && on_screen(switcher), "{target:?}");
        }
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn restored_by_windows_itself_the_window_opens_as_from_its_button() {
        use windows::Win32::UI::WindowsAndMessaging::{
            DispatchMessageW, PeekMessageW, MSG, PM_REMOVE,
        };
        let (mut hud, switcher) = hud_with(UiModel::new_for_test());
        hud.open_switcher();
        hud.close_switcher();
        hud.drain_commands();
        unsafe {
            let _ = ShowWindow(switcher, SW_RESTORE);
            let mut msg = MSG::default();
            let wake = win_platform::wake_message();
            while PeekMessageW(&mut msg, Some(switcher), wake, wake, PM_REMOVE).as_bool() {
                DispatchMessageW(&msg);
            }
        }
        assert!(hud.is_shown() && on_screen(switcher));
        assert_eq!(hud.drain_commands(), vec![UiCommand::OpenSwitcher]);
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn a_click_outside_folds_the_main_window_but_its_own_popups_do_not() {
        use crate::thumbnail::tests::solid_window;
        use windows::Win32::UI::WindowsAndMessaging::{GWLP_HWNDPARENT, WINDOW_EX_STYLE};

        let (mut hud, switcher) = hud_with(UiModel::new_for_test());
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
        let open = || on_screen(switcher);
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
        let (mut hud, _) = hud_with(UiModel::new_for_test());
        hud.model_mut().hdmi_enabled = true;
        assert_eq!(
            main_window_screen(&hud.storage).0,
            primary_monitor_work_and_scale().0
        );
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn starting_the_app_again_opens_the_main_window() {
        let (mut hud, switcher) = hud_with(UiModel::new_for_test());
        unsafe {
            SendMessageW(switcher, win_platform::wake_message(), None, None);
        }
        assert!(on_screen(switcher));
        assert_eq!(hud.drain_commands(), vec![UiCommand::OpenSwitcher]);
        // Started again while open: what was typed stays.
        hud.storage
            .with_mut(|s| s.model.switcher_search.paste("word"));
        unsafe {
            SendMessageW(switcher, win_platform::wake_message(), None, None);
        }
        assert!(on_screen(switcher));
        let typed = hud
            .storage
            .with_mut(|s| s.model.switcher_search.value.clone());
        assert_eq!(typed.as_deref(), Some("word"));
        hud.close_switcher();
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn the_title_row_drags_the_main_window() {
        let (mut hud, switcher) = hud_with(UiModel::new_for_test());
        hud.open_switcher();
        let rc = window_rect(switcher);
        // The empty part of the title row drags the window; a tab and the list do not.
        let hit = |x: i32, y: i32| unsafe {
            let at = LPARAM((((y & 0xFFFF) << 16) | (x & 0xFFFF)) as isize);
            SendMessageW(switcher, WM_NCHITTEST, None, Some(at)).0
        };
        let scale = unsafe { (*hud.storage.inner.get()).switcher.scale };
        let px = |v: f32| (v * scale) as i32;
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
        // It stays where it was put while open.
        hud.invalidate_all();
        let moved = window_rect(switcher);
        assert_eq!((moved.left, moved.top), (rc.left + 60, rc.top + 24));
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn the_wheel_scrolls_the_switcher_list() {
        let (mut hud, switcher) = hud_with(UiModel::new_for_test());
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
        assert!(on_screen(sw_hwnd), "the window stays open under its list");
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
    fn hovering_an_icon_shows_its_hint_under_it() {
        let mut model = UiModel::new_for_test();
        model.config.hotkeys.toggle_curtain = "Ctrl+Alt+B".into();
        let (mut hud, switcher) = hud_with(model);
        hud.open_switcher();
        let hint = unsafe { (*hud.storage.inner.get()).hint.hwnd };
        let cover = middle_of(&hud, Target::PillCurtain);
        unsafe { SendMessageW(switcher, WM_MOUSEMOVE, None, Some(cover)) };
        let tip = hud.model().button_hint().expect("a hint");
        assert!(tip.contains("Ctrl+Alt+B"), "{tip}");
        assert!(on_screen(hint), "the hint shows");
        let (win, rc) = (window_rect(switcher), window_rect(hint));
        let btn_cx = win.left + (cover.0 & 0xFFFF) as i32;
        assert!(((rc.left + rc.right) / 2 - btn_cx).abs() <= 2, "centred");
        assert!(
            rc.top > win.top + (cover.0 >> 16) as i32,
            "under the button"
        );

        // Off the icons (on the grip), the hint goes away.
        unsafe { SendMessageW(switcher, WM_MOUSEMOVE, None, Some(LPARAM(6 << 16 | 6))) };
        assert!(!on_screen(hint), "the hint hides");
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
        assert!(hwnds.len() >= 4, "expected at least 4 HUD windows");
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

        hud.show_control_center();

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

        // The main window is always on top.
        let ex = unsafe { GetWindowLongW(switcher_hwnd, GWL_EXSTYLE) as u32 };
        assert_ne!(ex & WS_EX_TOPMOST.0, 0);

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
            if on_screen(hwnd) {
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
        hud.close_switcher();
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
}
