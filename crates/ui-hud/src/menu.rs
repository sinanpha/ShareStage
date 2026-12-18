use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::{Mutex, OnceLock};

use core_domain::RectF;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    E_INVALIDARG, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, GetMonitorInfoW, InvalidateRect, MonitorFromPoint, MonitorFromWindow,
    MONITORINFO, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY, PAINTSTRUCT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_DOWN, VK_ESCAPE,
    VK_RETURN, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetWindowLongPtrW, IsWindow,
    LoadCursorW, RegisterClassExW, SetForegroundWindow, SetWindowLongPtrW, ShowWindow,
    CS_DROPSHADOW, GWLP_USERDATA, IDC_ARROW, SW_SHOW, WA_INACTIVE, WM_ACTIVATE, WM_CAPTURECHANGED,
    WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCDESTROY, WM_PAINT,
    WNDCLASSEXW, WNDCLASS_STYLES, WNDPROC, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::gfx::{
    fill_rect, fill_rounded_rect, stroke_rounded_rect_inset, style_acrylic_popup, DibSurface,
};
use crate::text::{draw_glyph_centered, draw_text_baseline, fit_text, text_width, FontFace};
use crate::theme::Theme;

const MENU_CLASS: &str = "ShareStage.AcrylicMenu";
const PAD_LOGICAL: f32 = 4.0;
const ROW_H_LOGICAL: f32 = 32.0;
const SEP_H_LOGICAL: f32 = 9.0;
const SIDE_MARGIN_LOGICAL: f32 = 4.0;
const ICON_X_LOGICAL: f32 = 16.0;
const TEXT_X_LOGICAL: f32 = 48.0;
const RIGHT_PAD_LOGICAL: f32 = 20.0;
const MIN_W_LOGICAL: f32 = 180.0;
const MAX_W_LOGICAL: f32 = 360.0;
const FS_BODY: f32 = 14.0;
const ICON_SIZE: f32 = 16.0;
const RADIUS_CONTROL: f32 = 4.0;
const RADIUS_OVERLAY: f32 = 8.0;

/// Actions exposed by the Windows 11 Acrylic tray context menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MenuAction {
    TogglePill,
    TogglePinPill,
    OpenControlCenter,
    OpenSwitcher,
    OpenRecordSwitcher,
    StopRecording,
    ToggleFreeze,
    ToggleCurtain,
    ToggleHdmi,
    ToggleTeams,
    Exit,
    /// A pick from a settings pick list: option `index` of the list behind `target`
    /// (see `UiModel::choices_for`).
    Choose(crate::model::Target, u8),
}

/// Single row entry in [`AcrylicMenu`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuItem {
    pub id: MenuAction,
    pub icon: char,
    pub label: String,
    pub enabled: bool,
}

/// Clamps and flips a popup's top-left origin `(x, y)` so a `popup_w × popup_h` menu
/// stays strictly inside `work_rect = (left, top, right, bottom)`.
pub fn clamp_popup_origin(
    anchor_x: i32,
    anchor_y: i32,
    popup_w: i32,
    popup_h: i32,
    work_rect: (i32, i32, i32, i32),
) -> (i32, i32) {
    let (left, top, right, bottom) = work_rect;
    let pw = popup_w.max(0);
    let ph = popup_h.max(0);
    let max_x = (right - pw).max(left);
    let max_y = (bottom - ph).max(top);

    let raw_x = if anchor_x + pw > right && anchor_x - pw >= left {
        anchor_x - pw
    } else {
        anchor_x
    };
    let raw_y = if anchor_y + ph > bottom && anchor_y - ph >= top {
        anchor_y - ph
    } else {
        anchor_y
    };

    (raw_x.clamp(left, max_x), raw_y.clamp(top, max_y))
}

#[inline]
pub(crate) fn lparam_xy(lp: LPARAM) -> (i32, i32) {
    (
        (lp.0 & 0xFFFF) as u16 as i16 as i32,
        ((lp.0 >> 16) & 0xFFFF) as u16 as i16 as i32,
    )
}

pub(crate) fn to_wide_nul(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub(crate) fn app_hinstance() -> HINSTANCE {
    unsafe { GetModuleHandleW(None).map(Into::into).unwrap_or_default() }
}

pub(crate) fn register_class_once(
    class_name: &str,
    style: WNDCLASS_STYLES,
    wndproc: WNDPROC,
) -> windows::core::Result<()> {
    static REGISTERED: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    let set = REGISTERED.get_or_init(|| Mutex::new(HashSet::new()));
    let mut guard = set.lock().unwrap_or_else(|e| e.into_inner());
    if guard.contains(class_name) {
        return Ok(());
    }

    let wide = to_wide_nul(class_name);
    let hinst = app_hinstance();
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style,
        lpfnWndProc: wndproc,
        hInstance: hinst,
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW).unwrap_or_default() },
        lpszClassName: PCWSTR(wide.as_ptr()),
        ..Default::default()
    };
    if unsafe { RegisterClassExW(&wc) } == 0 {
        let err = windows::core::Error::from_thread();
        // ERROR_CLASS_ALREADY_EXISTS (1410) is benign across test harnesses.
        if err.code().0 != 0x8007_0582u32 as i32 {
            return Err(err);
        }
    }
    guard.insert(class_name.to_string());
    Ok(())
}

pub(crate) fn monitor_work_and_scale_at(pt: POINT) -> ((i32, i32, i32, i32), f32) {
    unsafe {
        let hm = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        monitor_work_and_scale_for_handle(hm)
    }
}

pub(crate) fn primary_monitor_work_and_scale() -> ((i32, i32, i32, i32), f32) {
    unsafe {
        let hm = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        monitor_work_and_scale_for_handle(hm)
    }
}

pub(crate) fn monitor_work_and_scale_for_hwnd(hwnd: HWND) -> ((i32, i32, i32, i32), f32) {
    unsafe {
        let hm = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let (work, mon_scale) = monitor_work_and_scale_for_handle(hm);
        let dpi = GetDpiForWindow(hwnd);
        let scale = if dpi >= 96 {
            dpi as f32 / 96.0
        } else {
            mon_scale
        };
        (work, scale)
    }
}

pub(crate) fn dpi_scale_for_hwnd(hwnd: HWND) -> f32 {
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    if dpi >= 96 {
        dpi as f32 / 96.0
    } else {
        1.0
    }
}

fn monitor_work_and_scale_for_handle(
    hm: windows::Win32::Graphics::Gdi::HMONITOR,
) -> ((i32, i32, i32, i32), f32) {
    unsafe {
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(hm, &mut mi).as_bool() {
            return ((0, 0, 1920, 1032), 1.0);
        }
        let mut dx = 96u32;
        let mut dy = 96u32;
        let _ = GetDpiForMonitor(hm, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        let scale = (dx as f32 / 96.0).max(1.0);
        (
            (
                mi.rcWork.left,
                mi.rcWork.top,
                mi.rcWork.right,
                mi.rcWork.bottom,
            ),
            scale,
        )
    }
}

struct RowGeometry {
    top: f32,
    height: f32,
    separator_y_before: Option<f32>,
}

struct MenuLayout {
    width: i32,
    height: i32,
    rows: Vec<RowGeometry>,
}

fn measure_menu(items: &[MenuItem], scale: f32) -> MenuLayout {
    let s = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let pad = (PAD_LOGICAL * s).round();
    let row_h = (ROW_H_LOGICAL * s).round();
    let sep_h = (SEP_H_LOGICAL * s).round();
    let text_x = (TEXT_X_LOGICAL * s).round();
    let right_pad = (RIGHT_PAD_LOGICAL * s).round();
    let fs = (FS_BODY * s).round().max(1.0);

    let mut max_text = 0.0f32;
    let mut rows = Vec::with_capacity(items.len());
    let mut y = pad;

    for (idx, item) in items.iter().enumerate() {
        let separator_y_before = if idx > 0 && item.id == MenuAction::Exit {
            let sep_mid = (y + sep_h * 0.5).floor();
            y += sep_h;
            Some(sep_mid)
        } else {
            None
        };
        max_text = max_text.max(text_width(FontFace::Regular, fs, &item.label));
        rows.push(RowGeometry {
            top: y,
            height: row_h,
            separator_y_before,
        });
        y += row_h;
    }

    let width = (text_x + max_text + right_pad)
        .clamp(MIN_W_LOGICAL * s, MAX_W_LOGICAL * s)
        .ceil() as i32;
    let height = (y + pad).ceil() as i32;
    MenuLayout {
        width: width.max(1),
        height: height.max(1),
        rows,
    }
}

type MenuSelectCallback = Box<dyn FnOnce(MenuAction)>;
type SelectedMenuAction = (MenuAction, Option<MenuSelectCallback>);

struct MenuState {
    items: Vec<MenuItem>,
    layout: MenuLayout,
    theme: Theme,
    scale: f32,
    has_acrylic: bool,
    hover: Option<usize>,
    pressed: Option<usize>,
    tracking: bool,
    closing: bool,
    dib: Option<DibSurface>,
    on_select: Option<MenuSelectCallback>,
}

impl MenuState {
    fn hit(&self, _x: f32, y: f32) -> Option<usize> {
        for (i, row) in self.layout.rows.iter().enumerate() {
            if y >= row.top && y < row.top + row.height {
                return self.items[i].enabled.then_some(i);
            }
        }
        None
    }

    fn next_enabled(&self, dir: i32) -> Option<usize> {
        let n = self.items.len();
        if n == 0 {
            return None;
        }
        let start = match self.hover {
            Some(i) => i as i32,
            None => {
                if dir >= 0 {
                    -1
                } else {
                    n as i32
                }
            }
        };
        for step in 1..=n {
            let idx = ((start + dir * step as i32).rem_euclid(n as i32)) as usize;
            if self.items[idx].enabled {
                return Some(idx);
            }
        }
        None
    }

    fn paint_into_hdc(&mut self, hwnd: HWND, hdc: windows::Win32::Graphics::Gdi::HDC) {
        let mut rc = RECT::default();
        if unsafe { GetClientRect(hwnd, &mut rc) }.is_err() {
            return;
        }
        let w = (rc.right - rc.left).max(1);
        let h = (rc.bottom - rc.top).max(1);

        let needs_alloc = self
            .dib
            .as_ref()
            .is_none_or(|d| d.width() != w || d.height() != h);
        if needs_alloc {
            self.dib = DibSurface::new(w, h);
        }
        let Some(dib) = self.dib.as_mut() else {
            return;
        };

        dib.clear_transparent();
        let Some(mut pm) = dib.pixmap_mut() else {
            return;
        };

        let s = self.scale;
        let pal = &self.theme.palette;
        let wf = w as f32;
        let hf = h as f32;
        let full = RectF {
            x: 0.0,
            y: 0.0,
            width: wf,
            height: hf,
        };
        let surface = if self.has_acrylic {
            pal.popup_tint
        } else {
            pal.popup_solid
        };
        fill_rounded_rect(&mut pm, full, RADIUS_OVERLAY * s, surface);
        stroke_rounded_rect_inset(&mut pm, full, RADIUS_OVERLAY * s, pal.popup_border);

        let side_margin = (SIDE_MARGIN_LOGICAL * s).round();
        let icon_x = (ICON_X_LOGICAL * s).round();
        let text_x = (TEXT_X_LOGICAL * s).round();
        let icon_sz = (ICON_SIZE * s).round().max(1.0);
        let fs = (FS_BODY * s).round().max(1.0);
        let row_rad = RADIUS_CONTROL * s;
        let max_text_w = (wf - side_margin - (12.0 * s).round() - text_x).max(16.0);

        for (i, item) in self.items.iter().enumerate() {
            let row = &self.layout.rows[i];
            if let Some(sep_y) = row.separator_y_before {
                fill_rect(
                    &mut pm,
                    RectF {
                        x: 0.0,
                        y: sep_y,
                        width: wf,
                        height: 1.0,
                    },
                    pal.divider,
                );
            }

            let mid_y = row.top + row.height * 0.5;
            if item.enabled && self.hover == Some(i) {
                let bg = if self.pressed == Some(i) {
                    pal.pressed
                } else {
                    pal.hover
                };
                fill_rounded_rect(
                    &mut pm,
                    RectF {
                        x: side_margin,
                        y: row.top,
                        width: (wf - side_margin * 2.0).max(1.0),
                        height: row.height,
                    },
                    row_rad,
                    bg,
                );
            }

            // Windows 11 shell menus never paint Exit / destructive items red.
            let fg = if item.enabled {
                pal.text
            } else {
                pal.text_disabled
            };
            draw_glyph_centered(
                &mut pm,
                icon_sz,
                item.icon,
                icon_x + icon_sz * 0.5,
                mid_y,
                fg,
            );

            let fitted = fit_text(FontFace::Regular, fs, &item.label, max_text_w);
            draw_text_baseline(
                &mut pm,
                FontFace::Regular,
                fs,
                &fitted,
                text_x,
                (mid_y + fs * 0.35).round(),
                fg,
            );
        }

        dib.blit_to_hdc(hdc);
    }
}

/// Non-blocking Windows 11 Acrylic tray context menu (`DWMSBT_TRANSIENTWINDOW`).
pub struct AcrylicMenu {
    hwnd: HWND,
}

impl AcrylicMenu {
    /// Creates and displays an Acrylic popup menu anchored near `(anchor_x, anchor_y)`,
    /// excluding it from screen capture by default.
    pub fn show_at(
        owner: HWND,
        anchor_x: i32,
        anchor_y: i32,
        items: Vec<MenuItem>,
        theme: Theme,
        scale: f32,
        on_select: Box<dyn FnOnce(MenuAction)>,
    ) -> windows::core::Result<Self> {
        Self::show_at_with_capture(
            owner, anchor_x, anchor_y, items, theme, scale, true, on_select,
        )
    }

    /// Creates and displays an Acrylic popup menu anchored near `(anchor_x, anchor_y)` with
    /// explicit screen-capture exclusion control.
    #[allow(clippy::too_many_arguments)]
    pub fn show_at_with_capture(
        owner: HWND,
        anchor_x: i32,
        anchor_y: i32,
        items: Vec<MenuItem>,
        theme: Theme,
        scale: f32,
        exclude_from_capture: bool,
        on_select: Box<dyn FnOnce(MenuAction)>,
    ) -> windows::core::Result<Self> {
        if items.is_empty() {
            return Err(windows::core::Error::from(E_INVALIDARG));
        }

        register_class_once(MENU_CLASS, CS_DROPSHADOW, Some(menu_wndproc))?;

        let (work_rect, mon_scale) = monitor_work_and_scale_at(POINT {
            x: anchor_x,
            y: anchor_y,
        });
        let eff_scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            mon_scale
        };
        let layout = measure_menu(&items, eff_scale);
        let (x, y) = clamp_popup_origin(anchor_x, anchor_y, layout.width, layout.height, work_rect);

        let wide_class = to_wide_nul(MENU_CLASS);
        let wide_title = to_wide_nul("");
        let owner_opt = (!owner.is_invalid()).then_some(owner);

        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                PCWSTR(wide_class.as_ptr()),
                PCWSTR(wide_title.as_ptr()),
                WS_POPUP,
                x,
                y,
                layout.width,
                layout.height,
                owner_opt,
                None,
                Some(app_hinstance()),
                None,
            )?
        };

        if let Err(err) =
            win_platform::set_exclude_from_capture(hwnd.0 as isize, exclude_from_capture)
        {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            return Err(err);
        }

        let has_acrylic = style_acrylic_popup(hwnd, theme.is_dark);

        let state = Rc::new(RefCell::new(MenuState {
            items,
            layout,
            theme,
            scale: eff_scale,
            has_acrylic,
            hover: None,
            pressed: None,
            tracking: false,
            closing: false,
            dib: None,
            on_select: Some(on_select),
        }));
        let raw_ptr = Rc::into_raw(state);
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, raw_ptr as isize);
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
            let _ = InvalidateRect(Some(hwnd), None, false);
        }

        Ok(Self { hwnd })
    }

    /// Returns the underlying popup `HWND`.
    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    /// Closes and destroys the popup menu window if still open.
    pub fn close(&mut self) {
        if !self.hwnd.is_invalid() && unsafe { IsWindow(Some(self.hwnd)).as_bool() } {
            unsafe {
                let _ = DestroyWindow(self.hwnd);
            }
        }
        self.hwnd = HWND::default();
    }
}

impl Drop for AcrylicMenu {
    fn drop(&mut self) {
        self.close();
    }
}

fn clone_menu_state(hwnd: HWND) -> Option<Rc<RefCell<MenuState>>> {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const RefCell<MenuState>;
    if ptr.is_null() {
        return None;
    }
    unsafe {
        Rc::increment_strong_count(ptr);
        Some(Rc::from_raw(ptr))
    }
}

unsafe extern "system" fn menu_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            if let Some(state_rc) = clone_menu_state(hwnd) {
                if let Ok(mut state) = state_rc.try_borrow_mut() {
                    state.paint_into_hdc(hwnd, hdc);
                }
            }
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (x, y) = lparam_xy(lp);
            let mut need_track = false;
            let mut need_redraw = false;
            if let Some(state_rc) = clone_menu_state(hwnd) {
                if let Ok(mut state) = state_rc.try_borrow_mut() {
                    if !state.tracking {
                        need_track = true;
                        state.tracking = true;
                    }
                    let hit = state.hit(x as f32, y as f32);
                    if hit != state.hover {
                        state.hover = hit;
                        need_redraw = true;
                    }
                }
            }
            if need_track {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut tme);
            }
            if need_redraw {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            let mut need_redraw = false;
            if let Some(state_rc) = clone_menu_state(hwnd) {
                if let Ok(mut state) = state_rc.try_borrow_mut() {
                    state.tracking = false;
                    if state.hover.take().is_some() {
                        need_redraw = true;
                    }
                }
            }
            if need_redraw {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let (x, y) = lparam_xy(lp);
            let mut capture = false;
            let mut redraw = false;
            if let Some(state_rc) = clone_menu_state(hwnd) {
                if let Ok(mut state) = state_rc.try_borrow_mut() {
                    let hit = state.hit(x as f32, y as f32);
                    state.pressed = hit;
                    state.hover = hit;
                    capture = hit.is_some();
                    redraw = true;
                }
            }
            if capture {
                SetCapture(hwnd);
            }
            if redraw {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = lparam_xy(lp);
            let mut selected: Option<SelectedMenuAction> = None;
            let mut redraw = false;
            if let Some(state_rc) = clone_menu_state(hwnd) {
                if let Ok(mut state) = state_rc.try_borrow_mut() {
                    let was = state.pressed.take();
                    let up = state.hit(x as f32, y as f32);
                    redraw = true;
                    if let Some(idx) = was.filter(|&i| Some(i) == up) {
                        if let Some(action) =
                            state.items.get(idx).filter(|it| it.enabled).map(|it| it.id)
                        {
                            state.closing = true;
                            selected = Some((action, state.on_select.take()));
                        }
                    }
                }
            }
            let _ = ReleaseCapture();
            if let Some((action, cb)) = selected {
                let _ = DestroyWindow(hwnd);
                if let Some(func) = cb {
                    func(action);
                }
            } else if redraw {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            let mut redraw = false;
            if let Some(state_rc) = clone_menu_state(hwnd) {
                if let Ok(mut state) = state_rc.try_borrow_mut() {
                    if state.pressed.take().is_some() {
                        redraw = true;
                    }
                }
            }
            if redraw {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let vk = wp.0 as u16;
            let is_repeat = ((lp.0 >> 30) & 1) != 0;
            let mut close_now = false;
            let mut redraw = false;
            let mut selected: Option<SelectedMenuAction> = None;

            if let Some(state_rc) = clone_menu_state(hwnd) {
                if let Ok(mut state) = state_rc.try_borrow_mut() {
                    match vk {
                        v if v == VK_ESCAPE.0 => {
                            state.closing = true;
                            close_now = true;
                        }
                        v if v == VK_DOWN.0 => {
                            state.hover = state.next_enabled(1);
                            redraw = true;
                        }
                        v if v == VK_UP.0 => {
                            state.hover = state.next_enabled(-1);
                            redraw = true;
                        }
                        v if v == VK_RETURN.0 && !is_repeat => {
                            if let Some(idx) = state.hover {
                                if let Some(action) =
                                    state.items.get(idx).filter(|it| it.enabled).map(|it| it.id)
                                {
                                    state.closing = true;
                                    selected = Some((action, state.on_select.take()));
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }

            if let Some((action, cb)) = selected {
                let _ = DestroyWindow(hwnd);
                if let Some(func) = cb {
                    func(action);
                }
            } else if close_now {
                let _ = DestroyWindow(hwnd);
            } else if redraw {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_ACTIVATE => {
            if (wp.0 & 0xFFFF) == WA_INACTIVE as usize {
                let mut should_destroy = false;
                if let Some(state_rc) = clone_menu_state(hwnd) {
                    if let Ok(mut state) = state_rc.try_borrow_mut() {
                        if !state.closing {
                            state.closing = true;
                            should_destroy = true;
                        }
                    }
                }
                if should_destroy {
                    let _ = DestroyWindow(hwnd);
                }
            }
            LRESULT(0)
        }
        WM_NCDESTROY => {
            let ptr = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) as *const RefCell<MenuState>;
            if !ptr.is_null() {
                drop(Rc::from_raw(ptr));
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamp_popup_origin_keeps_acrylic_menu_inside_monitor_work_area() {
        let work = (0, 0, 1920, 1032);
        let (pw, ph) = (240, 220);

        // Bottom-right near tray: must remain strictly inside work area.
        let (bx, by) = clamp_popup_origin(1900, 1020, pw, ph, work);
        assert!(bx >= work.0 && bx + pw <= work.2, "x out of bounds: {bx}");
        assert!(by >= work.1 && by + ph <= work.3, "y out of bounds: {by}");

        // Top-left near origin / negative overshoot: clamped inside work area.
        let (tx, ty) = clamp_popup_origin(-16, -8, pw, ph, work);
        assert_eq!((tx, ty), (0, 0));

        // Multi-monitor negative work_rect near top-left.
        let left_work = (-1920, 0, 0, 1040);
        let (lx, ly) = clamp_popup_origin(-1950, 10, pw, ph, left_work);
        assert_eq!((lx, ly), (-1920, 10));
        let (lx2, ly2) = clamp_popup_origin(-1950, -25, pw, ph, left_work);
        assert_eq!((lx2, ly2), (-1920, 0));

        // Oversized popup larger than work area must clamp cleanly to (left, top) without panic.
        let (ox, oy) = clamp_popup_origin(500, 400, 3000, 2000, (100, 50, 1920, 1032));
        assert_eq!((ox, oy), (100, 50));
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn acrylic_menu_enables_dwm_and_exclude_from_capture() {
        use windows::Win32::Graphics::Dwm::{
            DwmGetWindowAttribute, DWMSBT_TRANSIENTWINDOW, DWMWA_SYSTEMBACKDROP_TYPE,
            DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DWM_SYSTEMBACKDROP_TYPE,
            DWM_WINDOW_CORNER_PREFERENCE,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            GetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE,
        };

        let items = vec![
            MenuItem {
                id: MenuAction::OpenControlCenter,
                icon: '\u{E713}',
                label: "Mở bảng điều khiển".into(),
                enabled: true,
            },
            MenuItem {
                id: MenuAction::Exit,
                icon: '\u{E7E8}',
                label: "Thoát".into(),
                enabled: true,
            },
        ];
        let theme = Theme::dark([0x4C, 0xC2, 0xFF, 0xFF]);
        let mut menu = AcrylicMenu::show_at(
            HWND::default(),
            200,
            200,
            items,
            theme,
            1.0,
            Box::new(|_| {}),
        )
        .expect("AcrylicMenu::show_at");
        let hwnd = menu.hwnd();
        assert!(unsafe { IsWindow(Some(hwnd)).as_bool() });

        let mut affinity = 0u32;
        unsafe {
            GetWindowDisplayAffinity(hwnd, &mut affinity).expect("GetWindowDisplayAffinity");
        }
        assert_eq!(affinity, WDA_EXCLUDEFROMCAPTURE.0);

        let mut corner = DWM_WINDOW_CORNER_PREFERENCE::default();
        unsafe {
            DwmGetWindowAttribute(
                hwnd,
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
                hwnd,
                DWMWA_SYSTEMBACKDROP_TYPE,
                (&raw mut sb).cast(),
                std::mem::size_of::<DWM_SYSTEMBACKDROP_TYPE>() as u32,
            )
        }
        .is_ok()
        {
            assert_eq!(sb, DWMSBT_TRANSIENTWINDOW);
        }

        menu.close();
        assert!(!unsafe { IsWindow(Some(hwnd)).as_bool() });
    }
}
