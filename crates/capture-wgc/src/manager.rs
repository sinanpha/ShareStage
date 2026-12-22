use crate::gate::FrameGate;
use crate::slot::{CapturedFrame, LatestFrameSlot};
use core_domain::{SlotId, WindowId};
use parking_lot::Mutex;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use thiserror::Error;
use windows::core::{h, AgileReference, IInspectable, Interface, Ref, HRESULT};
use windows::Foundation::Metadata::ApiInformation;
use windows::Foundation::TypedEventHandler;
use windows::Graphics::Capture::{
    Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession,
};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::{E_ACCESSDENIED, HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Direct3D11::{
    ID3D11Device, ID3D11Multithread, ID3D11Texture2D, D3D11_TEXTURE2D_DESC,
};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::System::WinRT::Direct3D11::{
    CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

const REGDB_E_CLASSNOTREG: HRESULT = HRESULT(0x8004_0154_u32 as i32);
const POOL_FRAME_BUFFER_COUNT: i32 = 2;

/// Errors returned while initializing or managing Windows Graphics Capture sessions.
#[derive(Debug, Error)]
pub enum WgcError {
    #[error("Windows Graphics Capture is not supported on this OS")]
    UnsupportedOs,
    #[error("Capture access denied (target window may be elevated)")]
    AccessDeniedElevated,
    #[error("Failed to create capture item: {0}")]
    ItemCreationFailed(String),
    #[error("Failed to start capture session: {0}")]
    SessionFailed(String),
}

struct ActiveSession {
    item: GraphicsCaptureItem,
    frame_pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    frame_arrived_token: i64,
    closed_token: i64,
    alive: Arc<AtomicBool>,
}

impl ActiveSession {
    fn shutdown(&mut self) {
        // Flip alive false before revoking tokens so in-flight callbacks stop posting immediately.
        if self.alive.swap(false, Ordering::SeqCst) {
            if let Err(err) = self.frame_pool.RemoveFrameArrived(self.frame_arrived_token) {
                tracing::debug!(error = ?err, "RemoveFrameArrived failed during slot shutdown");
            }
            if let Err(err) = self.item.RemoveClosed(self.closed_token) {
                tracing::debug!(error = ?err, "RemoveClosed failed during slot shutdown");
            }
            if let Err(err) = self.session.Close() {
                tracing::debug!(error = ?err, "GraphicsCaptureSession::Close failed during shutdown");
            }
            if let Err(err) = self.frame_pool.Close() {
                tracing::debug!(error = ?err, "Direct3D11CaptureFramePool::Close failed during shutdown");
            }
        }
    }
}

impl Drop for ActiveSession {
    fn drop(&mut self) {
        self.shutdown();
    }
}

struct SlotEntry {
    gate: Arc<FrameGate>,
    frame_slot: Arc<LatestFrameSlot<CapturedFrame>>,
    publish_lock: Arc<Mutex<()>>,
    active: Option<ActiveSession>,
}

impl SlotEntry {
    fn new() -> Self {
        Self {
            gate: Arc::new(FrameGate::new_blocked()),
            frame_slot: Arc::new(LatestFrameSlot::new()),
            publish_lock: Arc::new(Mutex::new(())),
            active: None,
        }
    }
}

/// Manages up to two concurrent free-threaded Windows Graphics Capture sessions (`SlotId::A` and `SlotId::B`).
pub struct WgcCaptureManager {
    d3d_device: IDirect3DDevice,
    notify_hwnd: isize,
    frame_msg: u32,
    closed_msg: u32,
    slots: [SlotEntry; 2],
}

impl WgcCaptureManager {
    /// Creates a new capture manager bound to `device`, posting notifications to `notify_hwnd`.
    pub fn new(
        device: ID3D11Device,
        notify_hwnd: isize,
        frame_msg: u32,
        closed_msg: u32,
    ) -> Result<Self, WgcError> {
        let supported = GraphicsCaptureSession::IsSupported().map_err(|err| {
            if err.code() == REGDB_E_CLASSNOTREG {
                WgcError::UnsupportedOs
            } else {
                WgcError::SessionFailed(format!(
                    "GraphicsCaptureSession::IsSupported failed: {err}"
                ))
            }
        })?;
        if !supported {
            return Err(WgcError::UnsupportedOs);
        }

        // Safety net for WGC internal capture threads alongside single-owner Main Thread DeviceContext use.
        if let Ok(multithread) = device.cast::<ID3D11Multithread>() {
            unsafe {
                let _ = multithread.SetMultithreadProtected(true);
            }
        }

        let dxgi_device: IDXGIDevice = device.cast().map_err(|e| {
            WgcError::SessionFailed(format!("cast ID3D11Device to IDXGIDevice: {e}"))
        })?;
        let inspectable =
            unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi_device) }.map_err(|e| {
                WgcError::SessionFailed(format!("CreateDirect3D11DeviceFromDXGIDevice: {e}"))
            })?;
        let d3d_device: IDirect3DDevice = inspectable
            .cast()
            .map_err(|e| WgcError::SessionFailed(format!("cast to IDirect3DDevice: {e}")))?;

        Ok(Self {
            d3d_device,
            notify_hwnd,
            frame_msg,
            closed_msg,
            slots: [SlotEntry::new(), SlotEntry::new()],
        })
    }

    /// Starts (or replaces) capture on `slot` for `target` window.
    ///
    /// Newly started slots always begin with their `FrameGate` blocked (fail-closed) until
    /// explicitly opened by the caller via `gate(slot).set_accepting(true)`.
    pub fn start_slot(
        &mut self,
        slot: SlotId,
        target: WindowId,
        cursor_enabled: bool,
    ) -> Result<(), WgcError> {
        self.stop_slot(slot);

        if target.0 == 0 {
            return Err(WgcError::ItemCreationFailed(
                "target WindowId is null (0)".to_string(),
            ));
        }
        let target_hwnd = HWND(target.0 as usize as *mut c_void);

        let interop: IGraphicsCaptureItemInterop = windows::core::factory::<
            GraphicsCaptureItem,
            IGraphicsCaptureItemInterop,
        >()
        .map_err(|e| {
            WgcError::ItemCreationFailed(format!("factory IGraphicsCaptureItemInterop: {e}"))
        })?;
        let item: GraphicsCaptureItem =
            unsafe { interop.CreateForWindow(target_hwnd) }.map_err(|e| {
                if e.code() == E_ACCESSDENIED {
                    WgcError::AccessDeniedElevated
                } else {
                    WgcError::ItemCreationFailed(format!("CreateForWindow: {e}"))
                }
            })?;

        let raw_size = item
            .Size()
            .map_err(|e| WgcError::SessionFailed(format!("GraphicsCaptureItem::Size: {e}")))?;
        let initial_size = SizeInt32 {
            Width: raw_size.Width.max(1),
            Height: raw_size.Height.max(1),
        };

        let d3d_device_ref = AgileReference::new(&self.d3d_device)
            .map_err(|e| WgcError::SessionFailed(format!("AgileReference IDirect3DDevice: {e}")))?;

        let frame_pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
            &self.d3d_device,
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            POOL_FRAME_BUFFER_COUNT,
            initial_size,
        )
        .map_err(|e| WgcError::SessionFailed(format!("CreateFreeThreaded: {e}")))?;

        let session = match frame_pool.CreateCaptureSession(&item) {
            Ok(session) => session,
            Err(err) => {
                let _ = frame_pool.Close();
                return Err(WgcError::SessionFailed(format!(
                    "CreateCaptureSession: {err}"
                )));
            }
        };

        apply_borderless_if_supported(&session);
        apply_cursor_capture_if_supported(&session, cursor_enabled);

        let slot_idx = Self::slot_index(slot);
        let entry = &mut self.slots[slot_idx];
        let gate = Arc::clone(&entry.gate);
        let frame_slot = Arc::clone(&entry.frame_slot);
        let publish_lock = Arc::clone(&entry.publish_lock);
        let alive = Arc::new(AtomicBool::new(true));
        let pool_size = Arc::new(AtomicU64::new(pack_size(initial_size)));

        let frame_handler = build_frame_arrived_handler(
            slot_idx,
            d3d_device_ref,
            gate,
            frame_slot,
            publish_lock,
            Arc::clone(&alive),
            pool_size,
            self.notify_hwnd,
            self.frame_msg,
        );
        let frame_arrived_token = match frame_pool.FrameArrived(&frame_handler) {
            Ok(token) => token,
            Err(err) => {
                let _ = session.Close();
                let _ = frame_pool.Close();
                return Err(WgcError::SessionFailed(format!("FrameArrived: {err}")));
            }
        };

        let closed_handler = build_closed_handler(
            slot_idx,
            target,
            Arc::clone(&alive),
            self.notify_hwnd,
            self.closed_msg,
        );
        let closed_token = match item.Closed(&closed_handler) {
            Ok(token) => token,
            Err(err) => {
                let _ = frame_pool.RemoveFrameArrived(frame_arrived_token);
                let _ = session.Close();
                let _ = frame_pool.Close();
                return Err(WgcError::SessionFailed(format!("item.Closed: {err}")));
            }
        };

        if let Err(err) = session.StartCapture() {
            let _ = frame_pool.RemoveFrameArrived(frame_arrived_token);
            let _ = item.RemoveClosed(closed_token);
            let _ = session.Close();
            let _ = frame_pool.Close();
            return Err(WgcError::SessionFailed(format!("StartCapture: {err}")));
        }

        entry.active = Some(ActiveSession {
            item,
            frame_pool,
            session,
            frame_arrived_token,
            closed_token,
            alive,
        });

        Ok(())
    }

    /// Stops capture on `slot`, revokes event tokens, clears buffered frames, and closes the gate.
    pub fn stop_slot(&mut self, slot: SlotId) {
        let idx = Self::slot_index(slot);
        let entry = &mut self.slots[idx];
        entry.gate.set_accepting(false);
        if let Some(mut active) = entry.active.take() {
            active.shutdown();
        }
        // Acquire publish_lock *after* active.shutdown() (WinRT Close/token revocation) so
        // no lock is held across WinRT calls and any in-flight FrameArrived publish finishes or
        // observes alive == false before clearing the shared LatestFrameSlot.
        let stale = {
            let _guard = entry.publish_lock.lock();
            entry.frame_slot.take_latest()
        };
        drop(stale);
    }

    /// Toggles cursor capture for an active session on `slot` when supported by the OS.
    pub fn set_cursor_enabled(&self, slot: SlotId, enabled: bool) {
        let idx = Self::slot_index(slot);
        if let Some(active) = &self.slots[idx].active {
            apply_cursor_capture_if_supported(&active.session, enabled);
        }
    }

    /// Returns the shared atomic gate controlling frame acceptance for `slot`.
    pub fn gate(&self, slot: SlotId) -> Arc<FrameGate> {
        Arc::clone(&self.slots[Self::slot_index(slot)].gate)
    }

    /// Returns the shared latest-frame slot for `slot`.
    pub fn frame_slot(&self, slot: SlotId) -> Arc<LatestFrameSlot<CapturedFrame>> {
        Arc::clone(&self.slots[Self::slot_index(slot)].frame_slot)
    }

    /// Maps `SlotId` to its zero-based slot array index (`A => 0`, `B => 1`).
    pub fn slot_index(slot: SlotId) -> usize {
        match slot {
            SlotId::A => 0,
            SlotId::B => 1,
        }
    }

    /// Maps a zero-based slot array index back to `SlotId`.
    pub fn slot_from_index(idx: usize) -> Option<SlotId> {
        match idx {
            0 => Some(SlotId::A),
            1 => Some(SlotId::B),
            _ => None,
        }
    }
}

impl Drop for WgcCaptureManager {
    fn drop(&mut self) {
        self.stop_slot(SlotId::A);
        self.stop_slot(SlotId::B);
    }
}

#[allow(clippy::too_many_arguments)]
fn build_frame_arrived_handler(
    slot_idx: usize,
    d3d_device_ref: AgileReference<IDirect3DDevice>,
    gate: Arc<FrameGate>,
    frame_slot: Arc<LatestFrameSlot<CapturedFrame>>,
    publish_lock: Arc<Mutex<()>>,
    alive: Arc<AtomicBool>,
    pool_size: Arc<AtomicU64>,
    notify_hwnd: isize,
    frame_msg: u32,
) -> TypedEventHandler<Direct3D11CaptureFramePool, IInspectable> {
    // Do NOT capture a strong clone of `frame_pool` here; use callback `sender` to avoid COM cycles.
    TypedEventHandler::new(move |sender: Ref<'_, Direct3D11CaptureFramePool>, _args| {
        let Some(frame_pool) = sender.as_ref() else {
            return Ok(());
        };

        // 1. Exit early if session shut down; if gate is blocked, drain and drop immediately (zero GPU work).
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

        // 2. Check ContentSize against pool size and recreate pool if resized.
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
                            slot = slot_idx,
                            width = content_size.Width,
                            height = content_size.Height,
                            error = ?err,
                            "Direct3D11CaptureFramePool::Recreate failed"
                        );
                    }
                }
            }
        }

        // 3. Extract ID3D11Texture2D without touching ID3D11DeviceContext, publish, and PostMessageW.
        let extracted = frame.Surface().and_then(|surface| {
            let access: IDirect3DDxgiInterfaceAccess = surface.cast()?;
            let texture: ID3D11Texture2D = unsafe { access.GetInterface()? };
            Ok(texture)
        });
        let large_change = changed_area(&frame).is_none_or(|changed| {
            is_large_change(changed, content_size.Width, content_size.Height)
        });
        let _ = frame.Close();

        let texture = match extracted {
            Ok(texture) => texture,
            Err(err) => {
                if alive.load(Ordering::SeqCst) {
                    tracing::debug!(slot = slot_idx, error = ?err, "Failed to extract ID3D11Texture2D from WGC frame");
                }
                return Ok(());
            }
        };

        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { texture.GetDesc(&mut desc) };
        if desc.Width == 0 || desc.Height == 0 {
            return Ok(());
        }

        // Re-check alive + gate under publish_lock so an in-flight callback from a stopped
        // session cannot publish after stop_slot() clears the slot; drop un-published frames
        // and call PostMessageW strictly outside publish_lock.
        let (width, height) = clamp_content_size(content_size, desc.Width, desc.Height);
        if publish_if_live(
            &alive,
            &gate,
            &publish_lock,
            &frame_slot,
            CapturedFrame {
                texture,
                width,
                height,
                large_change,
            },
        ) {
            post_slot_message(notify_hwnd, frame_msg, slot_idx, 0);
        }
        Ok(())
    })
}

/// Pixels of `frame` that changed since the one before, or `None` where Windows does not tell
/// (before Windows 11 24H2).
fn changed_area(frame: &Direct3D11CaptureFrame) -> Option<i64> {
    let regions = frame.DirtyRegions().ok()?;
    // A few regions tell enough; a page full of small ones is not worth reading to the end.
    Some(
        regions
            .into_iter()
            .take(16)
            .map(|r| i64::from(r.Width) * i64::from(r.Height))
            .sum(),
    )
}

/// At least 1.5% of the window. Word's fading caret changes 0.04%, a button lighting up under
/// the mouse 0.3 to 0.9%, a small video in a page 3% and more.
fn is_large_change(changed: i64, width: i32, height: i32) -> bool {
    changed * 200 >= i64::from(width) * i64::from(height) * 3
}

fn publish_if_live<T>(
    alive: &AtomicBool,
    gate: &FrameGate,
    publish_lock: &Mutex<()>,
    frame_slot: &LatestFrameSlot<T>,
    item: T,
) -> bool {
    let mut pending = Some(item);
    let published = {
        let _guard = publish_lock.lock();
        if alive.load(Ordering::SeqCst) && gate.is_accepting() {
            if let Some(frame) = pending.take() {
                frame_slot.publish(frame);
            }
            true
        } else {
            false
        }
    };
    drop(pending);
    published
}

fn clamp_content_size(content_size: SizeInt32, desc_w: u32, desc_h: u32) -> (u32, u32) {
    (
        (content_size.Width.max(1) as u32).min(desc_w),
        (content_size.Height.max(1) as u32).min(desc_h),
    )
}

fn build_closed_handler(
    slot_idx: usize,
    target: WindowId,
    alive: Arc<AtomicBool>,
    notify_hwnd: isize,
    closed_msg: u32,
) -> TypedEventHandler<GraphicsCaptureItem, IInspectable> {
    // Do NOT capture `GraphicsCaptureItem` here to avoid COM reference cycles.
    TypedEventHandler::new(move |_sender, _args| {
        if alive.load(Ordering::SeqCst) {
            post_slot_message(notify_hwnd, closed_msg, slot_idx, target.0 as isize);
        }
        Ok(())
    })
}

fn post_slot_message(notify_hwnd: isize, msg: u32, slot_idx: usize, lparam: isize) {
    if notify_hwnd == 0 {
        return;
    }
    let hwnd = HWND(notify_hwnd as *mut c_void);
    unsafe {
        if let Err(err) = PostMessageW(Some(hwnd), msg, WPARAM(slot_idx), LPARAM(lparam)) {
            tracing::trace!(slot = slot_idx, msg, error = ?err, "PostMessageW failed");
        }
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slot_index_roundtrips() {
        assert_eq!(WgcCaptureManager::slot_index(SlotId::A), 0);
        assert_eq!(WgcCaptureManager::slot_index(SlotId::B), 1);
        assert_eq!(WgcCaptureManager::slot_from_index(0), Some(SlotId::A));
        assert_eq!(WgcCaptureManager::slot_from_index(1), Some(SlotId::B));
        assert_eq!(WgcCaptureManager::slot_from_index(2), None);
    }

    #[test]
    fn clamp_content_size_crops_shrink_transition_padding_to_desc_bounds() {
        assert_eq!(
            clamp_content_size(
                SizeInt32 {
                    Width: 800,
                    Height: 600
                },
                1280,
                720
            ),
            (800, 600)
        );
        assert_eq!(
            clamp_content_size(
                SizeInt32 {
                    Width: 1600,
                    Height: 900
                },
                1280,
                720
            ),
            (1280, 720)
        );
        assert_eq!(
            clamp_content_size(
                SizeInt32 {
                    Width: 0,
                    Height: -5
                },
                1280,
                720
            ),
            (1, 1)
        );
    }

    #[test]
    fn publish_if_live_never_leaks_frame_across_shutdown_and_clear() {
        let gate = Arc::new(FrameGate::new_blocked());
        let frame_slot = Arc::new(LatestFrameSlot::<u32>::new());
        let publish_lock = Arc::new(Mutex::new(()));

        for round in 0..200_u32 {
            let alive = Arc::new(AtomicBool::new(true));
            gate.set_accepting(true);

            let cb_gate = Arc::clone(&gate);
            let cb_slot = Arc::clone(&frame_slot);
            let cb_lock = Arc::clone(&publish_lock);
            let cb_alive = Arc::clone(&alive);
            let handle = std::thread::spawn(move || {
                for seq in 0..50_u32 {
                    let _ =
                        publish_if_live(&cb_alive, &cb_gate, &cb_lock, &cb_slot, round * 100 + seq);
                }
            });

            // Mirror stop_slot: close gate, flip alive=false, then clear under publish_lock.
            std::thread::yield_now();
            gate.set_accepting(false);
            alive.store(false, Ordering::SeqCst);
            let _stale = {
                let _guard = publish_lock.lock();
                frame_slot.take_latest()
            };

            // Simulate immediate start_slot reuse + gate re-opening before the old callback exits.
            gate.set_accepting(true);
            handle.join().expect("callback thread should finish");
            assert_eq!(
                frame_slot.take_latest(),
                None,
                "stale frame leaked from stopped session in round {round}"
            );
            gate.set_accepting(false);
        }
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn wgc_captures_synthetic_window_with_gate_and_stops_cleanly() {
        use std::ffi::c_void;
        use std::time::{Duration, Instant};
        use windows::core::PCWSTR;
        use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
        use windows::Win32::Graphics::Direct3D::{
            D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_11_0,
        };
        use windows::Win32::Graphics::Direct3D11::{
            D3D11CreateDevice, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION,
            D3D11_TEXTURE2D_DESC,
        };
        use windows::Win32::Graphics::Gdi::{
            BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, FillRect, InvalidateRect,
            UpdateWindow, PAINTSTRUCT,
        };
        use windows::Win32::System::Com::{
            CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED,
        };
        use windows::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, PeekMessageW,
            RegisterClassExW, SetWindowPos, ShowWindow, TranslateMessage, UnregisterClassW, MSG,
            PM_REMOVE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER, SW_SHOWNOACTIVATE, WM_APP,
            WM_PAINT, WNDCLASSEXW, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
        };

        const FRAME_MSG: u32 = WM_APP + 1;
        const CLOSED_MSG: u32 = WM_APP + 2;

        struct ComGuard(bool);
        impl Drop for ComGuard {
            fn drop(&mut self) {
                if self.0 {
                    unsafe { CoUninitialize() };
                }
            }
        }
        let com_hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let _com_guard = ComGuard(com_hr.is_ok());

        unsafe extern "system" fn test_wnd_proc(
            hwnd: HWND,
            msg: u32,
            wparam: WPARAM,
            lparam: LPARAM,
        ) -> LRESULT {
            if msg == WM_PAINT {
                let mut ps = PAINTSTRUCT::default();
                let hdc = BeginPaint(hwnd, &mut ps);
                let brush = CreateSolidBrush(windows::Win32::Foundation::COLORREF(0x0033_6699));
                let _ = FillRect(hdc, &ps.rcPaint, brush);
                let _ = DeleteObject(brush.into());
                let _ = EndPaint(hwnd, &ps);
                return LRESULT(0);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }

        let mut device: Option<ID3D11Device> = None;
        let feature_levels = [D3D_FEATURE_LEVEL_11_0];
        let hr = unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                Default::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&feature_levels),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                None,
            )
        };
        if hr.is_err() {
            unsafe {
                D3D11CreateDevice(
                    None,
                    D3D_DRIVER_TYPE_WARP,
                    Default::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    Some(&feature_levels),
                    D3D11_SDK_VERSION,
                    Some(&mut device),
                    None,
                    None,
                )
                .expect("D3D11CreateDevice (WARP fallback) should succeed");
            }
        }
        let device = device.expect("D3D11 device created");

        let class_name: Vec<u16> = format!("ShareStageWgcTestClass_{}\0", std::process::id())
            .encode_utf16()
            .collect();
        let title: Vec<u16> = "ShareStage WGC Synthetic Window\0".encode_utf16().collect();
        let hinstance = unsafe { GetModuleHandleW(None).unwrap() };

        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(test_wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        let atom = unsafe { RegisterClassExW(&wc) };
        assert_ne!(atom, 0, "RegisterClassExW should succeed");

        struct ClassCleanup(Vec<u16>, windows::Win32::Foundation::HINSTANCE);
        impl Drop for ClassCleanup {
            fn drop(&mut self) {
                unsafe {
                    let _ = UnregisterClassW(PCWSTR(self.0.as_ptr()), Some(self.1));
                }
            }
        }
        let _class_guard = ClassCleanup(class_name.clone(), hinstance.into());

        let hwnd = unsafe {
            CreateWindowExW(
                Default::default(),
                PCWSTR(class_name.as_ptr()),
                PCWSTR(title.as_ptr()),
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                80,
                80,
                320,
                240,
                None,
                None,
                Some(hinstance.into()),
                None::<*const c_void>,
            )
            .expect("CreateWindowExW should succeed")
        };

        struct WindowCleanup(Option<HWND>);
        impl Drop for WindowCleanup {
            fn drop(&mut self) {
                if let Some(h) = self.0.take() {
                    unsafe {
                        let _ = DestroyWindow(h);
                    }
                }
            }
        }
        let mut window_guard = WindowCleanup(Some(hwnd));

        // Separate hidden notification HWND so DestroyWindow(captured_hwnd) can still deliver CLOSED_MSG.
        let notify_title: Vec<u16> = "ShareStage Notify\0".encode_utf16().collect();
        let notify_hwnd = unsafe {
            CreateWindowExW(
                Default::default(),
                PCWSTR(class_name.as_ptr()),
                PCWSTR(notify_title.as_ptr()),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                100,
                100,
                None,
                None,
                Some(hinstance.into()),
                None::<*const c_void>,
            )
            .expect("CreateWindowExW for notify window should succeed")
        };
        let _notify_guard = WindowCleanup(Some(notify_hwnd));

        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let _ = UpdateWindow(hwnd);
        }

        let mut manager =
            WgcCaptureManager::new(device, notify_hwnd.0 as isize, FRAME_MSG, CLOSED_MSG)
                .expect("WgcCaptureManager::new should succeed on supported Windows");

        assert!(matches!(
            manager.start_slot(SlotId::A, WindowId(0), false),
            Err(WgcError::ItemCreationFailed(_))
        ));

        let gate = manager.gate(SlotId::A);
        let slot = manager.frame_slot(SlotId::A);
        assert!(!gate.is_accepting(), "gate must default to blocked");

        manager
            .start_slot(SlotId::A, WindowId(hwnd.0 as usize as u64), true)
            .expect("start_slot should succeed");

        let pump_until = |repaint_hwnd: Option<HWND>,
                          deadline: Instant,
                          check_fn: &mut dyn FnMut(&MSG) -> bool| {
            let mut msg = MSG::default();
            while Instant::now() < deadline {
                unsafe {
                    if let Some(h) = repaint_hwnd {
                        let _ = InvalidateRect(Some(h), None, false);
                        let _ = UpdateWindow(h);
                    }
                    while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                        if check_fn(&msg) {
                            return;
                        }
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
                std::thread::sleep(Duration::from_millis(15));
            }
        };

        // Fail-closed: while gate is blocked, zero frames should be published or notified.
        let mut blocked_notifications = 0usize;
        pump_until(
            Some(hwnd),
            Instant::now() + Duration::from_millis(120),
            &mut |msg| {
                if msg.hwnd == notify_hwnd && msg.message == FRAME_MSG {
                    blocked_notifications += 1;
                }
                false
            },
        );
        assert_eq!(blocked_notifications, 0);
        assert!(slot.take_latest().is_none());

        // Dual-slot isolation: start Slot B on a visible second window while Slot A remains blocked.
        let hwnd_b = unsafe {
            CreateWindowExW(
                Default::default(),
                PCWSTR(class_name.as_ptr()),
                PCWSTR(title.as_ptr()),
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                440,
                80,
                200,
                160,
                None,
                None,
                Some(hinstance.into()),
                None::<*const c_void>,
            )
            .expect("CreateWindowExW for Slot B should succeed")
        };
        let _window_b_guard = WindowCleanup(Some(hwnd_b));
        unsafe {
            let _ = ShowWindow(hwnd_b, SW_SHOWNOACTIVATE);
            let _ = UpdateWindow(hwnd_b);
        }

        let gate_b = manager.gate(SlotId::B);
        let slot_b = manager.frame_slot(SlotId::B);
        assert!(!gate_b.is_accepting());
        manager
            .start_slot(SlotId::B, WindowId(hwnd_b.0 as usize as u64), false)
            .expect("start_slot(SlotId::B) should succeed");
        gate_b.set_accepting(true);

        let mut slot_b_captured: Option<CapturedFrame> = None;
        pump_until(
            Some(hwnd_b),
            Instant::now() + Duration::from_secs(5),
            &mut |msg| {
                if msg.hwnd == notify_hwnd && msg.message == FRAME_MSG {
                    assert_eq!(
                        msg.wParam.0,
                        WgcCaptureManager::slot_index(SlotId::B),
                        "only Slot B should notify while Slot A gate is blocked"
                    );
                }
                if let Some(frame) = slot_b.take_latest() {
                    slot_b_captured = Some(frame);
                    return true;
                }
                false
            },
        );
        let frame_b = slot_b_captured.expect("expected Slot B frame while Slot A is blocked");
        assert!(frame_b.width > 0 && frame_b.height > 0);
        assert!(
            slot.take_latest().is_none(),
            "Slot A must stay empty while its gate is blocked"
        );
        manager.stop_slot(SlotId::B);
        assert!(!gate_b.is_accepting());
        assert!(slot_b.take_latest().is_none());
        unsafe {
            let mut stale = MSG::default();
            while PeekMessageW(
                &mut stale,
                Some(notify_hwnd),
                FRAME_MSG,
                FRAME_MSG,
                PM_REMOVE,
            )
            .as_bool()
            {}
        }

        // Enable Slot A gate and verify captured frame arrives.
        gate.set_accepting(true);
        let mut frame_notifications = 0usize;
        let mut captured: Option<CapturedFrame> = None;
        pump_until(
            Some(hwnd),
            Instant::now() + Duration::from_secs(5),
            &mut |msg| {
                if msg.hwnd == notify_hwnd && msg.message == FRAME_MSG {
                    assert_eq!(msg.wParam.0, WgcCaptureManager::slot_index(SlotId::A));
                    frame_notifications += 1;
                }
                if let Some(frame) = slot.take_latest() {
                    captured = Some(frame);
                    return true;
                }
                false
            },
        );

        let initial_frame = captured.expect("expected a CapturedFrame while gate is accepting");
        assert!(initial_frame.width > 0 && initial_frame.height > 0);
        assert!(frame_notifications >= 1);

        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { initial_frame.texture.GetDesc(&mut desc) };
        assert_eq!(desc.Width, initial_frame.width);
        assert_eq!(desc.Height, initial_frame.height);

        // Resize window and verify ContentSize change triggers frame_pool.Recreate to new size.
        unsafe {
            SetWindowPos(
                hwnd,
                None,
                0,
                0,
                480,
                360,
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            )
            .expect("SetWindowPos resize should succeed");
        }
        let mut resized_frame: Option<CapturedFrame> = None;
        pump_until(
            Some(hwnd),
            Instant::now() + Duration::from_secs(5),
            &mut |msg| {
                if msg.hwnd == notify_hwnd && msg.message == FRAME_MSG {
                    frame_notifications += 1;
                }
                if let Some(frame) = slot.take_latest() {
                    if frame.width != initial_frame.width || frame.height != initial_frame.height {
                        resized_frame = Some(frame);
                        return true;
                    }
                }
                false
            },
        );
        let resized = resized_frame.expect("expected resized CapturedFrame after SetWindowPos");
        assert!(resized.width > initial_frame.width && resized.height > initial_frame.height);

        manager.set_cursor_enabled(SlotId::A, false);

        // Destroy target window and verify GraphicsCaptureItem::Closed notification fires.
        if let Some(target_hwnd) = window_guard.0.take() {
            unsafe {
                DestroyWindow(target_hwnd).expect("DestroyWindow should succeed");
            }
        }
        let mut closed_notified = false;
        pump_until(None, Instant::now() + Duration::from_secs(3), &mut |msg| {
            if msg.hwnd == notify_hwnd && msg.message == CLOSED_MSG {
                assert_eq!(msg.wParam.0, WgcCaptureManager::slot_index(SlotId::A));
                assert_eq!(msg.lParam.0, hwnd.0 as isize);
                closed_notified = true;
                return true;
            }
            false
        });
        assert!(closed_notified, "expected CLOSED_MSG after DestroyWindow");

        manager.stop_slot(SlotId::A);
        assert!(!gate.is_accepting());
        assert!(slot.take_latest().is_none());
    }

    #[test]
    fn a_caret_or_a_button_is_no_large_change() {
        // As measured: Word's fading caret, a button under the mouse, a 320x180 video in a page.
        let (w, h) = (2880, 1580);
        let all = i64::from(w) * i64::from(h);
        assert!(!is_large_change(all * 4 / 10_000, w, h));
        assert!(!is_large_change(all * 92 / 10_000, w, h));
        assert!(is_large_change(all * 3 / 100, w, h));
        assert!(is_large_change(all, w, h));
    }
}
