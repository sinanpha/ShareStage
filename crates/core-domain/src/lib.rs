pub mod config;
pub mod layout;
pub mod privacy;
pub mod types;

pub use config::{
    load_config_or_default, save_config_atomic, AppConfig, ConfigError, GeneralConfig,
    HotkeysConfig, NamedRegexRule, PrivacyConfig, StageConfig,
};
pub use layout::{compute_aspect_fit, compute_split_layout, RectF, SplitLayout, SplitRatio};
pub use privacy::{PrivacyDecision, PrivacyRuleEngine, RuleCompileWarning, RuleId, TemporaryGrant};
pub use types::{compute_title_hash, MonitorInfo, SinkTarget, WindowId, WindowInfo};
