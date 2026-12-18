mod audio;
pub mod encoder;
pub mod gate;
pub mod geometry;
pub mod mixer;
pub mod naming;
pub mod recorder;
mod video_proc;
mod wgc_source;

pub use encoder::{MfEncoder, VideoEncoderConfig};
pub use gate::RecordGate;
pub use geometry::{compute_record_canvas, fit_frame_in_canvas, select_video_bitrate};
pub use mixer::{mix_stereo_i16, AudioRingBuffer};
pub use naming::{
    allocate_recording_paths, resolve_output_dir, sanitize_app_label, RecordingPaths,
};
pub use recorder::{
    query_qpc_100ns, ActiveRecorder, AudioWarningKind, RecorderEvent, RecorderOptions,
};

#[derive(Debug, thiserror::Error)]
pub enum RecordError {
    #[error("Windows 10 version 1903 or newer is required for recording")]
    UnsupportedOs,
    #[error("access denied: target window belongs to an elevated process")]
    AccessDeniedElevated,
    #[error("device initialization failed: {0}")]
    DeviceInit(String),
    #[error("capture initialization failed: {0}")]
    CaptureInit(String),
    #[error("encoder initialization failed: {0}")]
    EncoderInit(String),
    #[error("encoding failed: {0}")]
    EncodeFailed(String),
    #[error("recording finalization failed: {0}")]
    FinalizeFailed(String),
    #[error("recording produced zero video frames")]
    ZeroFrames,
}
