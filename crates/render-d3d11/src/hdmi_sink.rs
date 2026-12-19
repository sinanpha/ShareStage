use crate::sinks::{
    destroy_sink_window, module_hinstance, register_sink_class, to_wide_nul, SwapChainTarget,
    WindowCreateGuard,
};
use crate::{D3d11Context, RenderError, RenderPlan, SingleFit, StageCompositor};
use core_domain::MonitorInfo;
use std::sync::OnceLock;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::ValidateRect;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, SetWindowPos, HWND_NOTOPMOST, HWND_TOPMOST, SWP_NOACTIVATE,
    SWP_SHOWWINDOW, WINDOW_EX_STYLE, WM_CLOSE, WM_ERASEBKGND, WM_PAINT, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

const HDMI_CLASS_NAME: &str = "ShareStageHdmiSink";
const HDMI_WINDOW_TITLE: &str = "ShareStage — HDMI Projector";
static HDMI_CLASS_ONCE: OnceLock<Result<(), String>> = OnceLock::new();

/// Borderless fullscreen output sink targeting a secondary HDMI/projector monitor.
pub struct HdmiSink {
    hwnd: HWND,
    target: SwapChainTarget,
}

impl HdmiSink {
    /// Creates a borderless `WS_POPUP` projector window covering `monitor` in exact physical pixels,
    /// shown without taking activation from the app's own windows.
    pub fn create(
        ctx: &D3d11Context,
        monitor: &MonitorInfo,
        topmost: bool,
    ) -> Result<Self, RenderError> {
        if monitor.width == 0 || monitor.height == 0 {
            return Err(RenderError::WindowCreation(
                "HDMI monitor dimensions must be non-zero".into(),
            ));
        }

        let class_wide = to_wide_nul(HDMI_CLASS_NAME);
        register_sink_class(&HDMI_CLASS_ONCE, &class_wide, Some(hdmi_wnd_proc))?;

        let title_wide = to_wide_nul(HDMI_WINDOW_TITLE);
        let hinstance = module_hinstance()?;
        let mut ex_style = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        if topmost {
            ex_style |= WS_EX_TOPMOST;
        } else {
            ex_style |= WINDOW_EX_STYLE(0);
        }

        let width_i32 = i32::try_from(monitor.width).map_err(|_| {
            RenderError::WindowCreation("HDMI monitor width exceeds i32::MAX".into())
        })?;
        let height_i32 = i32::try_from(monitor.height).map_err(|_| {
            RenderError::WindowCreation("HDMI monitor height exceeds i32::MAX".into())
        })?;

        // SAFETY: Class is registered for `hinstance`, strings are NUL-terminated UTF-16.
        let hwnd = unsafe {
            CreateWindowExW(
                ex_style,
                PCWSTR(class_wide.as_ptr()),
                PCWSTR(title_wide.as_ptr()),
                // Not WS_VISIBLE: a window created visible is activated even with
                // WS_EX_NOACTIVATE, which closes the switcher the HDMI toggle was clicked in.
                // `SetWindowPos(SWP_SHOWWINDOW | SWP_NOACTIVATE)` below shows it instead.
                WS_POPUP,
                monitor.left,
                monitor.top,
                width_i32,
                height_i32,
                None,
                None,
                Some(hinstance),
                None,
            )
        }
        .map_err(|e| RenderError::WindowCreation(format!("CreateWindowExW(HdmiSink): {e}")))?;

        let mut guard = WindowCreateGuard(Some(hwnd));

        // Explicitly apply physical monitor bounds and z-order without stealing focus.
        let insert_after = if topmost {
            HWND_TOPMOST
        } else {
            HWND_NOTOPMOST
        };
        // SAFETY: `hwnd` was just created and is owned by the calling thread.
        unsafe {
            SetWindowPos(
                hwnd,
                Some(insert_after),
                monitor.left,
                monitor.top,
                width_i32,
                height_i32,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
        }
        .map_err(|e| RenderError::WindowCreation(format!("SetWindowPos(HdmiSink): {e}")))?;

        let target = SwapChainTarget::create(ctx, hwnd, monitor.width, monitor.height)?;
        guard.0 = None;
        Ok(Self { hwnd, target })
    }

    /// Returns the raw Win32 `HWND` handle value.
    pub fn hwnd(&self) -> isize {
        self.hwnd.0 as isize
    }

    /// Renders `plan` directly to the HDMI swapchain backbuffer and presents it.
    ///
    /// Uses `Present(0, 0)` when `immediate` is `true` for sub-frame Curtain/AutoShield cuts,
    /// or `Present(1, 0)` for normal VSync presentation.
    pub fn present(
        &self,
        ctx: &D3d11Context,
        comp: &StageCompositor,
        plan: &RenderPlan<'_>,
        immediate: bool,
    ) -> Result<(), RenderError> {
        self.target
            .render_and_present(ctx, comp, plan, SingleFit::AspectFit, immediate)
    }
}

impl Drop for HdmiSink {
    fn drop(&mut self) {
        // Release D3D11 RTV & DXGI SwapChain before destroying the backing HWND.
        self.target.release();
        destroy_sink_window(self.hwnd);
    }
}

unsafe extern "system" fn hdmi_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let _ = ValidateRect(Some(hwnd), None);
            LRESULT(0)
        }
        WM_CLOSE => LRESULT(0),
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

#[cfg(all(test, feature = "win-integration"))]
mod tests {
    use super::*;
    use crate::{CurtainStyle, RenderMode};
    use std::ffi::c_void;
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowLongW, GetWindowRect, IsWindow, IsWindowVisible, GWL_EXSTYLE, GWL_STYLE,
        WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
    };

    #[test]
    fn turning_hdmi_on_leaves_the_active_window_alone() {
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, GetGUIThreadInfo, SetForegroundWindow, GUITHREADINFO,
        };
        // The switcher closes when it stops being the active window; turning HDMI on from it
        // must not make the projector window active.
        let active = || {
            let mut gi = GUITHREADINFO {
                cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
                ..Default::default()
            };
            unsafe {
                let _ = GetGUIThreadInfo(0, &mut gi);
            }
            gi.hwndActive
        };
        let ctx = D3d11Context::new(true).expect("D3d11Context::new(true) should succeed");
        let switcher = unsafe {
            CreateWindowExW(
                Default::default(),
                windows::core::w!("STATIC"),
                windows::core::w!("switcher"),
                WS_POPUP | WS_VISIBLE,
                0,
                0,
                200,
                200,
                None,
                None,
                None,
                None,
            )
            .expect("switcher stand-in")
        };
        unsafe {
            let _ = SetForegroundWindow(switcher);
        }
        let before = active();
        let monitor = MonitorInfo {
            device_name: "TEST_HDMI".to_string(),
            left: 40,
            top: 40,
            width: 320,
            height: 180,
            is_primary: false,
            dpi: 96,
        };
        let sink = HdmiSink::create(&ctx, &monitor, false).expect("HdmiSink::create");
        let hwnd = HWND(sink.hwnd() as *mut c_void);
        assert!(
            unsafe { IsWindowVisible(hwnd) }.as_bool(),
            "the projector shows"
        );
        assert_ne!(active(), hwnd, "but does not become the active window");
        assert_eq!(active(), before);
        drop(sink);
        unsafe {
            let _ = DestroyWindow(switcher);
        }
        crate::sinks::assert_no_d3d11_debug_warnings(&ctx);
    }

    #[test]
    fn hdmi_sink_creates_borderless_window_and_presents_cleanly() {
        let ctx = D3d11Context::new(true).expect("D3d11Context::new(true) should succeed");
        let comp = StageCompositor::new(&ctx).expect("StageCompositor::new should succeed");
        let monitor = MonitorInfo {
            device_name: "TEST_HDMI".to_string(),
            left: 0,
            top: 0,
            width: 320,
            height: 180,
            is_primary: false,
            dpi: 96,
        };

        let sink = HdmiSink::create(&ctx, &monitor, true).expect("HdmiSink::create should succeed");
        let raw_hwnd = sink.hwnd();
        assert_ne!(raw_hwnd, 0);
        let hwnd = HWND(raw_hwnd as *mut c_void);

        unsafe {
            assert!(IsWindow(Some(hwnd)).as_bool());
            let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
            let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            assert_ne!(style & WS_POPUP.0, 0);
            assert_ne!(style & WS_VISIBLE.0, 0);
            assert_ne!(ex_style & WS_EX_TOPMOST.0, 0);

            let mut rect = RECT::default();
            GetWindowRect(hwnd, &mut rect).expect("GetWindowRect should succeed");
            assert_eq!(
                (rect.left, rect.top, rect.right, rect.bottom),
                (0, 0, 320, 180)
            );
        }

        let plan = RenderPlan {
            mode: RenderMode::Curtain,
            curtain_style: CurtainStyle::SlateText,
        };
        sink.present(&ctx, &comp, &plan, false)
            .expect("vsync present should succeed");
        sink.present(&ctx, &comp, &plan, true)
            .expect("immediate present should succeed");

        drop(sink);
        assert!(!unsafe { IsWindow(Some(hwnd)).as_bool() });

        // Also verify non-topmost creation omits WS_EX_TOPMOST
        let non_topmost =
            HdmiSink::create(&ctx, &monitor, false).expect("non-topmost HdmiSink should succeed");
        let nt_hwnd = HWND(non_topmost.hwnd() as *mut c_void);
        let nt_ex = unsafe { GetWindowLongW(nt_hwnd, GWL_EXSTYLE) as u32 };
        assert_eq!(nt_ex & WS_EX_TOPMOST.0, 0);
        non_topmost
            .present(&ctx, &comp, &plan, false)
            .expect("non-topmost present should succeed");
        drop(non_topmost);
        assert!(!unsafe { IsWindow(Some(nt_hwnd)).as_bool() });
        crate::sinks::assert_no_d3d11_debug_warnings(&ctx);
    }
}
