use crate::sinks::{
    clamp_stage_client_size, clamp_stage_resolution, destroy_sink_window, module_hinstance,
    register_sink_class, to_wide_nul, SwapChainTarget, WindowCreateGuard, DEFAULT_STAGE_HEIGHT,
    DEFAULT_STAGE_WIDTH,
};
use crate::{D3d11Context, RenderError, RenderPlan, SingleFit, StageCompositor};
use std::ffi::c_void;
use std::mem::size_of;
use std::sync::OnceLock;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DwmSetWindowAttribute, DWMSBT_TRANSIENTWINDOW, DWMWA_CLOAKED,
    DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, ValidateRect, HMONITOR, MONITORINFO,
    MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, GetAwarenessFromDpiAwarenessContext, GetDpiForMonitor,
    GetThreadDpiAwarenessContext, DPI_AWARENESS_PER_MONITOR_AWARE, MDT_EFFECTIVE_DPI,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AdjustWindowRectEx, CreateWindowExW, DefWindowProcW, GetClientRect, GetForegroundWindow,
    GetShellWindow, GetWindow, GetWindowLongPtrW, GetWindowLongW, GetWindowRect, IsIconic,
    IsWindowVisible, IsZoomed, PostMessageW, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos,
    SetWindowTextW, ShowWindow, SystemParametersInfoW, CREATESTRUCTW, GWLP_USERDATA, GWL_EXSTYLE,
    GW_HWNDFIRST, GW_HWNDNEXT, HWND_BOTTOM, HWND_TOP, MINMAXINFO, SC_MINIMIZE, SPI_GETWORKAREA,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SW_RESTORE,
    SW_SHOWNOACTIVATE, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WINDOW_EX_STYLE, WM_CLOSE, WM_DESTROY,
    WM_ERASEBKGND, WM_GETMINMAXINFO, WM_NCCREATE, WM_NCDESTROY, WM_PAINT, WM_SYSCOMMAND,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_OVERLAPPEDWINDOW,
};

const TEAMS_CLASS_NAME: &str = "ShareStageTeamsStageSink";
/// The stage window's own AppUserModelID: the taskbar (and docks that group the same way)
/// gives it a button of its own instead of grouping it with the bar under ShareStage, where a
/// click on a two-window button only opens the thumbnails and a second click shows the stage.
pub const STAGE_APP_ID: &str = "ShareStage.Stage";
const MIN_STAGE_WIDTH: i32 = 320;
const MIN_STAGE_HEIGHT: i32 = 180;
const MAX_STAGE_TRACK_WIDTH: i32 = 4096;
const MAX_STAGE_TRACK_HEIGHT: i32 = 2304;
static TEAMS_CLASS_ONCE: OnceLock<Result<(), String>> = OnceLock::new();

struct TeamsWndState {
    notify_hwnd: isize,
    close_request_msg: u32,
}

/// Persistent `WS_OVERLAPPEDWINDOW` 16:9 stage window compatible with Microsoft Teams and Google Meet.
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

        let (work_rect, primary_mon) = primary_work_area();
        let work_w = (work_rect.right - work_rect.left).max(1) as u32;
        let work_h = (work_rect.bottom - work_rect.top).max(1) as u32;
        let (chrome_w, chrome_h) = estimate_overlapped_chrome(primary_mon);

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
        style_title_bar_mica(hwnd);
        set_window_app_id(hwnd, Some(STAGE_APP_ID));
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
        let (work_rect, mon) = window_work_area(self.hwnd);
        let work_w = (work_rect.right - work_rect.left).max(1) as u32;
        let work_h = (work_rect.bottom - work_rect.top).max(1) as u32;
        let (chrome_w, chrome_h) = estimate_overlapped_chrome(mon);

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
        // The stage is sized to the capture but kept inside the work area, so it is often a
        // few percent smaller: crop that thin band rather than resample the whole picture.
        self.target
            .render_and_present(ctx, comp, plan, SingleFit::CropSlightOverflow, immediate)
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

/// Gives the title bar a dark, see-through Windows 11 Acrylic look (what is behind the window
/// shows through, blurred) instead of the plain white caption; the picture below it is
/// unchanged. Older Windows ignores the attributes.
fn style_title_bar_mica(hwnd: HWND) {
    let dark: i32 = 1;
    let backdrop = DWMSBT_TRANSIENTWINDOW;
    // SAFETY: `hwnd` is a live window owned by this sink; the values match each attribute.
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const dark).cast::<c_void>(),
            size_of_val(&dark) as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE,
            (&raw const backdrop).cast::<c_void>(),
            size_of_val(&backdrop) as u32,
        );
    }
}

/// Sends the stage to the bottom, as close to a real minimize as capture allows: when it was
/// the active window, the window now on top becomes active, as a minimize would do. A buried
/// stage that stayed active made the taskbar treat the next click on its button as "minimize"
/// (the stage stayed hidden), so it took a second click to bring it back.
/// Sets (or, with `None`, clears) `hwnd`'s AppUserModelID, which decides the taskbar button
/// it is grouped under. It must be cleared again before the window is destroyed.
fn set_window_app_id(hwnd: HWND, id: Option<&str>) {
    use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
    use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
    use windows::Win32::UI::Shell::PropertiesSystem::{
        IPropertyStore, SHGetPropertyStoreForWindow,
    };

    // SAFETY: `hwnd` is a live window of this thread; the store is used and released here.
    let result = unsafe {
        SHGetPropertyStoreForWindow::<IPropertyStore>(hwnd).and_then(|store| {
            let value = id.map(PROPVARIANT::from).unwrap_or_default();
            store.SetValue(&PKEY_AppUserModel_ID, &value)?;
            store.Commit()
        })
    };
    if let Err(err) = result {
        tracing::warn!(error = %err, "teams_sink_app_id_failed");
    }
}

/// The AppUserModelID set on `hwnd`, if any.
#[cfg(all(test, feature = "win-integration"))]
fn window_app_id(hwnd: HWND) -> Option<String> {
    use windows::core::BSTR;
    use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
    use windows::Win32::UI::Shell::PropertiesSystem::{
        IPropertyStore, SHGetPropertyStoreForWindow,
    };

    // SAFETY: read-only query on a live window.
    unsafe {
        let store = SHGetPropertyStoreForWindow::<IPropertyStore>(hwnd).ok()?;
        let value = store.GetValue(&PKEY_AppUserModel_ID).ok()?;
        if value.is_empty() {
            return None;
        }
        BSTR::try_from(&value).ok().map(|b| b.to_string())
    }
}

fn tuck_behind_hwnd(hwnd: HWND) {
    // SAFETY: plain Win32 calls on windows of this desktop; `hwnd` is owned by this sink.
    unsafe {
        let was_active = GetForegroundWindow() == hwnd;
        // `HWND_BOTTOM` with `SWP_NOACTIVATE` tucks behind active apps while staying non-iconic.
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_BOTTOM),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
        if was_active {
            let next = top_app_window_other_than(hwnd).unwrap_or_else(|| GetShellWindow());
            if !next.is_invalid() {
                let _ = SetForegroundWindow(next);
            }
        }
    }
}

/// Gives the keyboard focus to the next app window below `skip`, or to the desktop when there is
/// none, as minimizing `skip` would. Returns whether one took it.
pub fn focus_next_app_window(skip: isize) -> bool {
    // SAFETY: plain Win32 calls on windows of this desktop.
    unsafe {
        let next = top_app_window_other_than(HWND(skip as *mut c_void))
            .unwrap_or_else(|| GetShellWindow());
        !next.is_invalid() && SetForegroundWindow(next).as_bool()
    }
}

/// The highest visible app window in the Z-order other than `skip` (no tool windows,
/// minimized or cloaked windows): the one a minimize would activate.
fn top_app_window_other_than(skip: HWND) -> Option<HWND> {
    // SAFETY: read-only Win32 queries walking the top-level Z-order.
    unsafe {
        let mut cur = GetWindow(skip, GW_HWNDFIRST).ok();
        let mut steps = 0;
        while let Some(w) = cur.filter(|w| !w.is_invalid()) {
            steps += 1;
            if steps > 512 {
                break;
            }
            let ex = GetWindowLongW(w, GWL_EXSTYLE) as u32;
            let mut cloaked: u32 = 0;
            let _ = DwmGetWindowAttribute(
                w,
                DWMWA_CLOAKED,
                (&raw mut cloaked).cast::<c_void>(),
                size_of::<u32>() as u32,
            );
            // Tool windows and windows that never take activation (such as ShareStage's own
            // bar) are skipped, as a minimize skips them.
            if w != skip
                && IsWindowVisible(w).as_bool()
                && !IsIconic(w).as_bool()
                && (ex & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0)) == 0
                && cloaked == 0
            {
                return Some(w);
            }
            cur = GetWindow(w, GW_HWNDNEXT).ok();
        }
        None
    }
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

fn estimate_overlapped_chrome(primary_mon: HMONITOR) -> (u32, u32) {
    let mut rc = RECT::default();
    // SAFETY: Reading thread DPI awareness context is always safe.
    let awareness = unsafe { GetAwarenessFromDpiAwarenessContext(GetThreadDpiAwarenessContext()) };
    let ok = if awareness == DPI_AWARENESS_PER_MONITOR_AWARE && !primary_mon.is_invalid() {
        let mut dpi_x = 96u32;
        let mut dpi_y = 96u32;
        let dpi =
            if unsafe { GetDpiForMonitor(primary_mon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) }
                .is_ok()
                && dpi_x > 0
            {
                dpi_x
            } else {
                96
            };
        unsafe {
            AdjustWindowRectExForDpi(&mut rc, WS_OVERLAPPEDWINDOW, false, WINDOW_EX_STYLE(0), dpi)
        }
    } else {
        unsafe { AdjustWindowRectEx(&mut rc, WS_OVERLAPPEDWINDOW, false, WINDOW_EX_STYLE(0)) }
    };

    if ok.is_ok() {
        (
            (rc.right - rc.left).max(0) as u32,
            (rc.bottom - rc.top).max(0) as u32,
        )
    } else {
        (16, 39)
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
        WM_DESTROY => {
            set_window_app_id(hwnd, None);
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_NCDESTROY => {
            let ptr = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) as *mut TeamsWndState;
            if !ptr.is_null() {
                drop(Box::from_raw(ptr));
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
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
            "ShareStage · Trình chiếu",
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
            assert_eq!(title, "ShareStage · Trình chiếu");

            // Its own taskbar button, not grouped with the bar: one window, one click.
            let _ = windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_APARTMENTTHREADED,
            );
            assert_eq!(window_app_id(hwnd).as_deref(), Some(STAGE_APP_ID));

            // Clicking Minimize sends WM_SYSCOMMAND(SC_MINIMIZE) -> must tuck_behind without minimizing
            let _ = SendMessageW(
                hwnd,
                WM_SYSCOMMAND,
                Some(WPARAM(SC_MINIMIZE as usize)),
                Some(LPARAM(0)),
            );
            assert!(!IsIconic(hwnd).as_bool());
            assert!(IsWindowVisible(hwnd).as_bool());

            // Minimizing the active stage hands activation on, as a real minimize does, so the
            // taskbar's next click on its button brings it back instead of "minimizing" again.
            let _ = SetForegroundWindow(hwnd);
            if GetForegroundWindow() == hwnd {
                let _ = SendMessageW(
                    hwnd,
                    WM_SYSCOMMAND,
                    Some(WPARAM(SC_MINIMIZE as usize)),
                    Some(LPARAM(0)),
                );
                assert_ne!(
                    GetForegroundWindow(),
                    hwnd,
                    "the buried stage is no longer active"
                );
            }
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
    fn teams_sink_honors_exact_1080p_when_it_fits_with_accessible_titlebar() {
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
        let (chrome_w, chrome_h) = estimate_overlapped_chrome(primary_work_area().1);
        if 1920 + chrome_w <= work_w && 1080 + chrome_h <= work_h {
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
    fn the_title_bar_is_dark_acrylic() {
        use windows::Win32::Graphics::Dwm::DWM_SYSTEMBACKDROP_TYPE;
        let ctx = D3d11Context::new(true).expect("D3d11Context::new(true) should succeed");
        let sink = TeamsStageSink::create(&ctx, 1280, 720, 0, 0, TEST_TITLE)
            .expect("TeamsStageSink::create should succeed");
        let hwnd = HWND(sink.hwnd() as *mut c_void);
        let mut dark: i32 = 0;
        let mut backdrop = DWM_SYSTEMBACKDROP_TYPE(0);
        unsafe {
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                (&raw mut dark).cast::<c_void>(),
                size_of_val(&dark) as u32,
            )
            .expect("dark mode attribute");
            // Windows builds without system backdrops refuse the query; nothing to check there.
            if DwmGetWindowAttribute(
                hwnd,
                DWMWA_SYSTEMBACKDROP_TYPE,
                (&raw mut backdrop).cast::<c_void>(),
                size_of_val(&backdrop) as u32,
            )
            .is_ok()
            {
                assert_eq!(backdrop, DWMSBT_TRANSIENTWINDOW);
            }
        }
        assert_eq!(dark, 1);
        drop(sink);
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
        sink.set_title("ShareStage · Presenting");
        assert_eq!(read(), "ShareStage · Presenting");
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
    fn handing_activation_on_skips_windows_that_never_take_it() {
        use windows::core::w;
        use windows::Win32::UI::WindowsAndMessaging::{
            DestroyWindow, WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
        };
        // A topmost no-activate window on top of everything, like ShareStage's own bar.
        let bar = unsafe {
            CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOPMOST,
                w!("STATIC"),
                w!("bar"),
                WS_POPUP | WS_VISIBLE,
                10,
                10,
                120,
                40,
                None,
                None,
                None,
                None,
            )
        }
        .expect("bar window");
        let ctx = D3d11Context::new(true).expect("D3d11Context::new(true) should succeed");
        let sink = TeamsStageSink::create(&ctx, 1280, 720, 0, 0, TEST_TITLE)
            .expect("TeamsStageSink::create should succeed");
        let stage = HWND(sink.hwnd() as *mut c_void);

        let next = top_app_window_other_than(stage);
        assert_ne!(next, Some(bar), "the bar never takes activation");
        assert_ne!(next, Some(stage));

        drop(sink);
        unsafe {
            let _ = DestroyWindow(bar);
        }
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
