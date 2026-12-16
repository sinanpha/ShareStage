use crate::sinks::{
    clamp_stage_client_size, clamp_stage_resolution, destroy_sink_window, module_hinstance,
    register_sink_class, to_wide_nul, SwapChainTarget, WindowCreateGuard, DEFAULT_STAGE_HEIGHT,
    DEFAULT_STAGE_WIDTH,
};
use crate::{D3d11Context, RenderError, RenderPlan, StageCompositor};
use std::ffi::c_void;
use std::mem::size_of;
use std::sync::OnceLock;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, ValidateRect, HMONITOR, MONITORINFO,
    MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, EnumThreadWindows, GetClientRect, GetWindow,
    GetWindowLongPtrW, GetWindowRect, IsIconic, IsZoomed, PostMessageW, SetForegroundWindow,
    SetWindowLongPtrW, SetWindowPos, SetWindowTextW, ShowWindow, SystemParametersInfoW,
    CREATESTRUCTW, GWLP_USERDATA, GW_HWNDPREV, GW_OWNER, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT,
    HTCAPTION, HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, HWND_BOTTOM, HWND_TOP, MINMAXINFO,
    NCCALCSIZE_PARAMS, SC_MINIMIZE, SM_CXPADDEDBORDER, SM_CXSIZEFRAME, SM_CYSIZEFRAME,
    SPI_GETWORKAREA, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW,
    SW_RESTORE, SW_SHOWNOACTIVATE, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WINDOW_EX_STYLE, WM_CLOSE,
    WM_ERASEBKGND, WM_GETMINMAXINFO, WM_NCCALCSIZE, WM_NCCREATE, WM_NCDESTROY, WM_NCHITTEST,
    WM_PAINT, WM_SYSCOMMAND, WS_OVERLAPPEDWINDOW,
};

const TEAMS_CLASS_NAME: &str = "ShareStageTeamsStageSink";
const MIN_STAGE_WIDTH: i32 = 320;
const MIN_STAGE_HEIGHT: i32 = 180;
const MAX_STAGE_TRACK_WIDTH: i32 = 4096;
const MAX_STAGE_TRACK_HEIGHT: i32 = 2304;
/// Width of the grab zone along each edge for resizing, in DIPs.
const RESIZE_EDGE_DIP: i32 = 8;
static TEAMS_CLASS_ONCE: OnceLock<Result<(), String>> = OnceLock::new();

struct TeamsWndState {
    notify_hwnd: isize,
    close_request_msg: u32,
}

/// Persistent `WS_OVERLAPPEDWINDOW` 16:9 stage window compatible with Microsoft Teams and Google Meet.
///
/// It keeps the overlapped style (so Meet and Teams list it by its title) but has no title bar:
/// the whole window is picture, draggable anywhere and resizable from its edges. The app draws
/// its border and buttons in a separate, uncaptured popup (`ui_hud::attach_stage_frame`).
pub struct TeamsStageSink {
    hwnd: HWND,
    target: SwapChainTarget,
}

impl TeamsStageSink {
    /// Creates the Teams/Meet-compatible stage window (`WS_OVERLAPPEDWINDOW`, no `WS_EX_TOOLWINDOW`),
    /// shown without activation and tucked behind the user's windows,
    /// clamping the requested client size cleanly within the primary monitor work area.
    pub fn create(
        ctx: &D3d11Context,
        req_w: u32,
        req_h: u32,
        notify_hwnd: isize,
        close_request_msg: u32,
        title: &str,
    ) -> Result<Self, RenderError> {
        let class_wide = to_wide_nul(TEAMS_CLASS_NAME);
        register_sink_class(&TEAMS_CLASS_ONCE, &class_wide, Some(teams_wnd_proc))?;

        let (work_rect, _) = primary_work_area();
        let work_w = (work_rect.right - work_rect.left).max(1) as u32;
        let work_h = (work_rect.bottom - work_rect.top).max(1) as u32;
        let (chrome_w, chrome_h) = (0, 0);

        let (client_w, client_h) = fit_client(req_w, req_h, work_w, work_h, chrome_w, chrome_h);

        let win_w = client_w.saturating_add(chrome_w);
        let win_h = client_h.saturating_add(chrome_h);
        let win_x = work_rect.left + ((work_w as i32 - win_w as i32).max(0) / 2);
        let win_y = work_rect.top + ((work_h as i32 - win_h as i32).max(0) / 2);

        let title_wide = to_wide_nul(title);
        let hinstance = module_hinstance()?;

        let mut pending_state = Some(Box::new(TeamsWndState {
            notify_hwnd,
            close_request_msg,
        }));

        // SAFETY: Class is registered for `hinstance`, `pending_state` lives on stack across `CreateWindowExW`
        // and is moved into `GWLP_USERDATA` inside `WM_NCCREATE`.
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                PCWSTR(class_wide.as_ptr()),
                PCWSTR(title_wide.as_ptr()),
                WS_OVERLAPPEDWINDOW,
                win_x,
                win_y,
                win_w as i32,
                win_h as i32,
                None,
                None,
                Some(hinstance),
                Some((&raw mut pending_state).cast::<c_void>()),
            )
        }
        .map_err(|e| {
            RenderError::WindowCreation(format!("CreateWindowExW(TeamsStageSink): {e}"))
        })?;

        let mut guard = WindowCreateGuard(Some(hwnd));
        // Square corners: the picture fills the window edge to edge.
        unsafe {
            let pref = DWMWCP_DONOTROUND;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&raw const pref).cast::<c_void>(),
                size_of_val(&pref) as u32,
            );
        }
        // Shown without taking the foreground and tucked behind the user's windows: Meet and
        // Teams still list and capture it, but it does not cover what the user works in.
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
        tuck_behind_hwnd(hwnd);

        let mut actual_rc = RECT::default();
        let (swap_w, swap_h) = if unsafe { GetClientRect(hwnd, &mut actual_rc) }.is_ok() {
            (
                (actual_rc.right - actual_rc.left).max(1) as u32,
                (actual_rc.bottom - actual_rc.top).max(1) as u32,
            )
        } else {
            (client_w, client_h)
        };

        let target = SwapChainTarget::create(ctx, hwnd, swap_w, swap_h)?;
        guard.0 = None;
        Ok(Self { hwnd, target })
    }

    /// Sets the window title (Meet and Teams list the window by it).
    pub fn set_title(&self, title: &str) {
        let wide = to_wide_nul(title);
        // SAFETY: `self.hwnd` is owned by this sink; `wide` is NUL-terminated UTF-16.
        unsafe {
            let _ = SetWindowTextW(self.hwnd, PCWSTR(wide.as_ptr()));
        }
    }

    /// Returns the raw Win32 `HWND` handle value.
    pub fn hwnd(&self) -> isize {
        self.hwnd.0 as isize
    }

    /// Sends the stage window to the bottom of the Z-order without minimizing or hiding it,
    /// keeping DWM frame capture alive for Teams / Google Meet.
    pub fn tuck_behind(&self) {
        tuck_behind_hwnd(self.hwnd);
    }

    /// Brings the stage window to the top of the Z-order (restoring only if externally iconic).
    pub fn bring_to_front(&self) {
        // SAFETY: `self.hwnd` is owned by this sink on the Main Thread.
        unsafe {
            if IsIconic(self.hwnd).as_bool() {
                let _ = ShowWindow(self.hwnd, SW_RESTORE);
            }
            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND_TOP),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
            );
            let _ = SetForegroundWindow(self.hwnd);
        }
    }

    /// Resizes the window and DXGI swapchain to `(req_w, req_h)` (1:1 when it fits), shrunk
    /// with its aspect kept when the window would not fit its monitor's work area. A window
    /// the user maximized keeps its size; only the swapchain follows it.
    pub fn set_client_size(
        &mut self,
        ctx: &D3d11Context,
        req_w: u32,
        req_h: u32,
    ) -> Result<(), RenderError> {
        if unsafe { IsZoomed(self.hwnd) }.as_bool() {
            return self.resize_if_needed(ctx);
        }
        let (work_rect, _) = window_work_area(self.hwnd);
        let work_w = (work_rect.right - work_rect.left).max(1) as u32;
        let work_h = (work_rect.bottom - work_rect.top).max(1) as u32;
        let (chrome_w, chrome_h) = (0, 0);

        let (client_w, client_h) = fit_client(req_w, req_h, work_w, work_h, chrome_w, chrome_h);
        let win_w = client_w.saturating_add(chrome_w);
        let win_h = client_h.saturating_add(chrome_h);

        let mut cur_rc = RECT::default();
        let (win_x, win_y) = if unsafe { GetWindowRect(self.hwnd, &mut cur_rc) }.is_ok() {
            let x = if win_w <= work_w {
                let max_x = (work_rect.right - win_w as i32).max(work_rect.left);
                cur_rc.left.clamp(work_rect.left, max_x)
            } else {
                work_rect.left + ((work_w as i32 - win_w as i32) / 2)
            };
            let max_y = (work_rect.bottom - win_h as i32).max(work_rect.top);
            let y = cur_rc.top.clamp(work_rect.top, max_y);
            (x, y)
        } else {
            (
                work_rect.left + ((work_w as i32 - win_w as i32) / 2),
                work_rect.top + ((work_h as i32 - win_h as i32).max(0) / 2),
            )
        };

        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                None,
                win_x,
                win_y,
                win_w as i32,
                win_h as i32,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        self.resize_if_needed(ctx)
    }

    /// Resizes the DXGI swapchain buffers if the window's client area changed.
    ///
    /// Drops all outstanding backbuffer RTV references before calling `ResizeBuffers`, then recreates the RTV.
    pub fn resize_if_needed(&mut self, ctx: &D3d11Context) -> Result<(), RenderError> {
        let mut rc = RECT::default();
        // SAFETY: `self.hwnd` is a live window owned by this sink.
        if unsafe { GetClientRect(self.hwnd, &mut rc) }.is_err() {
            return Ok(());
        }
        let new_w = (rc.right - rc.left).max(0) as u32;
        let new_h = (rc.bottom - rc.top).max(0) as u32;
        self.target.resize(ctx, new_w, new_h)
    }

    /// Ensures swapchain size matches the current client area, renders `plan`, and presents it.
    pub fn present(
        &mut self,
        ctx: &D3d11Context,
        comp: &StageCompositor,
        plan: &RenderPlan<'_>,
        immediate: bool,
    ) -> Result<(), RenderError> {
        self.resize_if_needed(ctx)?;
        self.target.render_and_present(ctx, comp, plan, immediate)
    }

    #[cfg(all(test, feature = "win-integration"))]
    pub(crate) fn swapchain_size(&self) -> (u32, u32) {
        self.target.size()
    }
}

impl Drop for TeamsStageSink {
    fn drop(&mut self) {
        // Release D3D11 RTV & DXGI SwapChain before destroying the backing HWND.
        self.target.release();
        destroy_sink_window(self.hwnd);
    }
}

fn tuck_behind_hwnd(hwnd: HWND) {
    // SAFETY: `HWND_BOTTOM` with `SWP_NOACTIVATE` tucks behind active apps while staying non-iconic.
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_BOTTOM),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
    // Windows the stage owns (the app's presenter frame) do not follow it down by themselves:
    // put each one right above it.
    unsafe {
        let _ = EnumThreadWindows(
            GetCurrentThreadId(),
            Some(sink_owned_just_above),
            LPARAM(hwnd.0 as isize),
        );
    }
}

unsafe extern "system" fn sink_owned_just_above(hwnd: HWND, owner: LPARAM) -> windows::core::BOOL {
    let stage = HWND(owner.0 as *mut c_void);
    if GetWindow(hwnd, GW_OWNER).ok() == Some(stage) {
        if let Ok(above) = GetWindow(stage, GW_HWNDPREV) {
            if above != hwnd {
                let _ = SetWindowPos(
                    hwnd,
                    Some(above),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        }
    }
    true.into()
}

fn window_work_area(hwnd: HWND) -> (RECT, HMONITOR) {
    let hmon = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    let mut mi = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if unsafe { GetMonitorInfoW(hmon, &mut mi) }.as_bool() {
        return (mi.rcWork, hmon);
    }
    primary_work_area()
}

fn primary_work_area() -> (RECT, HMONITOR) {
    // SAFETY: `MonitorFromPoint` always returns a valid monitor handle with `MONITOR_DEFAULTTOPRIMARY`.
    let hmon = unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) };
    let mut mi = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if unsafe { GetMonitorInfoW(hmon, &mut mi) }.as_bool() {
        return (mi.rcWork, hmon);
    }

    let mut spi_rc = RECT::default();
    if unsafe {
        SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some((&raw mut spi_rc).cast::<c_void>()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .is_ok()
    {
        return (spi_rc, hmon);
    }

    (
        RECT {
            left: 0,
            top: 0,
            right: DEFAULT_STAGE_WIDTH as i32,
            bottom: DEFAULT_STAGE_HEIGHT as i32,
        },
        hmon,
    )
}

/// The stage client size for a `req_w`×`req_h` capture: exact (sharp 1:1) when the window
/// with its frame fits the `work_w`×`work_h` work area, otherwise shrunk to fit with the
/// capture's aspect kept, so the window never spills under the taskbar or off screen.
fn fit_client(
    req_w: u32,
    req_h: u32,
    work_w: u32,
    work_h: u32,
    chrome_w: u32,
    chrome_h: u32,
) -> (u32, u32) {
    let (w, h) = clamp_stage_resolution(req_w, req_h);
    clamp_stage_client_size(w, h, work_w, work_h, chrome_w, chrome_h)
}

/// Hit-test code for screen point `(x, y)` on a title-bar-less stage with window rect `rc`:
/// edges and corners resize (unless maximized), everything else drags like a title bar.
fn stage_hit_test(rc: RECT, x: i32, y: i32, edge: i32, maximized: bool) -> u32 {
    if maximized {
        return HTCAPTION;
    }
    let left = x < rc.left + edge;
    let right = x >= rc.right - edge;
    let top = y < rc.top + edge;
    let bottom = y >= rc.bottom - edge;
    match (left, right, top, bottom) {
        (true, _, true, _) => HTTOPLEFT,
        (_, true, true, _) => HTTOPRIGHT,
        (true, _, _, true) => HTBOTTOMLEFT,
        (_, true, _, true) => HTBOTTOMRIGHT,
        (true, _, _, _) => HTLEFT,
        (_, true, _, _) => HTRIGHT,
        (_, _, true, _) => HTTOP,
        (_, _, _, true) => HTBOTTOM,
        _ => HTCAPTION,
    }
}

unsafe fn wnd_state<'a>(hwnd: HWND) -> Option<&'a TeamsWndState> {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const TeamsWndState;
    if ptr.is_null() {
        None
    } else {
        Some(&*ptr)
    }
}

unsafe extern "system" fn teams_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_NCCREATE => {
            if lparam.0 != 0 {
                let cs = &*(lparam.0 as *const CREATESTRUCTW);
                if !cs.lpCreateParams.is_null() {
                    let slot = &mut *cs.lpCreateParams.cast::<Option<Box<TeamsWndState>>>();
                    if let Some(boxed) = slot.take() {
                        let ptr = Box::into_raw(boxed);
                        SetWindowLongPtrW(hwnd, GWLP_USERDATA, ptr as isize);
                    }
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_NCDESTROY => {
            let ptr = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) as *mut TeamsWndState;
            if !ptr.is_null() {
                drop(Box::from_raw(ptr));
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_NCCALCSIZE => {
            // No title bar or frame: the client area is the whole window. A maximized window
            // hangs its invisible frame off the screen edges, so trim that back in.
            if wparam.0 != 0 && lparam.0 != 0 && IsZoomed(hwnd).as_bool() {
                let params = &mut *(lparam.0 as *mut NCCALCSIZE_PARAMS);
                let dpi = GetDpiForWindow(hwnd).max(96);
                let pad = GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
                let fx = GetSystemMetricsForDpi(SM_CXSIZEFRAME, dpi) + pad;
                let fy = GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) + pad;
                let rc = &mut params.rgrc[0];
                rc.left += fx;
                rc.right -= fx;
                rc.top += fy;
                rc.bottom -= fy;
            }
            LRESULT(0)
        }
        WM_NCHITTEST => {
            let x = (lparam.0 & 0xFFFF) as u16 as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as i32;
            let mut rc = RECT::default();
            let _ = GetWindowRect(hwnd, &mut rc);
            let edge = RESIZE_EDGE_DIP * GetDpiForWindow(hwnd).max(96) as i32 / 96;
            LRESULT(stage_hit_test(rc, x, y, edge, IsZoomed(hwnd).as_bool()) as isize)
        }
        WM_GETMINMAXINFO => {
            let res = DefWindowProcW(hwnd, msg, wparam, lparam);
            if lparam.0 != 0 {
                let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
                let mut mi = MONITORINFO {
                    cbSize: size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                if GetMonitorInfoW(hmon, &mut mi).as_bool() {
                    let work_w = (mi.rcWork.right - mi.rcWork.left).max(1);
                    let work_h = (mi.rcWork.bottom - mi.rcWork.top).max(1);
                    let mmi = &mut *(lparam.0 as *mut MINMAXINFO);
                    mmi.ptMinTrackSize.x = MIN_STAGE_WIDTH.min(work_w);
                    mmi.ptMinTrackSize.y = MIN_STAGE_HEIGHT.min(work_h);
                    mmi.ptMaxTrackSize.x = mmi.ptMaxTrackSize.x.max(MAX_STAGE_TRACK_WIDTH);
                    mmi.ptMaxTrackSize.y = mmi.ptMaxTrackSize.y.max(MAX_STAGE_TRACK_HEIGHT);
                }
            }
            res
        }
        WM_SYSCOMMAND => {
            // Never allow TeamsStageSink to minimize (DWM pauses capture of iconic windows).
            if (wparam.0 & 0xFFF0) == SC_MINIMIZE as usize {
                tuck_behind_hwnd(hwnd);
                return LRESULT(0);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_CLOSE => {
            if let Some(state) = wnd_state(hwnd) {
                if state.notify_hwnd != 0 && state.close_request_msg != 0 {
                    let target = HWND(state.notify_hwnd as *mut c_void);
                    let _ =
                        PostMessageW(Some(target), state.close_request_msg, WPARAM(0), LPARAM(0));
                }
            }
            // Keep window alive; app runtime decides whether to prompt before closing.
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let _ = ValidateRect(Some(hwnd), None);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

#[cfg(all(test, feature = "win-integration"))]
mod tests {
    use super::*;
    use crate::{CurtainStyle, RenderMode};
    use std::ffi::c_void;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetWindowLongW,
        GetWindowTextW, IsIconic, IsWindow, IsWindowVisible, PeekMessageW, RegisterClassExW,
        SendMessageW, SetWindowPos, TranslateMessage, UnregisterClassW, GWL_EXSTYLE, GWL_STYLE,
        HWND_MESSAGE, MSG, PM_REMOVE, SC_MINIMIZE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER,
        WM_APP, WM_CLOSE, WM_SYSCOMMAND, WNDCLASSEXW, WS_EX_TOOLWINDOW, WS_VISIBLE,
    };

    unsafe extern "system" fn notify_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }

    #[test]
    fn teams_sink_has_no_toolwindow_and_minimize_tucks_instead_of_iconic() {
        let class_name: Vec<u16> = format!("ShareStageTeamsNotifyTest_{}\0", std::process::id())
            .encode_utf16()
            .collect();
        let hinstance = unsafe { GetModuleHandleW(None).expect("GetModuleHandleW") };
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(notify_wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        let atom = unsafe { RegisterClassExW(&wc) };
        assert_ne!(atom, 0);

        struct ClassGuard(Vec<u16>, windows::Win32::Foundation::HINSTANCE);
        impl Drop for ClassGuard {
            fn drop(&mut self) {
                unsafe {
                    let _ = UnregisterClassW(PCWSTR(self.0.as_ptr()), Some(self.1));
                }
            }
        }
        let _class_guard = ClassGuard(class_name.clone(), hinstance.into());

        let notify_hwnd = unsafe {
            CreateWindowExW(
                Default::default(),
                PCWSTR(class_name.as_ptr()),
                PCWSTR::null(),
                Default::default(),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                Some(hinstance.into()),
                None,
            )
            .expect("create notify_hwnd")
        };
        struct NotifyWindowGuard(HWND);
        impl Drop for NotifyWindowGuard {
            fn drop(&mut self) {
                unsafe {
                    let _ = DestroyWindow(self.0);
                }
            }
        }
        let _notify_guard = NotifyWindowGuard(notify_hwnd);

        const CLOSE_REQ_MSG: u32 = WM_APP + 77;
        let ctx = D3d11Context::new(true).expect("D3d11Context::new(true) should succeed");
        let comp = StageCompositor::new(&ctx).expect("StageCompositor::new should succeed");

        let mut sink = TeamsStageSink::create(
            &ctx,
            1280,
            720,
            notify_hwnd.0 as isize,
            CLOSE_REQ_MSG,
            "ShareStage — Chọn cửa sổ này để share",
        )
        .expect("TeamsStageSink::create should succeed");

        let raw_hwnd = sink.hwnd();
        assert_ne!(raw_hwnd, 0);
        let hwnd = HWND(raw_hwnd as *mut c_void);

        unsafe {
            assert!(IsWindow(Some(hwnd)).as_bool());
            assert!(IsWindowVisible(hwnd).as_bool());
            let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
            let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            assert_ne!(style & WS_VISIBLE.0, 0);
            assert_eq!(ex_style & WS_EX_TOOLWINDOW.0, 0);

            let mut title_buf = [0u16; 128];
            let len = GetWindowTextW(hwnd, &mut title_buf);
            let title = String::from_utf16_lossy(&title_buf[..len as usize]);
            assert_eq!(title, "ShareStage — Chọn cửa sổ này để share");

            // Clicking Minimize sends WM_SYSCOMMAND(SC_MINIMIZE) -> must tuck_behind without minimizing
            let _ = SendMessageW(
                hwnd,
                WM_SYSCOMMAND,
                Some(WPARAM(SC_MINIMIZE as usize)),
                Some(LPARAM(0)),
            );
            assert!(!IsIconic(hwnd).as_bool());
            assert!(IsWindowVisible(hwnd).as_bool());
        }

        sink.tuck_behind();
        assert!(!unsafe { IsIconic(hwnd).as_bool() });
        sink.bring_to_front();
        assert!(!unsafe { IsIconic(hwnd).as_bool() });

        let plan = RenderPlan {
            mode: RenderMode::Standby,
            curtain_style: CurtainStyle::SlateText,
        };
        sink.present(&ctx, &comp, &plan, false)
            .expect("vsync present should succeed");

        // Resize window and verify resize_if_needed + present succeed cleanly
        unsafe {
            SetWindowPos(
                hwnd,
                None,
                0,
                0,
                800,
                500,
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            )
            .expect("SetWindowPos resize should succeed");
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, Some(hwnd), 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        sink.resize_if_needed(&ctx)
            .expect("resize_if_needed should succeed");
        let mut client_rc = RECT::default();
        unsafe { GetClientRect(hwnd, &mut client_rc) }.expect("GetClientRect after resize");
        assert_eq!(
            sink.swapchain_size(),
            (
                (client_rc.right - client_rc.left) as u32,
                (client_rc.bottom - client_rc.top) as u32
            )
        );
        sink.present(&ctx, &comp, &plan, true)
            .expect("immediate present after resize should succeed");

        sink.set_client_size(&ctx, 960, 540)
            .expect("set_client_size should succeed");
        let (sw, sh) = sink.swapchain_size();
        assert!(sw > 0 && sh > 0);
        assert!(((sw as f32 / sh as f32) - (16.0 / 9.0)).abs() < 0.02);

        // Sending WM_CLOSE must post CLOSE_REQ_MSG to notify_hwnd without destroying the window
        unsafe {
            let _ = SendMessageW(hwnd, WM_CLOSE, Some(WPARAM(0)), Some(LPARAM(0)));
            assert!(IsWindow(Some(hwnd)).as_bool());

            let mut msg = MSG::default();
            let mut saw_close_req = false;
            while PeekMessageW(&mut msg, Some(notify_hwnd), 0, 0, PM_REMOVE).as_bool() {
                if msg.message == CLOSE_REQ_MSG {
                    saw_close_req = true;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            assert!(
                saw_close_req,
                "WM_CLOSE must post close_request_msg to notify_hwnd"
            );
        }

        drop(sink);
        assert!(!unsafe { IsWindow(Some(hwnd)).as_bool() });
        crate::sinks::assert_no_d3d11_debug_warnings(&ctx);
    }

    #[test]
    fn teams_sink_honors_exact_1080p_when_it_fits_its_work_area() {
        let ctx = D3d11Context::new(true).expect("D3d11Context::new(true) should succeed");
        let sink = TeamsStageSink::create(&ctx, 1920, 1080, 0, 0, TEST_TITLE)
            .expect("TeamsStageSink::create(1920, 1080) should succeed");
        let hwnd = HWND(sink.hwnd() as *mut c_void);

        let (work_rc, _) = primary_work_area();
        let mut win_rc = RECT::default();
        unsafe {
            windows::Win32::UI::WindowsAndMessaging::GetWindowRect(hwnd, &mut win_rc)
                .expect("GetWindowRect should succeed");
        }
        assert!(
            win_rc.top >= work_rc.top,
            "window titlebar top {} went above work_rc.top {}",
            win_rc.top,
            work_rc.top
        );

        // Exact 1080p when the framed window fits the work area; otherwise shrunk to fit.
        let (work_w, work_h) = (
            (work_rc.right - work_rc.left) as u32,
            (work_rc.bottom - work_rc.top) as u32,
        );
        // No title bar: the client area is the whole window.
        if 1920 <= work_w && 1080 <= work_h {
            assert_eq!(sink.swapchain_size(), (1920, 1080));
        } else {
            assert_inside(win_rc, work_rc, "1080p on a small work area");
        }
        drop(sink);
        crate::sinks::assert_no_d3d11_debug_warnings(&ctx);
    }

    fn window_rect(hwnd: HWND) -> RECT {
        let mut rc = RECT::default();
        unsafe {
            windows::Win32::UI::WindowsAndMessaging::GetWindowRect(hwnd, &mut rc)
                .expect("GetWindowRect should succeed");
        }
        rc
    }

    fn assert_inside(rc: RECT, work: RECT, what: &str) {
        assert!(
            rc.left >= work.left
                && rc.top >= work.top
                && rc.right <= work.right
                && rc.bottom <= work.bottom,
            "{what}: window {:?} spills out of work area {:?}",
            (rc.left, rc.top, rc.right, rc.bottom),
            (work.left, work.top, work.right, work.bottom),
        );
    }

    const TEST_TITLE: &str = "ShareStage test";

    #[test]
    fn stage_has_no_title_bar_and_drags_anywhere_but_resizes_from_its_edges() {
        let ctx = D3d11Context::new(true).expect("D3d11Context::new(true) should succeed");
        let sink = TeamsStageSink::create(&ctx, 1280, 720, 0, 0, TEST_TITLE)
            .expect("TeamsStageSink::create should succeed");
        let hwnd = HWND(sink.hwnd() as *mut c_void);
        let win = window_rect(hwnd);
        let mut client = RECT::default();
        unsafe { GetClientRect(hwnd, &mut client) }.expect("GetClientRect");
        assert_eq!(
            (client.right, client.bottom),
            (win.right - win.left, win.bottom - win.top),
            "the picture fills the whole window"
        );
        assert_eq!(sink.swapchain_size(), (1280, 720));
        drop(sink);
        crate::sinks::assert_no_d3d11_debug_warnings(&ctx);

        let rc = RECT {
            left: 100,
            top: 100,
            right: 900,
            bottom: 550,
        };
        assert_eq!(stage_hit_test(rc, 500, 300, 8, false), HTCAPTION);
        assert_eq!(stage_hit_test(rc, 102, 300, 8, false), HTLEFT);
        assert_eq!(stage_hit_test(rc, 899, 549, 8, false), HTBOTTOMRIGHT);
        assert_eq!(stage_hit_test(rc, 500, 101, 8, false), HTTOP);
        assert_eq!(stage_hit_test(rc, 102, 101, 8, true), HTCAPTION);
    }

    #[test]
    fn tucking_the_stage_takes_the_windows_it_owns_along() {
        use windows::Win32::UI::WindowsAndMessaging::WS_POPUP;
        let ctx = D3d11Context::new(true).expect("D3d11Context::new(true) should succeed");
        let sink = TeamsStageSink::create(&ctx, 1280, 720, 0, 0, TEST_TITLE)
            .expect("TeamsStageSink::create should succeed");
        let stage = HWND(sink.hwnd() as *mut c_void);
        let owned = unsafe {
            CreateWindowExW(
                Default::default(),
                windows::core::w!("STATIC"),
                windows::core::w!("frame"),
                WS_POPUP,
                0,
                0,
                10,
                10,
                Some(stage),
                None,
                None,
                None,
            )
            .expect("owned window")
        };
        unsafe {
            let _ = ShowWindow(owned, SW_SHOWNOACTIVATE);
        }
        sink.bring_to_front();
        sink.tuck_behind();
        // The first visible window above the stage is the one it owns (hidden IME helper
        // windows may sit in between).
        let mut above = unsafe { GetWindow(stage, GW_HWNDPREV) }.ok();
        while let Some(h) = above {
            if unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(h) }.as_bool() {
                break;
            }
            above = unsafe { GetWindow(h, GW_HWNDPREV) }.ok();
        }
        assert_eq!(above, Some(owned));
        drop(sink);
        assert!(!unsafe { IsWindow(Some(owned)) }.as_bool());
        crate::sinks::assert_no_d3d11_debug_warnings(&ctx);
    }

    #[test]
    fn retitling_the_meet_window_changes_its_title() {
        let ctx = D3d11Context::new(true).expect("D3d11Context::new(true) should succeed");
        let sink = TeamsStageSink::create(&ctx, 1280, 720, 0, 0, "Tiêu đề Việt")
            .expect("TeamsStageSink::create should succeed");
        let hwnd = HWND(sink.hwnd() as *mut c_void);
        let read = || {
            let mut buf = [0u16; 128];
            let len = unsafe { GetWindowTextW(hwnd, &mut buf) };
            String::from_utf16_lossy(&buf[..len as usize])
        };
        assert_eq!(read(), "Tiêu đề Việt");
        sink.set_title("ShareStage — Pick this window to share");
        assert_eq!(read(), "ShareStage — Pick this window to share");
        drop(sink);
        crate::sinks::assert_no_d3d11_debug_warnings(&ctx);
    }

    #[test]
    fn new_teams_sink_opens_tucked_behind_other_windows() {
        use windows::Win32::UI::WindowsAndMessaging::{
            GetForegroundWindow, GetWindow, GetWindowLongW, IsWindowVisible, GW_HWNDNEXT,
            WS_CAPTION,
        };
        let ctx = D3d11Context::new(true).expect("D3d11Context::new(true) should succeed");
        let sink = TeamsStageSink::create(&ctx, 1280, 720, 0, 0, TEST_TITLE)
            .expect("TeamsStageSink::create should succeed");
        let hwnd = HWND(sink.hwnd() as *mut c_void);
        unsafe {
            // Still visible and not minimized: Meet keeps receiving frames.
            assert!(IsWindowVisible(hwnd).as_bool());
            assert!(!IsIconic(hwnd).as_bool());
            assert_ne!(GetForegroundWindow(), hwnd, "must not take the foreground");
            // No other visible captioned window sits below it.
            let mut below = GetWindow(hwnd, GW_HWNDNEXT).unwrap_or_default();
            while !below.is_invalid() {
                let style = GetWindowLongW(below, GWL_STYLE) as u32;
                assert!(
                    !(IsWindowVisible(below).as_bool() && style & WS_CAPTION.0 == WS_CAPTION.0),
                    "a visible app window {below:?} is below the new Meet window"
                );
                below = GetWindow(below, GW_HWNDNEXT).unwrap_or_default();
            }
        }
        drop(sink);
        crate::sinks::assert_no_d3d11_debug_warnings(&ctx);
    }

    #[test]
    fn teams_sink_never_grows_past_its_work_area() {
        let ctx = D3d11Context::new(true).expect("D3d11Context::new(true) should succeed");
        let (work, _) = primary_work_area();
        // A maximized source window is about as big as the work area itself; with the title
        // bar on top a 1:1 copy cannot fit, so the window must shrink (keeping the aspect).
        let big_w = (work.right - work.left) as u32;
        let big_h = (work.bottom - work.top) as u32;

        let mut sink = TeamsStageSink::create(&ctx, big_w, big_h, 0, 0, TEST_TITLE)
            .expect("TeamsStageSink::create should succeed");
        let hwnd = HWND(sink.hwnd() as *mut c_void);
        assert_inside(window_rect(hwnd), work, "create");

        sink.set_client_size(&ctx, 3840, 2160)
            .expect("set_client_size should succeed");
        assert_inside(window_rect(hwnd), work, "set_client_size");
        let (sw, sh) = sink.swapchain_size();
        let aspect = sw as f64 / sh as f64;
        assert!((aspect - 16.0 / 9.0).abs() < 0.01, "aspect kept: {sw}x{sh}");

        // A capture that fits keeps its exact size (sharp 1:1).
        sink.set_client_size(&ctx, 800, 500)
            .expect("set_client_size should succeed");
        assert_eq!(sink.swapchain_size(), (800, 500));
        drop(sink);
        crate::sinks::assert_no_d3d11_debug_warnings(&ctx);
    }

    #[test]
    fn maximized_teams_sink_is_left_maximized_when_the_capture_size_changes() {
        let ctx = D3d11Context::new(true).expect("D3d11Context::new(true) should succeed");
        let mut sink = TeamsStageSink::create(&ctx, 1280, 720, 0, 0, TEST_TITLE)
            .expect("TeamsStageSink::create should succeed");
        let hwnd = HWND(sink.hwnd() as *mut c_void);
        unsafe {
            let _ = ShowWindow(hwnd, windows::Win32::UI::WindowsAndMessaging::SW_MAXIMIZE);
        }
        let maximized = window_rect(hwnd);

        sink.set_client_size(&ctx, 3840, 2160)
            .expect("set_client_size should succeed");
        assert!(unsafe { windows::Win32::UI::WindowsAndMessaging::IsZoomed(hwnd) }.as_bool());
        let after = window_rect(hwnd);
        assert_eq!(
            (after.left, after.top, after.right, after.bottom),
            (
                maximized.left,
                maximized.top,
                maximized.right,
                maximized.bottom
            ),
            "the user's maximized window must not be resized"
        );
        drop(sink);
        crate::sinks::assert_no_d3d11_debug_warnings(&ctx);
    }
}
