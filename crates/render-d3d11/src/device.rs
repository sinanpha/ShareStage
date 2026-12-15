use crate::RenderError;
use windows::core::Interface;
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_11_0,
    D3D_FEATURE_LEVEL_11_1,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Multithread,
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CREATE_DEVICE_DEBUG, D3D11_CREATE_DEVICE_FLAG,
    D3D11_SDK_VERSION,
};

/// Shared Direct3D 11 device and immediate context owned by the Main Thread.
#[derive(Debug)]
pub struct D3d11Context {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
}

impl D3d11Context {
    /// Creates a shared D3D11 device and immediate context with BGRA support and multithread protection.
    ///
    /// When `enable_debug` is `true` and the Windows D3D11 SDK debug layer is missing, falls back
    /// cleanly to non-debug creation. Falls back from hardware to WARP only if hardware initialization fails.
    pub fn new(enable_debug: bool) -> Result<Self, RenderError> {
        let (device, context) = create_device_with_fallbacks(enable_debug)?;

        // Safety net for WGC internal capture threads alongside single-owner Main Thread context use.
        if let Ok(multithread) = device.cast::<ID3D11Multithread>() {
            // SAFETY: `multithread` is queried directly from the newly created `device`.
            unsafe {
                let _ = multithread.SetMultithreadProtected(true);
            }
        }

        Ok(Self { device, context })
    }

    /// Returns a reference to the shared `ID3D11Device`.
    pub fn device(&self) -> &ID3D11Device {
        &self.device
    }

    /// Returns a reference to the Main-Thread immediate `ID3D11DeviceContext`.
    pub fn context(&self) -> &ID3D11DeviceContext {
        &self.context
    }

    /// Returns `true` if the underlying GPU device has been removed or reset.
    pub fn is_device_removed(&self) -> bool {
        // SAFETY: `GetDeviceRemovedReason` is a thread-safe query on a valid `ID3D11Device`.
        unsafe { self.device.GetDeviceRemovedReason().is_err() }
    }
}

fn create_device_with_fallbacks(
    enable_debug: bool,
) -> Result<(ID3D11Device, ID3D11DeviceContext), RenderError> {
    let base_flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
    let debug_flags = base_flags | D3D11_CREATE_DEVICE_DEBUG;

    if enable_debug {
        if let Ok((dev, ctx)) = try_create_device(D3D_DRIVER_TYPE_HARDWARE, debug_flags) {
            return Ok((dev, ctx));
        }
        tracing::warn!(
            "D3D11 hardware device creation with debug layer failed; retrying without debug layer"
        );
    }

    match try_create_device(D3D_DRIVER_TYPE_HARDWARE, base_flags) {
        Ok((dev, ctx)) => Ok((dev, ctx)),
        Err(hw_err) => {
            tracing::warn!(
                error = ?hw_err,
                "D3D11 hardware device creation failed; falling back to WARP"
            );
            if enable_debug {
                if let Ok((dev, ctx)) = try_create_device(D3D_DRIVER_TYPE_WARP, debug_flags) {
                    return Ok((dev, ctx));
                }
            }
            try_create_device(D3D_DRIVER_TYPE_WARP, base_flags)
                .map_err(|warp_err| RenderError::DeviceCreation(warp_err.to_string()))
        }
    }
}

fn try_create_device(
    driver_type: D3D_DRIVER_TYPE,
    flags: D3D11_CREATE_DEVICE_FLAG,
) -> windows::core::Result<(ID3D11Device, ID3D11DeviceContext)> {
    let feature_levels = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0];
    let mut device: Option<ID3D11Device> = None;
    let mut context: Option<ID3D11DeviceContext> = None;

    // SAFETY: All out-pointers are valid stack options and `feature_levels` stays live for the call.
    unsafe {
        D3D11CreateDevice(
            None,
            driver_type,
            Default::default(),
            flags,
            Some(&feature_levels),
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )?;
    }

    let device =
        device.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?;
    let context =
        context.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?;
    Ok((device, context))
}
