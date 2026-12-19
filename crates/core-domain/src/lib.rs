pub mod config;
pub mod layout;
pub mod privacy;
pub mod record_state;
pub mod state;
pub mod telemetry;
pub mod types;

pub use config::{
    load_config_or_default, preserve_unreadable_config, save_config_atomic, AppConfig, ConfigError,
    GeneralConfig, HotkeysConfig, NamedRegexRule, PrivacyConfig, RecordingConfig, StageConfig,
    UnlockedApp, PILL_POSITION_AUTO,
};
pub use layout::{
    compute_aspect_fit, compute_crop_or_fit, compute_split_layout, crops_instead_of_shrinking,
    RectF, SplitLayout, SplitRatio, CROP_FILL_MIN_SCALE,
};
pub use privacy::{PrivacyDecision, PrivacyRuleEngine, RuleCompileWarning, RuleId, TemporaryGrant};
pub use record_state::{RecordEffect, RecordEvent, RecordMachine, RecordState, RecordTarget};
pub use state::{
    LiveLayout, SlotFeed, SlotId, SlotState, StageEffect, StageEvent, StageMachine, StageState,
};
pub use telemetry::PiiSafeWindowLog;
pub use types::{compute_title_hash, MonitorInfo, SinkTarget, WindowId, WindowInfo};
