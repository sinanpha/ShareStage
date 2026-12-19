use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use core_domain::WindowId;
use parking_lot::Mutex;
use windows::core::{h, AgileReference, IInspectable, Interface, Ref, HRESULT};
use windows::Foundation::Metadata::ApiInformation;
use windows::Foundation::TypedEventHandler;
use windows::Graphics::Capture::{
    Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession,
};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::{E_ACCESSDENIED, HWND};
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11Texture2D, D3D11_TEXTURE2D_DESC};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::System::WinRT::Direct3D11::{
    CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;

use crate::gate::RecordGate;
use crate::recorder::query_qpc_100ns;
use crate::RecordError;

const REGDB_E_CLASSNOTREG: HRESULT = HRESULT(0x8004_0154_u32 as i32);
/// One surface for WGC to write into, one for the latest published frame and one the recorder
/// is encoding: frames stay checked out of the pool until they are encoded.
const POOL_FRAME_BUFFER_COUNT: i32 = 3;

pub(crate) struct WgcFrame {
    pub texture: ID3D11Texture2D,
    pub content_size: (u32, u32),
    pub qpc_100ns: i64,
    _lease: FrameLease,
}

/// Holds a captured frame's pool surface (which `WgcFrame::texture` points into) until the
/// frame is dropped. Closing the frame earlier lets WGC write the next frame into that same
/// surface while it is still being encoded, mixing two moments into one video frame.
struct FrameLease(Direct3D11CaptureFrame);

impl Drop for FrameLease {
    fn drop(&mut self) {
        let _ = self.0.Close();
    }
}

// SAFETY: `ID3D11Texture2D` is a free-threaded D3D11 COM resource whose `GetDesc` and refcount
// operations are thread-safe; all `ID3D11DeviceContext` usage stays on the recorder worker thread.
unsafe impl Send for WgcFrame {}
unsafe impl Sync for WgcFrame {}

pub(crate) struct WgcSource {
    item: GraphicsCaptureItem,
    frame_pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    frame_arrived_token: i64,
    closed_token: i64,
    alive: Arc<AtomicBool>,
    target_closed: Arc<AtomicBool>,
    latest_frame: Arc<Mutex<Option<WgcFrame>>>,
    publish_lock: Arc<Mutex<()>>,
}

impl WgcSource {
    pub(crate) fn start(
        d3d_device: &ID3D11Device,
        target: WindowId,
        initial_cursor: bool,
        gate: Arc<RecordGate>,
    ) -> Result<Self, RecordError> {
        let supported = GraphicsCaptureSession::IsSupported().map_err(|err| {
            if err.code() == REGDB_E_CLASSNOTREG {
                RecordError::UnsupportedOs
            } else {
                RecordError::CaptureInit(format!(
                    "GraphicsCaptureSession::IsSupported failed: {err}"
                ))
            }
        })?;
        if !supported {
            return Err(RecordError::UnsupportedOs);
        }

        if target.0 == 0 {
            return Err(RecordError::CaptureInit(
                "target WindowId is null (0)".into(),
            ));
        }
        let target_hwnd = HWND(target.0 as usize as *mut c_void);

        let dxgi_device: IDXGIDevice = d3d_device.cast().map_err(|e| {
            RecordError::DeviceInit(format!("cast ID3D11Device to IDXGIDevice failed: {e}"))
        })?;
        // SAFETY: `dxgi_device` is a valid DXGI device created by `d3d_device`.
        let inspectable =
            unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi_device) }.map_err(|e| {
                RecordError::DeviceInit(format!("CreateDirect3D11DeviceFromDXGIDevice failed: {e}"))
            })?;
        let winrt_device: IDirect3DDevice = inspectable
            .cast()
            .map_err(|e| RecordError::DeviceInit(format!("cast to IDirect3DDevice failed: {e}")))?;

        let interop: IGraphicsCaptureItemInterop = windows::core::factory::<
            GraphicsCaptureItem,
            IGraphicsCaptureItemInterop,
        >()
        .map_err(|e| {
            RecordError::CaptureInit(format!("IGraphicsCaptureItemInterop factory failed: {e}"))
        })?;
        // SAFETY: `target_hwnd` is non-zero; `CreateForWindow` validates HWND and privilege access.
        let item: GraphicsCaptureItem =
            unsafe { interop.CreateForWindow(target_hwnd) }.map_err(|e| {
                if e.code() == E_ACCESSDENIED {
                    RecordError::AccessDeniedElevated
                } else {
                    RecordError::CaptureInit(format!("CreateForWindow failed: {e}"))
                }
            })?;

        let raw_size = item.Size().map_err(|e| {
            RecordError::CaptureInit(format!("GraphicsCaptureItem::Size failed: {e}"))
        })?;
        let initial_size = SizeInt32 {
            Width: raw_size.Width.max(1),
            Height: raw_size.Height.max(1),
        };

        let d3d_device_ref = AgileReference::new(&winrt_device).map_err(|e| {
            RecordError::CaptureInit(format!("AgileReference<IDirect3DDevice> failed: {e}"))
        })?;

        let frame_pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
            &winrt_device,
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            POOL_FRAME_BUFFER_COUNT,
            initial_size,
        )
        .map_err(|e| RecordError::CaptureInit(format!("CreateFreeThreaded failed: {e}")))?;

        let session = match frame_pool.CreateCaptureSession(&item) {
            Ok(session) => session,
            Err(err) => {
                let _ = frame_pool.Close();
                return Err(RecordError::CaptureInit(format!(
                    "CreateCaptureSession failed: {err}"
                )));
            }
        };

        apply_borderless_if_supported(&session);
        apply_cursor_capture_if_supported(&session, initial_cursor);

        let alive = Arc::new(AtomicBool::new(true));
        let target_closed = Arc::new(AtomicBool::new(false));
        let latest_frame = Arc::new(Mutex::new(None));
        let publish_lock = Arc::new(Mutex::new(()));
        let pool_size = Arc::new(AtomicU64::new(pack_size(initial_size)));

        let frame_handler = build_frame_arrived_handler(
            d3d_device_ref,
            gate,
            Arc::clone(&latest_frame),
            Arc::clone(&publish_lock),
            Arc::clone(&alive),
            pool_size,
        );
        let frame_arrived_token = match frame_pool.FrameArrived(&frame_handler) {
            Ok(token) => token,
            Err(err) => {
                let _ = session.Close();
                let _ = frame_pool.Close();
                return Err(RecordError::CaptureInit(format!(
                    "FrameArrived failed: {err}"
                )));
            }
        };

        let closed_handler = build_closed_handler(Arc::clone(&alive), Arc::clone(&target_closed));
        let closed_token = match item.Closed(&closed_handler) {
            Ok(token) => token,
            Err(err) => {
                let _ = frame_pool.RemoveFrameArrived(frame_arrived_token);
                let _ = session.Close();
                let _ = frame_pool.Close();
                return Err(RecordError::CaptureInit(format!(
                    "item.Closed failed: {err}"
                )));
            }
        };

        if let Err(err) = session.StartCapture() {
            let _ = frame_pool.RemoveFrameArrived(frame_arrived_token);
            let _ = item.RemoveClosed(closed_token);
            let _ = session.Close();
            let _ = frame_pool.Close();
            return Err(RecordError::CaptureInit(format!(
                "StartCapture failed: {err}"
            )));
        }

        Ok(Self {
            item,
            frame_pool,
            session,
            frame_arrived_token,
            closed_token,
            alive,
            target_closed,
            latest_frame,
            publish_lock,
        })
    }

    pub(crate) fn take_latest_frame(&self) -> Option<WgcFrame> {
        self.latest_frame.lock().take()
    }

    pub(crate) fn is_closed(&self) -> bool {
        self.target_closed.load(Ordering::Acquire)
    }

    pub(crate) fn set_cursor_enabled(&self, enabled: bool) {
        if self.alive.load(Ordering::Acquire) {
            apply_cursor_capture_if_supported(&self.session, enabled);
        }
    }

    pub(crate) fn shutdown(&mut self) {
        if self.alive.swap(false, Ordering::SeqCst) {
            if let Err(err) = self.frame_pool.RemoveFrameArrived(self.frame_arrived_token) {
                tracing::debug!(error = ?err, "RemoveFrameArrived failed during recorder shutdown");
            }
            if let Err(err) = self.item.RemoveClosed(self.closed_token) {
                tracing::debug!(error = ?err, "RemoveClosed failed during recorder shutdown");
            }
            if let Err(err) = self.session.Close() {
                tracing::debug!(error = ?err, "GraphicsCaptureSession::Close failed during recorder shutdown");
            }
            if let Err(err) = self.frame_pool.Close() {
                tracing::debug!(error = ?err, "Direct3D11CaptureFramePool::Close failed during recorder shutdown");
            }
            let stale = {
                let _guard = self.publish_lock.lock();
                self.latest_frame.lock().take()
            };
            drop(stale);
        }
    }
}

impl Drop for WgcSource {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn build_frame_arrived_handler(
    d3d_device_ref: AgileReference<IDirect3DDevice>,
    gate: Arc<RecordGate>,
    latest_frame: Arc<Mutex<Option<WgcFrame>>>,
    publish_lock: Arc<Mutex<()>>,
    alive: Arc<AtomicBool>,
    pool_size: Arc<AtomicU64>,
) -> TypedEventHandler<Direct3D11CaptureFramePool, IInspectable> {
    // Do NOT capture `frame_pool` strongly; read callback `sender` to avoid COM reference cycles.
    TypedEventHandler::new(move |sender: Ref<'_, Direct3D11CaptureFramePool>, _args| {
        let Some(frame_pool) = sender.as_ref() else {
            return Ok(());
        };
        if !alive.load(Ordering::SeqCst) {
            return Ok(());
        }

        if !gate.is_accepting() {
            for _ in 0..4 {
                match frame_pool.TryGetNextFrame() {
                    Ok(frame) => {
                        let _ = frame.Close();
                    }
                    Err(_) => break,
                }
            }
            return Ok(());
        }

        let Ok(frame) = frame_pool.TryGetNextFrame() else {
            return Ok(());
        };
        let qpc_100ns = query_qpc_100ns();

        let content_size = match frame.ContentSize() {
            Ok(size) => size,
            Err(_) => {
                let _ = frame.Close();
                return Ok(());
            }
        };
        if content_size.Width <= 0 || content_size.Height <= 0 {
            let _ = frame.Close();
            return Ok(());
        }

        let next_packed = pack_size(content_size);
        if pool_size.load(Ordering::Acquire) != next_packed {
            match d3d_device_ref.resolve().and_then(|d3d_device| {
                frame_pool.Recreate(
                    &d3d_device,
                    DirectXPixelFormat::B8G8R8A8UIntNormalized,
                    POOL_FRAME_BUFFER_COUNT,
                    content_size,
                )
            }) {
                Ok(()) => pool_size.store(next_packed, Ordering::Release),
                Err(err) => {
                    if alive.load(Ordering::SeqCst) {
                        tracing::warn!(
                            width = content_size.Width,
                            height = content_size.Height,
                            error = ?err,
                            "recorder WGC Direct3D11CaptureFramePool::Recreate failed"
                        );
                    }
                }
            }
        }

        let extracted = frame.Surface().and_then(|surface| {
            let access: IDirect3DDxgiInterfaceAccess = surface.cast()?;
            // SAFETY: `surface` wraps a Direct3D11 `ID3D11Texture2D` from WGC.
            let texture: ID3D11Texture2D = unsafe { access.GetInterface()? };
            Ok(texture)
        });

        let texture = match extracted {
            Ok(tex) => tex,
            Err(err) => {
                let _ = frame.Close();
                if alive.load(Ordering::SeqCst) {
                    tracing::debug!(error = ?err, "failed to extract ID3D11Texture2D from WGC frame");
                }
                return Ok(());
            }
        };

        let mut desc = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: `texture` is a valid D3D11 2D texture.
        unsafe {
            texture.GetDesc(&mut desc);
        }
        if desc.Width == 0 || desc.Height == 0 {
            let _ = frame.Close();
            return Ok(());
        }

        let clamped_w = (content_size.Width.max(1) as u32).min(desc.Width);
        let clamped_h = (content_size.Height.max(1) as u32).min(desc.Height);

        let mut pending = Some(WgcFrame {
            texture,
            content_size: (clamped_w, clamped_h),
            qpc_100ns,
            _lease: FrameLease(frame),
        });
        let stale = {
            let _guard = publish_lock.lock();
            if alive.load(Ordering::SeqCst) && gate.is_accepting() {
                latest_frame.lock().replace(
                    pending
                        .take()
                        .expect("pending frame initialized before publish"),
                )
            } else {
                None
            }
        };
        drop(stale);
        drop(pending);
        Ok(())
    })
}

fn build_closed_handler(
    alive: Arc<AtomicBool>,
    target_closed: Arc<AtomicBool>,
) -> TypedEventHandler<GraphicsCaptureItem, IInspectable> {
    // Do NOT capture `GraphicsCaptureItem` here to avoid COM reference cycles.
    TypedEventHandler::new(move |_sender, _args| {
        if alive.load(Ordering::SeqCst) {
            target_closed.store(true, Ordering::Release);
        }
        Ok(())
    })
}

fn pack_size(size: SizeInt32) -> u64 {
    ((size.Width as u32 as u64) << 32) | (size.Height as u32 as u64)
}

fn apply_borderless_if_supported(session: &GraphicsCaptureSession) {
    let supported = ApiInformation::IsPropertyPresent(
        h!("Windows.Graphics.Capture.GraphicsCaptureSession"),
        h!("IsBorderRequired"),
    )
    .unwrap_or(false);
    if supported {
        if let Err(err) = session.SetIsBorderRequired(false) {
            tracing::debug!(error = ?err, "SetIsBorderRequired(false) ignored");
        }
    }
}

fn apply_cursor_capture_if_supported(session: &GraphicsCaptureSession, enabled: bool) {
    let supported = ApiInformation::IsPropertyPresent(
        h!("Windows.Graphics.Capture.GraphicsCaptureSession"),
        h!("IsCursorCaptureEnabled"),
    )
    .unwrap_or(false);
    if supported {
        if let Err(err) = session.SetIsCursorCaptureEnabled(enabled) {
            tracing::debug!(enabled, error = ?err, "SetIsCursorCaptureEnabled ignored");
        }
    }
}
