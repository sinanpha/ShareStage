use crate::config::DEFAULT_BLOCKED_PROCESSES;
use crate::privacy::{normalize_process_name, RuleId};
use crate::types::{compute_title_hash, WindowId};

/// PII-redacted window telemetry entry safe for disk logs and diagnostics.
///
/// Never stores plaintext window titles or raw blocked process names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PiiSafeWindowLog {
    pub hwnd: u64,
    pub process_category: &'static str,
    pub title_hash: String,
    pub matched_rule_id: Option<String>,
}

impl PiiSafeWindowLog {
    /// Builds a PII-redacted log record from window metadata without storing plaintext title or blocked process names.
    pub fn from_window(
        id: WindowId,
        process_name: &str,
        title: &str,
        matched_rule: Option<RuleId>,
    ) -> Self {
        let normalized_proc = normalize_process_name(process_name);
        let is_blocked_process = !normalized_proc.is_empty()
            && DEFAULT_BLOCKED_PROCESSES.contains(&normalized_proc.as_str());

        let process_category = if matched_rule.is_some() || is_blocked_process {
            "blocked_app"
        } else {
            "app"
        };

        let matched_rule_id = matched_rule.map(format_rule_id);

        Self {
            hwnd: id.0,
            process_category,
            title_hash: compute_title_hash(title),
            matched_rule_id,
        }
    }
}

fn format_rule_id(rule_id: RuleId) -> String {
    match rule_id {
        RuleId::Process(idx) => format!("process:{idx}"),
        RuleId::TitleKeyword(idx) => format!("keyword:{idx}"),
        RuleId::TitleRegex(idx) => format!("regex:{idx}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pii_safe_window_log_never_emits_sensitive_title() {
        let sensitive_title = "Sep - Ma OTP 847291 - Mat khau";
        let entry = PiiSafeWindowLog::from_window(
            WindowId(0x1234),
            "zalo.exe",
            sensitive_title,
            Some(RuleId::TitleKeyword(6)),
        );

        assert_eq!(entry.hwnd, 0x1234);
        assert_eq!(entry.process_category, "blocked_app");
        assert_eq!(entry.title_hash.len(), 8);
        assert!(entry
            .title_hash
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
        assert_eq!(entry.title_hash, compute_title_hash(sensitive_title));
        assert_eq!(entry.matched_rule_id.as_deref(), Some("keyword:6"));

        let serialized = format!("{entry:?}");
        assert!(!serialized.contains("OTP"));
        assert!(!serialized.contains("Sep"));
        assert!(!serialized.contains("zalo.exe"));
        assert!(!serialized.to_lowercase().contains("otp"));
        assert!(!serialized.to_lowercase().contains("sep"));
        assert!(!serialized.to_lowercase().contains("zalo"));

        let process_entry = PiiSafeWindowLog::from_window(
            WindowId(77),
            r"C:\Users\Alice\AppData\Local\Zalo\Zalo.exe",
            "Chat",
            Some(RuleId::Process(0)),
        );
        assert_eq!(process_entry.process_category, "blocked_app");
        assert_eq!(process_entry.matched_rule_id.as_deref(), Some("process:0"));
        assert!(!format!("{process_entry:?}").to_lowercase().contains("zalo"));

        let regex_entry = PiiSafeWindowLog::from_window(
            WindowId(88),
            "chrome.exe",
            "Internal Secret",
            Some(RuleId::TitleRegex(0)),
        );
        assert_eq!(regex_entry.process_category, "blocked_app");
        assert_eq!(regex_entry.matched_rule_id.as_deref(), Some("regex:0"));

        let granted_blocked_proc_entry = PiiSafeWindowLog::from_window(
            WindowId(89),
            r"C:\Program Files\Zalo\Zalo.exe",
            "Normal Chat",
            None,
        );
        assert_eq!(granted_blocked_proc_entry.process_category, "blocked_app");
        assert_eq!(granted_blocked_proc_entry.matched_rule_id, None);
        assert!(!format!("{granted_blocked_proc_entry:?}")
            .to_lowercase()
            .contains("zalo"));

        let safe_entry =
            PiiSafeWindowLog::from_window(WindowId(99), "notepad.exe", "Meeting Notes", None);
        assert_eq!(safe_entry.process_category, "app");
        assert_eq!(safe_entry.matched_rule_id, None);
    }
}
