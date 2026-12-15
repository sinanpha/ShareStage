pub mod gate;
pub mod manager;
pub mod slot;

pub use gate::FrameGate;
pub use manager::{WgcCaptureManager, WgcError};
pub use slot::{CapturedFrame, LatestFrameSlot};
