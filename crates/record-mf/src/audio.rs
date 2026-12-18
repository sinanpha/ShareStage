use std::ffi::c_void;
use std::mem::{size_of, ManuallyDrop};
use std::ops::Deref;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crossbeam_channel::bounded;
use parking_lot::{Condvar, Mutex};
use windows::core::{
    ComObject, ComObjectInner, ComObjectInterface, IInspectable, IInspectable_Vtbl, IUnknown,
    IUnknownImpl, Interface, InterfaceRef, Ref, GUID, HRESULT,
};
use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
use windows::Win32::Media::Audio::{
    eCapture, eConsole, ActivateAudioInterfaceAsync, IActivateAudioInterfaceAsyncOperation,
    IActivateAudioInterfaceCompletionHandler, IActivateAudioInterfaceCompletionHandler_Impl,
    IActivateAudioInterfaceCompletionHandler_Vtbl, IAudioCaptureClient, IAudioClient,
    IMMDeviceEnumerator, MMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_LOOPBACK,
    AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, AUDIOCLIENT_ACTIVATION_PARAMS,
    AUDIOCLIENT_ACTIVATION_PARAMS_0, AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
    AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS, PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
    VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, WAVEFORMATEX, WAVEFORMATEXTENSIBLE,
    WAVEFORMATEXTENSIBLE_0,
};
use windows::Win32::Media::KernelStreaming::{
    SPEAKER_FRONT_LEFT, SPEAKER_FRONT_RIGHT, WAVE_FORMAT_EXTENSIBLE,
};
use windows::Win32::Media::Multimedia::KSDATAFORMAT_SUBTYPE_IEEE_FLOAT;
use windows::Win32::System::Com::StructuredStorage::{
    PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, IAgileObject, IAgileObject_Impl,
    IAgileObject_Vtbl, BLOB, CLSCTX_ALL, COINIT_MULTITHREADED,
};
use windows::Win32::System::Variant::VT_BLOB;

use crate::gate::RecordGate;
use crate::mixer::AudioRingBuffer;

pub(crate) const AUDIO_SAMPLE_RATE: u32 = 48_000;
pub(crate) const AUDIO_CHANNELS: u16 = 2;
pub(crate) const AUDIO_BITS_PER_SAMPLE: u16 = 32;

const WASAPI_BUFFER_DURATION_100NS: i64 = 1_000_000;
const WASAPI_POLL_INTERVAL: Duration = Duration::from_millis(5);
const LOOPBACK_ACTIVATE_TIMEOUT: Duration = Duration::from_secs(5);

/// RAII guard initializing COM in Multithreaded Apartment (MTA) mode on the current thread.
pub(crate) struct ComMtaGuard {
    should_uninit: bool,
}

impl ComMtaGuard {
    pub(crate) fn init() -> Result<Self, String> {
        // SAFETY: `CoInitializeEx` initializes COM MTA on the calling thread; `RPC_E_CHANGED_MODE`
        // indicates COM is already initialized on this thread under another apartment model.
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if hr.is_ok() {
            Ok(Self {
                should_uninit: true,
            })
        } else if hr == RPC_E_CHANGED_MODE {
            Ok(Self {
                should_uninit: false,
            })
        } else {
            Err(format!("CoInitializeEx(MTA) failed: {hr:?}"))
        }
    }
}

impl Drop for ComMtaGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            // SAFETY: Paired with a successful `CoInitializeEx` on the same thread.
            unsafe {
                CoUninitialize();
            }
        }
    }
}

/// Owned handle to a running WASAPI capture thread (`app` loopback or `mic`).
pub(crate) struct AudioCaptureHandle {
    thread: Option<JoinHandle<()>>,
}

impl AudioCaptureHandle {
    pub(crate) fn start_process_loopback(
        pid: u32,
        ring: Arc<AudioRingBuffer>,
        gate: Arc<RecordGate>,
        stop: Arc<AtomicBool>,
    ) -> Result<Self, String> {
        if pid == 0 {
            return Err("invalid target PID 0 for process audio loopback".into());
        }
        let stream_flags = AUDCLNT_STREAMFLAGS_LOOPBACK
            | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
            | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        Self::spawn_capture(
            "sharestage-audio-app",
            stream_flags,
            ring,
            gate,
            stop,
            move || activate_process_loopback_client(pid),
        )
    }

    pub(crate) fn start_mic(
        ring: Arc<AudioRingBuffer>,
        gate: Arc<RecordGate>,
        stop: Arc<AtomicBool>,
    ) -> Result<Self, String> {
        let stream_flags =
            AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        Self::spawn_capture(
            "sharestage-audio-mic",
            stream_flags,
            ring,
            gate,
            stop,
            activate_default_mic_client,
        )
    }

    fn spawn_capture<F>(
        thread_name: &'static str,
        stream_flags: u32,
        ring: Arc<AudioRingBuffer>,
        gate: Arc<RecordGate>,
        stop: Arc<AtomicBool>,
        init_client: F,
    ) -> Result<Self, String>
    where
        F: FnOnce() -> Result<IAudioClient, String> + Send + 'static,
    {
        let (startup_tx, startup_rx) = bounded::<Result<(), String>>(1);
        let handle = thread::Builder::new()
            .name(thread_name.to_string())
            .spawn(move || {
                capture_thread_entry(
                    thread_name,
                    stream_flags,
                    ring,
                    gate,
                    stop,
                    startup_tx,
                    init_client,
                );
            })
            .map_err(|e| format!("failed to spawn {thread_name} thread: {e}"))?;

        match startup_rx.recv() {
            Ok(Ok(())) => Ok(Self {
                thread: Some(handle),
            }),
            Ok(Err(reason)) => {
                let _ = handle.join();
                Err(reason)
            }
            Err(_) => {
                let _ = handle.join();
                Err(format!("{thread_name} exited unexpectedly during startup"))
            }
        }
    }

    pub(crate) fn join(mut self) {
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for AudioCaptureHandle {
    fn drop(&mut self) {
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

/// Drains and discards all buffered samples from `ring`.
pub(crate) fn drain_ring(ring: &AudioRingBuffer) {
    let mut discard = [0.0f32; 4096];
    while ring.pop_into(&mut discard) == discard.len() {}
}

/// Builds the shared 48 kHz stereo 32-bit `IEEE_FLOAT` WASAPI format descriptor.
pub(crate) fn build_f32_stereo_48khz_format() -> WAVEFORMATEXTENSIBLE {
    let block_align = AUDIO_CHANNELS * (AUDIO_BITS_PER_SAMPLE / 8);
    let avg_bytes_per_sec = AUDIO_SAMPLE_RATE * (block_align as u32);
    let cb_size = (size_of::<WAVEFORMATEXTENSIBLE>() - size_of::<WAVEFORMATEX>()) as u16;
    WAVEFORMATEXTENSIBLE {
        Format: WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_EXTENSIBLE as u16,
            nChannels: AUDIO_CHANNELS,
            nSamplesPerSec: AUDIO_SAMPLE_RATE,
            nAvgBytesPerSec: avg_bytes_per_sec,
            nBlockAlign: block_align,
            wBitsPerSample: AUDIO_BITS_PER_SAMPLE,
            cbSize: cb_size,
        },
        Samples: WAVEFORMATEXTENSIBLE_0 {
            wValidBitsPerSample: AUDIO_BITS_PER_SAMPLE,
        },
        dwChannelMask: SPEAKER_FRONT_LEFT | SPEAKER_FRONT_RIGHT,
        SubFormat: KSDATAFORMAT_SUBTYPE_IEEE_FLOAT,
    }
}

fn capture_thread_entry<F>(
    label: &str,
    stream_flags: u32,
    ring: Arc<AudioRingBuffer>,
    gate: Arc<RecordGate>,
    stop: Arc<AtomicBool>,
    startup_tx: crossbeam_channel::Sender<Result<(), String>>,
    init_client: F,
) where
    F: FnOnce() -> Result<IAudioClient, String>,
{
    let _com = match ComMtaGuard::init() {
        Ok(guard) => guard,
        Err(err) => {
            let _ = startup_tx.send(Err(err));
            return;
        }
    };

    // Inner scope guarantees all WASAPI COM objects drop before `CoUninitialize`.
    run_wasapi_capture(
        label,
        stream_flags,
        &ring,
        &gate,
        &stop,
        &startup_tx,
        init_client,
    );
}

fn run_wasapi_capture<F>(
    label: &str,
    stream_flags: u32,
    ring: &AudioRingBuffer,
    gate: &RecordGate,
    stop: &AtomicBool,
    startup_tx: &crossbeam_channel::Sender<Result<(), String>>,
    init_client: F,
) where
    F: FnOnce() -> Result<IAudioClient, String>,
{
    let setup = (|| -> Result<(IAudioClient, IAudioCaptureClient), String> {
        let client = init_client()?;
        let wfx = build_f32_stereo_48khz_format();
        // SAFETY: `wfx` starts with `WAVEFORMATEX` with `cbSize = 22` describing `WAVEFORMATEXTENSIBLE`.
        unsafe {
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                stream_flags,
                WASAPI_BUFFER_DURATION_100NS,
                0,
                (&raw const wfx).cast::<WAVEFORMATEX>(),
                None,
            )
        }
        .map_err(|e| format!("{label} IAudioClient::Initialize failed: {e}"))?;

        // SAFETY: `client` was initialized as a capture/loopback audio client.
        let capture: IAudioCaptureClient = unsafe { client.GetService() }
            .map_err(|e| format!("{label} GetService(IAudioCaptureClient) failed: {e}"))?;

        // SAFETY: `client` is initialized and ready to stream.
        unsafe { client.Start() }
            .map_err(|e| format!("{label} IAudioClient::Start failed: {e}"))?;
        Ok((client, capture))
    })();

    let (audio_client, capture_client) = match setup {
        Ok(pair) => pair,
        Err(reason) => {
            let _ = startup_tx.send(Err(reason));
            return;
        }
    };

    let _ = startup_tx.send(Ok(()));

    let mut scratch = Vec::<f32>::with_capacity(4096);
    'outer: while !stop.load(Ordering::Acquire) {
        loop {
            if stop.load(Ordering::Acquire) {
                break 'outer;
            }
            // SAFETY: `capture_client` is active on this MTA thread.
            let next_frames = match unsafe { capture_client.GetNextPacketSize() } {
                Ok(n) => n,
                Err(err) => {
                    tracing::warn!(stream = label, error = %err, "WASAPI GetNextPacketSize failed");
                    break 'outer;
                }
            };
            if next_frames == 0 {
                break;
            }

            let mut data_ptr: *mut u8 = std::ptr::null_mut();
            let mut num_frames = 0u32;
            let mut flags = 0u32;
            // SAFETY: Out-pointers are valid stack variables; buffer is released below before next call.
            if let Err(err) = unsafe {
                capture_client.GetBuffer(&mut data_ptr, &mut num_frames, &mut flags, None, None)
            } {
                tracing::warn!(stream = label, error = %err, "WASAPI GetBuffer failed");
                break 'outer;
            }

            let accepting = gate.is_accepting();
            let should_push = accepting && num_frames > 0;
            if should_push {
                let sample_count = (num_frames as usize) * (AUDIO_CHANNELS as usize);
                let is_silent = (flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)) != 0;
                scratch.resize(sample_count, 0.0);
                if is_silent || data_ptr.is_null() {
                    scratch.fill(0.0);
                } else {
                    let byte_len = sample_count * size_of::<f32>();
                    // SAFETY: `data_ptr` holds `num_frames` stereo `f32` frames until `ReleaseBuffer`.
                    unsafe {
                        std::ptr::copy_nonoverlapping(
                            data_ptr,
                            scratch.as_mut_ptr().cast::<u8>(),
                            byte_len,
                        );
                    }
                }
            }

            // SAFETY: Releases the buffer acquired by `GetBuffer` immediately after copying.
            if let Err(err) = unsafe { capture_client.ReleaseBuffer(num_frames) } {
                tracing::warn!(stream = label, error = %err, "WASAPI ReleaseBuffer failed");
                break 'outer;
            }

            if should_push && gate.is_accepting() {
                ring.push(&scratch);
            } else if !accepting || !gate.is_accepting() {
                drain_ring(ring);
            }
        }

        if stop.load(Ordering::Acquire) {
            break;
        }
        thread::sleep(WASAPI_POLL_INTERVAL);
    }

    // SAFETY: Stops the active WASAPI stream before releasing COM interfaces.
    unsafe {
        let _ = audio_client.Stop();
    }
}

struct SendAudioClient(IAudioClient);

// SAFETY: Both `ActivateCompleted` (MMDevAPI MTA workqueue) and the receiving WASAPI capture
// thread (`ComMtaGuard`) execute in the process MTA, where COM interface pointers are agile.
unsafe impl Send for SendAudioClient {}

struct ActivationState {
    done: bool,
    result: Option<Result<SendAudioClient, String>>,
}

struct BoxedActivationParams(*mut AUDIOCLIENT_ACTIVATION_PARAMS);

// SAFETY: `AUDIOCLIENT_ACTIVATION_PARAMS` is plain data and read-only after handoff to WASAPI;
// ownership stays exclusively with this wrapper until COM releases the completion handler.
unsafe impl Send for BoxedActivationParams {}
unsafe impl Sync for BoxedActivationParams {}

impl Drop for BoxedActivationParams {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: Pointer was created with `Box::into_raw` in `activate_process_loopback_client`.
            unsafe {
                drop(Box::from_raw(self.0));
            }
        }
    }
}

struct LoopbackCompletionHandler {
    state: Arc<(Mutex<ActivationState>, Condvar)>,
    _params: BoxedActivationParams,
}

#[repr(C)]
struct LoopbackCompletionHandlerImpl {
    identity: &'static IInspectable_Vtbl,
    interface1_handler: &'static IActivateAudioInterfaceCompletionHandler_Vtbl,
    interface2_agile: &'static IAgileObject_Vtbl,
    this: LoopbackCompletionHandler,
    count: windows::core::imp::WeakRefCount,
}

impl Deref for LoopbackCompletionHandlerImpl {
    type Target = LoopbackCompletionHandler;

    fn deref(&self) -> &Self::Target {
        &self.this
    }
}

impl LoopbackCompletionHandlerImpl {
    const VTABLE_IDENTITY: IInspectable_Vtbl =
        IInspectable_Vtbl::new::<Self, IActivateAudioInterfaceCompletionHandler, 0>();
    const VTABLE_HANDLER: IActivateAudioInterfaceCompletionHandler_Vtbl =
        IActivateAudioInterfaceCompletionHandler_Vtbl::new::<Self, -1>();
    const VTABLE_AGILE: IAgileObject_Vtbl = IAgileObject_Vtbl::new::<Self, -2>();
}

impl LoopbackCompletionHandler {
    fn into_outer(self) -> LoopbackCompletionHandlerImpl {
        LoopbackCompletionHandlerImpl {
            identity: &LoopbackCompletionHandlerImpl::VTABLE_IDENTITY,
            interface1_handler: &LoopbackCompletionHandlerImpl::VTABLE_HANDLER,
            interface2_agile: &LoopbackCompletionHandlerImpl::VTABLE_AGILE,
            this: self,
            count: windows::core::imp::WeakRefCount::new(),
        }
    }
}

impl ComObjectInner for LoopbackCompletionHandler {
    type Outer = LoopbackCompletionHandlerImpl;

    fn into_object(self) -> ComObject<Self> {
        let boxed = Box::new(self.into_outer());
        let ptr = Box::into_raw(boxed);
        // SAFETY: `ptr` is non-null, heap-allocated, and starts with reference count 1.
        unsafe { ComObject::from_raw(NonNull::new_unchecked(ptr)) }
    }
}

impl IUnknownImpl for LoopbackCompletionHandlerImpl {
    type Impl = LoopbackCompletionHandler;

    fn get_impl(&self) -> &Self::Impl {
        &self.this
    }

    fn get_impl_mut(&mut self) -> &mut Self::Impl {
        &mut self.this
    }

    fn into_inner(self) -> Self::Impl {
        self.this
    }

    unsafe fn QueryInterface(&self, iid: *const GUID, interface: *mut *mut c_void) -> HRESULT {
        if iid.is_null() || interface.is_null() {
            return windows::core::imp::E_POINTER;
        }
        let iid = *iid;
        let interface_ptr: *const c_void = 'found: {
            if iid == IUnknown::IID
                || iid == IInspectable::IID
                || iid == windows::core::imp::IAgileObject::IID
            {
                break 'found (&raw const self.identity).cast::<c_void>();
            }
            if IActivateAudioInterfaceCompletionHandler_Vtbl::matches(&iid) {
                break 'found (&raw const self.interface1_handler).cast::<c_void>();
            }
            if IAgileObject_Vtbl::matches(&iid) {
                break 'found (&raw const self.interface2_agile).cast::<c_void>();
            }
            if iid == windows::core::imp::IMarshal::IID {
                // SAFETY: `self.to_interface()` creates a counted `IUnknown` for the free-threaded marshaler.
                return unsafe { windows::core::imp::marshaler(self.to_interface(), interface) };
            }
            let tear_off_ptr = self.count.query(&iid, (&raw const self.identity) as *mut _);
            if !tear_off_ptr.is_null() {
                // SAFETY: `interface` was checked non-null above.
                unsafe {
                    *interface = tear_off_ptr;
                }
                return HRESULT(0);
            }
            // SAFETY: `interface` was checked non-null above.
            unsafe {
                *interface = std::ptr::null_mut();
            }
            return windows::core::imp::E_NOINTERFACE;
        };
        // SAFETY: `interface` is valid and `interface_ptr` points to the matching vtable slot.
        unsafe {
            *interface = interface_ptr.cast_mut();
        }
        self.count.add_ref();
        HRESULT(0)
    }

    fn AddRef(&self) -> u32 {
        self.count.add_ref()
    }

    unsafe fn Release(self_: *mut Self) -> u32 {
        // SAFETY: `self_` points to a live `LoopbackCompletionHandlerImpl` boxed via `Box::into_raw`.
        let remaining = unsafe { (*self_).count.release() };
        if remaining == 0 {
            // SAFETY: Last reference dropped; reclaim heap allocation.
            unsafe {
                drop(Box::from_raw(self_));
            }
        }
        remaining
    }

    fn is_reference_count_one(&self) -> bool {
        self.count.is_one()
    }

    unsafe fn GetTrustLevel(&self, value: *mut i32) -> HRESULT {
        if value.is_null() {
            return windows::core::imp::E_POINTER;
        }
        // SAFETY: `value` was checked non-null above.
        unsafe {
            *value = 0;
        }
        HRESULT(0)
    }

    fn to_object(&self) -> ComObject<Self::Impl> {
        self.count.add_ref();
        // SAFETY: `self` is pinned inside the heap `ComObject` box.
        unsafe { ComObject::from_raw(NonNull::new_unchecked((self as *const Self).cast_mut())) }
    }
}

impl ComObjectInterface<IUnknown> for LoopbackCompletionHandlerImpl {
    fn as_interface_ref(&self) -> InterfaceRef<'_, IUnknown> {
        // SAFETY: `self.identity` starts with `IUnknown_Vtbl`.
        unsafe { std::mem::transmute(&self.identity) }
    }
}

impl ComObjectInterface<IActivateAudioInterfaceCompletionHandler>
    for LoopbackCompletionHandlerImpl
{
    fn as_interface_ref(&self) -> InterfaceRef<'_, IActivateAudioInterfaceCompletionHandler> {
        // SAFETY: `self.interface1_handler` holds `IActivateAudioInterfaceCompletionHandler_Vtbl`.
        unsafe { std::mem::transmute(&self.interface1_handler) }
    }
}

impl ComObjectInterface<IAgileObject> for LoopbackCompletionHandlerImpl {
    fn as_interface_ref(&self) -> InterfaceRef<'_, IAgileObject> {
        // SAFETY: `self.interface2_agile` holds `IAgileObject_Vtbl`.
        unsafe { std::mem::transmute(&self.interface2_agile) }
    }
}

impl From<LoopbackCompletionHandler> for IActivateAudioInterfaceCompletionHandler {
    fn from(this: LoopbackCompletionHandler) -> Self {
        ComObject::new(this).into_interface()
    }
}

impl IAgileObject_Impl for LoopbackCompletionHandlerImpl {}

impl IActivateAudioInterfaceCompletionHandler_Impl for LoopbackCompletionHandlerImpl {
    fn ActivateCompleted(
        &self,
        activateoperation: Ref<'_, IActivateAudioInterfaceAsyncOperation>,
    ) -> windows::core::Result<()> {
        let outcome = (|| -> Result<SendAudioClient, String> {
            let op = activateoperation
                .as_ref()
                .ok_or_else(|| "ActivateCompleted received null operation".to_string())?;
            let mut hr = HRESULT(0);
            let mut unknown: Option<IUnknown> = None;
            // SAFETY: `op` is a live `IActivateAudioInterfaceAsyncOperation` with stack out-pointers.
            unsafe { op.GetActivateResult(&mut hr, &mut unknown) }
                .map_err(|e| format!("GetActivateResult failed: {e}"))?;
            hr.ok()
                .map_err(|e| format!("process loopback activation failed: {e}"))?;
            let unknown = unknown.ok_or_else(|| {
                "ActivateAudioInterfaceAsync returned null audio interface".to_string()
            })?;
            let client = unknown.cast::<IAudioClient>().map_err(|e| {
                format!("cast process loopback interface to IAudioClient failed: {e}")
            })?;
            Ok(SendAudioClient(client))
        })();

        let (lock, cvar) = &*self.state;
        let mut guard = lock.lock();
        guard.done = true;
        guard.result = Some(outcome);
        cvar.notify_all();
        Ok(())
    }
}

fn activate_process_loopback_client(pid: u32) -> Result<IAudioClient, String> {
    let params_ptr = Box::into_raw(Box::new(AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: pid,
                ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
            },
        },
    }));

    let state = Arc::new((
        Mutex::new(ActivationState {
            done: false,
            result: None,
        }),
        Condvar::new(),
    ));

    let propvariant = ManuallyDrop::new(PROPVARIANT {
        Anonymous: PROPVARIANT_0 {
            Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 {
                vt: VT_BLOB,
                wReserved1: 0,
                wReserved2: 0,
                wReserved3: 0,
                Anonymous: PROPVARIANT_0_0_0 {
                    blob: BLOB {
                        cbSize: size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32,
                        pBlobData: params_ptr.cast::<u8>(),
                    },
                },
            }),
        },
    });

    let handler: IActivateAudioInterfaceCompletionHandler = LoopbackCompletionHandler {
        state: Arc::clone(&state),
        _params: BoxedActivationParams(params_ptr),
    }
    .into();

    // SAFETY: `VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK`, `IAudioClient::IID`, `propvariant`, and
    // agile `handler` remain valid for the duration of `ActivateAudioInterfaceAsync` and completion.
    let _op = unsafe {
        ActivateAudioInterfaceAsync(
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            &IAudioClient::IID,
            Some(&*propvariant),
            &handler,
        )
    }
    .map_err(|e| format!("ActivateAudioInterfaceAsync(ProcessLoopback) failed: {e}"))?;

    let (lock, cvar) = &*state;
    let mut guard = lock.lock();
    let deadline = std::time::Instant::now() + LOOPBACK_ACTIVATE_TIMEOUT;
    while !guard.done {
        let now = std::time::Instant::now();
        if now >= deadline {
            return Err("process loopback activation timed out".into());
        }
        if cvar.wait_for(&mut guard, deadline - now).timed_out() && !guard.done {
            return Err("process loopback activation timed out".into());
        }
    }

    guard
        .result
        .take()
        .unwrap_or_else(|| Err("process loopback activation produced no result".into()))
        .map(|SendAudioClient(client)| client)
}

fn activate_default_mic_client() -> Result<IAudioClient, String> {
    // SAFETY: COM MTA is initialized on this thread; `MMDeviceEnumerator` is a registered Win32 CLSID.
    let enumerator: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
            .map_err(|e| format!("CoCreateInstance(MMDeviceEnumerator) failed: {e}"))?;
    // SAFETY: Queries the default console capture endpoint.
    let device = unsafe { enumerator.GetDefaultAudioEndpoint(eCapture, eConsole) }
        .map_err(|e| format!("GetDefaultAudioEndpoint(eCapture, eConsole) failed: {e}"))?;
    // SAFETY: Activates `IAudioClient` on the capture device with no activation params.
    unsafe { device.Activate(CLSCTX_ALL, None) }
        .map_err(|e| format!("IMMDevice::Activate(IAudioClient) failed: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Media::KernelStreaming::WAVE_FORMAT_EXTENSIBLE;
    use windows::Win32::Media::Multimedia::KSDATAFORMAT_SUBTYPE_IEEE_FLOAT;

    #[test]
    fn f32_stereo_48khz_waveformat_matches_wasapi_contract() {
        let wfx = build_f32_stereo_48khz_format();
        let format = wfx.Format;
        let samples = wfx.Samples;
        let channel_mask = wfx.dwChannelMask;
        let subformat = wfx.SubFormat;

        let tag = format.wFormatTag;
        let channels = format.nChannels;
        let sample_rate = format.nSamplesPerSec;
        let bits = format.wBitsPerSample;
        let block_align = format.nBlockAlign;
        let avg_bytes = format.nAvgBytesPerSec;
        let cb_size = format.cbSize;
        let valid_bits = unsafe { samples.wValidBitsPerSample };

        assert_eq!(tag, WAVE_FORMAT_EXTENSIBLE as u16);
        assert_eq!(channels, 2);
        assert_eq!(sample_rate, 48_000);
        assert_eq!(bits, 32);
        assert_eq!(block_align, 8);
        assert_eq!(avg_bytes, 384_000);
        assert_eq!(cb_size, 22);
        assert_eq!(valid_bits, 32);
        assert_eq!(channel_mask, 0x3);
        assert_eq!(subformat, KSDATAFORMAT_SUBTYPE_IEEE_FLOAT);
    }

    #[test]
    fn drain_ring_empties_all_queued_samples() {
        let ring = AudioRingBuffer::new(16_384);
        ring.push(&[0.25f32; 5_000]);
        drain_ring(&ring);
        let mut out = [99.0f32; 16];
        assert_eq!(ring.pop_into(&mut out), 0);
        assert_eq!(out, [0.0f32; 16]);
    }
}
