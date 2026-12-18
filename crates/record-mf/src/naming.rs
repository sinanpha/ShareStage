use std::path::{Path, PathBuf};

use directories::UserDirs;

const MAX_LABEL_CHARS: usize = 40;
const FALLBACK_LABEL: &str = "Window";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordingPaths {
    pub temp_path: PathBuf,
    pub final_path: PathBuf,
}

/// Resolves the output directory from user configuration.
///
/// A non-blank setting is used as-is. A blank setting means the user's Desktop
/// folder (no subfolder), falling back to `%USERPROFILE%\Desktop` when the
/// known-folder lookup is unavailable.
pub fn resolve_output_dir(configured: &str) -> PathBuf {
    let trimmed = configured.trim();
    if !trimmed.is_empty() {
        return PathBuf::from(trimmed);
    }

    UserDirs::new()
        .and_then(|u| u.desktop_dir().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var("USERPROFILE").unwrap_or_else(|_| ".".into()))
                .join("Desktop")
        })
}

fn is_forbidden_filename_char(c: char) -> bool {
    c.is_control() || matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
}

fn is_dos_reserved_name(label: &str) -> bool {
    let stem = label.split('.').next().unwrap_or("").trim();
    let upper = stem.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

fn truncate_and_trim_label(s: &str) -> String {
    let truncated: String = s.chars().take(MAX_LABEL_CHARS).collect();
    truncated
        .trim_matches(|c: char| c == '.' || c.is_whitespace())
        .to_string()
}

/// Sanitizes an application/process name into a safe Windows filename label (<= 40 chars).
pub fn sanitize_app_label(process_name: &str) -> String {
    let trimmed = process_name.trim();
    let without_exe = match trimmed.len().checked_sub(4) {
        Some(idx)
            if trimmed.is_char_boundary(idx) && trimmed[idx..].eq_ignore_ascii_case(".exe") =>
        {
            &trimmed[..idx]
        }
        _ => trimmed,
    };

    let replaced: String = without_exe
        .chars()
        .map(|c| {
            if is_forbidden_filename_char(c) {
                ' '
            } else {
                c
            }
        })
        .collect();

    let collapsed = replaced.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut cleaned = truncate_and_trim_label(&collapsed);

    if cleaned.is_empty() {
        return FALLBACK_LABEL.to_string();
    }

    if is_dos_reserved_name(&cleaned) {
        cleaned = truncate_and_trim_label(&format!("_{cleaned}"));
    }

    if cleaned.is_empty() {
        FALLBACK_LABEL.to_string()
    } else {
        cleaned
    }
}

/// Allocates non-colliding `.recording.mp4` and `.mp4` paths in `dir`.
pub fn allocate_recording_paths(
    dir: &Path,
    process_name: &str,
    local_ymdh_m: (i32, u32, u32, u32, u32),
) -> RecordingPaths {
    let (year, month, day, hour, minute) = local_ymdh_m;
    let label = sanitize_app_label(process_name);
    let base_stem = format!("{year:04}-{month:02}-{day:02} {hour:02}-{minute:02} {label}");

    let mut suffix = 1u32;
    loop {
        let stem = if suffix == 1 {
            base_stem.clone()
        } else {
            format!("{base_stem} ({suffix})")
        };
        let final_path = dir.join(format!("{stem}.mp4"));
        let temp_path = dir.join(format!("{stem}.recording.mp4"));
        if !final_path.exists() && !temp_path.exists() {
            return RecordingPaths {
                temp_path,
                final_path,
            };
        }
        suffix = suffix.saturating_add(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TempDirGuard(PathBuf);

    impl TempDirGuard {
        fn new(prefix: &str) -> Self {
            let unique = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("time")
                .as_nanos();
            let dir = std::env::temp_dir().join(format!("record-mf-{prefix}-{unique}"));
            fs::create_dir_all(&dir).expect("create temp dir");
            Self(dir)
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn sanitize_strips_exe_case_insensitively_and_preserves_unicode() {
        assert_eq!(sanitize_app_label("chrome.exe"), "chrome");
        assert_eq!(sanitize_app_label("Code.EXE"), "Code");
        assert_eq!(
            sanitize_app_label("Trình duyệt Việt.exe"),
            "Trình duyệt Việt"
        );
        assert_eq!(sanitize_app_label("日本語アプリ.ExE"), "日本語アプリ");
    }

    #[test]
    fn sanitize_strips_forbidden_and_control_chars_and_trailing_dots_spaces() {
        assert_eq!(
            sanitize_app_label("My<App>:Name/Test\\1|2?3*4\"5\x00\x1f.. "),
            "My App Name Test 1 2 3 4 5"
        );
        assert_eq!(sanitize_app_label("...   ..."), "Window");
        assert_eq!(sanitize_app_label(""), "Window");
        assert_eq!(sanitize_app_label(".exe"), "Window");
    }

    #[test]
    fn sanitize_avoids_dos_reserved_device_names() {
        for reserved in ["CON.exe", "nul", "COM1", "LPT9.txt", "prn.foo", "Aux"] {
            let label = sanitize_app_label(reserved);
            let stem = label.split('.').next().unwrap_or("");
            let upper = stem.to_ascii_uppercase();
            assert!(
                !matches!(
                    upper.as_str(),
                    "CON"
                        | "PRN"
                        | "AUX"
                        | "NUL"
                        | "COM1"
                        | "COM2"
                        | "COM3"
                        | "COM4"
                        | "COM5"
                        | "COM6"
                        | "COM7"
                        | "COM8"
                        | "COM9"
                        | "LPT1"
                        | "LPT2"
                        | "LPT3"
                        | "LPT4"
                        | "LPT5"
                        | "LPT6"
                        | "LPT7"
                        | "LPT8"
                        | "LPT9"
                ),
                "reserved label slipped through for {reserved}: {label}"
            );
            assert!(!label.is_empty());
        }
    }

    #[test]
    fn sanitize_caps_length_at_40_chars_on_utf8_boundaries() {
        let long_viet =
            "Ứng dụng rất dài với nhiều ký tự tiếng Việt để kiểm tra giới hạn bốn mươi ký tự";
        let sanitized = sanitize_app_label(long_viet);
        assert!(sanitized.chars().count() <= 40);
        assert!(!sanitized.ends_with(' '));
        assert!(!sanitized.ends_with('.'));
    }

    #[test]
    fn allocate_recording_paths_avoids_final_and_temp_collisions() {
        let guard = TempDirGuard::new("naming-collision");
        let ts = (2026, 12, 18, 9, 5);

        let first = allocate_recording_paths(&guard.0, "Code.exe", ts);
        assert_eq!(first.final_path, guard.0.join("2026-12-18 09-05 Code.mp4"));
        assert_eq!(
            first.temp_path,
            guard.0.join("2026-12-18 09-05 Code.recording.mp4")
        );

        // Existing .mp4 forces (2)
        fs::write(&first.final_path, b"mp4").expect("write final");
        let second = allocate_recording_paths(&guard.0, "Code.exe", ts);
        assert_eq!(
            second.final_path,
            guard.0.join("2026-12-18 09-05 Code (2).mp4")
        );
        assert_eq!(
            second.temp_path,
            guard.0.join("2026-12-18 09-05 Code (2).recording.mp4")
        );

        // Existing .recording.mp4 on (2) forces (3)
        fs::write(&second.temp_path, b"tmp").expect("write temp");
        let third = allocate_recording_paths(&guard.0, "Code.exe", ts);
        assert_eq!(
            third.final_path,
            guard.0.join("2026-12-18 09-05 Code (3).mp4")
        );
        assert_eq!(
            third.temp_path,
            guard.0.join("2026-12-18 09-05 Code (3).recording.mp4")
        );
    }

    #[test]
    fn resolve_output_dir_uses_configured_path() {
        assert_eq!(
            resolve_output_dir("  D:\\Recordings\\Custom  "),
            PathBuf::from("D:\\Recordings\\Custom")
        );
    }

    #[test]
    fn empty_setting_saves_to_the_desktop() {
        let expected =
            directories::UserDirs::new().and_then(|u| u.desktop_dir().map(|d| d.to_path_buf()));
        if let Some(desktop) = expected {
            assert_eq!(resolve_output_dir(""), desktop);
            assert_eq!(resolve_output_dir("   "), desktop);
        }
        assert_eq!(
            resolve_output_dir(r"D:\Rec"),
            std::path::PathBuf::from(r"D:\Rec")
        );
    }
}
