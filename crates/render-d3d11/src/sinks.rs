use crate::{D3d11Context, RenderError, RenderPlan, SingleFit, StageCompositor};
use std::sync::OnceLock;
use windows::core::{Interface, HRESULT, PCWSTR};
use windows::Win32::Foundation::{GetLastError, ERROR_CLASS_ALREADY_EXISTS, HINSTANCE, HWND};
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11RenderTargetView, ID3D11Texture2D};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_IGNORE, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    IDXGIAdapter, IDXGIDevice, IDXGIFactory2, IDXGISwapChain1, DXGI_ERROR_DEVICE_REMOVED,
    DXGI_ERROR_DEVICE_RESET, DXGI_MWA_NO_ALT_ENTER, DXGI_PRESENT, DXGI_SCALING_STRETCH,
    DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG, DXGI_SWAP_EFFECT_FLIP_DISCARD,
    DXGI_USAGE_RENDER_TARGET_OUTPUT,
};
use windows::Win32::Graphics::Gdi::{GetStockObject, BLACK_BRUSH, HBRUSH};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, GetSystemMetrics, IsWindow, LoadCursorW, LoadImageW, RegisterClassExW,
    CS_HREDRAW, CS_VREDRAW, HICON, IDC_ARROW, IMAGE_ICON, LR_DEFAULTCOLOR, SM_CXICON, SM_CXSMICON,
    WNDCLASSEXW, WNDPROC,
};

/// The ShareStage icon (resource id 1, baked in by `crates/app/build.rs`) at the size of the
/// system metric `metric`; null when the executable carries none (e.g. test binaries).
fn app_icon(
    hinstance: HINSTANCE,
    metric: windows::Win32::UI::WindowsAndMessaging::SYSTEM_METRICS_INDEX,
) -> HICON {
    let size = unsafe { GetSystemMetrics(metric) };
    // SAFETY: loads a shared icon resource by ordinal from this module; failure yields null.
    unsafe {
        LoadImageW(
            Some(hinstance),
            // MAKEINTRESOURCE(1)
            PCWSTR(std::ptr::without_provenance::<u16>(1)),
            IMAGE_ICON,
            size,
            size,
            LR_DEFAULTCOLOR,
        )
    }
    .map(|h| HICON(h.0))
    .unwrap_or_default()
}

pub(crate) const DEFAULT_STAGE_WIDTH: u32 = 1280;
pub(crate) const DEFAULT_STAGE_HEIGHT: u32 = 720;
pub(crate) const MIN_STAGE_CLIENT_WIDTH: u32 = 320;
pub(crate) const MIN_STAGE_CLIENT_HEIGHT: u32 = 180;
pub(crate) const MAX_STAGE_CLIENT_WIDTH: u32 = 3840;
pub(crate) const MAX_STAGE_CLIENT_HEIGHT: u32 = 2160;
pub(crate) const NATIVE_FALLBACK_STAGE_WIDTH: u32 = 1920;
pub(crate) const NATIVE_FALLBACK_STAGE_HEIGHT: u32 = 1080;

/// Clamps a requested stage client resolution to `[320..=3840] x [180..=2160]`,
/// defaulting to `1920x1080` when either dimension is zero.
pub fn clamp_stage_resolution(req_w: u32, req_h: u32) -> (u32, u32) {
    if req_w == 0 || req_h == 0 {
        return (NATIVE_FALLBACK_STAGE_WIDTH, NATIVE_FALLBACK_STAGE_HEIGHT);
    }
    (
        req_w.clamp(MIN_STAGE_CLIENT_WIDTH, MAX_STAGE_CLIENT_WIDTH),
        req_h.clamp(MIN_STAGE_CLIENT_HEIGHT, MAX_STAGE_CLIENT_HEIGHT),
    )
}

/// Clamps a requested Teams Stage client area (`req_w` x `req_h`) so that adding non-client
/// window chrome (`chrome_w` x `chrome_h`) fits inside the target monitor work area
/// (`work_w` x `work_h`), preserving the requested aspect ratio (typically 16:9).
pub fn clamp_stage_client_size(
    req_w: u32,
    req_h: u32,
    work_w: u32,
    work_h: u32,
    chrome_w: u32,
    chrome_h: u32,
) -> (u32, u32) {
    let (req_w, req_h) = if req_w == 0 || req_h == 0 {
        (DEFAULT_STAGE_WIDTH, DEFAULT_STAGE_HEIGHT)
    } else {
        (req_w, req_h)
    };

    let avail_w = work_w.saturating_sub(chrome_w);
    let avail_h = work_h.saturating_sub(chrome_h);
    if avail_w == 0 || avail_h == 0 {
        return (avail_w.max(1), avail_h.max(1));
    }

    if req_w <= avail_w && req_h <= avail_h {
        return (req_w, req_h);
    }

    let lhs = (avail_w as u64) * (req_h as u64);
    let rhs = (avail_h as u64) * (req_w as u64);
    if lhs <= rhs {
        let h = ((lhs + (req_w as u64 / 2)) / req_w as u64) as u32;
        (avail_w, h.clamp(1, avail_h))
    } else {
        let w = ((rhs + (req_h as u64 / 2)) / req_h as u64) as u32;
        (w.clamp(1, avail_w), avail_h)
    }
}

/// Shared flip-discard DXGI SwapChain + backbuffer RTV backing both output sinks.
pub(crate) struct SwapChainTarget {
    swap_chain: Option<IDXGISwapChain1>,
    rtv: Option<ID3D11RenderTargetView>,
    width: u32,
    height: u32,
}

impl SwapChainTarget {
    pub(crate) fn create(
        ctx: &D3d11Context,
        hwnd: HWND,
        width: u32,
        height: u32,
    ) -> Result<Self, RenderError> {
        let w = width.max(1);
        let h = height.max(1);

        let dxgi_device: IDXGIDevice = ctx
            .device()
            .cast()
            .map_err(|e| RenderError::ResourceCreation(format!("QI IDXGIDevice: {e}")))?;
        // SAFETY: `dxgi_device` is a valid `IDXGIDevice` owned by `ctx`.
        let adapter: IDXGIAdapter = unsafe { dxgi_device.GetAdapter() }
            .map_err(|e| RenderError::ResourceCreation(format!("IDXGIDevice::GetAdapter: {e}")))?;
        // SAFETY: `adapter` always has an `IDXGIFactory2` parent on Windows 8+.
        let factory: IDXGIFactory2 = unsafe { adapter.GetParent() }
            .map_err(|e| RenderError::ResourceCreation(format!("IDXGIAdapter::GetParent: {e}")))?;

        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: w,
            Height: h,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            Stereo: false.into(),
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            AlphaMode: DXGI_ALPHA_MODE_IGNORE,
            Flags: 0,
        };

        // SAFETY: `ctx.device()` and `hwnd` are valid; `desc` uses FLIP_DISCARD with 2 BGRA8 buffers.
        let swap_chain =
            unsafe { factory.CreateSwapChainForHwnd(ctx.device(), hwnd, &desc, None, None) }
                .map_err(|e| map_dxgi_error(ctx, "CreateSwapChainForHwnd", e))?;

        // Prevent DXGI from hijacking Alt+Enter into exclusive fullscreen mode.
        // SAFETY: `hwnd` is associated with `swap_chain` created by `factory`.
        unsafe {
            let _ = factory.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER);
        }

        let rtv = create_backbuffer_rtv(ctx, &swap_chain)?;
        Ok(Self {
            swap_chain: Some(swap_chain),
            rtv: Some(rtv),
            width: w,
            height: h,
        })
    }

    #[cfg(all(test, feature = "win-integration"))]
    pub(crate) fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub(crate) fn render_and_present(
        &self,
        ctx: &D3d11Context,
        comp: &StageCompositor,
        plan: &RenderPlan<'_>,
        fit: SingleFit,
        immediate: bool,
    ) -> Result<(), RenderError> {
        let rtv = self.rtv.as_ref().ok_or_else(|| {
            RenderError::ResourceCreation("swapchain backbuffer RTV is unavailable".into())
        })?;
        let swap_chain = self
            .swap_chain
            .as_ref()
            .ok_or_else(|| RenderError::ResourceCreation("swapchain is unavailable".into()))?;

        comp.render_to_target_with_fit(ctx, rtv, self.width, self.height, plan, fit)?;

        let sync_interval = u32::from(!immediate);
        // SAFETY: `swap_chain` backbuffer RTV is unbound by `render_to_target` before `Present`.
        let hr = unsafe { swap_chain.Present(sync_interval, DXGI_PRESENT(0)) };
        classify_present_hresult(hr, ctx.is_device_removed())
    }

    pub(crate) fn resize(
        &mut self,
        ctx: &D3d11Context,
        new_w: u32,
        new_h: u32,
    ) -> Result<(), RenderError> {
        if new_w == 0
            || new_h == 0
            || (new_w == self.width && new_h == self.height && self.rtv.is_some())
        {
            return Ok(());
        }

        // Unbind and drop every backbuffer RTV reference before `ResizeBuffers`.
        // SAFETY: Unbinding render targets on Main Thread immediate context is always valid.
        unsafe {
            ctx.context().OMSetRenderTargets(None, None);
        }
        self.rtv = None;

        let swap_chain = self.swap_chain.as_ref().ok_or_else(|| {
            RenderError::ResourceCreation("swapchain is unavailable for resize".into())
        })?;

        // SAFETY: All outstanding views to swapchain buffers have been released above.
        unsafe {
            swap_chain
                .ResizeBuffers(
                    0,
                    new_w,
                    new_h,
                    DXGI_FORMAT_UNKNOWN,
                    DXGI_SWAP_CHAIN_FLAG(0),
                )
                .map_err(|e| map_dxgi_error(ctx, "ResizeBuffers", e))?;
        }

        let rtv = create_backbuffer_rtv(ctx, swap_chain)?;
        self.rtv = Some(rtv);
        self.width = new_w;
        self.height = new_h;
        Ok(())
    }

    pub(crate) fn release(&mut self) {
        self.rtv = None;
        self.swap_chain = None;
    }
}

fn create_backbuffer_rtv(
    ctx: &D3d11Context,
    swap_chain: &IDXGISwapChain1,
) -> Result<ID3D11RenderTargetView, RenderError> {
    let device: &ID3D11Device = ctx.device();
    // SAFETY: Buffer 0 always exists on a valid swapchain.
    let backbuffer: ID3D11Texture2D = unsafe { swap_chain.GetBuffer(0) }
        .map_err(|e| map_dxgi_error(ctx, "SwapChain::GetBuffer(0)", e))?;
    let mut rtv: Option<ID3D11RenderTargetView> = None;
    // SAFETY: `backbuffer` is created with `DXGI_USAGE_RENDER_TARGET_OUTPUT`.
    unsafe {
        device
            .CreateRenderTargetView(&backbuffer, None, Some(&mut rtv))
            .map_err(|e| map_dxgi_error(ctx, "CreateRenderTargetView(backbuffer)", e))?;
    }
    rtv.ok_or_else(|| RenderError::ResourceCreation("missing backbuffer RTV".into()))
}

pub(crate) fn classify_present_hresult(
    hr: HRESULT,
    device_already_removed: bool,
) -> Result<(), RenderError> {
    if hr.is_ok() {
        return Ok(());
    }
    if hr == DXGI_ERROR_DEVICE_REMOVED || hr == DXGI_ERROR_DEVICE_RESET || device_already_removed {
        return Err(RenderError::DeviceRemoved);
    }
    Err(RenderError::PresentFailed(format!(
        "IDXGISwapChain1::Present failed: 0x{:08X}",
        hr.0 as u32
    )))
}

fn map_dxgi_error(ctx: &D3d11Context, op: &str, err: windows::core::Error) -> RenderError {
    let code = err.code();
    if code == DXGI_ERROR_DEVICE_REMOVED
        || code == DXGI_ERROR_DEVICE_RESET
        || ctx.is_device_removed()
    {
        RenderError::DeviceRemoved
    } else {
        RenderError::ResourceCreation(format!("{op}: {err}"))
    }
}

pub(crate) fn to_wide_nul(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub(crate) fn module_hinstance() -> Result<HINSTANCE, RenderError> {
    // SAFETY: `GetModuleHandleW(None)` returns the current executable's `HMODULE`.
    unsafe { GetModuleHandleW(None) }
        .map(Into::into)
        .map_err(|e| RenderError::WindowCreation(format!("GetModuleHandleW: {e}")))
}

pub(crate) fn register_sink_class(
    once: &OnceLock<Result<(), String>>,
    class_name_wide: &[u16],
    wnd_proc: WNDPROC,
) -> Result<(), RenderError> {
    let hinstance = module_hinstance()?;
    let res = once.get_or_init(|| {
        // SAFETY: `IDC_ARROW` and `BLACK_BRUSH` are standard shared system resources.
        let cursor = unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default();
        let bg = HBRUSH(unsafe { GetStockObject(BLACK_BRUSH) }.0);
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: wnd_proc,
            hInstance: hinstance,
            hCursor: cursor,
            hIcon: app_icon(hinstance, SM_CXICON),
            hIconSm: app_icon(hinstance, SM_CXSMICON),
            hbrBackground: bg,
            lpszClassName: PCWSTR(class_name_wide.as_ptr()),
            ..Default::default()
        };
        // SAFETY: `class_name_wide` is NUL-terminated UTF-16 and `wc.cbSize` matches `WNDCLASSEXW`.
        let atom = unsafe { RegisterClassExW(&wc) };
        if atom == 0 {
            let last_err = unsafe { GetLastError() };
            if last_err != ERROR_CLASS_ALREADY_EXISTS {
                return Err(format!("RegisterClassExW failed: {:?}", last_err));
            }
        }
        Ok(())
    });

    res.clone().map_err(RenderError::WindowCreation)
}

/// RAII guard that destroys an `HWND` on drop unless disarmed after sink initialization succeeds.
pub(crate) struct WindowCreateGuard(pub(crate) Option<HWND>);

impl Drop for WindowCreateGuard {
    fn drop(&mut self) {
        if let Some(hwnd) = self.0.take() {
            destroy_sink_window(hwnd);
        }
    }
}

pub(crate) fn destroy_sink_window(hwnd: HWND) {
    if !hwnd.is_invalid() && unsafe { IsWindow(Some(hwnd)).as_bool() } {
        // SAFETY: `hwnd` is a valid window created by this sink.
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }
}

#[cfg(all(test, feature = "win-integration"))]
pub(crate) fn assert_no_d3d11_debug_warnings(ctx: &D3d11Context) {
    use windows::Win32::Graphics::Direct3D11::{
        ID3D11InfoQueue, D3D11_CREATE_DEVICE_DEBUG, D3D11_MESSAGE,
        D3D11_MESSAGE_SEVERITY_CORRUPTION, D3D11_MESSAGE_SEVERITY_ERROR,
        D3D11_MESSAGE_SEVERITY_WARNING,
    };

    if (unsafe { ctx.device().GetCreationFlags() } & D3D11_CREATE_DEVICE_DEBUG.0) == 0 {
        return;
    }
    let Ok(queue) = ctx.device().cast::<ID3D11InfoQueue>() else {
        return;
    };
    unsafe {
        let count = queue.GetNumStoredMessagesAllowedByRetrievalFilter();
        let mut bad_messages = Vec::new();
        for idx in 0..count {
            let mut len = 0usize;
            if queue.GetMessage(idx, None, &mut len).is_ok() && len > 0 {
                let mut buf = vec![0u64; len.div_ceil(8)];
                let msg_ptr = buf.as_mut_ptr().cast::<D3D11_MESSAGE>();
                if queue.GetMessage(idx, Some(msg_ptr), &mut len).is_ok() {
                    let msg = &*msg_ptr;
                    if matches!(
                        msg.Severity,
                        D3D11_MESSAGE_SEVERITY_CORRUPTION
                            | D3D11_MESSAGE_SEVERITY_ERROR
                            | D3D11_MESSAGE_SEVERITY_WARNING
                    ) {
                        let desc = if !msg.pDescription.is_null() && msg.DescriptionByteLength > 0 {
                            let slice = std::slice::from_raw_parts(
                                msg.pDescription,
                                msg.DescriptionByteLength.saturating_sub(1),
                            );
                            String::from_utf8_lossy(slice).into_owned()
                        } else {
                            format!("D3D11 message id {:?}", msg.ID)
                        };
                        bad_messages.push(desc);
                    }
                }
            }
        }
        assert!(
            bad_messages.is_empty(),
            "D3D11 debug layer reported warnings/errors: {bad_messages:?}"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::S_OK;
    use windows::Win32::Graphics::Dxgi::DXGI_ERROR_INVALID_CALL;

    #[test]
    fn clamp_stage_client_size_fits_1080p_laptop_work_area_preserving_16_9() {
        // Laptop 1920x1080 with 48px taskbar -> work_h = 1032, chrome = 16x39
        let (w, h) = clamp_stage_client_size(1920, 1080, 1920, 1032, 16, 39);
        assert!(w + 16 <= 1920 && h + 39 <= 1032);
        assert!(((w as f32 / h as f32) - (16.0 / 9.0)).abs() < 0.02);
        // Default 1280x720 fits without shrinking
        assert_eq!(
            clamp_stage_client_size(1280, 720, 1920, 1032, 16, 39),
            (1280, 720)
        );
    }

    #[test]
    fn clamp_stage_client_size_handles_width_limit_and_degenerate_bounds() {
        // Narrow work area where width is the limiting axis
        let (w, h) = clamp_stage_client_size(1280, 720, 1000, 900, 16, 39);
        assert!(w + 16 <= 1000 && h + 39 <= 900);
        assert!(((w as f32 / h as f32) - (16.0 / 9.0)).abs() < 0.02);

        // Zero requested size defaults to 1280x720 before clamping
        assert_eq!(
            clamp_stage_client_size(0, 0, 1920, 1032, 16, 39),
            (1280, 720)
        );

        // Degenerate work area never returns 0x0 or panics
        let (dw, dh) = clamp_stage_client_size(1280, 720, 10, 20, 16, 39);
        assert!(dw >= 1 && dh >= 1);
    }

    #[test]
    fn clamp_stage_resolution_preserves_exact_native_and_bounds_extremes() {
        assert_eq!(clamp_stage_resolution(0, 0), (1920, 1080));
        assert_eq!(clamp_stage_resolution(1920, 0), (1920, 1080));
        assert_eq!(clamp_stage_resolution(1920, 1080), (1920, 1080));
        assert_eq!(clamp_stage_resolution(1920, 1032), (1920, 1032));
        assert_eq!(clamp_stage_resolution(2560, 1440), (2560, 1440));
        assert_eq!(clamp_stage_resolution(100, 50), (320, 180));
        assert_eq!(clamp_stage_resolution(7680, 4320), (3840, 2160));
    }

    #[test]
    fn classify_present_hresult_maps_device_removed_and_reset() {
        assert!(classify_present_hresult(S_OK, false).is_ok());
        // DXGI_STATUS_OCCLUDED (0x087A0001) is a non-error success status.
        assert!(classify_present_hresult(HRESULT(0x087A_0001), false).is_ok());

        assert!(matches!(
            classify_present_hresult(DXGI_ERROR_DEVICE_REMOVED, false),
            Err(RenderError::DeviceRemoved)
        ));
        assert!(matches!(
            classify_present_hresult(DXGI_ERROR_DEVICE_RESET, false),
            Err(RenderError::DeviceRemoved)
        ));
        assert!(matches!(
            classify_present_hresult(DXGI_ERROR_INVALID_CALL, true),
            Err(RenderError::DeviceRemoved)
        ));
        assert!(matches!(
            classify_present_hresult(DXGI_ERROR_INVALID_CALL, false),
            Err(RenderError::PresentFailed(_))
        ));
    }
}
