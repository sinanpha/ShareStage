use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static TMP_FILE_SEQ: AtomicU64 = AtomicU64::new(0);

/// A user-defined regular expression rule with a display label for privacy blocking.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NamedRegexRule {
    pub label: String,
    pub pattern: String,
}

/// An app the user unlocked from a privacy rule in the Quick Switcher. `rule` is the
/// matched rule's label, so a different rule matching later still blocks the app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnlockedApp {
    pub process: String,
    pub rule: String,
}

/// Sentinel for `GeneralConfig::pill_position`: "not placed yet", the bar starts in the
/// bottom-right corner of the work area.
pub const PILL_POSITION_AUTO: [i32; 2] = [i32::MIN, i32::MIN];

/// The position older versions saved as their default; treated as "not placed yet".
const OLD_DEFAULT_PILL_POSITION: [i32; 2] = [760, 12];

/// General application behavior and output defaults.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralConfig {
    pub start_with_windows: bool,
    pub auto_attach_hdmi: bool,
    pub preferred_hdmi_device: String,
    pub teams_stage_resolution: String,
    pub pill_position: [i32; 2],
    pub pill_pinned: bool,
    /// Opacity of the floating bar in percent (the expanded window stays opaque).
    pub pill_opacity: u8,
    /// UI language: `"auto"` (the Windows display language), `"vi"` or `"en"`.
    pub language: String,
}

impl GeneralConfig {
    /// True when the user never placed the bar (new default or the old default position).
    pub fn pill_position_is_auto(&self) -> bool {
        self.pill_position == PILL_POSITION_AUTO || self.pill_position == OLD_DEFAULT_PILL_POSITION
    }
}

impl Default for GeneralConfig {
    fn default() -> Self {
        Self {
            start_with_windows: false,
            auto_attach_hdmi: true,
            preferred_hdmi_device: String::new(),
            teams_stage_resolution: "native".to_string(),
            pill_position: PILL_POSITION_AUTO,
            pill_pinned: true,
            pill_opacity: 85,
            language: "auto".to_string(),
        }
    }
}

/// Stage presentation and curtain defaults.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StageConfig {
    pub default_split_ratio: f32,
    pub show_cursor_when_live: bool,
    pub smart_cursor_privacy: bool,
    pub curtain_style: String,
    pub curtain_message: String,
}

impl Default for StageConfig {
    fn default() -> Self {
        Self {
            default_split_ratio: 0.5,
            show_cursor_when_live: true,
            smart_cursor_privacy: true,
            curtain_style: "midnight".to_string(),
            curtain_message: "Đang chuẩn bị nội dung trình chiếu".to_string(),
        }
    }
}

/// Privacy shield behavior and fail-closed blocklists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PrivacyConfig {
    pub auto_shield_on_title_change: bool,
    pub auto_resume_after_shield: bool,
    pub auto_resume_delay_ms: u64,
    pub hide_hud_from_capture: bool,
    pub blocked_processes: Vec<String>,
    pub blocked_title_regexes: Vec<NamedRegexRule>,
    /// Apps (process names, lower case) hidden from the Quick Switcher's safe list with "Ẩn".
    pub switcher_hidden_apps: Vec<String>,
    /// Apps unlocked into the Quick Switcher's safe list with "Mở khóa tạm".
    pub switcher_unlocked_apps: Vec<UnlockedApp>,
    /// Whether the Quick Switcher's "Đã khóa riêng tư" section is expanded.
    pub switcher_show_blocked: bool,
}

pub(crate) const DEFAULT_BLOCKED_PROCESSES: &[&str] = &[
    "zalo.exe",
    "telegram.exe",
    "whatsapp.exe",
    "signal.exe",
    "viber.exe",
    "1password.exe",
    "keepassxc.exe",
    "bitwarden.exe",
    "enpass.exe",
    "olk.exe",
    "outlook.exe",
    "thunderbird.exe",
];

impl Default for PrivacyConfig {
    fn default() -> Self {
        Self {
            auto_shield_on_title_change: true,
            auto_resume_after_shield: false,
            auto_resume_delay_ms: 1500,
            hide_hud_from_capture: true,
            blocked_processes: DEFAULT_BLOCKED_PROCESSES
                .iter()
                .map(|proc_name| (*proc_name).to_string())
                .collect(),
            blocked_title_regexes: Vec::new(),
            switcher_hidden_apps: Vec::new(),
            switcher_unlocked_apps: Vec::new(),
            switcher_show_blocked: true,
        }
    }
}

/// Global keyboard shortcut bindings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HotkeysConfig {
    pub quick_switcher: String,
    pub toggle_freeze: String,
    pub toggle_curtain: String,
    pub toggle_hdmi: String,
    pub toggle_teams_stage: String,
    pub toggle_split: String,
    pub resume_shield: String,
    pub toggle_record: String,
}

impl Default for HotkeysConfig {
    fn default() -> Self {
        Self {
            quick_switcher: "Ctrl+Alt+Space".to_string(),
            toggle_freeze: "Ctrl+Alt+F".to_string(),
            toggle_curtain: "Ctrl+Alt+B".to_string(),
            toggle_hdmi: "Ctrl+Alt+P".to_string(),
            toggle_teams_stage: "Ctrl+Alt+T".to_string(),
            toggle_split: "Ctrl+Alt+S".to_string(),
            resume_shield: "Ctrl+Alt+R".to_string(),
            toggle_record: "Ctrl+Alt+V".to_string(),
        }
    }
}

/// Window recording output and capture defaults.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RecordingConfig {
    pub output_dir: String,
    pub capture_app_audio: bool,
    pub capture_mic: bool,
    pub fps: u32,
    /// Chain recording: clicking another window switches the running recording to it.
    pub chain_mode: bool,
}

impl Default for RecordingConfig {
    fn default() -> Self {
        Self {
            output_dir: String::new(),
            capture_app_audio: true,
            capture_mic: false,
            fps: 60,
            chain_mode: false,
        }
    }
}

impl RecordingConfig {
    /// Returns the recording frame rate clamped to the supported `15..=60` fps range.
    pub fn effective_fps(&self) -> u32 {
        self.fps.clamp(15, 60)
    }
}

/// Top-level ShareStage application configuration (`config.toml`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub schema_version: u32,
    pub general: GeneralConfig,
    pub stage: StageConfig,
    pub privacy: PrivacyConfig,
    pub hotkeys: HotkeysConfig,
    pub recording: RecordingConfig,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            schema_version: 3,
            general: GeneralConfig::default(),
            stage: StageConfig::default(),
            privacy: PrivacyConfig::default(),
            hotkeys: HotkeysConfig::default(),
            recording: RecordingConfig::default(),
        }
    }
}

/// Errors returned when serializing or atomically saving configuration.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("failed to serialize config to TOML: {0}")]
    Serialize(#[from] toml::ser::Error),
    #[error("failed to {action} config path {path}: {source}")]
    Io {
        action: &'static str,
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
}

/// Loads `config.toml` from `path`, returning `(AppConfig::default(), None)` when missing
/// or `(AppConfig::default(), Some(reason))` when unreadable or malformed.
pub fn load_config_or_default(path: &Path) -> (AppConfig, Option<String>) {
    let contents = match std::fs::read_to_string(path) {
        Ok(contents) => contents,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return (AppConfig::default(), None);
        }
        Err(err) => {
            return (
                AppConfig::default(),
                Some(format!("failed to read config {}: {err}", path.display())),
            );
        }
    };

    match toml::from_str::<AppConfig>(&contents) {
        Ok(mut cfg) => {
            if cfg.stage.curtain_style == "solid_black" {
                cfg.stage.curtain_style = "pure_black".to_string();
            }
            if cfg.schema_version < 2 {
                if cfg.general.teams_stage_resolution == "1280x720" {
                    cfg.general.teams_stage_resolution = "native".to_string();
                }
                cfg.schema_version = 2;
            }
            if cfg.schema_version < 3 {
                // Black was the curtain default before soft gray: move files still on it.
                if cfg.stage.curtain_style == "pure_black" {
                    cfg.stage.curtain_style = "midnight".to_string();
                }
                cfg.schema_version = 3;
            }
            (cfg, None)
        }
        Err(err) => (
            AppConfig::default(),
            Some(format!("failed to parse config {}: {err}", path.display())),
        ),
    }
}

/// Keeps a copy of a config file that could not be read, before the app's next save writes
/// defaults over it: `config.toml` → `config.unreadable-<unix seconds>.toml` beside it.
/// Returns the copy's path, or `None` when there is no file to keep.
pub fn preserve_unreadable_config(path: &Path) -> Option<std::path::PathBuf> {
    if !path.is_file() {
        return None;
    }
    let stem = path.file_stem()?.to_string_lossy().into_owned();
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let mut copy = path.with_file_name(format!("{stem}.unreadable-{secs}.toml"));
    let mut n = 1;
    while copy.exists() {
        copy = path.with_file_name(format!("{stem}.unreadable-{secs}-{n}.toml"));
        n += 1;
    }
    std::fs::copy(path, &copy).ok().map(|_| copy)
}

/// Serializes `cfg` to pretty TOML and atomically writes it to `path` via a unique sibling `.tmp` file.
pub fn save_config_atomic(path: &Path, cfg: &AppConfig) -> Result<(), ConfigError> {
    use std::io::Write;

    if path.as_os_str().is_empty() || path.file_name().is_none() {
        return Err(ConfigError::Io {
            action: "validate path for",
            path: path.to_path_buf(),
            source: std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "config path must include a file name",
            ),
        });
    }

    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|source| ConfigError::Io {
                action: "create parent directory for",
                path: parent.to_path_buf(),
                source,
            })?;
        }
    }

    let serialized = toml::to_string_pretty(cfg)?;

    let seq = TMP_FILE_SEQ.fetch_add(1, Ordering::Relaxed);
    let mut tmp_os = path.as_os_str().to_os_string();
    tmp_os.push(format!(".{}.{}.tmp", std::process::id(), seq));
    let tmp_path = PathBuf::from(tmp_os);

    {
        let mut file = std::fs::File::create(&tmp_path).map_err(|source| ConfigError::Io {
            action: "create temp file",
            path: tmp_path.clone(),
            source,
        })?;
        file.write_all(serialized.as_bytes())
            .map_err(|source| ConfigError::Io {
                action: "write temp file",
                path: tmp_path.clone(),
                source,
            })?;
        file.sync_all().map_err(|source| ConfigError::Io {
            action: "sync temp file",
            path: tmp_path.clone(),
            source,
        })?;
    }

    if let Err(source) = std::fs::rename(&tmp_path, path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(ConfigError::Io {
            action: "replace",
            path: path.to_path_buf(),
            source,
        });
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bar_position_defaults_to_auto_and_old_default_counts_as_auto() {
        let cfg = AppConfig::default();
        assert_eq!(cfg.general.pill_position, PILL_POSITION_AUTO);
        assert!(cfg.general.pill_position_is_auto());
        let mut old = AppConfig::default();
        old.general.pill_position = [760, 12];
        assert!(old.general.pill_position_is_auto());
        old.general.pill_position = [120, 24];
        assert!(!old.general.pill_position_is_auto());
    }

    struct TempDirGuard(PathBuf);

    impl TempDirGuard {
        fn new(prefix: &str) -> Self {
            let unique = format!(
                "sharestage_{prefix}_{}_{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0)
            );
            let dir = std::env::temp_dir().join(unique);
            std::fs::create_dir_all(&dir).expect("create temp test dir");
            Self(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn an_unreadable_config_is_copied_aside_before_defaults_replace_it() {
        let dir =
            std::env::temp_dir().join(format!("sharestage-unreadable-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        let cfg_path = dir.join("config.toml");
        assert_eq!(
            preserve_unreadable_config(&cfg_path),
            None,
            "no file, nothing to keep"
        );

        let broken = "[privacy]\nblocked_processes = [\"zalo.exe\", \"mybank.exe\"\n";
        std::fs::write(&cfg_path, broken).expect("write");
        let (_, warn) = load_config_or_default(&cfg_path);
        assert!(warn.is_some());
        let first = preserve_unreadable_config(&cfg_path).expect("copied");
        let second = preserve_unreadable_config(&cfg_path).expect("copied again");
        assert_ne!(first, second, "an earlier copy is never overwritten");
        assert_eq!(std::fs::read_to_string(&first).expect("read"), broken);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_toml_falls_back_to_defaults_and_atomic_save_roundtrips() {
        let dir = TempDirGuard::new("config_test");
        let cfg_path = dir.path().join("nested").join("config.toml");

        let (missing_cfg, missing_warn) = load_config_or_default(&cfg_path);
        assert!(missing_warn.is_none());
        assert_eq!(missing_cfg.schema_version, 3);
        assert_eq!(missing_cfg.privacy.blocked_processes.len(), 12);
        assert_eq!(missing_cfg.general.teams_stage_resolution, "native");
        assert!(missing_cfg.general.pill_pinned);

        std::fs::create_dir_all(cfg_path.parent().expect("parent")).expect("create parent");
        std::fs::write(&cfg_path, "this is = [not valid toml").expect("write corrupt toml");

        let (corrupt_cfg, corrupt_warn) = load_config_or_default(&cfg_path);
        assert!(corrupt_warn.is_some());
        assert_eq!(corrupt_cfg.schema_version, 3);
        assert_eq!(corrupt_cfg.privacy.blocked_processes.len(), 12);
        assert_eq!(corrupt_cfg.general.teams_stage_resolution, "native");
        assert!(corrupt_cfg.general.pill_pinned);

        let mut custom = AppConfig::default();
        custom.general.teams_stage_resolution = "1920x1080".to_string();
        custom.general.pill_pinned = false;
        custom.privacy.blocked_title_regexes.push(NamedRegexRule {
            label: "Internal".to_string(),
            pattern: r"(?i)\bconfidential\b".to_string(),
        });

        save_config_atomic(&cfg_path, &custom).expect("first atomic save");
        // Second save verifies clean atomic overwrite on Windows when destination exists.
        custom.general.pill_position = [120, 24];
        save_config_atomic(&cfg_path, &custom).expect("overwrite atomic save");

        let (loaded, loaded_warn) = load_config_or_default(&cfg_path);
        assert!(loaded_warn.is_none());
        assert_eq!(loaded, custom);

        let parent = cfg_path.parent().expect("parent");
        let leftovers: Vec<_> = std::fs::read_dir(parent)
            .expect("read config dir")
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "leftover tmp files: {leftovers:?}");
    }

    #[test]
    fn old_config_with_title_keywords_still_loads_and_drops_them_on_save() {
        let dir = TempDirGuard::new("legacy_keywords");
        let cfg_path = dir.path().join("config.toml");
        std::fs::write(
            &cfg_path,
            "[privacy]\nblocked_processes = [\"zalo.exe\"]\nblocked_title_keywords = [\"Gmail\", \"OTP\"]\n",
        )
        .expect("write legacy config");

        let (cfg, warn) = load_config_or_default(&cfg_path);
        assert!(
            warn.is_none(),
            "legacy keywords must not make the file look corrupt"
        );
        assert_eq!(cfg.privacy.blocked_processes, vec!["zalo.exe"]);

        save_config_atomic(&cfg_path, &cfg).expect("save");
        let saved = std::fs::read_to_string(&cfg_path).expect("read back");
        assert!(!saved.contains("blocked_title_keywords"), "{saved}");
    }

    #[test]
    fn the_old_black_curtain_default_becomes_midnight_once_and_a_later_choice_stays() {
        let dir = TempDirGuard::new("curtain_v3");
        let cfg_path = dir.path().join("config.toml");
        std::fs::write(
            &cfg_path,
            "schema_version = 2\n[stage]\ncurtain_style = \"pure_black\"\n",
        )
        .expect("write v2 config");
        let (cfg, warn) = load_config_or_default(&cfg_path);
        assert!(warn.is_none());
        assert_eq!(cfg.stage.curtain_style, "midnight");
        assert_eq!(cfg.schema_version, 3);

        std::fs::write(
            &cfg_path,
            "schema_version = 3\n[stage]\ncurtain_style = \"pure_black\"\n",
        )
        .expect("write v3 config");
        let (kept, _) = load_config_or_default(&cfg_path);
        assert_eq!(
            kept.stage.curtain_style, "pure_black",
            "chosen after the change"
        );
    }

    #[test]
    fn solid_black_curtain_style_normalizes_to_pure_black_on_load() {
        let dir = TempDirGuard::new("curtain_alias");
        let cfg_path = dir.path().join("config.toml");
        std::fs::write(
            &cfg_path,
            "schema_version = 3\n[stage]\ncurtain_style = \"solid_black\"\n",
        )
        .expect("write legacy curtain_style");

        let (cfg, warn) = load_config_or_default(&cfg_path);
        assert!(warn.is_none());
        assert_eq!(cfg.stage.curtain_style, "pure_black");
    }

    #[test]
    fn partial_toml_uses_defaults_for_omitted_fields_and_sections() {
        let dir = TempDirGuard::new("partial_config");
        let cfg_path = dir.path().join("config.toml");
        std::fs::write(
            &cfg_path,
            "[general]\nteams_stage_resolution = \"1920x1080\"\n",
        )
        .expect("write partial toml");

        let (cfg, warn) = load_config_or_default(&cfg_path);
        assert!(warn.is_none());
        assert_eq!(cfg.schema_version, 3);
        assert_eq!(cfg.general.teams_stage_resolution, "1920x1080");
        assert_eq!(cfg.general.pill_position, PILL_POSITION_AUTO);
        assert!(cfg.general.pill_pinned);
        assert_eq!(cfg.privacy.blocked_processes.len(), 12);
        assert!(cfg.privacy.hide_hud_from_capture);
        assert_eq!(cfg.hotkeys.quick_switcher, "Ctrl+Alt+Space");
        assert_eq!(cfg.general.language, "auto", "older files follow Windows");
    }

    #[test]
    fn v1_config_migrates_legacy_720p_default_to_native_while_v2_keeps_720p() {
        let dir = TempDirGuard::new("schema_v2_migration");
        let cfg_path = dir.path().join("config.toml");

        std::fs::write(
            &cfg_path,
            "schema_version = 1\n[general]\nteams_stage_resolution = \"1280x720\"\n",
        )
        .expect("write v1 config");
        let (migrated, warn1) = load_config_or_default(&cfg_path);
        assert!(warn1.is_none());
        assert_eq!(migrated.schema_version, 3);
        assert_eq!(migrated.general.teams_stage_resolution, "native");
        assert!(migrated.general.pill_pinned);

        std::fs::write(
            &cfg_path,
            "schema_version = 2\n[general]\nteams_stage_resolution = \"1280x720\"\n",
        )
        .expect("write v2 config");
        let (kept, warn2) = load_config_or_default(&cfg_path);
        assert!(warn2.is_none());
        assert_eq!(kept.schema_version, 3);
        assert_eq!(kept.general.teams_stage_resolution, "1280x720");
    }

    #[test]
    fn hide_hud_from_capture_defaults_true_and_persists_false() {
        let dir = TempDirGuard::new("hide_hud_toggle");
        let cfg_path = dir.path().join("config.toml");
        let mut cfg = AppConfig::default();
        assert!(cfg.privacy.hide_hud_from_capture);
        cfg.privacy.hide_hud_from_capture = false;
        save_config_atomic(&cfg_path, &cfg).expect("save config");
        let (reloaded, warn) = load_config_or_default(&cfg_path);
        assert!(warn.is_none());
        assert!(!reloaded.privacy.hide_hud_from_capture);
    }

    #[test]
    fn switcher_app_choices_default_empty_and_persist() {
        assert!(AppConfig::default().privacy.switcher_hidden_apps.is_empty());
        assert!(AppConfig::default()
            .privacy
            .switcher_unlocked_apps
            .is_empty());
        assert!(AppConfig::default().privacy.switcher_show_blocked);

        let dir = TempDirGuard::new("switcher_app_choices");
        let cfg_path = dir.path().join("config.toml");
        let mut cfg = AppConfig::default();
        cfg.privacy.switcher_hidden_apps = vec!["taskmgr.exe".to_string()];
        cfg.privacy.switcher_unlocked_apps = vec![UnlockedApp {
            process: "olk.exe".to_string(),
            rule: "olk.exe".to_string(),
        }];
        cfg.privacy.switcher_show_blocked = false;
        save_config_atomic(&cfg_path, &cfg).expect("save config");
        let (reloaded, warn) = load_config_or_default(&cfg_path);
        assert!(warn.is_none());
        assert_eq!(reloaded.privacy, cfg.privacy);
    }

    #[test]
    fn legacy_config_without_recording_section_loads_defaults() {
        let dir = TempDirGuard::new("legacy_no_recording");
        let cfg_path = dir.path().join("config.toml");
        std::fs::write(
            &cfg_path,
            "schema_version = 3\n[general]\nlanguage = \"en\"\n[hotkeys]\nquick_switcher = \"Ctrl+Alt+Space\"\n",
        )
        .expect("write v3 config without recording");

        let (cfg, warn) = load_config_or_default(&cfg_path);
        assert!(warn.is_none());
        assert_eq!(cfg.recording, RecordingConfig::default());
        assert!(cfg.recording.output_dir.is_empty());
        assert!(cfg.recording.capture_app_audio);
        assert!(!cfg.recording.capture_mic);
        assert_eq!(cfg.recording.fps, 60);
        assert_eq!(cfg.hotkeys.toggle_record, "Ctrl+Alt+V");
        assert_eq!(cfg.recording.effective_fps(), 60);

        let low = RecordingConfig {
            fps: 5,
            ..RecordingConfig::default()
        };
        assert_eq!(low.effective_fps(), 15);

        let high = RecordingConfig {
            fps: 144,
            ..RecordingConfig::default()
        };
        assert_eq!(high.effective_fps(), 60);

        let mid = RecordingConfig {
            fps: 30,
            ..RecordingConfig::default()
        };
        assert_eq!(mid.effective_fps(), 30);

        // v1 and v2 configs lacking [recording] and hotkeys.toggle_record also load cleanly.
        for ver in [1, 2] {
            std::fs::write(&cfg_path, format!("schema_version = {ver}\n"))
                .expect("write legacy versioned config");
            let (legacy, legacy_warn) = load_config_or_default(&cfg_path);
            assert!(legacy_warn.is_none());
            assert_eq!(legacy.recording, RecordingConfig::default());
            assert_eq!(legacy.hotkeys.toggle_record, "Ctrl+Alt+V");
        }

        // Custom recording & toggle_record round-trip cleanly.
        let mut custom = cfg;
        custom.recording = RecordingConfig {
            output_dir: r"D:\Recordings".to_string(),
            capture_app_audio: false,
            capture_mic: true,
            fps: 30,
            chain_mode: true,
        };
        custom.hotkeys.toggle_record = "Ctrl+Shift+R".to_string();
        save_config_atomic(&cfg_path, &custom).expect("save custom config");
        let (reloaded, reload_warn) = load_config_or_default(&cfg_path);
        assert!(reload_warn.is_none());
        assert_eq!(reloaded, custom);
    }

    #[test]
    fn chain_mode_defaults_off_and_old_files_load() {
        assert!(!RecordingConfig::default().chain_mode);
        let cfg: AppConfig =
            toml::from_str("[recording]\nfps = 30\n").expect("recording table without chain_mode");
        assert!(!cfg.recording.chain_mode);
        assert_eq!(cfg.recording.fps, 30);
    }
}
