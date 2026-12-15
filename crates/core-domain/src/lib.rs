pub mod layout;
pub mod types;

pub use layout::{compute_aspect_fit, compute_split_layout, RectF, SplitLayout, SplitRatio};
pub use types::{compute_title_hash, MonitorInfo, SinkTarget, WindowId, WindowInfo};
