use std::path::{Path, PathBuf};

use windows::core::{Interface, GUID, HSTRING};
use windows::Win32::Graphics::Direct3D11::{
    ID3D11Device, ID3D11DeviceContext, ID3D11Multithread, ID3D11Texture2D, D3D11_BOX,
    D3D11_CPU_ACCESS_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_READ, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT, DXGI_SAMPLE_DESC};
use windows::Win32::Media::MediaFoundation::{
    eAVEncH264VProfile_High, IMF2DBuffer, IMFAttributes, IMFDXGIDeviceManager, IMFMediaBuffer,
    IMFMediaType, IMFSinkWriter, MFAudioFormat_AAC, MFAudioFormat_PCM, MFCreateAttributes,
    MFCreateDXGIDeviceManager, MFCreateDXGISurfaceBuffer, MFCreateMediaType, MFCreateMemoryBuffer,
    MFCreateSample, MFCreateSinkWriterFromURL, MFMediaType_Audio, MFMediaType_Video,
    MFNominalRange_16_235, MFTranscodeContainerType_MPEG4, MFVideoFormat_H264, MFVideoFormat_NV12,
    MFVideoInterlace_Progressive, MFVideoPrimaries_BT709, MFVideoTransFunc_709,
    MFVideoTransferMatrix_BT709, MF_LOW_LATENCY, MF_MT_AAC_PAYLOAD_TYPE,
    MF_MT_AUDIO_AVG_BYTES_PER_SECOND, MF_MT_AUDIO_BITS_PER_SAMPLE, MF_MT_AUDIO_BLOCK_ALIGNMENT,
    MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_AVG_BITRATE,
    MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE,
    MF_MT_MAJOR_TYPE, MF_MT_MPEG2_PROFILE, MF_MT_PIXEL_ASPECT_RATIO, MF_MT_SUBTYPE,
    MF_MT_TRANSFER_FUNCTION, MF_MT_VIDEO_NOMINAL_RANGE, MF_MT_VIDEO_PRIMARIES, MF_MT_YUV_MATRIX,
    MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, MF_SINK_WRITER_D3D_MANAGER,
    MF_TRANSCODE_CONTAINERTYPE,
};

use crate::video_proc::{bgra_to_nv12_bt709_cpu, GpuVideoProcessor};
use crate::RecordError;

const AUDIO_SAMPLE_RATE: u32 = 48_000;
const AUDIO_CHANNELS: u32 = 2;
const AUDIO_BITS_PER_SAMPLE: u32 = 16;
const AUDIO_BLOCK_ALIGN: u32 = 4;
const AUDIO_PCM_AVG_BYTES_PER_SEC: u32 = 192_000;
const AUDIO_AAC_AVG_BYTES_PER_SEC: u32 = 24_000;

/// Configuration for [`MfEncoder`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoEncoderConfig {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub bitrate: u32,
    pub has_audio: bool,
}

struct CpuStagingTexture {
    width: u32,
    height: u32,
    format: DXGI_FORMAT,
    tex: ID3D11Texture2D,
}

struct BufferLockGuard<'a> {
    buf: &'a IMFMediaBuffer,
    locked: bool,
}

impl<'a> BufferLockGuard<'a> {
    fn lock(buf: &'a IMFMediaBuffer) -> Result<(Self, *mut u8, u32), RecordError> {
        let mut ptr = std::ptr::null_mut();
        let mut max_len = 0u32;
        // SAFETY: `buf` is a valid `IMFMediaBuffer` and `ptr`/`max_len` are valid out-pointers.
        unsafe { buf.Lock(&mut ptr, Some(&mut max_len), None) }
            .map_err(|e| RecordError::EncodeFailed(format!("IMFMediaBuffer::Lock failed: {e}")))?;
        let guard = Self { buf, locked: true };
        if ptr.is_null() {
            return Err(RecordError::EncodeFailed(
                "IMFMediaBuffer::Lock returned null pointer".into(),
            ));
        }
        Ok((guard, ptr, max_len))
    }

    fn unlock(mut self) -> Result<(), RecordError> {
        self.locked = false;
        // SAFETY: `self.buf` is currently locked by this guard.
        unsafe { self.buf.Unlock() }
            .map_err(|e| RecordError::EncodeFailed(format!("IMFMediaBuffer::Unlock failed: {e}")))
    }
}

impl Drop for BufferLockGuard<'_> {
    fn drop(&mut self) {
        if self.locked {
            // SAFETY: Ensures `Unlock` is paired if an early return or panic occurs while locked.
            unsafe {
                let _ = self.buf.Unlock();
            }
        }
    }
}

struct TextureMapGuard<'a> {
    ctx: &'a ID3D11DeviceContext,
    tex: &'a ID3D11Texture2D,
}

impl<'a> TextureMapGuard<'a> {
    fn map_read(
        ctx: &'a ID3D11DeviceContext,
        tex: &'a ID3D11Texture2D,
    ) -> Result<(Self, D3D11_MAPPED_SUBRESOURCE), RecordError> {
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: `tex` is a `D3D11_USAGE_STAGING` CPU-readable texture on `ctx`'s device.
        unsafe { ctx.Map(tex, 0, D3D11_MAP_READ, 0, Some(&mut mapped)) }
            .map_err(|e| RecordError::EncodeFailed(format!("ID3D11DeviceContext::Map failed: {e}")))?;
        Ok((Self { ctx, tex }, mapped))
    }
}

impl Drop for TextureMapGuard<'_> {
    fn drop(&mut self) {
        // SAFETY: Paired with `Map` on subresource 0.
        unsafe {
            self.ctx.Unmap(self.tex, 0);
        }
    }
}

enum GpuWriteFailure {
    PreSubmit(RecordError),
    WriteSample(RecordError),
}

/// Media Foundation H.264/AAC MP4 sink-writer encoder with GPU conversion and CPU fallback.
pub struct MfEncoder {
    temp_path: PathBuf,
    d3d_device: ID3D11Device,
    cfg: VideoEncoderConfig,
    writer: Option<IMFSinkWriter>,
    video_stream: u32,
    audio_stream: Option<u32>,
    gpu_proc: Option<GpuVideoProcessor>,
    cpu_staging: Option<CpuStagingTexture>,
    video_frame_count: u64,
    audio_written: bool,
    #[cfg(all(test, feature = "win-integration"))]
    fail_next_gpu_write_sample: bool,
}

impl MfEncoder {
    /// Creates an MP4 sink-writer encoder writing to `temp_path`.
    ///
    /// Caller must initialize COM (MTA recommended) and call `MFStartup` on the current thread
    /// before calling this constructor.
    pub fn create(
        temp_path: &Path,
        d3d_device: &ID3D11Device,
        cfg: VideoEncoderConfig,
    ) -> Result<Self, RecordError> {
        if cfg.width == 0
            || cfg.height == 0
            || !cfg.width.is_multiple_of(2)
            || !cfg.height.is_multiple_of(2)
        {
            return Err(RecordError::EncoderInit(format!(
                "video dimensions must be positive even integers, got {}x{}",
                cfg.width, cfg.height
            )));
        }
        if cfg.fps == 0 || cfg.bitrate == 0 {
            return Err(RecordError::EncoderInit(
                "fps and bitrate must be positive".into(),
            ));
        }

        match Self::init_gpu(temp_path, d3d_device, cfg) {
            Ok((writer, video_stream, audio_stream, gpu_proc)) => {
                tracing::info!(
                    width = cfg.width,
                    height = cfg.height,
                    fps = cfg.fps,
                    bitrate = cfg.bitrate,
                    has_audio = cfg.has_audio,
                    mode = "gpu",
                    "initialized Media Foundation H.264/AAC sink writer"
                );
                Ok(Self {
                    temp_path: temp_path.to_path_buf(),
                    d3d_device: d3d_device.clone(),
                    cfg,
                    writer: Some(writer),
                    video_stream,
                    audio_stream,
                    gpu_proc: Some(gpu_proc),
                    cpu_staging: None,
                    video_frame_count: 0,
                    audio_written: false,
                    #[cfg(all(test, feature = "win-integration"))]
                    fail_next_gpu_write_sample: false,
                })
            }
            Err(gpu_err) => {
                tracing::warn!(
                    error = %gpu_err,
                    "GPU Media Foundation encoder init failed; falling back to CPU encoder"
                );
                let (writer, video_stream, audio_stream) = Self::init_cpu(temp_path, cfg)?;
                tracing::info!(
                    width = cfg.width,
                    height = cfg.height,
                    fps = cfg.fps,
                    bitrate = cfg.bitrate,
                    has_audio = cfg.has_audio,
                    mode = "cpu",
                    "initialized Media Foundation H.264/AAC sink writer"
                );
                Ok(Self {
                    temp_path: temp_path.to_path_buf(),
                    d3d_device: d3d_device.clone(),
                    cfg,
                    writer: Some(writer),
                    video_stream,
                    audio_stream,
                    gpu_proc: None,
                    cpu_staging: None,
                    video_frame_count: 0,
                    audio_written: false,
                    #[cfg(all(test, feature = "win-integration"))]
                    fail_next_gpu_write_sample: false,
                })
            }
        }
    }

    /// Encodes a single BGRA texture frame, aspect-fit letterboxing `content_size` into the fixed canvas.
    pub fn write_bgra_texture(
        &mut self,
        ctx: &ID3D11DeviceContext,
        tex: &ID3D11Texture2D,
        content_size: (u32, u32),
        timestamp_100ns: i64,
        duration_100ns: i64,
    ) -> Result<(), RecordError> {
        if self.gpu_proc.is_some() {
            match self.try_write_bgra_gpu(tex, content_size, timestamp_100ns, duration_100ns) {
                Ok(()) => {
                    self.video_frame_count += 1;
                    return Ok(());
                }
                Err(GpuWriteFailure::PreSubmit(gpu_err) | GpuWriteFailure::WriteSample(gpu_err))
                    if self.video_frame_count == 0 && !self.audio_written =>
                {
                    tracing::warn!(
                        error = %gpu_err,
                        "first-frame GPU video write failed; switching to CPU sink writer fallback"
                    );
                    self.gpu_proc = None;
                    // Drop the GPU sink writer first so its open file handle is released before
                    // `MFCreateSinkWriterFromURL` reopens `self.temp_path`.
                    self.writer = None;
                    let (writer, video_stream, audio_stream) =
                        Self::init_cpu(&self.temp_path, self.cfg)?;
                    self.writer = Some(writer);
                    self.video_stream = video_stream;
                    self.audio_stream = audio_stream;
                }
                Err(GpuWriteFailure::PreSubmit(gpu_err)) => {
                    tracing::warn!(
                        error = %gpu_err,
                        frame = self.video_frame_count,
                        "mid-stream GPU video conversion failed; falling back to CPU staging for frame"
                    );
                    self.gpu_proc = None;
                }
                Err(GpuWriteFailure::WriteSample(write_err)) => {
                    return Err(write_err);
                }
            }
        }

        self.write_bgra_cpu(ctx, tex, content_size, timestamp_100ns, duration_100ns)?;
        self.video_frame_count += 1;
        Ok(())
    }

    /// Encodes an interleaved stereo 48 kHz `i16` PCM audio chunk (no-op if `!has_audio` or empty).
    pub fn write_audio_pcm_i16(
        &mut self,
        samples: &[i16],
        timestamp_100ns: i64,
    ) -> Result<(), RecordError> {
        let Some(audio_stream) = self.audio_stream else {
            return Ok(());
        };
        let usable_len = (samples.len() / 2) * 2;
        if usable_len == 0 {
            return Ok(());
        }
        let usable = &samples[..usable_len];
        let byte_len = u32::try_from(usable.len() * 2).map_err(|_| {
            RecordError::EncodeFailed("audio PCM buffer exceeds u32 byte length".into())
        })?;

        // SAFETY: `MFCreateMemoryBuffer` and `MFCreateSample` are thread-safe MF platform calls.
        let buf = unsafe { MFCreateMemoryBuffer(byte_len) }.map_err(|e| {
            RecordError::EncodeFailed(format!("MFCreateMemoryBuffer audio failed: {e}"))
        })?;

        {
            let (guard, ptr, max_len) = BufferLockGuard::lock(&buf)?;
            if (max_len as usize) < byte_len as usize {
                return Err(RecordError::EncodeFailed(
                    "audio IMFMediaBuffer smaller than requested length".into(),
                ));
            }
            // SAFETY: `ptr` is valid for `byte_len` bytes while `guard` holds the buffer lock.
            let dst = unsafe { std::slice::from_raw_parts_mut(ptr, byte_len as usize) };
            for (slot, &sample) in dst.as_chunks_mut::<2>().0.iter_mut().zip(usable.iter()) {
                slot.copy_from_slice(&sample.to_le_bytes());
            }
            guard.unlock()?;
        }

        // SAFETY: `buf` is unlocked and contains `byte_len` bytes of PCM audio.
        unsafe { buf.SetCurrentLength(byte_len) }.map_err(|e| {
            RecordError::EncodeFailed(format!("audio SetCurrentLength failed: {e}"))
        })?;

        let frames = (usable.len() / 2) as i64;
        let duration_100ns = frames * 10_000_000 / (AUDIO_SAMPLE_RATE as i64);
        let writer = self
            .writer
            .as_ref()
            .ok_or_else(|| RecordError::EncodeFailed("sink writer is closed".into()))?;
        #[cfg(all(test, feature = "win-integration"))]
        if self.fail_next_gpu_write_sample {
            self.fail_next_gpu_write_sample = false;
            return Err(RecordError::EncodeFailed(
                "injected GPU WriteSample failure".into(),
            ));
        }
        submit_sample(
            writer,
            audio_stream,
            &buf,
            timestamp_100ns,
            duration_100ns,
            "audio",
        )?;

        self.audio_written = true;
        Ok(())
    }

    /// Returns the number of video frames written so far.
    pub fn video_frame_count(&self) -> u64 {
        self.video_frame_count
    }

    /// Returns `true` if the encoder is currently operating on the GPU `VideoProcessor` path.
    #[cfg(all(test, feature = "win-integration"))]
    pub(crate) fn is_gpu_active(&self) -> bool {
        self.gpu_proc.is_some()
    }

    #[cfg(all(test, feature = "win-integration"))]
    pub(crate) fn inject_next_gpu_convert_failure(&mut self) {
        if let Some(proc) = self.gpu_proc.as_mut() {
            proc.fail_next_convert = true;
        }
    }

    #[cfg(all(test, feature = "win-integration"))]
    pub(crate) fn inject_next_gpu_write_sample_failure(&mut self) {
        self.fail_next_gpu_write_sample = true;
    }

    /// Finalizes the MP4 container and returns the written video frame count.
    ///
    /// If zero video frames were written, returns `Ok(0)` cleanly without invoking
    /// `IMFSinkWriter::Finalize()` (which would fail with `MF_E_SINK_NO_SAMPLES_PROCESSED`).
    pub fn finalize(mut self) -> Result<u64, RecordError> {
        if self.video_frame_count == 0 {
            return Ok(0);
        }
        let writer = self
            .writer
            .take()
            .ok_or_else(|| RecordError::FinalizeFailed("sink writer is closed".into()))?;
        // SAFETY: `writer` is active and has at least one video sample written.
        unsafe { writer.Finalize() }
            .map_err(|e| RecordError::FinalizeFailed(format!("IMFSinkWriter::Finalize failed: {e}")))?;
        Ok(self.video_frame_count)
    }

    fn init_gpu(
        temp_path: &Path,
        d3d_device: &ID3D11Device,
        cfg: VideoEncoderConfig,
    ) -> Result<(IMFSinkWriter, u32, Option<u32>, GpuVideoProcessor), RecordError> {
        if let Ok(mt) = d3d_device.cast::<ID3D11Multithread>() {
            // SAFETY: `mt` is queried directly from `d3d_device`.
            unsafe {
                let _ = mt.SetMultithreadProtected(true);
            }
        }

        let mut reset_token = 0u32;
        let mut dxgi_manager: Option<IMFDXGIDeviceManager> = None;
        // SAFETY: `reset_token` and `dxgi_manager` are stack out-pointers.
        unsafe { MFCreateDXGIDeviceManager(&mut reset_token, &mut dxgi_manager) }.map_err(
            |e| RecordError::EncoderInit(format!("MFCreateDXGIDeviceManager failed: {e}")),
        )?;
        let dxgi_manager = dxgi_manager.ok_or_else(|| {
            RecordError::EncoderInit("MFCreateDXGIDeviceManager returned None".into())
        })?;
        // SAFETY: `d3d_device` is a valid D3D11 device and `reset_token` came from creation.
        unsafe { dxgi_manager.ResetDevice(d3d_device, reset_token) }.map_err(|e| {
            RecordError::EncoderInit(format!("IMFDXGIDeviceManager::ResetDevice failed: {e}"))
        })?;

        let mut attrs: Option<IMFAttributes> = None;
        // SAFETY: `attrs` is a stack out-pointer.
        unsafe { MFCreateAttributes(&mut attrs, 4) }
            .map_err(|e| RecordError::EncoderInit(format!("MFCreateAttributes failed: {e}")))?;
        let attrs =
            attrs.ok_or_else(|| RecordError::EncoderInit("MFCreateAttributes returned None".into()))?;
        // SAFETY: `attrs` is initialized and GUID/object values remain live for each call.
        unsafe {
            attrs
                .SetUnknown(&MF_SINK_WRITER_D3D_MANAGER, &dxgi_manager)
                .map_err(|e| {
                    RecordError::EncoderInit(format!("SetUnknown D3D_MANAGER failed: {e}"))
                })?;
            attrs
                .SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)
                .map_err(|e| {
                    RecordError::EncoderInit(format!("SetUINT32 HARDWARE_TRANSFORMS failed: {e}"))
                })?;
            attrs
                .SetUINT32(&MF_LOW_LATENCY, 0)
                .map_err(|e| RecordError::EncoderInit(format!("SetUINT32 LOW_LATENCY failed: {e}")))?;
            attrs
                .SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)
                .map_err(|e| {
                    RecordError::EncoderInit(format!("SetGUID CONTAINERTYPE failed: {e}"))
                })?;
        }

        let gpu_proc = GpuVideoProcessor::new(d3d_device, cfg.width, cfg.height)?;
        let (writer, video_stream, audio_stream) =
            Self::create_and_begin_writer(temp_path, &attrs, cfg)?;
        Ok((writer, video_stream, audio_stream, gpu_proc))
    }

    fn init_cpu(
        temp_path: &Path,
        cfg: VideoEncoderConfig,
    ) -> Result<(IMFSinkWriter, u32, Option<u32>), RecordError> {
        let mut attrs: Option<IMFAttributes> = None;
        // SAFETY: `attrs` is a stack out-pointer.
        unsafe { MFCreateAttributes(&mut attrs, 3) }
            .map_err(|e| RecordError::EncoderInit(format!("MFCreateAttributes failed: {e}")))?;
        let attrs =
            attrs.ok_or_else(|| RecordError::EncoderInit("MFCreateAttributes returned None".into()))?;
        // SAFETY: `attrs` is initialized and GUID values remain live for each call.
        unsafe {
            attrs
                .SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 0)
                .map_err(|e| {
                    RecordError::EncoderInit(format!("SetUINT32 HARDWARE_TRANSFORMS failed: {e}"))
                })?;
            attrs
                .SetUINT32(&MF_LOW_LATENCY, 0)
                .map_err(|e| RecordError::EncoderInit(format!("SetUINT32 LOW_LATENCY failed: {e}")))?;
            attrs
                .SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)
                .map_err(|e| {
                    RecordError::EncoderInit(format!("SetGUID CONTAINERTYPE failed: {e}"))
                })?;
        }

        Self::create_and_begin_writer(temp_path, &attrs, cfg)
    }

    fn create_and_begin_writer(
        temp_path: &Path,
        attrs: &IMFAttributes,
        cfg: VideoEncoderConfig,
    ) -> Result<(IMFSinkWriter, u32, Option<u32>), RecordError> {
        let url = HSTRING::from(temp_path.as_os_str());
        // SAFETY: `url` is a valid null-terminated UTF-16 `HSTRING` and `attrs` is initialized.
        let writer = unsafe { MFCreateSinkWriterFromURL(&url, None, attrs) }.map_err(|e| {
            RecordError::EncoderInit(format!("MFCreateSinkWriterFromURL failed: {e}"))
        })?;

        let video_out = build_h264_output_type(cfg)?;
        let video_in = build_nv12_input_type(cfg)?;
        // SAFETY: `writer`, `video_out`, and `video_in` are valid MF COM interfaces.
        let video_stream = unsafe { writer.AddStream(&video_out) }
            .map_err(|e| RecordError::EncoderInit(format!("AddStream(H264) failed: {e}")))?;
        // SAFETY: `video_stream` was returned by `AddStream`.
        unsafe { writer.SetInputMediaType(video_stream, &video_in, None) }.map_err(|e| {
            RecordError::EncoderInit(format!("SetInputMediaType(NV12) failed: {e}"))
        })?;

        let audio_stream = if cfg.has_audio {
            let audio_out = build_aac_output_type()?;
            let audio_in = build_pcm_input_type()?;
            // SAFETY: `writer`, `audio_out`, and `audio_in` are valid MF COM interfaces.
            let stream = unsafe { writer.AddStream(&audio_out) }
                .map_err(|e| RecordError::EncoderInit(format!("AddStream(AAC) failed: {e}")))?;
            // SAFETY: `stream` was returned by `AddStream`.
            unsafe { writer.SetInputMediaType(stream, &audio_in, None) }.map_err(|e| {
                RecordError::EncoderInit(format!("SetInputMediaType(PCM) failed: {e}"))
            })?;
            Some(stream)
        } else {
            None
        };

        // SAFETY: All streams and input types have been configured before `BeginWriting`.
        unsafe { writer.BeginWriting() }
            .map_err(|e| RecordError::EncoderInit(format!("BeginWriting failed: {e}")))?;

        Ok((writer, video_stream, audio_stream))
    }

    fn try_write_bgra_gpu(
        &mut self,
        tex: &ID3D11Texture2D,
        content_size: (u32, u32),
        timestamp_100ns: i64,
        duration_100ns: i64,
    ) -> Result<(), GpuWriteFailure> {
        let nv12_tex = self
            .gpu_proc
            .as_mut()
            .expect("gpu_proc checked before try_write_bgra_gpu")
            .convert_bgra_to_nv12(tex, content_size)
            .map_err(GpuWriteFailure::PreSubmit)?;

        // SAFETY: `nv12_tex` is a valid single-subresource DXGI texture on `d3d_device`.
        let buf =
            unsafe { MFCreateDXGISurfaceBuffer(&ID3D11Texture2D::IID, &nv12_tex, 0, false) }
                .map_err(|e| {
                    GpuWriteFailure::PreSubmit(RecordError::EncodeFailed(format!(
                        "MFCreateDXGISurfaceBuffer failed: {e}"
                    )))
                })?;

        if let Ok(buf_2d) = buf.cast::<IMF2DBuffer>() {
            // SAFETY: `buf_2d` wraps the newly created NV12 DXGI surface buffer.
            if let Ok(len) = unsafe { buf_2d.GetContiguousLength() } {
                unsafe {
                    let _ = buf.SetCurrentLength(len);
                }
            }
        }

        let sample = prepare_sample(&buf, timestamp_100ns, duration_100ns, "video GPU")
            .map_err(GpuWriteFailure::PreSubmit)?;
        let writer = self.writer.as_ref().ok_or_else(|| {
            GpuWriteFailure::WriteSample(RecordError::EncodeFailed("sink writer is closed".into()))
        })?;
        #[cfg(all(test, feature = "win-integration"))]
        if self.fail_next_gpu_write_sample {
            self.fail_next_gpu_write_sample = false;
            return Err(GpuWriteFailure::WriteSample(RecordError::EncodeFailed(
                "injected GPU WriteSample failure".into(),
            )));
        }
        // SAFETY: `writer` and `sample` are valid MF COM objects and `video_stream` is open.
        unsafe { writer.WriteSample(self.video_stream, &sample) }.map_err(|e| {
            GpuWriteFailure::WriteSample(RecordError::EncodeFailed(format!(
                "video GPU WriteSample failed: {e}"
            )))
        })
    }

    fn write_bgra_cpu(
        &mut self,
        ctx: &ID3D11DeviceContext,
        tex: &ID3D11Texture2D,
        content_size: (u32, u32),
        timestamp_100ns: i64,
        duration_100ns: i64,
    ) -> Result<(), RecordError> {
        let mut src_desc = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: `tex` is a valid `ID3D11Texture2D`.
        unsafe {
            tex.GetDesc(&mut src_desc);
        }
        let clamped_w = content_size.0.min(src_desc.Width);
        let clamped_h = content_size.1.min(src_desc.Height);

        let y_len = (self.cfg.width as usize)
            .checked_mul(self.cfg.height as usize)
            .ok_or_else(|| RecordError::EncodeFailed("NV12 Y-plane size overflow".into()))?;
        let uv_len = (self.cfg.width as usize)
            .checked_mul((self.cfg.height / 2) as usize)
            .ok_or_else(|| RecordError::EncodeFailed("NV12 UV-plane size overflow".into()))?;
        let nv12_len = y_len
            .checked_add(uv_len)
            .ok_or_else(|| RecordError::EncodeFailed("NV12 total size overflow".into()))?;
        let nv12_len_u32 = u32::try_from(nv12_len).map_err(|_| {
            RecordError::EncodeFailed("NV12 frame byte length exceeds u32".into())
        })?;

        // SAFETY: `MFCreateMemoryBuffer` allocates a CPU-accessible MF buffer of `nv12_len_u32`.
        let buf = unsafe { MFCreateMemoryBuffer(nv12_len_u32) }.map_err(|e| {
            RecordError::EncodeFailed(format!("MFCreateMemoryBuffer video failed: {e}"))
        })?;

        {
            let (guard, ptr, max_len) = BufferLockGuard::lock(&buf)?;
            if (max_len as usize) < nv12_len {
                return Err(RecordError::EncodeFailed(
                    "video IMFMediaBuffer smaller than NV12 frame size".into(),
                ));
            }
            // SAFETY: `ptr` is non-null and valid for `nv12_len` bytes while `guard` holds the lock.
            let dst_nv12 = unsafe { std::slice::from_raw_parts_mut(ptr, nv12_len) };

            if clamped_w == 0 || clamped_h == 0 {
                bgra_to_nv12_bt709_cpu(&[], 0, 0, 0, self.cfg.width, self.cfg.height, dst_nv12);
            } else {
                let staging = self.ensure_cpu_staging(src_desc.Width, src_desc.Height, src_desc.Format)?;
                let src_box = D3D11_BOX {
                    left: 0,
                    top: 0,
                    front: 0,
                    right: clamped_w,
                    bottom: clamped_h,
                    back: 1,
                };
                // SAFETY: `src_box` lies strictly inside both `tex` and `staging`.
                unsafe {
                    ctx.CopySubresourceRegion(&staging, 0, 0, 0, 0, tex, 0, Some(&src_box));
                }

                let (_map_guard, mapped) = TextureMapGuard::map_read(ctx, &staging)?;
                if mapped.pData.is_null() {
                    return Err(RecordError::EncodeFailed(
                        "ID3D11DeviceContext::Map returned null pData".into(),
                    ));
                }
                let row_pitch = mapped.RowPitch as usize;
                let min_row_bytes = (clamped_w as usize)
                    .checked_mul(4)
                    .ok_or_else(|| RecordError::EncodeFailed("BGRA row bytes overflow".into()))?;
                if row_pitch < min_row_bytes {
                    return Err(RecordError::EncodeFailed(format!(
                        "mapped staging RowPitch ({row_pitch}) smaller than row bytes ({min_row_bytes})"
                    )));
                }
                let required = (clamped_h as usize - 1)
                    .checked_mul(row_pitch)
                    .and_then(|off| off.checked_add(min_row_bytes))
                    .ok_or_else(|| {
                        RecordError::EncodeFailed("mapped BGRA slice size overflow".into())
                    })?;
                // SAFETY: `mapped.pData` is non-null and valid for `required` bytes until `_map_guard` drops.
                let bgra = unsafe { std::slice::from_raw_parts(mapped.pData.cast::<u8>(), required) };
                bgra_to_nv12_bt709_cpu(
                    bgra,
                    clamped_w,
                    clamped_h,
                    row_pitch,
                    self.cfg.width,
                    self.cfg.height,
                    dst_nv12,
                );
            }

            guard.unlock()?;
        }

        // SAFETY: `buf` is unlocked and holds one complete NV12 frame.
        unsafe { buf.SetCurrentLength(nv12_len_u32) }.map_err(|e| {
            RecordError::EncodeFailed(format!("video SetCurrentLength failed: {e}"))
        })?;

        let writer = self
            .writer
            .as_ref()
            .ok_or_else(|| RecordError::EncodeFailed("sink writer is closed".into()))?;
        #[cfg(all(test, feature = "win-integration"))]
        if self.fail_next_gpu_write_sample {
            self.fail_next_gpu_write_sample = false;
            return Err(RecordError::EncodeFailed(
                "injected GPU WriteSample failure".into(),
            ));
        }
        submit_sample(
            writer,
            self.video_stream,
            &buf,
            timestamp_100ns,
            duration_100ns,
            "video CPU",
        )
    }

    fn ensure_cpu_staging(
        &mut self,
        width: u32,
        height: u32,
        format: DXGI_FORMAT,
    ) -> Result<ID3D11Texture2D, RecordError> {
        let recreate = match &self.cpu_staging {
            Some(s) => s.width < width || s.height < height || s.format != format,
            None => true,
        };
        if recreate {
            let desc = D3D11_TEXTURE2D_DESC {
                Width: width,
                Height: height,
                MipLevels: 1,
                ArraySize: 1,
                Format: format,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_STAGING,
                BindFlags: 0,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                MiscFlags: 0,
            };
            let mut tex = None;
            // SAFETY: `desc` is valid and `tex` is a stack out-pointer.
            unsafe { self.d3d_device.CreateTexture2D(&desc, None, Some(&mut tex)) }.map_err(
                |e| RecordError::EncodeFailed(format!("CreateTexture2D staging failed: {e}")),
            )?;
            let tex = tex.ok_or_else(|| {
                RecordError::EncodeFailed("CreateTexture2D staging returned None".into())
            })?;
            self.cpu_staging = Some(CpuStagingTexture {
                width,
                height,
                format,
                tex,
            });
        }

        Ok(self
            .cpu_staging
            .as_ref()
            .expect("cpu_staging just initialized")
            .tex
            .clone())
    }
}

fn prepare_sample(
    buf: &IMFMediaBuffer,
    timestamp_100ns: i64,
    duration_100ns: i64,
    label: &str,
) -> Result<windows::Win32::Media::MediaFoundation::IMFSample, RecordError> {
    // SAFETY: `buf` and `sample` are valid MF COM objects.
    let sample = unsafe { MFCreateSample() }
        .map_err(|e| RecordError::EncodeFailed(format!("MFCreateSample {label} failed: {e}")))?;
    unsafe {
        sample.AddBuffer(buf).map_err(|e| {
            RecordError::EncodeFailed(format!("{label} AddBuffer failed: {e}"))
        })?;
        sample.SetSampleTime(timestamp_100ns).map_err(|e| {
            RecordError::EncodeFailed(format!("{label} SetSampleTime failed: {e}"))
        })?;
        sample.SetSampleDuration(duration_100ns).map_err(|e| {
            RecordError::EncodeFailed(format!("{label} SetSampleDuration failed: {e}"))
        })?;
    }
    Ok(sample)
}

fn submit_sample(
    writer: &IMFSinkWriter,
    stream_index: u32,
    buf: &IMFMediaBuffer,
    timestamp_100ns: i64,
    duration_100ns: i64,
    label: &str,
) -> Result<(), RecordError> {
    let sample = prepare_sample(buf, timestamp_100ns, duration_100ns, label)?;
    // SAFETY: `writer` is open for writing and `sample` is prepared.
    unsafe { writer.WriteSample(stream_index, &sample) }.map_err(|e| {
        RecordError::EncodeFailed(format!("{label} WriteSample failed: {e}"))
    })
}

#[inline]
fn pack_u32_pair(high: u32, low: u32) -> u64 {
    ((high as u64) << 32) | (low as u64)
}

fn build_base_video_type(
    subtype: &GUID,
    cfg: VideoEncoderConfig,
    label: &str,
) -> Result<IMFMediaType, RecordError> {
    // SAFETY: `MFCreateMediaType` is safe after `MFStartup`, and GUIDs are valid static refs.
    let mt = unsafe { MFCreateMediaType() }.map_err(|e| {
        RecordError::EncoderInit(format!("MFCreateMediaType {label} failed: {e}"))
    })?;
    unsafe {
        mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
            .map_err(|e| RecordError::EncoderInit(format!("{label} MAJOR_TYPE failed: {e}")))?;
        mt.SetGUID(&MF_MT_SUBTYPE, subtype)
            .map_err(|e| RecordError::EncoderInit(format!("{label} SUBTYPE failed: {e}")))?;
        mt.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)
            .map_err(|e| {
                RecordError::EncoderInit(format!("{label} INTERLACE_MODE failed: {e}"))
            })?;
        mt.SetUINT64(&MF_MT_FRAME_SIZE, pack_u32_pair(cfg.width, cfg.height))
            .map_err(|e| RecordError::EncoderInit(format!("{label} FRAME_SIZE failed: {e}")))?;
        mt.SetUINT64(&MF_MT_FRAME_RATE, pack_u32_pair(cfg.fps, 1))
            .map_err(|e| RecordError::EncoderInit(format!("{label} FRAME_RATE failed: {e}")))?;
        mt.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack_u32_pair(1, 1))
            .map_err(|e| RecordError::EncoderInit(format!("{label} PAR failed: {e}")))?;
        mt.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32)
            .map_err(|e| RecordError::EncoderInit(format!("{label} PRIMARIES failed: {e}")))?;
        mt.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)
            .map_err(|e| RecordError::EncoderInit(format!("{label} TRANSFER failed: {e}")))?;
        mt.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)
            .map_err(|e| RecordError::EncoderInit(format!("{label} YUV_MATRIX failed: {e}")))?;
        mt.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)
            .map_err(|e| {
                RecordError::EncoderInit(format!("{label} NOMINAL_RANGE failed: {e}"))
            })?;
    }
    Ok(mt)
}

fn build_h264_output_type(cfg: VideoEncoderConfig) -> Result<IMFMediaType, RecordError> {
    let mt = build_base_video_type(&MFVideoFormat_H264, cfg, "H264")?;
    // SAFETY: `mt` is a valid video `IMFMediaType`.
    unsafe {
        mt.SetUINT32(&MF_MT_AVG_BITRATE, cfg.bitrate)
            .map_err(|e| RecordError::EncoderInit(format!("H264 AVG_BITRATE failed: {e}")))?;
        mt.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High.0 as u32)
            .map_err(|e| RecordError::EncoderInit(format!("H264 PROFILE failed: {e}")))?;
    }
    Ok(mt)
}

fn build_nv12_input_type(cfg: VideoEncoderConfig) -> Result<IMFMediaType, RecordError> {
    let mt = build_base_video_type(&MFVideoFormat_NV12, cfg, "NV12")?;
    // SAFETY: `mt` is a valid video `IMFMediaType`.
    unsafe {
        mt.SetUINT32(&MF_MT_DEFAULT_STRIDE, cfg.width)
            .map_err(|e| RecordError::EncoderInit(format!("NV12 DEFAULT_STRIDE failed: {e}")))?;
    }
    Ok(mt)
}

fn build_base_audio_type(
    subtype: &GUID,
    avg_bytes_per_sec: u32,
    label: &str,
) -> Result<IMFMediaType, RecordError> {
    // SAFETY: `MFCreateMediaType` is safe after `MFStartup`, and `subtype` is a static GUID.
    let mt = unsafe { MFCreateMediaType() }.map_err(|e| {
        RecordError::EncoderInit(format!("MFCreateMediaType {label} failed: {e}"))
    })?;
    unsafe {
        mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)
            .map_err(|e| RecordError::EncoderInit(format!("{label} MAJOR_TYPE failed: {e}")))?;
        mt.SetGUID(&MF_MT_SUBTYPE, subtype)
            .map_err(|e| RecordError::EncoderInit(format!("{label} SUBTYPE failed: {e}")))?;
        mt.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, AUDIO_SAMPLE_RATE)
            .map_err(|e| RecordError::EncoderInit(format!("{label} SAMPLE_RATE failed: {e}")))?;
        mt.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, AUDIO_CHANNELS)
            .map_err(|e| RecordError::EncoderInit(format!("{label} CHANNELS failed: {e}")))?;
        mt.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, AUDIO_BITS_PER_SAMPLE)
            .map_err(|e| RecordError::EncoderInit(format!("{label} BPS failed: {e}")))?;
        mt.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, avg_bytes_per_sec)
            .map_err(|e| RecordError::EncoderInit(format!("{label} AVG_BYTES failed: {e}")))?;
    }
    Ok(mt)
}

fn build_aac_output_type() -> Result<IMFMediaType, RecordError> {
    let mt = build_base_audio_type(&MFAudioFormat_AAC, AUDIO_AAC_AVG_BYTES_PER_SEC, "AAC")?;
    // SAFETY: `mt` is a valid audio `IMFMediaType`.
    unsafe {
        mt.SetUINT32(&MF_MT_AAC_PAYLOAD_TYPE, 0)
            .map_err(|e| RecordError::EncoderInit(format!("AAC PAYLOAD_TYPE failed: {e}")))?;
    }
    Ok(mt)
}

fn build_pcm_input_type() -> Result<IMFMediaType, RecordError> {
    let mt = build_base_audio_type(&MFAudioFormat_PCM, AUDIO_PCM_AVG_BYTES_PER_SEC, "PCM")?;
    // SAFETY: `mt` is a valid audio `IMFMediaType`.
    unsafe {
        mt.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, AUDIO_BLOCK_ALIGN)
            .map_err(|e| RecordError::EncoderInit(format!("PCM BLOCK_ALIGN failed: {e}")))?;
    }
    Ok(mt)
}

#[cfg(all(test, feature = "win-integration"))]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};
    use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
    use windows::Win32::Graphics::Direct3D::{
        D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_11_0,
        D3D_FEATURE_LEVEL_11_1,
    };
    use windows::Win32::Graphics::Direct3D11::{
        D3D11CreateDevice, D3D11_BIND_SHADER_RESOURCE, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
        D3D11_SDK_VERSION, D3D11_SUBRESOURCE_DATA, D3D11_USAGE_DEFAULT,
    };
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
    use windows::Win32::Media::MediaFoundation::{
        MFCreateSourceReaderFromURL, MFShutdown, MFStartup, MF_SOURCE_READER_FIRST_AUDIO_STREAM,
        MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_VERSION, MFSTARTUP_NOSOCKET,
    };
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

    struct ComMtaGuard {
        should_uninit: bool,
    }

    impl ComMtaGuard {
        fn init() -> Self {
            let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            if hr.is_ok() {
                Self {
                    should_uninit: true,
                }
            } else if hr == RPC_E_CHANGED_MODE {
                Self {
                    should_uninit: false,
                }
            } else {
                panic!("CoInitializeEx failed: {hr:?}");
            }
        }
    }

    impl Drop for ComMtaGuard {
        fn drop(&mut self) {
            if self.should_uninit {
                unsafe {
                    CoUninitialize();
                }
            }
        }
    }

    struct MfStartupGuard;

    impl MfStartupGuard {
        fn init() -> Self {
            unsafe {
                MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).expect("MFStartup should succeed");
            }
            Self
        }
    }

    impl Drop for MfStartupGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = MFShutdown();
            }
        }
    }

    struct TempFileCleanup(PathBuf);

    impl Drop for TempFileCleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    fn unique_temp_mp4(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system time after unix epoch")
            .as_nanos();
        std::env::temp_dir().join(format!(
            "sharestage-record-mf-{name}-{}-{nanos}.mp4",
            std::process::id()
        ))
    }

    fn create_test_d3d_device() -> (ID3D11Device, ID3D11DeviceContext) {
        let levels = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0];
        for driver in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
            let mut dev = None;
            let mut ctx = None;
            let res = unsafe {
                D3D11CreateDevice(
                    None,
                    driver,
                    Default::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    Some(&levels),
                    D3D11_SDK_VERSION,
                    Some(&mut dev),
                    None,
                    Some(&mut ctx),
                )
            };
            if res.is_ok() {
                if let (Some(d), Some(c)) = (dev, ctx) {
                    return (d, c);
                }
            }
        }
        panic!("failed to create hardware or WARP D3D11 device");
    }

    fn create_bgra_texture(
        device: &ID3D11Device,
        w: u32,
        h: u32,
        b: u8,
        g: u8,
        r: u8,
    ) -> ID3D11Texture2D {
        let mut pixels = Vec::with_capacity((w as usize) * (h as usize) * 4);
        for _ in 0..(w as usize * h as usize) {
            pixels.extend_from_slice(&[b, g, r, 255]);
        }
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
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
        let init_data = D3D11_SUBRESOURCE_DATA {
            pSysMem: pixels.as_ptr().cast(),
            SysMemPitch: w * 4,
            SysMemSlicePitch: w * h * 4,
        };
        let mut tex = None;
        unsafe {
            device
                .CreateTexture2D(&desc, Some(&init_data), Some(&mut tex))
                .expect("CreateTexture2D BGRA should succeed");
        }
        tex.expect("CreateTexture2D returned None")
    }

    #[test]
    fn mf_encoder_writes_valid_h264_aac_mp4_readable_by_source_reader_across_resize() {
        let _com = ComMtaGuard::init();
        let _mf = MfStartupGuard::init();
        let (device, ctx) = create_test_d3d_device();

        let path = unique_temp_mp4("h264-aac-resize");
        let _cleanup = TempFileCleanup(path.clone());

        let cfg = VideoEncoderConfig {
            width: 320,
            height: 180,
            fps: 60,
            bitrate: 1_500_000,
            has_audio: true,
        };
        let mut encoder = MfEncoder::create(&path, &device, cfg).expect("MfEncoder::create");
        let initial_gpu = encoder.is_gpu_active();

        let tex_full = create_bgra_texture(&device, 320, 180, 255, 0, 0);
        let tex_resized = create_bgra_texture(&device, 200, 180, 0, 0, 255);
        let frame_dur = 10_000_000i64 / 60;
        let silence_20ms = vec![0i16; 1920];

        let mut audio_ts = 0i64;
        for i in 0..10i64 {
            encoder
                .write_bgra_texture(&ctx, &tex_full, (320, 180), i * frame_dur, frame_dur)
                .expect("write_bgra_texture 320x180 should succeed");
            encoder
                .write_audio_pcm_i16(&silence_20ms, audio_ts)
                .expect("write_audio_pcm_i16 should succeed");
            audio_ts += 200_000;
        }

        for i in 10..15i64 {
            encoder
                .write_bgra_texture(&ctx, &tex_resized, (200, 180), i * frame_dur, frame_dur)
                .expect("write_bgra_texture resized 200x180 should succeed");
            encoder
                .write_audio_pcm_i16(&silence_20ms, audio_ts)
                .expect("write_audio_pcm_i16 should succeed");
            audio_ts += 200_000;
        }

        let end_gpu = encoder.is_gpu_active();
        eprintln!("mf_encoder integration path: initial_gpu={initial_gpu}, end_gpu={end_gpu}");

        assert_eq!(encoder.video_frame_count(), 15);
        let finalized_count = encoder.finalize().expect("finalize should succeed");
        assert_eq!(finalized_count, 15);

        let meta = std::fs::metadata(&path).expect("output mp4 metadata");
        assert!(meta.len() > 0, "output mp4 must be non-empty");

        let url = HSTRING::from(path.as_os_str());
        let reader = unsafe { MFCreateSourceReaderFromURL(&url, None) }
            .expect("MFCreateSourceReaderFromURL should open output mp4");

        let video_type = unsafe {
            reader.GetNativeMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, 0)
        }
        .expect("video stream native media type");
        let video_subtype =
            unsafe { video_type.GetGUID(&MF_MT_SUBTYPE) }.expect("video MF_MT_SUBTYPE");
        assert_eq!(video_subtype, MFVideoFormat_H264);
        let packed_size =
            unsafe { video_type.GetUINT64(&MF_MT_FRAME_SIZE) }.expect("video MF_MT_FRAME_SIZE");
        let out_w = (packed_size >> 32) as u32;
        let out_h = (packed_size & 0xFFFF_FFFF) as u32;
        assert_eq!((out_w, out_h), (320, 180));

        let audio_type = unsafe {
            reader.GetNativeMediaType(MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32, 0)
        }
        .expect("audio stream native media type");
        let audio_subtype =
            unsafe { audio_type.GetGUID(&MF_MT_SUBTYPE) }.expect("audio MF_MT_SUBTYPE");
        assert_eq!(audio_subtype, MFAudioFormat_AAC);

        let mut stream_idx = 0u32;
        let mut flags = 0u32;
        let mut ts = 0i64;
        let mut sample = None;
        unsafe {
            reader.ReadSample(
                MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32,
                0,
                Some(&mut stream_idx),
                Some(&mut flags),
                Some(&mut ts),
                Some(&mut sample),
            )
        }
        .expect("ReadSample video should succeed");
        assert!(sample.is_some(), "MP4 must contain readable video sample");
    }

    #[test]
    fn mf_encoder_zero_frames_finalize_returns_zero_cleanly() {
        let _com = ComMtaGuard::init();
        let _mf = MfStartupGuard::init();
        let (device, _ctx) = create_test_d3d_device();

        let path = unique_temp_mp4("zero-frames");
        let _cleanup = TempFileCleanup(path.clone());

        let cfg = VideoEncoderConfig {
            width: 320,
            height: 180,
            fps: 60,
            bitrate: 1_500_000,
            has_audio: true,
        };
        let encoder = MfEncoder::create(&path, &device, cfg).expect("MfEncoder::create");
        assert_eq!(encoder.video_frame_count(), 0);
        let finalized = encoder
            .finalize()
            .expect("zero-frame finalize should return Ok(0)");
        assert_eq!(finalized, 0);
    }

    #[test]
    fn mf_encoder_cpu_fallback_encodes_valid_h264_mp4_across_resize_and_clamp() {
        let _com = ComMtaGuard::init();
        let _mf = MfStartupGuard::init();

        // WARP device forces automatic CPU fallback since WARP lacks ID3D11VideoDevice.
        let levels = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0];
        let mut dev = None;
        let mut ctx = None;
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_WARP,
                Default::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&levels),
                D3D11_SDK_VERSION,
                Some(&mut dev),
                None,
                Some(&mut ctx),
            )
            .expect("WARP D3D11CreateDevice");
        }
        let (device, ctx) = (dev.unwrap(), ctx.unwrap());

        let path = unique_temp_mp4("cpu-fallback");
        let _cleanup = TempFileCleanup(path.clone());

        let cfg = VideoEncoderConfig {
            width: 320,
            height: 180,
            fps: 60,
            bitrate: 1_500_000,
            has_audio: false,
        };
        let mut encoder = MfEncoder::create(&path, &device, cfg).expect("CPU fallback create");
        assert!(
            !encoder.is_gpu_active(),
            "WARP device should automatically fall back to CPU path"
        );

        let tex_full = create_bgra_texture(&device, 320, 180, 0, 255, 0);
        let tex_small = create_bgra_texture(&device, 200, 180, 0, 0, 255);
        let dur = 10_000_000i64 / 60;

        // Normal, over-sized content_size (must clamp cleanly), and zero content_size (black frame)
        encoder
            .write_bgra_texture(&ctx, &tex_full, (320, 180), 0, dur)
            .expect("CPU frame 0");
        encoder
            .write_bgra_texture(&ctx, &tex_small, (500, 500), dur, dur)
            .expect("CPU clamped resized frame 1");
        encoder
            .write_bgra_texture(&ctx, &tex_small, (0, 0), 2 * dur, dur)
            .expect("CPU zero-content frame 2");
        encoder
            .write_audio_pcm_i16(&[123, -123], 0)
            .expect("has_audio=false should no-op cleanly");

        assert_eq!(encoder.finalize().expect("CPU finalize"), 3);
        let meta = std::fs::metadata(&path).expect("CPU output metadata");
        assert!(meta.len() > 0);

        let url = HSTRING::from(path.as_os_str());
        let reader = unsafe { MFCreateSourceReaderFromURL(&url, None) }
            .expect("SourceReader should open CPU fallback MP4");
        let video_type = unsafe {
            reader.GetNativeMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, 0)
        }
        .expect("CPU video native type");
        assert_eq!(
            unsafe { video_type.GetGUID(&MF_MT_SUBTYPE) }.unwrap(),
            MFVideoFormat_H264
        );
    }

    #[test]
    fn mf_encoder_first_frame_gpu_fallback_reopens_cpu_writer_and_writes_valid_mp4() {
        let _com = ComMtaGuard::init();
        let _mf = MfStartupGuard::init();
        let (device, ctx) = create_test_d3d_device();

        let path = unique_temp_mp4("gpu-first-frame-fallback");
        let _cleanup = TempFileCleanup(path.clone());

        let cfg = VideoEncoderConfig {
            width: 320,
            height: 180,
            fps: 60,
            bitrate: 1_500_000,
            has_audio: true,
        };
        let mut encoder = MfEncoder::create(&path, &device, cfg).expect("MfEncoder::create");
        encoder.inject_next_gpu_convert_failure();

        let tex_full = create_bgra_texture(&device, 320, 180, 255, 0, 0);
        let tex_resized = create_bgra_texture(&device, 200, 180, 0, 0, 255);
        let dur = 10_000_000i64 / 60;
        let silence_20ms = vec![0i16; 1920];

        let mut audio_ts = 0i64;
        for i in 0..5i64 {
            encoder
                .write_bgra_texture(&ctx, &tex_full, (320, 180), i * dur, dur)
                .expect("first-frame fallback frame should succeed");
            encoder
                .write_audio_pcm_i16(&silence_20ms, audio_ts)
                .expect("audio after fallback should succeed");
            audio_ts += 200_000;
        }
        for i in 5..10i64 {
            encoder
                .write_bgra_texture(&ctx, &tex_resized, (200, 180), i * dur, dur)
                .expect("resized CPU frame after fallback should succeed");
            encoder
                .write_audio_pcm_i16(&silence_20ms, audio_ts)
                .expect("audio after resize should succeed");
            audio_ts += 200_000;
        }

        assert!(
            !encoder.is_gpu_active(),
            "first-frame GPU failure should switch encoder to CPU path"
        );
        assert_eq!(encoder.finalize().expect("finalize should succeed"), 10);

        let url = HSTRING::from(path.as_os_str());
        let reader = unsafe { MFCreateSourceReaderFromURL(&url, None) }
            .expect("SourceReader should open first-frame fallback MP4");
        let video_type = unsafe {
            reader.GetNativeMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, 0)
        }
        .expect("video native type");
        assert_eq!(
            unsafe { video_type.GetGUID(&MF_MT_SUBTYPE) }.unwrap(),
            MFVideoFormat_H264
        );
        let audio_type = unsafe {
            reader.GetNativeMediaType(MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32, 0)
        }
        .expect("audio native type");
        assert_eq!(
            unsafe { audio_type.GetGUID(&MF_MT_SUBTYPE) }.unwrap(),
            MFAudioFormat_AAC
        );
    }

    #[test]
    fn mf_encoder_mid_stream_gpu_convert_failure_falls_back_to_cpu_into_existing_writer() {
        let _com = ComMtaGuard::init();
        let _mf = MfStartupGuard::init();
        let (device, ctx) = create_test_d3d_device();

        let path = unique_temp_mp4("gpu-mid-stream-fallback");
        let _cleanup = TempFileCleanup(path.clone());

        let cfg = VideoEncoderConfig {
            width: 320,
            height: 180,
            fps: 60,
            bitrate: 1_500_000,
            has_audio: true,
        };
        let mut encoder = MfEncoder::create(&path, &device, cfg).expect("MfEncoder::create");
        let tex_full = create_bgra_texture(&device, 320, 180, 0, 255, 0);
        let tex_resized = create_bgra_texture(&device, 200, 180, 0, 0, 255);
        let dur = 10_000_000i64 / 60;
        let silence_20ms = vec![0i16; 1920];

        let mut audio_ts = 0i64;
        for i in 0..5i64 {
            encoder
                .write_bgra_texture(&ctx, &tex_full, (320, 180), i * dur, dur)
                .expect("initial GPU frames should succeed");
            encoder
                .write_audio_pcm_i16(&silence_20ms, audio_ts)
                .expect("initial audio should succeed");
            audio_ts += 200_000;
        }

        // Simulate mid-stream GpuVideoProcessor failure after frames and audio are committed.
        encoder.inject_next_gpu_convert_failure();
        for i in 5..10i64 {
            encoder
                .write_bgra_texture(&ctx, &tex_resized, (200, 180), i * dur, dur)
                .expect("mid-stream CPU fallback frame into existing writer should succeed");
            encoder
                .write_audio_pcm_i16(&silence_20ms, audio_ts)
                .expect("audio after mid-stream fallback should succeed");
            audio_ts += 200_000;
        }

        assert!(
            !encoder.is_gpu_active(),
            "mid-stream gpu_proc failure should disable GPU path"
        );
        assert_eq!(encoder.finalize().expect("finalize should succeed"), 10);

        let url = HSTRING::from(path.as_os_str());
        let reader = unsafe { MFCreateSourceReaderFromURL(&url, None) }
            .expect("SourceReader should open mid-stream fallback MP4");
        let video_type = unsafe {
            reader.GetNativeMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, 0)
        }
        .expect("video native type");
        assert_eq!(
            unsafe { video_type.GetGUID(&MF_MT_SUBTYPE) }.unwrap(),
            MFVideoFormat_H264
        );
        let audio_type = unsafe {
            reader.GetNativeMediaType(MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32, 0)
        }
        .expect("audio native type");
        assert_eq!(
            unsafe { audio_type.GetGUID(&MF_MT_SUBTYPE) }.unwrap(),
            MFAudioFormat_AAC
        );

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
        .expect("ReadSample video after mid-stream fallback");
        assert!(sample.is_some(), "MP4 must contain readable video sample");
    }

    #[test]
    fn mf_encoder_mid_stream_gpu_write_sample_failure_propagates_error() {
        let _com = ComMtaGuard::init();
        let _mf = MfStartupGuard::init();
        let (device, ctx) = create_test_d3d_device();

        let path = unique_temp_mp4("gpu-mid-stream-writesample-err");
        let _cleanup = TempFileCleanup(path.clone());

        let cfg = VideoEncoderConfig {
            width: 320,
            height: 180,
            fps: 60,
            bitrate: 1_500_000,
            has_audio: false,
        };
        let mut encoder = MfEncoder::create(&path, &device, cfg).expect("MfEncoder::create");
        if !encoder.is_gpu_active() {
            return;
        }

        let tex = create_bgra_texture(&device, 320, 180, 0, 255, 0);
        let dur = 10_000_000i64 / 60;
        encoder
            .write_bgra_texture(&ctx, &tex, (320, 180), 0, dur)
            .expect("frame 0 GPU should succeed");

        encoder.inject_next_gpu_write_sample_failure();
        let res = encoder.write_bgra_texture(&ctx, &tex, (320, 180), dur, dur);
        assert!(
            matches!(res, Err(RecordError::EncodeFailed(_))),
            "mid-stream WriteSample failure must propagate instead of masking: {res:?}"
        );
    }
}
