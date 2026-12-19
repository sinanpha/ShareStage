use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use core_domain::WindowId;
use crossbeam_channel::{bounded, unbounded, Receiver, Sender, TryRecvError};
use parking_lot::{Condvar, Mutex};
use win_platform::{get_window_pid, is_window_alive, SmartCursorGuard};
use windows::core::Interface;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Multithread, ID3D11Texture2D,
    D3D11_BIND_SHADER_RESOURCE, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
    D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_SDK_VERSION, D3D11_SUBRESOURCE_DATA,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Media::MediaFoundation::{
    MFShutdown, MFStartup, MFSTARTUP_NOSOCKET, MF_VERSION,
};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::audio::{drain_ring, AudioCaptureHandle, ComMtaGuard, AUDIO_SAMPLE_RATE};
use crate::encoder::{MfEncoder, VideoEncoderConfig};
use crate::gate::RecordGate;
use crate::geometry::{compute_record_canvas, select_video_bitrate};
use crate::mixer::{mix_stereo_i16, AudioRingBuffer};
use crate::naming::RecordingPaths;
use crate::wgc_source::{WgcFrame, WgcSource};
use crate::RecordError;

const AUDIO_RING_CAPACITY_SAMPLES: usize = (AUDIO_SAMPLE_RATE as usize) * 2;
const AUDIO_CHUNK_SAMPLES: usize = 1920; // 20 ms * 48 kHz * 2 channels
const AUDIO_CHUNK_DURATION_100NS: i64 = 200_000;
const AUDIO_CATCHUP_LAG_100NS: i64 = 600_000;
const WORKER_TICK: Duration = Duration::from_millis(10);
const VIDEO_HEARTBEAT_INTERVAL: Duration = Duration::from_millis(250);
const VIDEO_HEARTBEAT_DURATION_100NS: i64 = 2_500_000;
/// Side of the black still frame shown after a switch until the new window sends a frame
/// (fitted into the output, so its size does not matter).
const BLACK_FRAME_DIM: u32 = 64;

static QPC_FREQ: OnceLock<i64> = OnceLock::new();

#[derive(Debug, Clone)]
pub struct RecorderOptions {
    pub hwnd: WindowId,
    pub target_pid: Option<u32>,
    pub output_paths: RecordingPaths,
    pub fps: u32,
    pub capture_app_audio: bool,
    pub capture_mic: bool,
    pub show_cursor: bool,
    pub smart_cursor_privacy: bool,
    pub notify_hwnd: isize,
    pub notify_msg: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioWarningKind {
    AppAudioUnavailable,
    MicUnavailable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecorderEvent {
    Started,
    AudioWarning {
        kind: AudioWarningKind,
        reason: String,
    },
    Finished {
        final_path: PathBuf,
        duration_ms: u64,
        frame_count: u64,
    },
    Failed(String),
    /// The recorded window closed (after a switch: the window being recorded now).
    TargetClosed,
    /// The recording continues from `hwnd` in the same file.
    TargetSwitched {
        hwnd: WindowId,
    },
    /// `hwnd` could not be recorded; the recording continues on the previous window.
    SwitchFailed {
        hwnd: WindowId,
        reason: String,
    },
}

/// A request to continue the recording from another window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SwitchRequest {
    hwnd: WindowId,
    target_pid: Option<u32>,
}

/// Takes every queued switch request and returns only the newest: when the user switches
/// twice between two worker ticks, only the last window is opened.
fn take_latest_switch(rx: &Receiver<SwitchRequest>) -> Option<SwitchRequest> {
    rx.try_iter().last()
}

/// Returns a monotonic 100 ns QPC timestamp suitable for `RecordGate` and MF sample times.
pub fn query_qpc_100ns() -> i64 {
    let freq = *QPC_FREQ.get_or_init(|| {
        let mut f = 0i64;
        // SAFETY: `f` is a valid stack out-pointer.
        unsafe {
            let _ = QueryPerformanceFrequency(&mut f);
        }
        f
    });
    if freq <= 0 {
        return 0;
    }
    let mut counter = 0i64;
    // SAFETY: `counter` is a valid stack out-pointer.
    unsafe {
        let _ = QueryPerformanceCounter(&mut counter);
    }
    ((counter as i128 * 10_000_000_i128) / (freq as i128)) as i64
}

/// Background recorder handle managing an independent WGC + WASAPI + MF recording session.
pub struct ActiveRecorder {
    gate: Arc<RecordGate>,
    stop_flag: Arc<AtomicBool>,
    show_cursor: Arc<AtomicBool>,
    smart_cursor_privacy: Arc<AtomicBool>,
    mic_wanted: Arc<AtomicBool>,
    switch_tx: Sender<SwitchRequest>,
    event_rx: Receiver<RecorderEvent>,
    finished: Arc<(Mutex<bool>, Condvar)>,
    worker: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for ActiveRecorder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ActiveRecorder")
            .field("accepting", &self.gate.is_accepting())
            .finish_non_exhaustive()
    }
}

impl ActiveRecorder {
    /// Starts recording `opts.hwnd` on a dedicated `sharestage-recorder` worker thread.
    pub fn start(opts: RecorderOptions, gate: Arc<RecordGate>) -> Result<Self, RecordError> {
        if opts.hwnd.0 == 0 {
            return Err(RecordError::CaptureInit(
                "null window handle cannot be recorded".into(),
            ));
        }

        let stop_flag = Arc::new(AtomicBool::new(false));
        let show_cursor = Arc::new(AtomicBool::new(opts.show_cursor));
        let smart_cursor_privacy = Arc::new(AtomicBool::new(opts.smart_cursor_privacy));
        let mic_wanted = Arc::new(AtomicBool::new(opts.capture_mic));
        let finished = Arc::new((Mutex::new(false), Condvar::new()));
        let (event_tx, event_rx) = unbounded();
        let (switch_tx, switch_rx) = unbounded();
        let (startup_tx, startup_rx) = bounded::<Result<(), RecordError>>(1);

        let worker_opts = opts;
        let worker_gate = Arc::clone(&gate);
        let worker_stop = Arc::clone(&stop_flag);
        let worker_show_cursor = Arc::clone(&show_cursor);
        let worker_smart_cursor = Arc::clone(&smart_cursor_privacy);
        let worker_mic_wanted = Arc::clone(&mic_wanted);
        let worker_finished = Arc::clone(&finished);

        let worker = thread::Builder::new()
            .name("sharestage-recorder".to_string())
            .spawn(move || {
                recorder_worker_entry(
                    worker_opts,
                    worker_gate,
                    worker_stop,
                    worker_show_cursor,
                    worker_smart_cursor,
                    worker_mic_wanted,
                    switch_rx,
                    worker_finished,
                    event_tx,
                    startup_tx,
                );
            })
            .map_err(|e| {
                RecordError::CaptureInit(format!("failed to spawn recorder worker: {e}"))
            })?;

        match startup_rx.recv() {
            Ok(Ok(())) => Ok(Self {
                gate,
                stop_flag,
                show_cursor,
                smart_cursor_privacy,
                mic_wanted,
                switch_tx,
                event_rx,
                finished,
                worker: Some(worker),
            }),
            Ok(Err(err)) => {
                let _ = worker.join();
                Err(err)
            }
            Err(_) => {
                let _ = worker.join();
                Err(RecordError::CaptureInit(
                    "recorder worker exited unexpectedly during startup".into(),
                ))
            }
        }
    }

    /// Updates cursor visibility policy dynamically while recording.
    pub fn update_cursor_policy(&self, show_cursor: bool, smart_cursor_privacy: bool) {
        self.show_cursor.store(show_cursor, Ordering::Release);
        self.smart_cursor_privacy
            .store(smart_cursor_privacy, Ordering::Release);
    }

    /// Opens or closes the microphone while recording; the mic part is silent while off.
    pub fn set_mic_enabled(&self, enabled: bool) {
        self.mic_wanted.store(enabled, Ordering::Release);
    }

    /// Continues the recording from `hwnd` in the same file. Returns at once: the worker
    /// answers with [`RecorderEvent::TargetSwitched`], or [`RecorderEvent::SwitchFailed`]
    /// and keeps the current window. Of several requests queued between two worker ticks
    /// only the newest is applied; requests after the recording stopped are ignored.
    pub fn switch_target(&self, hwnd: WindowId, target_pid: Option<u32>) {
        let _ = self.switch_tx.send(SwitchRequest { hwnd, target_pid });
    }

    /// Signals the recorder worker to stop and finalize asynchronously.
    pub fn request_stop(&self) {
        self.stop_flag.store(true, Ordering::Release);
    }

    /// Signals stop and waits up to `timeout` for the worker thread to finish.
    pub fn stop_and_join(mut self, timeout: Duration) {
        self.stop_flag.store(true, Ordering::Release);
        let finished = Arc::clone(&self.finished);
        let (lock, cvar) = &*finished;
        let mut done = lock.lock();
        let deadline = Instant::now() + timeout;
        while !*done {
            let now = Instant::now();
            if now >= deadline || cvar.wait_for(&mut done, deadline - now).timed_out() {
                break;
            }
        }
        let is_done = *done;
        drop(done);

        if is_done {
            if let Some(handle) = self.worker.take() {
                let _ = handle.join();
            }
        } else {
            tracing::warn!(
                timeout_ms = timeout.as_millis() as u64,
                "ActiveRecorder worker did not finish before stop_and_join timeout"
            );
        }
    }

    /// Drains the next pending [`RecorderEvent`], if any.
    pub fn try_recv_event(&self) -> Option<RecorderEvent> {
        self.event_rx.try_recv().ok()
    }

    /// Returns total active (non-paused) elapsed milliseconds recorded so far.
    pub fn active_elapsed_ms(&self) -> u64 {
        self.gate.active_elapsed_ms(query_qpc_100ns())
    }
}

impl Drop for ActiveRecorder {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
    }
}

struct MfStartupGuard;

impl MfStartupGuard {
    fn init() -> Result<Self, RecordError> {
        // SAFETY: `MFStartup` initializes Media Foundation on this worker thread.
        unsafe { MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET) }
            .map_err(|e| RecordError::DeviceInit(format!("MFStartup failed: {e}")))?;
        Ok(Self)
    }
}

impl Drop for MfStartupGuard {
    fn drop(&mut self) {
        // SAFETY: Paired with a successful `MFStartup` call on the same thread.
        unsafe {
            let _ = MFShutdown();
        }
    }
}

struct FinishSignalGuard(Arc<(Mutex<bool>, Condvar)>);

impl Drop for FinishSignalGuard {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.0;
        let mut done = lock.lock();
        *done = true;
        cvar.notify_all();
    }
}

#[allow(clippy::too_many_arguments)]
fn recorder_worker_entry(
    opts: RecorderOptions,
    gate: Arc<RecordGate>,
    stop_flag: Arc<AtomicBool>,
    show_cursor: Arc<AtomicBool>,
    smart_cursor_privacy: Arc<AtomicBool>,
    mic_wanted: Arc<AtomicBool>,
    switch_rx: Receiver<SwitchRequest>,
    finished: Arc<(Mutex<bool>, Condvar)>,
    event_tx: Sender<RecorderEvent>,
    startup_tx: Sender<Result<(), RecordError>>,
) {
    let _finish_guard = FinishSignalGuard(finished);

    let _com = match ComMtaGuard::init() {
        Ok(guard) => guard,
        Err(msg) => {
            let _ = startup_tx.send(Err(RecordError::DeviceInit(msg)));
            return;
        }
    };
    let _mf = match MfStartupGuard::init() {
        Ok(guard) => guard,
        Err(err) => {
            let _ = startup_tx.send(Err(err));
            return;
        }
    };

    run_recorder_session(
        opts,
        gate,
        stop_flag,
        show_cursor,
        smart_cursor_privacy,
        mic_wanted,
        switch_rx,
        event_tx,
        startup_tx,
    );
}

#[allow(clippy::too_many_arguments)]
fn run_recorder_session(
    opts: RecorderOptions,
    gate: Arc<RecordGate>,
    stop_flag: Arc<AtomicBool>,
    show_cursor: Arc<AtomicBool>,
    smart_cursor_privacy: Arc<AtomicBool>,
    mic_wanted: Arc<AtomicBool>,
    switch_rx: Receiver<SwitchRequest>,
    event_tx: Sender<RecorderEvent>,
    startup_tx: Sender<Result<(), RecordError>>,
) {
    let (d3d_device, d3d_ctx) = match create_recorder_d3d11_device() {
        Ok(pair) => pair,
        Err(err) => {
            let _ = startup_tx.send(Err(err));
            return;
        }
    };

    let mut cursor_guard = SmartCursorGuard::new();
    let mut prev_cursor_policy = (
        show_cursor.load(Ordering::Acquire),
        smart_cursor_privacy.load(Ordering::Acquire),
    );
    let initial_cursor = cursor_guard
        .force_evaluate(
            Instant::now(),
            prev_cursor_policy.0,
            prev_cursor_policy.1,
            &[opts.hwnd],
        )
        .unwrap_or(prev_cursor_policy.0);

    let mut wgc = match WgcSource::start(&d3d_device, opts.hwnd, initial_cursor, Arc::clone(&gate))
    {
        Ok(src) => src,
        Err(err) => {
            let _ = startup_tx.send(Err(err));
            return;
        }
    };

    if startup_tx.send(Ok(())).is_err() {
        wgc.shutdown();
        return;
    }
    emit_event(
        &event_tx,
        opts.notify_hwnd,
        opts.notify_msg,
        RecorderEvent::Started,
    );

    let Some(first_frame) = wait_for_first_frame(
        &opts,
        &gate,
        &stop_flag,
        &show_cursor,
        &smart_cursor_privacy,
        &mut cursor_guard,
        &mut prev_cursor_policy,
        &mut wgc,
        &event_tx,
    ) else {
        return;
    };

    if let Err(err) = ensure_output_parent_dir(&opts.output_paths.temp_path) {
        wgc.shutdown();
        emit_event(
            &event_tx,
            opts.notify_hwnd,
            opts.notify_msg,
            RecorderEvent::Failed(err),
        );
        return;
    }

    let effective_fps = opts.fps.clamp(15, 60);
    let (canvas_w, canvas_h) =
        compute_record_canvas(first_frame.content_size.0, first_frame.content_size.1);
    let bitrate = select_video_bitrate(canvas_w, canvas_h);

    let app_ring = Arc::new(AudioRingBuffer::new(AUDIO_RING_CAPACITY_SAMPLES));
    let mic_ring = Arc::new(AudioRingBuffer::new(AUDIO_RING_CAPACITY_SAMPLES));
    let first_app_stop = Arc::new(AtomicBool::new(false));
    let first_app_stream =
        start_requested_audio(&opts, &gate, &first_app_stop, &app_ring, &event_tx);
    let mut app_audio = AppAudioSwitch::new(
        {
            let app_ring = Arc::clone(&app_ring);
            let gate = Arc::clone(&gate);
            move |pid, stop| {
                AudioCaptureHandle::start_process_loopback(
                    pid,
                    Arc::clone(&app_ring),
                    Arc::clone(&gate),
                    stop,
                )
            }
        },
        first_app_stream.map(|(pid, handle)| (pid, handle, first_app_stop)),
    );
    let mut mic = MicSwitch::new({
        let mic_ring = Arc::clone(&mic_ring);
        let gate = Arc::clone(&gate);
        move |stop| AudioCaptureHandle::start_mic(Arc::clone(&mic_ring), Arc::clone(&gate), stop)
    });
    sync_mic(&opts, &mic_wanted, &mut mic, &mic_ring, &event_tx);

    let mut encoder = match MfEncoder::create(
        &opts.output_paths.temp_path,
        &d3d_device,
        video_encoder_config(canvas_w, canvas_h, effective_fps, bitrate),
    ) {
        Ok(enc) => enc,
        Err(err) => {
            wgc.shutdown();
            stop_audio_threads(&mut app_audio, &mut mic, &app_ring, &mic_ring);
            cleanup_temp_file(&opts.output_paths.temp_path);
            emit_event(
                &event_tx,
                opts.notify_hwnd,
                opts.notify_msg,
                RecorderEvent::Failed(err.to_string()),
            );
            return;
        }
    };

    // Creating the encoder takes a second or more. Open the file on the freshest frame and drop
    // the audio queued meanwhile, so it does not start on one frame held for that long.
    let first_frame = wgc.take_latest_frame().unwrap_or(first_frame);
    app_ring.clear();
    mic_ring.clear();

    let mut state = RecordingLoopState::new(
        &d3d_device,
        &d3d_ctx,
        &gate,
        &mut encoder,
        first_frame,
        10_000_000_i64 / (effective_fps as i64),
        &app_ring,
        &mic_ring,
    );

    let mut target = CaptureTarget {
        hwnd: opts.hwnd,
        wgc,
    };
    if state.encode_error.is_none() {
        pump_recording_loop(
            &opts,
            &gate,
            &stop_flag,
            &show_cursor,
            &smart_cursor_privacy,
            &mut cursor_guard,
            &mut prev_cursor_policy,
            &mut target,
            &switch_rx,
            &d3d_device,
            &d3d_ctx,
            &mut encoder,
            &app_ring,
            &mic_ring,
            &mut app_audio,
            &mic_wanted,
            &mut mic,
            &event_tx,
            &mut state,
        );
    }

    target.wgc.shutdown();
    stop_audio_threads(&mut app_audio, &mut mic, &app_ring, &mic_ring);
    finalize_recording(&opts, &gate, encoder, state.encode_error, &event_tx);
}

#[allow(clippy::too_many_arguments)]
fn wait_for_first_frame(
    opts: &RecorderOptions,
    gate: &RecordGate,
    stop_flag: &AtomicBool,
    show_cursor: &AtomicBool,
    smart_cursor_privacy: &AtomicBool,
    cursor_guard: &mut SmartCursorGuard,
    prev_cursor_policy: &mut (bool, bool),
    wgc: &mut WgcSource,
    event_tx: &Sender<RecorderEvent>,
) -> Option<WgcFrame> {
    loop {
        poll_cursor_policy(
            cursor_guard,
            prev_cursor_policy,
            show_cursor,
            smart_cursor_privacy,
            opts.hwnd,
            wgc,
        );

        if wgc.is_closed() || !is_window_alive(opts.hwnd) {
            wgc.shutdown();
            cleanup_temp_file(&opts.output_paths.temp_path);
            emit_event(
                event_tx,
                opts.notify_hwnd,
                opts.notify_msg,
                RecorderEvent::TargetClosed,
            );
            emit_event(
                event_tx,
                opts.notify_hwnd,
                opts.notify_msg,
                RecorderEvent::Failed(
                    "target window closed before any video frame was captured".into(),
                ),
            );
            return None;
        }

        if stop_flag.load(Ordering::Acquire) {
            wgc.shutdown();
            cleanup_temp_file(&opts.output_paths.temp_path);
            emit_event(
                event_tx,
                opts.notify_hwnd,
                opts.notify_msg,
                RecorderEvent::Failed("recording stopped with zero video frames".into()),
            );
            return None;
        }

        if let Some(frame) = wgc.take_latest_frame() {
            if gate.is_accepting() {
                return Some(frame);
            }
            drop(frame);
        }

        thread::sleep(WORKER_TICK);
    }
}

fn ensure_output_parent_dir(temp_path: &std::path::Path) -> Result<(), String> {
    if let Some(parent) = temp_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create recording directory: {e}"))?;
        }
    }
    Ok(())
}

/// Starts the app (process loopback) stream; the mic is opened separately by [`MicSwitch`].
fn start_requested_audio(
    opts: &RecorderOptions,
    gate: &Arc<RecordGate>,
    stop: &Arc<AtomicBool>,
    app_ring: &Arc<AudioRingBuffer>,
    event_tx: &Sender<RecorderEvent>,
) -> Option<(u32, AudioCaptureHandle)> {
    start_audio_streams_with(opts, event_tx, |pid| {
        AudioCaptureHandle::start_process_loopback(
            pid,
            Arc::clone(app_ring),
            Arc::clone(gate),
            Arc::clone(stop),
        )
    })
}

fn start_audio_streams_with<FApp>(
    opts: &RecorderOptions,
    event_tx: &Sender<RecorderEvent>,
    start_app: FApp,
) -> Option<(u32, AudioCaptureHandle)>
where
    FApp: FnOnce(u32) -> Result<AudioCaptureHandle, String>,
{
    if opts.capture_app_audio {
        match resolve_loopback_pid(opts.target_pid, opts.hwnd) {
            Some(pid) => match start_app(pid) {
                Ok(handle) => Some((pid, handle)),
                Err(reason) => {
                    emit_app_audio_warning(opts, event_tx, reason);
                    None
                }
            },
            None => {
                emit_app_audio_warning(opts, event_tx, NO_LOOPBACK_PID.to_string());
                None
            }
        }
    } else {
        None
    }
}

const NO_LOOPBACK_PID: &str = "target process PID unavailable for process audio loopback";

/// Reports that the app's own audio is missing from the recording (it goes on without it).
fn emit_app_audio_warning(
    opts: &RecorderOptions,
    event_tx: &Sender<RecorderEvent>,
    reason: String,
) {
    tracing::warn!(error = %reason, "process loopback audio unavailable; continuing without app audio");
    emit_event(
        event_tx,
        opts.notify_hwnd,
        opts.notify_msg,
        RecorderEvent::AudioWarning {
            kind: AudioWarningKind::AppAudioUnavailable,
            reason,
        },
    );
}

/// App (process loopback) audio that can follow the recording to another window's process.
///
/// Each stream has its own stop flag so the old one can be stopped alone. A new stream is
/// opened on a helper thread (loopback activation can take seconds), so the recording loop
/// is never blocked; an open that is given up is told to stop, and its helper thread joins
/// whatever it opened. Samples left by an old stream are dropped, never mixed in.
struct AppAudioSwitch<H> {
    start: OpenAppStream<H>,
    /// Process the current (or opening) stream captures.
    pid: Option<u32>,
    stream: CaptureStream<H>,
}

type OpenAppStream<H> = Arc<dyn Fn(u32, Arc<AtomicBool>) -> Result<H, String> + Send + Sync>;

impl<H: Send + 'static> AppAudioSwitch<H> {
    /// `running` is the stream opened at the start of the recording, if any.
    fn new(
        start: impl Fn(u32, Arc<AtomicBool>) -> Result<H, String> + Send + Sync + 'static,
        running: Option<(u32, H, Arc<AtomicBool>)>,
    ) -> Self {
        let (pid, stream) = match running {
            Some((pid, handle, stop)) => (Some(pid), CaptureStream::Running { handle, stop }),
            None => (None, CaptureStream::Off),
        };
        Self {
            start: Arc::new(start),
            pid,
            stream,
        }
    }

    fn is_running(&self) -> bool {
        matches!(self.stream, CaptureStream::Running { .. })
    }

    /// Moves app audio to process `pid`: a stream on the same process is kept; otherwise the
    /// old stream stops now and the new one opens in the background. Returns a reason when
    /// app audio is unavailable right away (no process id, no helper thread).
    fn retarget(&mut self, pid: Option<u32>, ring: &AudioRingBuffer) -> Option<String> {
        if pid.is_some() && pid == self.pid && !matches!(self.stream, CaptureStream::Off) {
            return None;
        }
        self.stop(ring);
        self.pid = pid;
        let Some(pid) = pid else {
            return Some(NO_LOOPBACK_PID.to_string());
        };
        self.begin_start(pid).err()
    }

    /// One worker tick: takes the result of a pending open, if it has arrived. Returns the
    /// reason an open failed (once).
    fn poll(&mut self, ring: &AudioRingBuffer) -> Option<String> {
        let CaptureStream::Starting { result_rx, .. } = &self.stream else {
            return None;
        };
        let result = match result_rx.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err("app audio open thread exited".to_string()),
        };
        let CaptureStream::Starting { stop, .. } =
            std::mem::replace(&mut self.stream, CaptureStream::Off)
        else {
            unreachable!("checked above");
        };
        match result {
            Ok(handle) => {
                // Whatever an old or given-up stream left behind is not this process's audio.
                drain_ring(ring);
                self.stream = CaptureStream::Running { handle, stop };
                None
            }
            Err(reason) => Some(reason),
        }
    }

    fn begin_start(&mut self, pid: u32) -> Result<(), String> {
        let stop = Arc::new(AtomicBool::new(false));
        let (result_tx, result_rx) = bounded(1);
        let start = Arc::clone(&self.start);
        let opener_stop = Arc::clone(&stop);
        thread::Builder::new()
            .name("sharestage-app-audio-open".to_string())
            .spawn(move || {
                // If the open was given up the send fails and the stream (already told to
                // stop) is joined here, off the recording thread.
                let _ = result_tx.send(start(pid, opener_stop));
            })
            .map_err(|e| format!("failed to spawn app audio open thread: {e}"))?;
        self.stream = CaptureStream::Starting { result_rx, stop };
        Ok(())
    }

    /// Stops and joins a running stream and drops its samples; a pending open is given up
    /// without waiting for it.
    fn stop(&mut self, ring: &AudioRingBuffer) {
        if self.release() {
            drain_ring(ring);
        }
    }
}

impl<H> AppAudioSwitch<H> {
    /// Ends the current stream; returns whether a running one was joined.
    fn release(&mut self) -> bool {
        match std::mem::replace(&mut self.stream, CaptureStream::Off) {
            CaptureStream::Off => false,
            CaptureStream::Starting { stop, .. } => {
                stop.store(true, Ordering::Release);
                false
            }
            CaptureStream::Running { handle, stop } => {
                stop.store(true, Ordering::Release);
                // `AudioCaptureHandle` joins its capture thread on drop.
                drop(handle);
                true
            }
        }
    }
}

impl<H> Drop for AppAudioSwitch<H> {
    fn drop(&mut self) {
        // Never join a capture thread that was not told to stop, never wait on an open.
        self.release();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MicAction {
    Start,
    Stop,
    Keep,
}

/// Decides what the mic stream does this tick. A failed start is not retried until the
/// user turns the mic off and on again (`start_failed` is cleared while the mic is off).
fn next_mic_action(wanted: bool, running: bool, start_failed: bool) -> MicAction {
    match (wanted, running) {
        (true, false) if !start_failed => MicAction::Start,
        (false, true) => MicAction::Stop,
        _ => MicAction::Keep,
    }
}

/// Microphone capture that can be opened and closed while recording.
///
/// The stream has its own stop flag (like each app-audio stream) so it can be stopped
/// alone. Opening runs on a helper thread (WASAPI init can take seconds, e.g. a Bluetooth
/// headset switching profile, or never return), so the recording loop is never blocked;
/// a pending open counts as a stream, so at most one exists at a time.
struct MicSwitch<H, F> {
    start: Arc<F>,
    stream: CaptureStream<H>,
    start_failed: bool,
}

/// One audio capture stream (mic or app) that can be opened and closed while recording.
enum CaptureStream<H> {
    Off,
    /// Opening on a helper thread; a set stop flag means the open was abandoned.
    Starting {
        result_rx: Receiver<Result<H, String>>,
        stop: Arc<AtomicBool>,
    },
    Running {
        handle: H,
        stop: Arc<AtomicBool>,
    },
}

impl<H, F> MicSwitch<H, F>
where
    H: Send + 'static,
    F: Fn(Arc<AtomicBool>) -> Result<H, String> + Send + Sync + 'static,
{
    fn new(start: F) -> Self {
        Self {
            start: Arc::new(start),
            stream: CaptureStream::Off,
            start_failed: false,
        }
    }

    fn is_running(&self) -> bool {
        matches!(self.stream, CaptureStream::Running { .. })
    }

    #[cfg(test)]
    fn is_starting(&self) -> bool {
        matches!(self.stream, CaptureStream::Starting { .. })
    }

    /// One worker tick: collects a finished open, then opens or closes the stream to match
    /// `wanted`. Never blocks on WASAPI init. Returns the reason an open failed.
    fn sync(&mut self, wanted: bool, ring: &AudioRingBuffer) -> Option<String> {
        let mut failure = self.poll_start(ring);
        if !wanted {
            self.start_failed = false;
        }
        let busy = !matches!(self.stream, CaptureStream::Off);
        match next_mic_action(wanted, busy, self.start_failed) {
            MicAction::Start => {
                if let Err(reason) = self.begin_start() {
                    self.start_failed = true;
                    failure = Some(reason);
                }
            }
            MicAction::Stop => self.stop(ring),
            MicAction::Keep => {}
        }
        failure
    }

    /// Takes the result of a pending open, if it has arrived.
    fn poll_start(&mut self, ring: &AudioRingBuffer) -> Option<String> {
        let CaptureStream::Starting { result_rx, .. } = &self.stream else {
            return None;
        };
        let result = match result_rx.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err("microphone open thread exited".to_string()),
        };
        let CaptureStream::Starting { stop, .. } =
            std::mem::replace(&mut self.stream, CaptureStream::Off)
        else {
            unreachable!("checked above");
        };
        let abandoned = stop.load(Ordering::Acquire);
        match result {
            Ok(handle) if !abandoned => {
                self.stream = CaptureStream::Running { handle, stop };
                None
            }
            Ok(handle) => {
                // Turned off while opening: the stream already sees its stop flag.
                drop(handle);
                drain_ring(ring);
                None
            }
            Err(_) if abandoned => None,
            Err(reason) => {
                self.start_failed = true;
                Some(reason)
            }
        }
    }

    fn begin_start(&mut self) -> Result<(), String> {
        let stop = Arc::new(AtomicBool::new(false));
        let (result_tx, result_rx) = bounded(1);
        let start = Arc::clone(&self.start);
        let opener_stop = Arc::clone(&stop);
        thread::Builder::new()
            .name("sharestage-mic-open".to_string())
            .spawn(move || {
                // If the switch is gone the send fails and the stream (already told to
                // stop) is joined here, off the recording thread.
                let _ = result_tx.send(start(opener_stop));
            })
            .map_err(|e| format!("failed to spawn microphone open thread: {e}"))?;
        self.stream = CaptureStream::Starting { result_rx, stop };
        Ok(())
    }

    /// Stops and joins a running stream, then drops the samples it left behind. A pending
    /// open is only told to stop: it is reaped by a later tick, or by its helper thread if
    /// the switch is gone, so this never waits on WASAPI init.
    fn stop(&mut self, ring: &AudioRingBuffer) {
        match &self.stream {
            CaptureStream::Off => {}
            CaptureStream::Starting { stop, .. } => stop.store(true, Ordering::Release),
            CaptureStream::Running { .. } => {
                if let CaptureStream::Running { handle, stop } =
                    std::mem::replace(&mut self.stream, CaptureStream::Off)
                {
                    stop.store(true, Ordering::Release);
                    // `AudioCaptureHandle` joins its capture thread on drop.
                    drop(handle);
                    drain_ring(ring);
                }
            }
        }
    }
}

impl<H, F> Drop for MicSwitch<H, F> {
    fn drop(&mut self) {
        // Never join a capture thread that was not told to stop, and never wait on a
        // pending open (its helper thread reaps the stream).
        match std::mem::replace(&mut self.stream, CaptureStream::Off) {
            CaptureStream::Off => {}
            CaptureStream::Starting { stop, .. } => stop.store(true, Ordering::Release),
            CaptureStream::Running { handle, stop } => {
                stop.store(true, Ordering::Release);
                drop(handle);
            }
        }
    }
}

/// Applies the live mic switch and reports a mic that cannot be opened as an audio warning.
fn sync_mic<H, F>(
    opts: &RecorderOptions,
    mic_wanted: &AtomicBool,
    mic: &mut MicSwitch<H, F>,
    mic_ring: &AudioRingBuffer,
    event_tx: &Sender<RecorderEvent>,
) where
    H: Send + 'static,
    F: Fn(Arc<AtomicBool>) -> Result<H, String> + Send + Sync + 'static,
{
    if let Some(reason) = mic.sync(mic_wanted.load(Ordering::Acquire), mic_ring) {
        tracing::warn!(error = %reason, "microphone capture unavailable; continuing without mic");
        emit_event(
            event_tx,
            opts.notify_hwnd,
            opts.notify_msg,
            RecorderEvent::AudioWarning {
                kind: AudioWarningKind::MicUnavailable,
                reason,
            },
        );
    }
}

/// Encoder settings for a recording. Every recording gets an audio track, even when no
/// audio is captured at start, so the mic can be switched on mid-recording.
fn video_encoder_config(width: u32, height: u32, fps: u32, bitrate: u32) -> VideoEncoderConfig {
    VideoEncoderConfig {
        width,
        height,
        fps,
        bitrate,
        has_audio: true,
    }
}

struct RecordingLoopState {
    last_safe_tex: Option<ID3D11Texture2D>,
    heartbeat_tex: Option<ID3D11Texture2D>,
    last_safe_content_size: (u32, u32),
    last_written_video_ts_100ns: Option<i64>,
    last_video_write_instant: Instant,
    frame_duration_100ns: i64,
    audio_cursor_100ns: i64,
    app_pcm: Vec<f32>,
    mic_pcm: Vec<f32>,
    mixed_pcm: Vec<i16>,
    encode_error: Option<RecordError>,
    /// Set by a switch until the new window's first frame is written.
    awaiting_source_frame: bool,
    /// Gate state seen on the previous tick, to notice a resume.
    gate_was_accepting: bool,
}

impl RecordingLoopState {
    #[allow(clippy::too_many_arguments)]
    fn new(
        d3d_device: &ID3D11Device,
        d3d_ctx: &ID3D11DeviceContext,
        gate: &RecordGate,
        encoder: &mut MfEncoder,
        first_frame: WgcFrame,
        frame_duration_100ns: i64,
        app_ring: &AudioRingBuffer,
        mic_ring: &AudioRingBuffer,
    ) -> Self {
        // The clock starts now, once the encoder is ready, not when `first_frame` was captured.
        gate.begin_clock(query_qpc_100ns().max(first_frame.qpc_100ns));
        let mut state = Self {
            last_safe_tex: None,
            heartbeat_tex: None,
            last_safe_content_size: first_frame.content_size,
            last_written_video_ts_100ns: None,
            last_video_write_instant: Instant::now(),
            frame_duration_100ns,
            audio_cursor_100ns: 0,
            app_pcm: vec![0.0f32; AUDIO_CHUNK_SAMPLES],
            mic_pcm: vec![0.0f32; AUDIO_CHUNK_SAMPLES],
            mixed_pcm: vec![0i16; AUDIO_CHUNK_SAMPLES],
            encode_error: None,
            awaiting_source_frame: false,
            gate_was_accepting: gate.is_accepting(),
        };

        if let Some(ts) = gate.map_timestamp_100ns(first_frame.qpc_100ns) {
            if let Err(err) = write_video_frame(
                d3d_device,
                d3d_ctx,
                encoder,
                &mut state.last_safe_tex,
                &first_frame,
                ts,
                frame_duration_100ns,
            ) {
                state.encode_error = Some(err);
            } else {
                state.last_written_video_ts_100ns = Some(ts);
                state.last_video_write_instant = Instant::now();
            }
        } else {
            drop(first_frame);
            drain_ring(app_ring);
            drain_ring(mic_ring);
        }
        state
    }

    fn next_monotonic_ts(&self, mapped_ts: i64) -> i64 {
        match self.last_written_video_ts_100ns {
            Some(prev) => mapped_ts.max(prev + 1),
            None => mapped_ts,
        }
    }

    /// After a switch: until the new window sends a frame, still-frame heartbeats show black,
    /// never the previous window, starting with the next tick.
    fn begin_new_source(&mut self, d3d_device: &ID3D11Device) {
        self.awaiting_source_frame = true;
        match create_black_texture(d3d_device, BLACK_FRAME_DIM, BLACK_FRAME_DIM) {
            Ok(black) => {
                self.last_safe_tex = Some(black);
                self.last_safe_content_size = (BLACK_FRAME_DIM, BLACK_FRAME_DIM);
            }
            Err(err) => {
                tracing::warn!(error = %err, "black still frame unavailable after window switch");
                self.last_safe_tex = None;
            }
        }
        let now = Instant::now();
        self.last_video_write_instant = now.checked_sub(VIDEO_HEARTBEAT_INTERVAL).unwrap_or(now);
    }
}

/// A BGRA texture of `width` x `height` filled with black.
fn create_black_texture(
    device: &ID3D11Device,
    width: u32,
    height: u32,
) -> Result<ID3D11Texture2D, RecordError> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    let pixels = vec![0u8; (width * height * 4) as usize];
    let init = D3D11_SUBRESOURCE_DATA {
        pSysMem: pixels.as_ptr().cast(),
        SysMemPitch: width * 4,
        SysMemSlicePitch: 0,
    };
    let mut tex = None;
    // SAFETY: `desc` is valid, `init` points at `width * height` BGRA pixels that outlive the
    // call, and `tex` is a stack out-pointer.
    unsafe { device.CreateTexture2D(&desc, Some(&init), Some(&mut tex)) }.map_err(|e| {
        RecordError::EncodeFailed(format!("CreateTexture2D black frame failed: {e}"))
    })?;
    tex.ok_or_else(|| RecordError::EncodeFailed("CreateTexture2D black frame returned None".into()))
}

/// The window being recorded now and its capture.
struct CaptureTarget {
    hwnd: WindowId,
    wgc: WgcSource,
}

/// Continues the recording from `request.hwnd`. The new capture starts before the old one
/// is dropped, so a window that cannot be captured leaves the recording on the current one.
/// Its frames reuse the resize path (fitted into the first window's frame size) and its
/// timestamps come from the shared gate clock, so the file stays continuous. Returns
/// whether the recording moved to another window.
#[allow(clippy::too_many_arguments)]
fn switch_capture_target(
    request: SwitchRequest,
    opts: &RecorderOptions,
    d3d_device: &ID3D11Device,
    gate: &Arc<RecordGate>,
    show_cursor: &AtomicBool,
    smart_cursor_privacy: &AtomicBool,
    cursor_guard: &mut SmartCursorGuard,
    prev_cursor_policy: &mut (bool, bool),
    target: &mut CaptureTarget,
    app_audio: &mut AppAudioSwitch<AudioCaptureHandle>,
    app_ring: &AudioRingBuffer,
    event_tx: &Sender<RecorderEvent>,
) -> bool {
    let hwnd = request.hwnd;
    let emit = |event| emit_event(event_tx, opts.notify_hwnd, opts.notify_msg, event);
    if hwnd == target.hwnd {
        emit(RecorderEvent::TargetSwitched { hwnd });
        return false;
    }

    let started = if hwnd.0 == 0 || !is_window_alive(hwnd) {
        Err("window is not open".to_string())
    } else {
        start_capture(d3d_device, hwnd, gate, show_cursor, smart_cursor_privacy)
    };

    match started {
        Err(reason) => {
            tracing::warn!(error = %reason, "recording window switch failed; keeping the current window");
            emit(RecorderEvent::SwitchFailed { hwnd, reason });
            false
        }
        Ok(capture) => {
            install_capture(target, cursor_guard, prev_cursor_policy, hwnd, capture);
            emit(RecorderEvent::TargetSwitched { hwnd });
            if opts.capture_app_audio {
                let pid = resolve_loopback_pid(request.target_pid, hwnd);
                if let Some(reason) = app_audio.retarget(pid, app_ring) {
                    emit_app_audio_warning(opts, event_tx, reason);
                }
            }
            true
        }
    }
}

/// A started capture with the cursor guard and policy it was started with.
type StartedCapture = (WgcSource, SmartCursorGuard, (bool, bool));

fn start_capture(
    d3d_device: &ID3D11Device,
    hwnd: WindowId,
    gate: &Arc<RecordGate>,
    show_cursor: &AtomicBool,
    smart_cursor_privacy: &AtomicBool,
) -> Result<StartedCapture, String> {
    let policy = (
        show_cursor.load(Ordering::Acquire),
        smart_cursor_privacy.load(Ordering::Acquire),
    );
    // A fresh guard: its first evaluation always reports this window's cursor state.
    let mut guard = SmartCursorGuard::new();
    let cursor = guard
        .force_evaluate(Instant::now(), policy.0, policy.1, &[hwnd])
        .unwrap_or(policy.0);
    WgcSource::start(d3d_device, hwnd, cursor, Arc::clone(gate))
        .map(|wgc| (wgc, guard, policy))
        .map_err(|err| err.to_string())
}

/// Makes `capture` (of `hwnd`) the recorded one; the previous capture is shut down at once
/// so its window's close is never reported.
fn install_capture(
    target: &mut CaptureTarget,
    cursor_guard: &mut SmartCursorGuard,
    prev_cursor_policy: &mut (bool, bool),
    hwnd: WindowId,
    (wgc, guard, policy): StartedCapture,
) {
    let mut old = std::mem::replace(&mut target.wgc, wgc);
    old.shutdown();
    target.hwnd = hwnd;
    *cursor_guard = guard;
    *prev_cursor_policy = policy;
}

/// Restarts the capture of the current window. Used on resume when a window switched to
/// has sent no frame yet: its frames during the pause were dropped (privacy) and a still
/// or hidden window sends no more, while a fresh capture delivers its current content.
fn restart_capture(
    d3d_device: &ID3D11Device,
    gate: &Arc<RecordGate>,
    show_cursor: &AtomicBool,
    smart_cursor_privacy: &AtomicBool,
    cursor_guard: &mut SmartCursorGuard,
    prev_cursor_policy: &mut (bool, bool),
    target: &mut CaptureTarget,
) {
    let hwnd = target.hwnd;
    match start_capture(d3d_device, hwnd, gate, show_cursor, smart_cursor_privacy) {
        Ok(capture) => install_capture(target, cursor_guard, prev_cursor_policy, hwnd, capture),
        Err(reason) => {
            tracing::warn!(error = %reason, "capture restart on resume failed; keeping the current capture");
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn pump_recording_loop<H, F>(
    opts: &RecorderOptions,
    gate: &Arc<RecordGate>,
    stop_flag: &AtomicBool,
    show_cursor: &AtomicBool,
    smart_cursor_privacy: &AtomicBool,
    cursor_guard: &mut SmartCursorGuard,
    prev_cursor_policy: &mut (bool, bool),
    target: &mut CaptureTarget,
    switch_rx: &Receiver<SwitchRequest>,
    d3d_device: &ID3D11Device,
    d3d_ctx: &ID3D11DeviceContext,
    encoder: &mut MfEncoder,
    app_ring: &AudioRingBuffer,
    mic_ring: &AudioRingBuffer,
    app_audio: &mut AppAudioSwitch<AudioCaptureHandle>,
    mic_wanted: &AtomicBool,
    mic: &mut MicSwitch<H, F>,
    event_tx: &Sender<RecorderEvent>,
    state: &mut RecordingLoopState,
) where
    H: Send + 'static,
    F: Fn(Arc<AtomicBool>) -> Result<H, String> + Send + Sync + 'static,
{
    loop {
        poll_cursor_policy(
            cursor_guard,
            prev_cursor_policy,
            show_cursor,
            smart_cursor_privacy,
            target.hwnd,
            &target.wgc,
        );

        if stop_flag.load(Ordering::Acquire) {
            break;
        }
        // Before the closed check: a window closed right after a switch was asked for no
        // longer ends the recording.
        if let Some(request) = take_latest_switch(switch_rx) {
            let switched = switch_capture_target(
                request,
                opts,
                d3d_device,
                gate,
                show_cursor,
                smart_cursor_privacy,
                cursor_guard,
                prev_cursor_policy,
                target,
                app_audio,
                app_ring,
                event_tx,
            );
            if switched {
                state.begin_new_source(d3d_device);
            }
        }
        if target.wgc.is_closed() || !is_window_alive(target.hwnd) {
            emit_event(
                event_tx,
                opts.notify_hwnd,
                opts.notify_msg,
                RecorderEvent::TargetClosed,
            );
            break;
        }

        // Applied while privacy-paused too, so turning the mic off always closes it.
        sync_mic(opts, mic_wanted, mic, mic_ring, event_tx);
        if let Some(reason) = app_audio.poll(app_ring) {
            emit_app_audio_warning(opts, event_tx, reason);
        }

        let accepting = gate.is_accepting();
        if accepting && !state.gate_was_accepting && state.awaiting_source_frame {
            restart_capture(
                d3d_device,
                gate,
                show_cursor,
                smart_cursor_privacy,
                cursor_guard,
                prev_cursor_policy,
                target,
            );
        }
        state.gate_was_accepting = accepting;

        let incoming = target.wgc.take_latest_frame();
        if !accepting {
            drop(incoming);
            drain_ring(app_ring);
            drain_ring(mic_ring);
            thread::sleep(WORKER_TICK);
            continue;
        }

        if let Some(frame) = incoming {
            if let Some(mapped_ts) = gate.map_timestamp_100ns(frame.qpc_100ns) {
                let write_ts = state.next_monotonic_ts(mapped_ts);
                if let Err(err) = write_video_frame(
                    d3d_device,
                    d3d_ctx,
                    encoder,
                    &mut state.last_safe_tex,
                    &frame,
                    write_ts,
                    state.frame_duration_100ns,
                ) {
                    state.encode_error = Some(err);
                    break;
                }
                state.last_safe_content_size = frame.content_size;
                state.last_written_video_ts_100ns = Some(write_ts);
                state.last_video_write_instant = Instant::now();
                state.awaiting_source_frame = false;
            } else {
                drop(frame);
                drain_ring(app_ring);
                drain_ring(mic_ring);
            }
        } else if state.last_video_write_instant.elapsed() >= VIDEO_HEARTBEAT_INTERVAL {
            // The audio track always exists, so video keeps pace with it on a still window.
            if let Err(err) = write_heartbeat_frame(d3d_device, d3d_ctx, gate, encoder, state) {
                state.encode_error = Some(err);
                break;
            }
        }

        if let Err(err) = pump_audio_chunks(
            gate,
            encoder,
            app_ring,
            mic_ring,
            app_audio.is_running(),
            mic.is_running(),
            state,
        ) {
            state.encode_error = Some(err);
            break;
        }

        thread::sleep(WORKER_TICK);
    }
}

fn write_heartbeat_frame(
    d3d_device: &ID3D11Device,
    d3d_ctx: &ID3D11DeviceContext,
    gate: &RecordGate,
    encoder: &mut MfEncoder,
    state: &mut RecordingLoopState,
) -> Result<(), RecordError> {
    let Some(ref safe_tex) = state.last_safe_tex else {
        return Ok(());
    };
    let Some(mapped_ts) = gate.map_timestamp_100ns(query_qpc_100ns()) else {
        return Ok(());
    };
    let write_ts = state.next_monotonic_ts(mapped_ts);
    let snapshot = copy_texture_snapshot(d3d_device, d3d_ctx, &mut state.heartbeat_tex, safe_tex)?;
    encoder.write_bgra_texture(
        d3d_ctx,
        snapshot,
        state.last_safe_content_size,
        write_ts,
        VIDEO_HEARTBEAT_DURATION_100NS,
    )?;
    state.last_written_video_ts_100ns = Some(write_ts);
    state.last_video_write_instant = Instant::now();
    Ok(())
}

fn should_emit_audio_chunk(
    audio_cursor_100ns: i64,
    video_ts_100ns: i64,
    app_len: Option<usize>,
    mic_len: Option<usize>,
) -> bool {
    if audio_cursor_100ns + AUDIO_CHUNK_DURATION_100NS > video_ts_100ns {
        return false;
    }
    if audio_cursor_100ns + AUDIO_CATCHUP_LAG_100NS <= video_ts_100ns {
        return true;
    }
    (app_len.is_some() || mic_len.is_some())
        && app_len.is_none_or(|len| len >= AUDIO_CHUNK_SAMPLES)
        && mic_len.is_none_or(|len| len >= AUDIO_CHUNK_SAMPLES)
}

fn pump_audio_chunks(
    gate: &RecordGate,
    encoder: &mut MfEncoder,
    app_ring: &AudioRingBuffer,
    mic_ring: &AudioRingBuffer,
    has_app_audio: bool,
    has_mic_audio: bool,
    state: &mut RecordingLoopState,
) -> Result<(), RecordError> {
    let Some(video_ts) = state.last_written_video_ts_100ns else {
        return Ok(());
    };
    while gate.is_accepting() {
        let app_len = has_app_audio.then(|| app_ring.len());
        let mic_len = has_mic_audio.then(|| mic_ring.len());
        if !should_emit_audio_chunk(state.audio_cursor_100ns, video_ts, app_len, mic_len) {
            break;
        }
        if has_app_audio {
            app_ring.pop_into(&mut state.app_pcm);
        } else {
            state.app_pcm.fill(0.0);
        }
        if has_mic_audio {
            mic_ring.pop_into(&mut state.mic_pcm);
        } else {
            state.mic_pcm.fill(0.0);
        }
        mix_stereo_i16(&state.app_pcm, &state.mic_pcm, &mut state.mixed_pcm);
        encoder.write_audio_pcm_i16(&state.mixed_pcm, state.audio_cursor_100ns)?;
        state.audio_cursor_100ns += AUDIO_CHUNK_DURATION_100NS;
    }
    Ok(())
}

fn finalize_recording(
    opts: &RecorderOptions,
    gate: &RecordGate,
    encoder: MfEncoder,
    encode_error: Option<RecordError>,
    event_tx: &Sender<RecorderEvent>,
) {
    if let Some(err) = encode_error {
        drop(encoder);
        cleanup_temp_file(&opts.output_paths.temp_path);
        emit_event(
            event_tx,
            opts.notify_hwnd,
            opts.notify_msg,
            RecorderEvent::Failed(err.to_string()),
        );
        return;
    }

    match encoder.finalize() {
        Ok(0) => {
            cleanup_temp_file(&opts.output_paths.temp_path);
            emit_event(
                event_tx,
                opts.notify_hwnd,
                opts.notify_msg,
                RecorderEvent::Failed("recording produced zero video frames".into()),
            );
        }
        Ok(frame_count) => {
            if let Err(err) =
                std::fs::rename(&opts.output_paths.temp_path, &opts.output_paths.final_path)
            {
                cleanup_temp_file(&opts.output_paths.temp_path);
                emit_event(
                    event_tx,
                    opts.notify_hwnd,
                    opts.notify_msg,
                    RecorderEvent::Failed(format!("failed to finalize recording file: {err}")),
                );
            } else {
                let duration_ms = gate.active_elapsed_ms(query_qpc_100ns());
                emit_event(
                    event_tx,
                    opts.notify_hwnd,
                    opts.notify_msg,
                    RecorderEvent::Finished {
                        final_path: opts.output_paths.final_path.clone(),
                        duration_ms,
                        frame_count,
                    },
                );
            }
        }
        Err(err) => {
            cleanup_temp_file(&opts.output_paths.temp_path);
            emit_event(
                event_tx,
                opts.notify_hwnd,
                opts.notify_msg,
                RecorderEvent::Failed(err.to_string()),
            );
        }
    }
}

fn resolve_loopback_pid(target_pid: Option<u32>, hwnd: WindowId) -> Option<u32> {
    target_pid
        .filter(|&pid| pid != 0)
        .or_else(|| get_window_pid(hwnd))
}

fn stop_audio_threads<A, H, F>(
    app_audio: &mut AppAudioSwitch<A>,
    mic: &mut MicSwitch<H, F>,
    app_ring: &AudioRingBuffer,
    mic_ring: &AudioRingBuffer,
) where
    A: Send + 'static,
    H: Send + 'static,
    F: Fn(Arc<AtomicBool>) -> Result<H, String> + Send + Sync + 'static,
{
    app_audio.stop(app_ring);
    mic.stop(mic_ring);
}

fn cleanup_temp_file(temp_path: &std::path::Path) {
    if temp_path.exists() {
        if let Err(err) = std::fs::remove_file(temp_path) {
            tracing::warn!(kind = ?err.kind(), "failed to remove temporary recording file");
        }
    }
}

fn poll_cursor_policy(
    guard: &mut SmartCursorGuard,
    prev_policy: &mut (bool, bool),
    show_cursor: &AtomicBool,
    smart_cursor_privacy: &AtomicBool,
    hwnd: WindowId,
    wgc: &WgcSource,
) {
    let cur_policy = (
        show_cursor.load(Ordering::Acquire),
        smart_cursor_privacy.load(Ordering::Acquire),
    );
    let active = [hwnd];
    let changed = if cur_policy != *prev_policy {
        *prev_policy = cur_policy;
        guard.force_evaluate(Instant::now(), cur_policy.0, cur_policy.1, &active)
    } else {
        guard.poll_if_due(Instant::now(), cur_policy.0, cur_policy.1, &active)
    };
    if let Some(visible) = changed {
        wgc.set_cursor_enabled(visible);
    }
}

fn write_video_frame(
    device: &ID3D11Device,
    ctx: &ID3D11DeviceContext,
    encoder: &mut MfEncoder,
    last_safe_tex: &mut Option<ID3D11Texture2D>,
    frame: &WgcFrame,
    timestamp_100ns: i64,
    duration_100ns: i64,
) -> Result<(), RecordError> {
    let _ = copy_texture_snapshot(device, ctx, last_safe_tex, &frame.texture)?;
    encoder.write_bgra_texture(
        ctx,
        &frame.texture,
        frame.content_size,
        timestamp_100ns,
        duration_100ns,
    )
}

fn copy_texture_snapshot<'a>(
    device: &ID3D11Device,
    ctx: &ID3D11DeviceContext,
    cached: &'a mut Option<ID3D11Texture2D>,
    src: &ID3D11Texture2D,
) -> Result<&'a ID3D11Texture2D, RecordError> {
    let mut src_desc = D3D11_TEXTURE2D_DESC::default();
    // SAFETY: `src` is a valid D3D11 2D texture.
    unsafe {
        src.GetDesc(&mut src_desc);
    }
    let recreate = match cached.as_ref() {
        Some(existing) => {
            let mut ex_desc = D3D11_TEXTURE2D_DESC::default();
            // SAFETY: `existing` is a valid D3D11 2D texture owned by this recorder.
            unsafe {
                existing.GetDesc(&mut ex_desc);
            }
            ex_desc.Width != src_desc.Width
                || ex_desc.Height != src_desc.Height
                || ex_desc.Format != src_desc.Format
        }
        None => true,
    };

    if recreate {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: src_desc.Width,
            Height: src_desc.Height,
            MipLevels: 1,
            ArraySize: 1,
            Format: src_desc.Format,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let mut tex = None;
        // SAFETY: `desc` is valid and `tex` is a stack out-pointer.
        unsafe { device.CreateTexture2D(&desc, None, Some(&mut tex)) }.map_err(|e| {
            RecordError::EncodeFailed(format!("CreateTexture2D snapshot failed: {e}"))
        })?;
        *cached = Some(tex.ok_or_else(|| {
            RecordError::EncodeFailed("CreateTexture2D snapshot returned None".into())
        })?);
    }

    let dst = cached.as_ref().expect("snapshot texture just initialized");
    // SAFETY: Both textures are on `device` with identical dimensions, format, and mip count.
    unsafe {
        ctx.CopyResource(dst, src);
    }
    Ok(dst)
}

fn create_recorder_d3d11_device() -> Result<(ID3D11Device, ID3D11DeviceContext), RecordError> {
    let levels = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0];
    let attempts = [
        (
            D3D_DRIVER_TYPE_HARDWARE,
            (D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT).0,
        ),
        (D3D_DRIVER_TYPE_HARDWARE, D3D11_CREATE_DEVICE_BGRA_SUPPORT.0),
        (D3D_DRIVER_TYPE_WARP, D3D11_CREATE_DEVICE_BGRA_SUPPORT.0),
    ];

    let mut last_err = None;
    for (driver, flags) in attempts {
        let mut dev = None;
        let mut ctx = None;
        // SAFETY: Stack out-pointers for `D3D11CreateDevice`.
        let res = unsafe {
            D3D11CreateDevice(
                None,
                driver,
                Default::default(),
                windows::Win32::Graphics::Direct3D11::D3D11_CREATE_DEVICE_FLAG(flags),
                Some(&levels),
                D3D11_SDK_VERSION,
                Some(&mut dev),
                None,
                Some(&mut ctx),
            )
        };
        match res {
            Ok(()) => {
                if let (Some(device), Some(context)) = (dev, ctx) {
                    if let Ok(mt) = device.cast::<ID3D11Multithread>() {
                        // SAFETY: `mt` is queried directly from `device`.
                        unsafe {
                            let _ = mt.SetMultithreadProtected(true);
                        }
                    }
                    return Ok((device, context));
                }
            }
            Err(err) => {
                last_err = Some(err);
            }
        }
    }

    Err(RecordError::DeviceInit(format!(
        "D3D11CreateDevice failed for hardware and WARP: {:?}",
        last_err
    )))
}

fn emit_event(
    tx: &Sender<RecorderEvent>,
    notify_hwnd: isize,
    notify_msg: u32,
    event: RecorderEvent,
) {
    let _ = tx.send(event);
    if notify_hwnd != 0 && notify_msg != 0 {
        let hwnd = HWND(notify_hwnd as *mut c_void);
        // SAFETY: `notify_hwnd` is an application-owned message window handle when non-zero.
        unsafe {
            let _ = PostMessageW(Some(hwnd), notify_msg, WPARAM(0), LPARAM(0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_qpc_100ns_is_non_decreasing() {
        let mut prev = query_qpc_100ns();
        assert!(prev >= 0);
        for _ in 0..1_000 {
            let next = query_qpc_100ns();
            assert!(
                next >= prev,
                "QPC timestamp regressed: prev={prev}, next={next}"
            );
            prev = next;
        }
    }

    #[test]
    fn audio_pacing_avoids_premature_zero_fill_and_catches_up_past_60ms() {
        // Video at 33.3 ms, audio cursor at 0, ring only has 10 ms (960 samples): wait for WASAPI.
        assert!(!should_emit_audio_chunk(0, 333_333, Some(960), None));
        // Once a full 20 ms chunk (1920 samples) arrives, emit immediately.
        assert!(should_emit_audio_chunk(0, 333_333, Some(1_920), None));
        // Never run ahead of the latest written video timestamp even if audio is buffered.
        assert!(!should_emit_audio_chunk(
            200_000,
            333_333,
            Some(4_000),
            None
        ));
        // If audio is silent/stalled (< 1920 samples) and lag reaches 60 ms, zero-fill catch-up fires.
        assert!(should_emit_audio_chunk(
            0,
            AUDIO_CATCHUP_LAG_100NS,
            Some(0),
            None
        ));
        // Dual active streams wait until both rings have >= 1920 samples unless lag >= 60 ms.
        assert!(!should_emit_audio_chunk(0, 333_333, Some(1_920), Some(960)));
        assert!(should_emit_audio_chunk(
            0,
            333_333,
            Some(1_920),
            Some(1_920)
        ));
    }

    fn test_opts() -> RecorderOptions {
        RecorderOptions {
            hwnd: WindowId(0),
            target_pid: Some(4242),
            output_paths: RecordingPaths {
                temp_path: PathBuf::from("clip.recording.mp4"),
                final_path: PathBuf::from("clip.mp4"),
            },
            fps: 60,
            capture_app_audio: true,
            capture_mic: true,
            show_cursor: true,
            smart_cursor_privacy: false,
            notify_hwnd: 0,
            notify_msg: 0,
        }
    }

    #[test]
    fn mic_switch_starts_stops_and_does_not_retry_a_failed_start() {
        assert_eq!(next_mic_action(true, false, false), MicAction::Start);
        assert_eq!(next_mic_action(true, false, true), MicAction::Keep); // failed: wait for off→on
        assert_eq!(next_mic_action(true, true, false), MicAction::Keep);
        assert_eq!(next_mic_action(false, true, false), MicAction::Stop);
        assert_eq!(next_mic_action(false, true, true), MicAction::Stop);
        assert_eq!(next_mic_action(false, false, true), MicAction::Keep);
    }

    #[test]
    fn every_recording_gets_an_audio_track_so_the_mic_can_join_later() {
        let cfg = video_encoder_config(1920, 1080, 60, 12_000_000);
        assert!(cfg.has_audio);
        assert_eq!(
            (cfg.width, cfg.height, cfg.fps, cfg.bitrate),
            (1920, 1080, 60, 12_000_000)
        );
    }

    /// Stand-in for a mic capture thread: counts live streams and checks it was told to stop.
    struct FakeCaptureStream {
        live: Arc<std::sync::atomic::AtomicUsize>,
        stop: Arc<AtomicBool>,
    }

    impl Drop for FakeCaptureStream {
        fn drop(&mut self) {
            assert!(
                std::thread::panicking() || self.stop.load(Ordering::Acquire),
                "a mic stream must be told to stop before it is joined"
            );
            self.live.fetch_sub(1, Ordering::AcqRel);
        }
    }

    /// Counts fake mic streams; each start waits for one `release` message when `gated`.
    struct FakeMicDevice {
        live: Arc<std::sync::atomic::AtomicUsize>,
        starts: Arc<std::sync::atomic::AtomicUsize>,
        release_tx: Sender<()>,
        release_rx: Receiver<()>,
    }

    impl FakeMicDevice {
        fn new() -> Self {
            let (release_tx, release_rx) = unbounded();
            Self {
                live: Arc::default(),
                starts: Arc::default(),
                release_tx,
                release_rx,
            }
        }

        fn opener(
            &self,
            gated: bool,
        ) -> impl Fn(Arc<AtomicBool>) -> Result<FakeCaptureStream, String> + Send + Sync + 'static
        {
            let live = Arc::clone(&self.live);
            let starts = Arc::clone(&self.starts);
            let release_rx = self.release_rx.clone();
            move |stop| {
                starts.fetch_add(1, Ordering::AcqRel);
                if gated && release_rx.recv().is_err() {
                    return Err("mic init abandoned".to_string());
                }
                assert_eq!(
                    live.fetch_add(1, Ordering::AcqRel),
                    0,
                    "never two mic capture streams"
                );
                Ok(FakeCaptureStream {
                    live: Arc::clone(&live),
                    stop,
                })
            }
        }

        fn live(&self) -> usize {
            self.live.load(Ordering::Acquire)
        }

        fn starts(&self) -> usize {
            self.starts.load(Ordering::Acquire)
        }
    }

    /// Runs worker ticks until `done` holds (fails after 5 s); returns the start failures seen.
    fn tick_until<H, F>(
        mic: &mut MicSwitch<H, F>,
        wanted: bool,
        ring: &AudioRingBuffer,
        done: impl Fn(&MicSwitch<H, F>) -> bool,
    ) -> Vec<String>
    where
        H: Send + 'static,
        F: Fn(Arc<AtomicBool>) -> Result<H, String> + Send + Sync + 'static,
    {
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut failures = Vec::new();
        loop {
            failures.extend(mic.sync(wanted, ring));
            if done(mic) {
                return failures;
            }
            assert!(Instant::now() < deadline, "mic switch did not settle");
            thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn fast_mic_toggles_never_run_two_streams_and_drop_a_stopped_streams_samples() {
        let device = FakeMicDevice::new();
        let ring = AudioRingBuffer::new(AUDIO_RING_CAPACITY_SAMPLES);
        let mut mic = MicSwitch::new(device.opener(false));

        // on, on (no restart), off, on, off, on — each settled before the next.
        for wanted in [true, true, false, true, false, true] {
            let failures = tick_until(&mut mic, wanted, &ring, |m| {
                m.is_running() == wanted && !m.is_starting()
            });
            assert!(failures.is_empty());
            assert_eq!(device.live(), usize::from(wanted));
            if !wanted {
                assert_eq!(ring.len(), 0, "a stopped stream's samples are dropped");
            }
            // The live stream leaves samples behind in the ring.
            ring.push(&[0.5f32; 960]);
        }
        assert_eq!(device.starts(), 3);

        // Stopping at the end of the recording joins a running stream too.
        mic.stop(&ring);
        assert!(!mic.is_running());
        assert_eq!(device.live(), 0);
        assert_eq!(ring.len(), 0);
    }

    #[test]
    fn slow_mic_start_does_not_block_the_recording_loop() {
        let device = FakeMicDevice::new();
        let ring = AudioRingBuffer::new(AUDIO_RING_CAPACITY_SAMPLES);
        let mut mic = MicSwitch::new(device.opener(true));

        // The device is still initialising: every tick returns at once, one start only.
        for _ in 0..5 {
            assert_eq!(mic.sync(true, &ring), None);
            assert!(!mic.is_running());
            assert!(mic.is_starting());
        }
        tick_until(&mut mic, true, &ring, |_| device.starts() == 1);

        // Init finishes: the stream becomes running on a later tick.
        device.release_tx.send(()).unwrap();
        tick_until(&mut mic, true, &ring, MicSwitch::is_running);
        assert_eq!(device.starts(), 1);
        assert_eq!(device.live(), 1);
        mic.stop(&ring);
        assert_eq!(device.live(), 0);
    }

    #[test]
    fn turning_the_mic_off_while_it_opens_never_yields_two_streams() {
        let device = FakeMicDevice::new();
        let ring = AudioRingBuffer::new(AUDIO_RING_CAPACITY_SAMPLES);
        let mut mic = MicSwitch::new(device.opener(true));

        tick_until(&mut mic, true, &ring, |_| device.starts() == 1);
        // Off, then on again, while the first open is still pending: no second open.
        assert_eq!(mic.sync(false, &ring), None);
        assert!(!mic.is_running());
        for _ in 0..5 {
            assert_eq!(mic.sync(true, &ring), None);
        }
        assert_eq!(device.starts(), 1);
        assert!(!mic.is_running());

        // The abandoned open completes and leaves samples behind: reaped, samples dropped.
        device.release_tx.send(()).unwrap();
        ring.push(&[0.5f32; 960]);
        tick_until(&mut mic, false, &ring, |m| !m.is_starting());
        assert!(!mic.is_running());
        assert_eq!(device.live(), 0);
        assert_eq!(ring.len(), 0);

        // On again: a fresh stream, still never two.
        tick_until(&mut mic, true, &ring, |_| device.starts() == 2);
        device.release_tx.send(()).unwrap();
        tick_until(&mut mic, true, &ring, MicSwitch::is_running);
        assert_eq!(device.live(), 1);
        mic.stop(&ring);
        assert_eq!(device.live(), 0);
    }

    #[test]
    fn mic_open_that_never_returns_does_not_stop_the_recording_from_finishing() {
        let device = FakeMicDevice::new();
        let ring = AudioRingBuffer::new(AUDIO_RING_CAPACITY_SAMPLES);
        let mut mic = MicSwitch::new(device.opener(true));
        tick_until(&mut mic, true, &ring, |_| device.starts() == 1);

        // The recording stops while the open hangs: stop and drop return at once.
        let began = Instant::now();
        mic.stop(&ring);
        assert!(!mic.is_running());
        drop(mic);
        assert!(began.elapsed() < Duration::from_secs(1));

        // Let the leaked opener thread finish (it was told to stop).
        drop(device);
    }

    #[test]
    fn mic_that_fails_to_open_warns_once_and_retries_only_after_off_then_on() {
        let opts = test_opts();
        let ring = AudioRingBuffer::new(AUDIO_RING_CAPACITY_SAMPLES);
        let attempts = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut mic = MicSwitch::new({
            let attempts = Arc::clone(&attempts);
            move |_stop: Arc<AtomicBool>| {
                attempts.fetch_add(1, Ordering::AcqRel);
                Err::<FakeCaptureStream, _>("no mic device".to_string())
            }
        });
        let wanted = AtomicBool::new(true);
        let (tx, rx) = unbounded();
        let tick_until_idle = |mic: &mut MicSwitch<_, _>| {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                sync_mic(&opts, &wanted, mic, &ring, &tx);
                if !mic.is_starting() {
                    break;
                }
                assert!(Instant::now() < deadline, "mic switch did not settle");
                thread::sleep(Duration::from_millis(1));
            }
        };

        // Many 10 ms ticks with the mic wanted but missing: one attempt, one warning.
        tick_until_idle(&mut mic);
        for _ in 0..5 {
            sync_mic(&opts, &wanted, &mut mic, &ring, &tx);
            thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(attempts.load(Ordering::Acquire), 1);
        assert!(!mic.is_running());

        // The user turns the mic off and on again: one more attempt and warning.
        wanted.store(false, Ordering::Release);
        sync_mic(&opts, &wanted, &mut mic, &ring, &tx);
        wanted.store(true, Ordering::Release);
        tick_until_idle(&mut mic);
        sync_mic(&opts, &wanted, &mut mic, &ring, &tx);
        assert_eq!(attempts.load(Ordering::Acquire), 2);

        let warning = RecorderEvent::AudioWarning {
            kind: AudioWarningKind::MicUnavailable,
            reason: "no mic device".to_string(),
        };
        let events: Vec<_> = rx.try_iter().collect();
        assert_eq!(events, vec![warning.clone(), warning]);
    }

    #[test]
    fn only_the_latest_switch_request_is_applied() {
        let (tx, rx) = unbounded();
        assert_eq!(take_latest_switch(&rx), None);

        let req = |hwnd: u64, target_pid: Option<u32>| SwitchRequest {
            hwnd: WindowId(hwnd),
            target_pid,
        };
        // A fast double (triple) switch between two loop ticks collapses to the last one.
        tx.send(req(0x10, Some(1))).unwrap();
        tx.send(req(0x20, None)).unwrap();
        tx.send(req(0x30, Some(3))).unwrap();
        assert_eq!(take_latest_switch(&rx), Some(req(0x30, Some(3))));
        assert_eq!(take_latest_switch(&rx), None, "older requests are dropped");

        tx.send(req(0x40, None)).unwrap();
        assert_eq!(take_latest_switch(&rx), Some(req(0x40, None)));

        // After the recorder handle is gone nothing is pending and nothing panics.
        drop(tx);
        assert_eq!(take_latest_switch(&rx), None);
    }

    /// Stand-in for a loopback capture thread on one process.
    struct FakeAppStream {
        live: Arc<std::sync::atomic::AtomicUsize>,
        stop: Arc<AtomicBool>,
    }

    impl Drop for FakeAppStream {
        fn drop(&mut self) {
            assert!(
                std::thread::panicking() || self.stop.load(Ordering::Acquire),
                "an app stream must be told to stop before it is joined"
            );
            self.live.fetch_sub(1, Ordering::AcqRel);
        }
    }

    #[test]
    fn app_audio_follows_the_new_process_without_blocking_the_loop() {
        let live = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let starts = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (release_tx, release_rx) = unbounded::<()>();
        let open = {
            let live = Arc::clone(&live);
            let starts = Arc::clone(&starts);
            move |pid: u32, stop: Arc<AtomicBool>| {
                starts.fetch_add(1, Ordering::AcqRel);
                if pid == 0xBAD {
                    return Err("loopback unsupported".to_string());
                }
                if release_rx.recv().is_err() {
                    return Err("abandoned".to_string());
                }
                live.fetch_add(1, Ordering::AcqRel);
                Ok(FakeAppStream {
                    live: Arc::clone(&live),
                    stop,
                })
            }
        };
        let ring = AudioRingBuffer::new(AUDIO_RING_CAPACITY_SAMPLES);
        let first_stop = Arc::new(AtomicBool::new(false));
        live.fetch_add(1, Ordering::AcqRel);
        let first = FakeAppStream {
            live: Arc::clone(&live),
            stop: Arc::clone(&first_stop),
        };
        let mut app = AppAudioSwitch::new(open, Some((1, first, first_stop)));
        assert!(app.is_running());

        // Same process (two windows of one app): the stream is kept, nothing reopens.
        assert_eq!(app.retarget(Some(1), &ring), None);
        assert!(app.is_running());
        assert_eq!(starts.load(Ordering::Acquire), 0);

        // Another process: the old stream stops at once, the new one opens off the loop.
        ring.push(&[0.5f32; 960]);
        let began = Instant::now();
        assert_eq!(app.retarget(Some(2), &ring), None);
        assert!(began.elapsed() < Duration::from_millis(500));
        assert!(!app.is_running(), "silent while the new stream opens");
        assert_eq!(live.load(Ordering::Acquire), 0, "old stream stopped");
        assert_eq!(ring.len(), 0, "the old process's samples are dropped");
        for _ in 0..5 {
            assert_eq!(app.poll(&ring), None);
            assert!(!app.is_running());
        }
        release_tx.send(()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !app.is_running() {
            assert_eq!(app.poll(&ring), None);
            assert!(Instant::now() < deadline, "new app stream never ran");
            thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(live.load(Ordering::Acquire), 1);

        // A process whose loopback cannot open: warned once, recording goes on silent.
        assert_eq!(app.retarget(Some(0xBAD), &ring), None);
        let deadline = Instant::now() + Duration::from_secs(5);
        let failure = loop {
            if let Some(reason) = app.poll(&ring) {
                break reason;
            }
            assert!(Instant::now() < deadline, "failed open never reported");
            thread::sleep(Duration::from_millis(1));
        };
        assert_eq!(failure, "loopback unsupported");
        assert_eq!(app.poll(&ring), None, "reported once");
        assert!(!app.is_running());
        assert_eq!(live.load(Ordering::Acquire), 0);

        // No process id at all: the old stream is not left running for the new window.
        assert!(app.retarget(None, &ring).is_some());
        assert!(!app.is_running());

        drop(app);
        drop(release_tx);
    }

    #[test]
    fn start_audio_streams_emits_typed_audio_warnings_for_app_failures() {
        let base_opts = test_opts();

        let (tx, rx) = unbounded();
        let app =
            start_audio_streams_with(&base_opts, &tx, |_| Err("loopback unsupported".to_string()));
        assert!(app.is_none());
        let events: Vec<_> = rx.try_iter().collect();
        assert_eq!(
            events,
            vec![RecorderEvent::AudioWarning {
                kind: AudioWarningKind::AppAudioUnavailable,
                reason: "loopback unsupported".to_string(),
            }]
        );

        let no_pid_opts = RecorderOptions {
            target_pid: None,
            capture_mic: false,
            ..base_opts
        };
        let (tx2, rx2) = unbounded();
        let app2 = start_audio_streams_with(&no_pid_opts, &tx2, |_| {
            unreachable!("start_app should not be called without a PID")
        });
        assert!(app2.is_none());
        let events2: Vec<_> = rx2.try_iter().collect();
        assert_eq!(events2.len(), 1);
        assert!(matches!(
            &events2[0],
            RecorderEvent::AudioWarning {
                kind: AudioWarningKind::AppAudioUnavailable,
                ..
            }
        ));
    }
}

#[cfg(all(test, feature = "win-integration"))]
mod win_tests {
    use super::*;
    use std::time::SystemTime;
    use std::time::UNIX_EPOCH;
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, FillRect, InvalidateRect,
        UpdateWindow, PAINTSTRUCT,
    };
    use windows::Win32::Media::MediaFoundation::{
        MFAudioFormat_AAC, MFCreateAttributes, MFCreateMediaType, MFCreateSourceReaderFromURL,
        MFMediaType_Video, MFShutdown, MFStartup, MFVideoFormat_H264, MFVideoFormat_RGB32,
        MFSTARTUP_NOSOCKET, MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE,
        MF_SOURCE_READERF_ENDOFSTREAM, MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING,
        MF_SOURCE_READER_FIRST_AUDIO_STREAM, MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_VERSION,
    };
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetWindowLongPtrW,
        PeekMessageW, RegisterClassExW, SetWindowLongPtrW, SetWindowPos, ShowWindow,
        TranslateMessage, UnregisterClassW, GWLP_USERDATA, MSG, PM_REMOVE, SWP_NOACTIVATE,
        SWP_NOMOVE, SWP_NOZORDER, SW_MINIMIZE, SW_RESTORE, SW_SHOWNOACTIVATE, WM_APP, WM_PAINT,
        WNDCLASSEXW, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
    };

    struct TempDirGuard(PathBuf);

    impl TempDirGuard {
        fn new(name: &str) -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("system time")
                .as_nanos();
            let dir = std::env::temp_dir().join(format!(
                "sharestage-recorder-{name}-{}-{nanos}",
                std::process::id()
            ));
            std::fs::create_dir_all(&dir).expect("create temp dir");
            Self(dir)
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    struct ComStaGuard(bool);
    impl ComStaGuard {
        fn init() -> Self {
            let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            Self(hr.is_ok())
        }
    }
    impl Drop for ComStaGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }

    struct MfGuard;
    impl MfGuard {
        fn init() -> Self {
            unsafe {
                MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).expect("MFStartup");
            }
            Self
        }
    }
    impl Drop for MfGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = MFShutdown();
            }
        }
    }

    /// Upper bound for a recording to start (the active clock starts once the MF encoder is
    /// created, which takes seconds when several recording tests run in parallel).
    const RECORDING_START_TIMEOUT: Duration = Duration::from_secs(10);
    const DEFAULT_PAINT_COLOR: u32 = 0x0022_88CC;
    const PAINT_RED: u32 = 0x0000_00FF;
    const PAINT_GREEN: u32 = 0x0000_FF00;

    /// Dispatches this thread's window messages for `duration` without asking any window to
    /// repaint (a still window sends no new capture frames).
    fn pump_messages_for(duration: Duration) {
        pump_messages_until(duration, || false);
    }

    fn pump_messages_until(timeout: Duration, mut stop_when: impl FnMut() -> bool) {
        let deadline = Instant::now() + timeout;
        let mut msg = MSG::default();
        while Instant::now() < deadline {
            unsafe {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            if stop_when() {
                return;
            }
            std::thread::sleep(Duration::from_millis(16));
        }
    }

    struct SyntheticPaintWindow {
        hwnd: Option<HWND>,
        class_name: Vec<u16>,
        hinstance: HINSTANCE,
    }

    impl SyntheticPaintWindow {
        fn new(tag: &str, width: i32, height: i32) -> Self {
            Self::new_colored(tag, width, height, DEFAULT_PAINT_COLOR)
        }

        /// A window painted in solid `color` (a non-zero `COLORREF` value, 0x00BBGGRR).
        fn new_colored(tag: &str, width: i32, height: i32, color: u32) -> Self {
            unsafe extern "system" fn wnd_proc(
                hwnd: HWND,
                msg: u32,
                wparam: WPARAM,
                lparam: LPARAM,
            ) -> LRESULT {
                if msg == WM_PAINT {
                    let mut ps = PAINTSTRUCT::default();
                    let hdc = BeginPaint(hwnd, &mut ps);
                    let color = match GetWindowLongPtrW(hwnd, GWLP_USERDATA) {
                        0 => DEFAULT_PAINT_COLOR,
                        c => c as u32,
                    };
                    let brush = CreateSolidBrush(COLORREF(color));
                    let _ = FillRect(hdc, &ps.rcPaint, brush);
                    let _ = DeleteObject(brush.into());
                    let _ = EndPaint(hwnd, &ps);
                    return LRESULT(0);
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }

            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("time")
                .as_nanos();
            let class_name: Vec<u16> = format!(
                "ShareStageRecordTest_{tag}_{}_{nanos}\0",
                std::process::id()
            )
            .encode_utf16()
            .collect();
            let title: Vec<u16> = format!("ShareStage Record Test {tag}\0")
                .encode_utf16()
                .collect();
            let hinstance: HINSTANCE =
                unsafe { GetModuleHandleW(None).expect("GetModuleHandleW") }.into();
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(wnd_proc),
                hInstance: hinstance,
                lpszClassName: PCWSTR(class_name.as_ptr()),
                ..Default::default()
            };
            let atom = unsafe { RegisterClassExW(&wc) };
            assert_ne!(atom, 0, "RegisterClassExW should succeed");

            let hwnd = unsafe {
                CreateWindowExW(
                    Default::default(),
                    PCWSTR(class_name.as_ptr()),
                    PCWSTR(title.as_ptr()),
                    WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                    100,
                    100,
                    width,
                    height,
                    None,
                    None,
                    Some(hinstance),
                    None::<*const c_void>,
                )
                .expect("CreateWindowExW should succeed")
            };
            unsafe {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, color as isize);
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                let _ = UpdateWindow(hwnd);
            }
            Self {
                hwnd: Some(hwnd),
                class_name,
                hinstance,
            }
        }

        fn hwnd(&self) -> HWND {
            self.hwnd.expect("window still alive")
        }

        fn window_id(&self) -> WindowId {
            WindowId(self.hwnd().0 as usize as u64)
        }

        fn destroy_now(&mut self) {
            if let Some(h) = self.hwnd.take() {
                unsafe {
                    let _ = DestroyWindow(h);
                }
            }
        }

        fn pump_and_paint_for(&self, duration: Duration) {
            self.pump_and_paint_until(duration, || false);
        }

        fn pump_and_paint_until<F>(&self, timeout: Duration, mut stop_when: F)
        where
            F: FnMut() -> bool,
        {
            let deadline = Instant::now() + timeout;
            let mut msg = MSG::default();
            while Instant::now() < deadline {
                if let Some(h) = self.hwnd {
                    unsafe {
                        let _ = InvalidateRect(Some(h), None, false);
                        let _ = UpdateWindow(h);
                    }
                }
                unsafe {
                    while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
                if stop_when() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(16));
            }
        }
    }

    impl Drop for SyntheticPaintWindow {
        fn drop(&mut self) {
            if let Some(h) = self.hwnd.take() {
                unsafe {
                    let _ = DestroyWindow(h);
                }
            }
            unsafe {
                let _ = UnregisterClassW(PCWSTR(self.class_name.as_ptr()), Some(self.hinstance));
            }
        }
    }

    #[test]
    fn active_recorder_records_window_through_privacy_pause_and_saves_playable_mp4() {
        let _com = ComStaGuard::init();
        let _mf = MfGuard::init();
        let dir = TempDirGuard::new("pause-resume");
        let win = SyntheticPaintWindow::new("PauseResume", 360, 240);

        let paths = RecordingPaths {
            temp_path: dir.0.join("clip.recording.mp4"),
            final_path: dir.0.join("clip.mp4"),
        };
        let gate = Arc::new(RecordGate::new_accepting());

        let rec = ActiveRecorder::start(
            RecorderOptions {
                hwnd: win.window_id(),
                target_pid: Some(std::process::id()),
                output_paths: paths.clone(),
                fps: 60,
                capture_app_audio: true,
                capture_mic: false,
                show_cursor: true,
                smart_cursor_privacy: true,
                notify_hwnd: win.hwnd().0 as isize,
                notify_msg: WM_APP + 50,
            },
            Arc::clone(&gate),
        )
        .expect("ActiveRecorder::start should succeed");

        // Ensure initial frames are encoded before privacy pause.
        win.pump_and_paint_until(RECORDING_START_TIMEOUT, || rec.active_elapsed_ms() >= 400);
        assert!(
            rec.active_elapsed_ms() >= 200,
            "expected active recording elapsed >= 200ms before pause, got {}ms",
            rec.active_elapsed_ms()
        );

        // Privacy pause for 200 ms while window keeps repainting.
        gate.set_accepting(false, query_qpc_100ns());
        let elapsed_at_pause = rec.active_elapsed_ms();
        win.pump_and_paint_for(Duration::from_millis(220));
        let elapsed_during_pause = rec.active_elapsed_ms();
        assert!(
            elapsed_during_pause <= elapsed_at_pause + 20,
            "active_elapsed_ms should freeze during pause: before={elapsed_at_pause}, during={elapsed_during_pause}"
        );

        // Resume and record ~500 ms more so audio/video frames flush cleanly after resume.
        gate.set_accepting(true, query_qpc_100ns());
        win.pump_and_paint_for(Duration::from_millis(500));

        rec.request_stop();
        let mut events = Vec::new();
        let finish_deadline = Instant::now() + Duration::from_secs(3);
        let mut finished_event = None;
        while Instant::now() < finish_deadline {
            while let Some(ev) = rec.try_recv_event() {
                if let RecorderEvent::Finished {
                    ref final_path,
                    duration_ms,
                    frame_count,
                } = ev
                {
                    finished_event = Some((final_path.clone(), duration_ms, frame_count));
                }
                events.push(ev);
            }
            if finished_event.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        rec.stop_and_join(Duration::from_secs(3));
        assert!(
            events.iter().any(|e| matches!(e, RecorderEvent::Started)),
            "expected RecorderEvent::Started, got {events:?}"
        );
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, RecorderEvent::AudioWarning { .. })),
            "unexpected RecorderEvent::AudioWarning during process loopback recording: {events:?}"
        );
        assert!(
            !events.iter().any(|e| matches!(e, RecorderEvent::Failed(_))),
            "unexpected RecorderEvent::Failed: {events:?}"
        );
        let (finished_path, finished_duration_ms, finished_frames) =
            finished_event.expect("expected RecorderEvent::Finished after request_stop");
        assert_eq!(finished_path, paths.final_path);
        assert!(finished_frames > 0, "expected frame_count > 0");
        assert!(finished_duration_ms > 0, "expected duration_ms > 0");
        assert!(
            !paths.temp_path.exists(),
            "temp_path must not remain after finish"
        );
        assert!(
            paths.final_path.exists(),
            "final_path must exist after finish"
        );
        let meta = std::fs::metadata(&paths.final_path).expect("final_path metadata");
        assert!(meta.len() > 0, "final MP4 must be non-empty");

        let url = HSTRING::from(paths.final_path.as_os_str());
        let reader = unsafe { MFCreateSourceReaderFromURL(&url, None) }
            .expect("MFCreateSourceReaderFromURL should open recorded MP4");
        let video_type =
            unsafe { reader.GetNativeMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, 0) }
                .expect("video native media type");
        let subtype = unsafe { video_type.GetGUID(&MF_MT_SUBTYPE) }.expect("video subtype");
        assert_eq!(subtype, MFVideoFormat_H264);
        let packed_size =
            unsafe { video_type.GetUINT64(&MF_MT_FRAME_SIZE) }.expect("video frame size");
        assert!((packed_size >> 32) >= 64 && (packed_size & 0xFFFF_FFFF) >= 64);

        let audio_type =
            unsafe { reader.GetNativeMediaType(MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32, 0) }
                .expect("audio native media type");
        let audio_subtype = unsafe { audio_type.GetGUID(&MF_MT_SUBTYPE) }.expect("audio subtype");
        assert_eq!(audio_subtype, MFAudioFormat_AAC);

        let mut flags = 0u32;
        let mut sample = None;
        unsafe {
            reader.ReadSample(
                MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32,
                0,
                None,
                Some(&mut flags),
                None,
                Some(&mut sample),
            )
        }
        .expect("ReadSample video should succeed");
        assert!(
            sample.is_some(),
            "recorded MP4 must contain readable video sample"
        );

        let mut audio_flags = 0u32;
        let mut audio_sample = None;
        unsafe {
            reader.ReadSample(
                MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32,
                0,
                None,
                Some(&mut audio_flags),
                None,
                Some(&mut audio_sample),
            )
        }
        .expect("ReadSample audio should succeed");
        assert!(
            audio_sample.is_some(),
            "recorded MP4 must contain readable AAC audio sample"
        );
    }

    #[test]
    fn active_recorder_cleans_up_temp_file_when_stopped_with_zero_frames_or_invalid_hwnd() {
        let _com = ComStaGuard::init();
        let dir = TempDirGuard::new("zero-invalid");

        // (a) Null HWND returns Err cleanly and writes nothing on disk.
        let null_paths = RecordingPaths {
            temp_path: dir.0.join("null.recording.mp4"),
            final_path: dir.0.join("null.mp4"),
        };
        let gate_null = Arc::new(RecordGate::new_accepting());
        let err_null = ActiveRecorder::start(
            RecorderOptions {
                hwnd: WindowId(0),
                target_pid: None,
                output_paths: null_paths.clone(),
                fps: 60,
                capture_app_audio: false,
                capture_mic: false,
                show_cursor: true,
                smart_cursor_privacy: false,
                notify_hwnd: 0,
                notify_msg: 0,
            },
            gate_null,
        );
        assert!(
            matches!(err_null, Err(RecordError::CaptureInit(_))),
            "expected CaptureInit for null HWND, got {err_null:?}"
        );
        assert!(!null_paths.temp_path.exists());
        assert!(!null_paths.final_path.exists());

        // (a2) Invalid non-zero HWND returns Err cleanly and leaves no temp/final file.
        let bad_paths = RecordingPaths {
            temp_path: dir.0.join("bad.recording.mp4"),
            final_path: dir.0.join("bad.mp4"),
        };
        let err_bad = ActiveRecorder::start(
            RecorderOptions {
                hwnd: WindowId(0xDEAD_BEEF),
                target_pid: None,
                output_paths: bad_paths.clone(),
                fps: 60,
                capture_app_audio: false,
                capture_mic: false,
                show_cursor: true,
                smart_cursor_privacy: false,
                notify_hwnd: 0,
                notify_msg: 0,
            },
            Arc::new(RecordGate::new_accepting()),
        );
        assert!(
            matches!(err_bad, Err(RecordError::CaptureInit(_))),
            "expected CaptureInit for invalid HWND, got {err_bad:?}"
        );
        assert!(!bad_paths.temp_path.exists());
        assert!(!bad_paths.final_path.exists());

        // (b) Valid window stopped before any frame is encoded leaves neither temp nor 0-byte MP4.
        let win = SyntheticPaintWindow::new("ZeroFrames", 320, 200);
        let zero_paths = RecordingPaths {
            temp_path: dir.0.join("zero.recording.mp4"),
            final_path: dir.0.join("zero.mp4"),
        };
        let gate_zero = Arc::new(RecordGate::new_accepting());
        gate_zero.set_accepting(false, query_qpc_100ns());
        let rec = ActiveRecorder::start(
            RecorderOptions {
                hwnd: win.window_id(),
                target_pid: None,
                output_paths: zero_paths.clone(),
                fps: 60,
                capture_app_audio: false,
                capture_mic: false,
                show_cursor: true,
                smart_cursor_privacy: false,
                notify_hwnd: 0,
                notify_msg: 0,
            },
            gate_zero,
        )
        .expect("ActiveRecorder::start on valid window should succeed");

        rec.request_stop();
        let mut events = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            while let Some(ev) = rec.try_recv_event() {
                let done = matches!(
                    ev,
                    RecorderEvent::Failed(_) | RecorderEvent::Finished { .. }
                );
                events.push(ev);
                if done {
                    break;
                }
            }
            if events
                .iter()
                .any(|e| matches!(e, RecorderEvent::Failed(_) | RecorderEvent::Finished { .. }))
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        rec.stop_and_join(Duration::from_secs(3));
        assert!(
            !zero_paths.temp_path.exists(),
            "temp_path must be cleaned up on zero frames"
        );
        assert!(
            !zero_paths.final_path.exists(),
            "final_path must never be created on zero frames"
        );
        assert!(
            events.iter().any(|e| matches!(e, RecorderEvent::Started)),
            "expected Started event before zero-frame stop: {events:?}"
        );
        assert!(
            events.iter().any(|e| matches!(e, RecorderEvent::Failed(_))),
            "expected Failed event on zero-frame stop: {events:?}"
        );
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, RecorderEvent::Finished { .. })),
            "zero-frame stop must never emit Finished: {events:?}"
        );
    }

    #[test]
    fn active_recorder_handles_resize_minimize_heartbeat_cursor_policy_and_target_closed() {
        let _com = ComStaGuard::init();
        let _mf = MfGuard::init();
        let dir = TempDirGuard::new("resize-min-close");
        let mut win = SyntheticPaintWindow::new("ResizeMin", 320, 240);

        let paths = RecordingPaths {
            temp_path: dir.0.join("resize.recording.mp4"),
            final_path: dir.0.join("resize.mp4"),
        };
        let gate = Arc::new(RecordGate::new_accepting());
        let rec = ActiveRecorder::start(
            RecorderOptions {
                hwnd: win.window_id(),
                target_pid: None,
                output_paths: paths.clone(),
                fps: 30,
                capture_app_audio: false,
                capture_mic: false,
                show_cursor: true,
                smart_cursor_privacy: true,
                notify_hwnd: 0,
                notify_msg: 0,
            },
            Arc::clone(&gate),
        )
        .expect("ActiveRecorder::start should succeed");

        win.pump_and_paint_until(RECORDING_START_TIMEOUT, || rec.active_elapsed_ms() >= 150);
        assert!(rec.active_elapsed_ms() >= 100);

        // Exercise live cursor policy update + dynamic resize.
        rec.update_cursor_policy(false, false);
        unsafe {
            SetWindowPos(
                win.hwnd(),
                None,
                0,
                0,
                480,
                320,
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            )
            .expect("SetWindowPos resize should succeed");
        }
        win.pump_and_paint_for(Duration::from_millis(200));

        // Minimize window for > 550 ms so minimize heartbeat emits frames, then restore.
        unsafe {
            let _ = ShowWindow(win.hwnd(), SW_MINIMIZE);
        }
        win.pump_and_paint_for(Duration::from_millis(600));
        unsafe {
            let _ = ShowWindow(win.hwnd(), SW_RESTORE);
        }
        win.pump_and_paint_for(Duration::from_millis(150));

        // Destroy target window and verify TargetClosed + finalization completes.
        win.destroy_now();
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut saw_closed = false;
        let mut saw_finished = false;
        let mut seen_events = Vec::new();
        win.pump_and_paint_until(Duration::from_secs(5), || {
            while let Some(ev) = rec.try_recv_event() {
                match &ev {
                    RecorderEvent::TargetClosed => saw_closed = true,
                    RecorderEvent::Finished {
                        final_path,
                        frame_count,
                        ..
                    } => {
                        assert_eq!(final_path, &paths.final_path);
                        assert!(*frame_count >= 2);
                        saw_finished = true;
                    }
                    RecorderEvent::Failed(msg) => panic!("unexpected failure: {msg}"),
                    _ => {}
                }
                seen_events.push(ev);
            }
            (saw_closed && saw_finished) || Instant::now() >= deadline
        });

        rec.stop_and_join(Duration::from_secs(3));
        assert!(
            saw_closed,
            "expected RecorderEvent::TargetClosed when target window destroyed; events={seen_events:?}"
        );
        assert!(
            saw_finished,
            "expected RecorderEvent::Finished after TargetClosed; events={seen_events:?}"
        );
        assert!(paths.final_path.exists());
        assert!(!paths.temp_path.exists());

        // No app audio and no mic at start: the file still has an AAC track for the mic.
        let url = HSTRING::from(paths.final_path.as_os_str());
        let reader = unsafe { MFCreateSourceReaderFromURL(&url, None) }
            .expect("MFCreateSourceReaderFromURL should open recorded MP4");
        let audio_type =
            unsafe { reader.GetNativeMediaType(MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32, 0) }
                .expect("a recording without audio sources still has an audio track");
        let audio_subtype = unsafe { audio_type.GetGUID(&MF_MT_SUBTYPE) }.expect("audio subtype");
        assert_eq!(audio_subtype, MFAudioFormat_AAC);
    }

    fn switch_test_opts(hwnd: WindowId, paths: &RecordingPaths) -> RecorderOptions {
        RecorderOptions {
            hwnd,
            target_pid: None,
            output_paths: paths.clone(),
            fps: 30,
            capture_app_audio: false,
            capture_mic: false,
            show_cursor: true,
            smart_cursor_privacy: false,
            notify_hwnd: 0,
            notify_msg: 0,
        }
    }

    /// Reads the (width, height) of the first video stream of a finished MP4.
    fn mp4_frame_size(path: &std::path::Path) -> (u32, u32) {
        let url = HSTRING::from(path.as_os_str());
        let reader = unsafe { MFCreateSourceReaderFromURL(&url, None) }
            .expect("MFCreateSourceReaderFromURL should open recorded MP4");
        let video_type =
            unsafe { reader.GetNativeMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, 0) }
                .expect("video native media type");
        let packed = unsafe { video_type.GetUINT64(&MF_MT_FRAME_SIZE) }.expect("video frame size");
        ((packed >> 32) as u32, (packed & 0xFFFF_FFFF) as u32)
    }

    /// Stops `rec`, pumping `win` until `Finished`/`Failed`; returns every event seen.
    fn stop_and_collect(
        rec: ActiveRecorder,
        win: &SyntheticPaintWindow,
        mut seen: Vec<RecorderEvent>,
    ) -> Vec<RecorderEvent> {
        rec.request_stop();
        let done = |events: &[RecorderEvent]| {
            events
                .iter()
                .any(|e| matches!(e, RecorderEvent::Finished { .. } | RecorderEvent::Failed(_)))
        };
        win.pump_and_paint_until(Duration::from_secs(5), || {
            while let Some(ev) = rec.try_recv_event() {
                seen.push(ev);
            }
            done(&seen)
        });
        rec.stop_and_join(Duration::from_secs(3));
        assert!(done(&seen), "recording never finished: {seen:?}");
        seen
    }

    fn finished_frames(events: &[RecorderEvent]) -> u64 {
        events
            .iter()
            .find_map(|e| match e {
                RecorderEvent::Finished { frame_count, .. } => Some(*frame_count),
                _ => None,
            })
            .unwrap_or_else(|| panic!("expected RecorderEvent::Finished; events={events:?}"))
    }

    #[test]
    fn recording_switches_to_another_window_in_the_same_file() {
        let _com = ComStaGuard::init();
        let _mf = MfGuard::init();
        let dir = TempDirGuard::new("switch");
        let mut win_a = SyntheticPaintWindow::new("SwitchA", 640, 360);
        let win_b = SyntheticPaintWindow::new("SwitchB", 300, 500);

        // Reference: the frame size a recording of window A alone gets.
        let ref_paths = RecordingPaths {
            temp_path: dir.0.join("ref.recording.mp4"),
            final_path: dir.0.join("ref.mp4"),
        };
        let rec = ActiveRecorder::start(
            switch_test_opts(win_a.window_id(), &ref_paths),
            Arc::new(RecordGate::new_accepting()),
        )
        .expect("ActiveRecorder::start on A should succeed");
        win_a.pump_and_paint_until(RECORDING_START_TIMEOUT, || rec.active_elapsed_ms() >= 200);
        let ref_events = stop_and_collect(rec, &win_a, Vec::new());
        assert!(finished_frames(&ref_events) > 0);
        let a_size = mp4_frame_size(&ref_paths.final_path);

        // Record A, then switch to B (other size and aspect) into the same file.
        let paths = RecordingPaths {
            temp_path: dir.0.join("switch.recording.mp4"),
            final_path: dir.0.join("switch.mp4"),
        };
        let rec = ActiveRecorder::start(
            switch_test_opts(win_a.window_id(), &paths),
            Arc::new(RecordGate::new_accepting()),
        )
        .expect("ActiveRecorder::start on A should succeed");
        win_a.pump_and_paint_until(RECORDING_START_TIMEOUT, || rec.active_elapsed_ms() >= 300);

        rec.switch_target(win_b.window_id(), None);
        let mut seen = Vec::new();
        let switched = |events: &[RecorderEvent]| {
            events.iter().any(|e| {
                matches!(e, RecorderEvent::TargetSwitched { hwnd } if *hwnd == win_b.window_id())
            })
        };
        win_b.pump_and_paint_until(Duration::from_secs(3), || {
            while let Some(ev) = rec.try_recv_event() {
                seen.push(ev);
            }
            switched(&seen)
        });
        assert!(
            switched(&seen),
            "expected TargetSwitched{{B}}; events={seen:?}"
        );

        // The old window closes: the recording follows B only and keeps going.
        let elapsed_at_close = rec.active_elapsed_ms();
        win_a.destroy_now();
        win_b.pump_and_paint_for(Duration::from_millis(600));
        while let Some(ev) = rec.try_recv_event() {
            seen.push(ev);
        }
        assert!(
            rec.active_elapsed_ms() >= elapsed_at_close + 300,
            "recording must keep running on B after A closes"
        );

        let events = stop_and_collect(rec, &win_b, seen);
        assert!(
            !events.iter().any(|e| matches!(
                e,
                RecorderEvent::TargetClosed | RecorderEvent::SwitchFailed { .. }
            )),
            "no TargetClosed for the old window and no failed switch; events={events:?}"
        );
        assert!(finished_frames(&events) > 0);
        assert!(paths.final_path.exists());
        assert!(!paths.temp_path.exists());
        assert_eq!(
            mp4_frame_size(&paths.final_path),
            a_size,
            "the output keeps the first window's frame size"
        );
    }

    /// Presentation times (100 ns) of every video sample in a finished MP4, in file order.
    fn mp4_video_sample_times(path: &std::path::Path) -> Vec<i64> {
        let url = HSTRING::from(path.as_os_str());
        let reader = unsafe { MFCreateSourceReaderFromURL(&url, None) }
            .expect("MFCreateSourceReaderFromURL should open recorded MP4");
        let mut times = Vec::new();
        loop {
            let mut flags = 0u32;
            let mut ts = 0i64;
            let mut sample = None;
            unsafe {
                reader.ReadSample(
                    MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32,
                    0,
                    None,
                    Some(&mut flags),
                    Some(&mut ts),
                    Some(&mut sample),
                )
            }
            .expect("ReadSample video should succeed");
            if sample.is_some() {
                times.push(ts);
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 || sample.is_none() {
                return times;
            }
        }
    }

    #[test]
    fn recording_starts_live_instead_of_holding_the_first_frame_while_the_encoder_starts() {
        let _com = ComStaGuard::init();
        let _mf = MfGuard::init();
        let dir = TempDirGuard::new("live-start");
        let win = SyntheticPaintWindow::new("LiveStart", 480, 320);
        let paths = RecordingPaths {
            temp_path: dir.0.join("live.recording.mp4"),
            final_path: dir.0.join("live.mp4"),
        };
        let rec = ActiveRecorder::start(
            switch_test_opts(win.window_id(), &paths),
            Arc::new(RecordGate::new_accepting()),
        )
        .expect("ActiveRecorder::start should succeed");
        win.pump_and_paint_until(RECORDING_START_TIMEOUT, || rec.active_elapsed_ms() >= 600);
        win.pump_and_paint_for(Duration::from_millis(600));
        let events = stop_and_collect(rec, &win, Vec::new());
        assert!(finished_frames(&events) > 0);

        let times = mp4_video_sample_times(&paths.final_path);
        assert!(times.len() > 5, "expected a few frames: {times:?}");
        // The window repaints continuously, so the file must move from its very first frame:
        // no frame may stand still for the second or so the encoder takes to start.
        let first_gap = times[1] - times[0];
        assert!(
            first_gap < 2_000_000,
            "first frame held for {} ms while the encoder started: {times:?}",
            first_gap / 10_000
        );
    }

    #[test]
    fn switch_while_privacy_paused_resumes_on_the_new_window_without_a_time_jump() {
        let _com = ComStaGuard::init();
        let _mf = MfGuard::init();
        let dir = TempDirGuard::new("switch-paused");
        let win_a = SyntheticPaintWindow::new("PausedA", 480, 320);
        let win_b = SyntheticPaintWindow::new("PausedB", 320, 480);
        let paths = RecordingPaths {
            temp_path: dir.0.join("paused.recording.mp4"),
            final_path: dir.0.join("paused.mp4"),
        };
        let gate = Arc::new(RecordGate::new_accepting());
        let rec = ActiveRecorder::start(
            switch_test_opts(win_a.window_id(), &paths),
            Arc::clone(&gate),
        )
        .expect("ActiveRecorder::start should succeed");
        win_a.pump_and_paint_until(RECORDING_START_TIMEOUT, || rec.active_elapsed_ms() >= 300);
        // Record a while longer so frames are flowing from A when the pause starts.
        win_a.pump_and_paint_for(Duration::from_millis(600));

        // Privacy pause, switch while paused, stay paused well past the heartbeat.
        gate.set_accepting(false, query_qpc_100ns());
        rec.switch_target(win_b.window_id(), None);
        let mut seen = Vec::new();
        win_b.pump_and_paint_until(Duration::from_secs(3), || {
            while let Some(ev) = rec.try_recv_event() {
                seen.push(ev);
            }
            seen.iter()
                .any(|e| matches!(e, RecorderEvent::TargetSwitched { .. }))
        });
        assert!(
            seen.iter()
                .any(|e| matches!(e, RecorderEvent::TargetSwitched { hwnd } if *hwnd == win_b.window_id())),
            "a switch while paused still succeeds; events={seen:?}"
        );
        win_b.pump_and_paint_for(Duration::from_millis(800));

        // Resume: the new window records.
        let elapsed_at_resume = rec.active_elapsed_ms();
        gate.set_accepting(true, query_qpc_100ns());
        win_b.pump_and_paint_for(Duration::from_millis(500));
        assert!(rec.active_elapsed_ms() >= elapsed_at_resume + 300);

        let events = stop_and_collect(rec, &win_b, seen);
        assert!(finished_frames(&events) > 0);
        let times = mp4_video_sample_times(&paths.final_path);
        assert!(
            times.len() > 10,
            "expected frames from both windows: {times:?}"
        );
        for pair in times.windows(2) {
            assert!(pair[1] > pair[0], "timestamps must never rewind: {times:?}");
            assert!(
                pair[1] - pair[0] < 5_000_000,
                "no time jump across the paused switch (gap {} ms): {times:?}",
                (pair[1] - pair[0]) / 10_000
            );
        }
    }

    /// Decodes every video frame of a finished MP4 and returns (time in 100 ns, centre pixel
    /// as [r, g, b]) per frame, in file order.
    fn mp4_center_pixels(path: &std::path::Path) -> Vec<(i64, [u8; 3])> {
        let url = HSTRING::from(path.as_os_str());
        let mut attrs = None;
        unsafe { MFCreateAttributes(&mut attrs, 1) }.expect("MFCreateAttributes");
        let attrs = attrs.expect("attributes");
        unsafe { attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1) }
            .expect("enable video processing");
        let reader = unsafe { MFCreateSourceReaderFromURL(&url, &attrs) }
            .expect("MFCreateSourceReaderFromURL should open recorded MP4");
        let stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        let rgb = unsafe { MFCreateMediaType() }.expect("MFCreateMediaType");
        unsafe {
            rgb.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                .expect("major type");
            rgb.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)
                .expect("subtype");
            reader
                .SetCurrentMediaType(stream, None, &rgb)
                .expect("decode to RGB32");
        }
        let current = unsafe { reader.GetCurrentMediaType(stream) }.expect("current type");
        let packed = unsafe { current.GetUINT64(&MF_MT_FRAME_SIZE) }.expect("frame size");
        let (w, h) = ((packed >> 32) as usize, (packed & 0xFFFF_FFFF) as usize);

        let mut pixels = Vec::new();
        loop {
            let mut flags = 0u32;
            let mut ts = 0i64;
            let mut sample = None;
            unsafe {
                reader.ReadSample(
                    stream,
                    0,
                    None,
                    Some(&mut flags),
                    Some(&mut ts),
                    Some(&mut sample),
                )
            }
            .expect("ReadSample decoded video should succeed");
            if let Some(sample) = sample {
                let buffer = unsafe { sample.ConvertToContiguousBuffer() }.expect("buffer");
                let mut data = std::ptr::null_mut();
                let mut len = 0u32;
                unsafe { buffer.Lock(&mut data, None, Some(&mut len)) }.expect("lock");
                let bytes = unsafe { std::slice::from_raw_parts(data, len as usize) };
                let stride = bytes.len() / h;
                let at = (h / 2) * stride + (w / 2) * 4;
                pixels.push((ts, [bytes[at + 2], bytes[at + 1], bytes[at]]));
                unsafe { buffer.Unlock() }.expect("unlock");
            } else if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                return pixels;
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                return pixels;
            }
        }
    }

    fn is_red([r, g, b]: [u8; 3]) -> bool {
        r > 150 && g < 100 && b < 100
    }

    fn is_green([r, g, b]: [u8; 3]) -> bool {
        g > 150 && r < 100 && b < 100
    }

    /// Pumps messages (no repaint) until `TargetSwitched { hwnd }` arrives; returns the events.
    fn wait_switched(rec: &ActiveRecorder, hwnd: WindowId) -> Vec<RecorderEvent> {
        let mut seen = Vec::new();
        let switched = |events: &[RecorderEvent]| {
            events
                .iter()
                .any(|e| matches!(e, RecorderEvent::TargetSwitched { hwnd: h } if *h == hwnd))
        };
        pump_messages_until(Duration::from_secs(3), || {
            while let Some(ev) = rec.try_recv_event() {
                seen.push(ev);
            }
            switched(&seen)
        });
        assert!(switched(&seen), "expected TargetSwitched; events={seen:?}");
        seen
    }

    #[test]
    fn switch_to_a_window_that_sends_no_frames_never_shows_the_old_window_again() {
        let _com = ComStaGuard::init();
        let _mf = MfGuard::init();
        let dir = TempDirGuard::new("switch-no-frames");
        let win_a = SyntheticPaintWindow::new_colored("NoFramesA", 480, 320, PAINT_RED);
        let win_b = SyntheticPaintWindow::new_colored("NoFramesB", 320, 480, PAINT_GREEN);
        unsafe {
            let _ = ShowWindow(win_b.hwnd(), SW_MINIMIZE);
        }
        let paths = RecordingPaths {
            temp_path: dir.0.join("noframes.recording.mp4"),
            final_path: dir.0.join("noframes.mp4"),
        };
        let rec = ActiveRecorder::start(
            switch_test_opts(win_a.window_id(), &paths),
            Arc::new(RecordGate::new_accepting()),
        )
        .expect("ActiveRecorder::start should succeed");
        win_a.pump_and_paint_until(RECORDING_START_TIMEOUT, || rec.active_elapsed_ms() >= 300);
        win_a.pump_and_paint_for(Duration::from_millis(600));

        // B is minimized: its capture sends no frames.
        rec.switch_target(win_b.window_id(), None);
        let seen = wait_switched(&rec, win_b.window_id());
        let switched_ms = rec.active_elapsed_ms() as i64;
        pump_messages_for(Duration::from_millis(900));

        let events = stop_and_collect(rec, &win_b, seen);
        assert!(finished_frames(&events) > 0);
        let pixels = mp4_center_pixels(&paths.final_path);
        assert!(
            pixels.iter().any(|&(_, px)| is_red(px)),
            "A's frames are in the file: {pixels:?}"
        );
        let after: Vec<_> = pixels
            .iter()
            .filter(|&&(ts, _)| ts > (switched_ms + 300) * 10_000)
            .collect();
        assert!(
            !after.is_empty(),
            "video keeps going after the switch: {pixels:?}"
        );
        assert!(
            after.iter().all(|&&(_, px)| !is_red(px)),
            "no frame after the switch shows the old window: {after:?}"
        );
    }

    #[test]
    fn switch_while_paused_to_a_still_window_resumes_with_its_content() {
        let _com = ComStaGuard::init();
        let _mf = MfGuard::init();
        let dir = TempDirGuard::new("switch-paused-still");
        let win_a = SyntheticPaintWindow::new_colored("StillA", 480, 320, PAINT_RED);
        let win_b = SyntheticPaintWindow::new_colored("StillB", 320, 480, PAINT_GREEN);
        pump_messages_for(Duration::from_millis(100)); // B paints once, then never again
        let paths = RecordingPaths {
            temp_path: dir.0.join("still.recording.mp4"),
            final_path: dir.0.join("still.mp4"),
        };
        let gate = Arc::new(RecordGate::new_accepting());
        let rec = ActiveRecorder::start(
            switch_test_opts(win_a.window_id(), &paths),
            Arc::clone(&gate),
        )
        .expect("ActiveRecorder::start should succeed");
        win_a.pump_and_paint_until(RECORDING_START_TIMEOUT, || rec.active_elapsed_ms() >= 300);
        win_a.pump_and_paint_for(Duration::from_millis(600));

        gate.set_accepting(false, query_qpc_100ns());
        rec.switch_target(win_b.window_id(), None);
        let seen = wait_switched(&rec, win_b.window_id());
        pump_messages_for(Duration::from_millis(400));

        let resumed_ms = rec.active_elapsed_ms() as i64;
        gate.set_accepting(true, query_qpc_100ns());
        pump_messages_for(Duration::from_millis(900));

        let events = stop_and_collect(rec, &win_b, seen);
        assert!(finished_frames(&events) > 0);
        let pixels = mp4_center_pixels(&paths.final_path);
        let after: Vec<_> = pixels
            .iter()
            .filter(|&&(ts, _)| ts > (resumed_ms + 300) * 10_000)
            .collect();
        assert!(
            !after.is_empty(),
            "video keeps going after resume: {pixels:?}"
        );
        assert!(
            after.iter().all(|&&(_, px)| !is_red(px)),
            "no frame after the switch shows the old window: {after:?}"
        );
        assert!(
            is_green(after.last().expect("frames after resume").1),
            "the still new window's content is recorded after resume: {after:?}"
        );
    }

    #[test]
    fn switch_to_invalid_window_keeps_recording_old_one() {
        let _com = ComStaGuard::init();
        let _mf = MfGuard::init();
        let dir = TempDirGuard::new("switch-invalid");
        let win = SyntheticPaintWindow::new("SwitchInvalid", 400, 300);
        let paths = RecordingPaths {
            temp_path: dir.0.join("invalid.recording.mp4"),
            final_path: dir.0.join("invalid.mp4"),
        };
        let rec = ActiveRecorder::start(
            switch_test_opts(win.window_id(), &paths),
            Arc::new(RecordGate::new_accepting()),
        )
        .expect("ActiveRecorder::start should succeed");
        win.pump_and_paint_until(RECORDING_START_TIMEOUT, || rec.active_elapsed_ms() >= 200);

        let bogus = WindowId(0x7fff_fff0);
        rec.switch_target(bogus, None);
        let mut seen = Vec::new();
        let failed = |events: &[RecorderEvent]| {
            events
                .iter()
                .any(|e| matches!(e, RecorderEvent::SwitchFailed { hwnd, .. } if *hwnd == bogus))
        };
        win.pump_and_paint_until(Duration::from_secs(3), || {
            while let Some(ev) = rec.try_recv_event() {
                seen.push(ev);
            }
            failed(&seen)
        });
        assert!(
            failed(&seen),
            "expected SwitchFailed for a non-window; events={seen:?}"
        );

        // Still recording the old window.
        win.pump_and_paint_for(Duration::from_millis(300));

        // A switch asked for after stop is ignored: no switch, a normal finish.
        let other = SyntheticPaintWindow::new("SwitchAfterStop", 300, 200);
        rec.request_stop();
        rec.switch_target(other.window_id(), None);
        let events = stop_and_collect(rec, &win, seen);
        assert!(
            !events.iter().any(|e| matches!(
                e,
                RecorderEvent::TargetSwitched { .. } | RecorderEvent::TargetClosed
            )),
            "no switch after a failed one or after stop; events={events:?}"
        );
        assert!(finished_frames(&events) > 0);
        assert!(paths.final_path.exists());
    }
}
