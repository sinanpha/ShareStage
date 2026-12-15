use crate::config::PrivacyConfig;
use crate::types::WindowId;
use regex::Regex;
use unicode_normalization::UnicodeNormalization;

/// Identifies a specific rule in `PrivacyConfig` that triggered a privacy block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RuleId {
    Process(usize),
    TitleKeyword(usize),
    TitleRegex(usize),
}

/// Temporary per-window exemption for a single privacy rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TemporaryGrant {
    pub hwnd: WindowId,
    pub rule_id: RuleId,
}

/// Result of evaluating a window against the privacy rule engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrivacyDecision {
    Allowed,
    Blocked { rule_id: RuleId, label: String },
}

/// Non-fatal warning emitted when a user-configured rule fails to compile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleCompileWarning {
    pub index: usize,
    pub label: String,
    pub error: String,
}

#[derive(Debug, Clone)]
struct CompiledProcessRule {
    rule_id: RuleId,
    label: String,
    normalized: String,
}

#[derive(Debug, Clone)]
struct CompiledTitleRule {
    rule_id: RuleId,
    label: String,
    regex: Regex,
}

/// Compiled fail-closed privacy rule matcher for processes, NFC keywords, and regexes.
#[derive(Debug, Clone)]
pub struct PrivacyRuleEngine {
    process_rules: Vec<CompiledProcessRule>,
    title_rules: Vec<CompiledTitleRule>,
}

impl PrivacyRuleEngine {
    /// Compiles process, keyword, and custom regex rules from `cfg`.
    /// Invalid regexes are skipped with a `RuleCompileWarning` instead of panicking.
    pub fn from_config(cfg: &PrivacyConfig) -> (Self, Vec<RuleCompileWarning>) {
        let mut warnings = Vec::new();

        let process_rules = cfg
            .blocked_processes
            .iter()
            .enumerate()
            .filter_map(|(index, raw)| {
                let normalized = normalize_process_name(raw);
                if normalized.is_empty() {
                    return None;
                }
                Some(CompiledProcessRule {
                    rule_id: RuleId::Process(index),
                    label: raw.clone(),
                    normalized,
                })
            })
            .collect();

        let mut title_rules =
            Vec::with_capacity(cfg.blocked_title_keywords.len() + cfg.blocked_title_regexes.len());

        for (index, kw) in cfg.blocked_title_keywords.iter().enumerate() {
            let nfc_kw: String = kw.nfc().collect();
            if nfc_kw.trim().is_empty() {
                continue;
            }
            let pattern = format!(
                r"(?i)(?:^|[^\p{{L}}\p{{N}}]){}(?:$|[^\p{{L}}\p{{N}}])",
                regex::escape(&nfc_kw)
            );
            match Regex::new(&pattern) {
                Ok(regex) => title_rules.push(CompiledTitleRule {
                    rule_id: RuleId::TitleKeyword(index),
                    label: kw.clone(),
                    regex,
                }),
                Err(err) => warnings.push(RuleCompileWarning {
                    index,
                    label: kw.clone(),
                    error: err.to_string(),
                }),
            }
        }

        for (index, rule) in cfg.blocked_title_regexes.iter().enumerate() {
            if rule.pattern.trim().is_empty() {
                warnings.push(RuleCompileWarning {
                    index,
                    label: rule.label.clone(),
                    error: "empty regex pattern skipped".to_string(),
                });
                continue;
            }
            match Regex::new(&rule.pattern) {
                Ok(regex) => title_rules.push(CompiledTitleRule {
                    rule_id: RuleId::TitleRegex(index),
                    label: rule.label.clone(),
                    regex,
                }),
                Err(err) => warnings.push(RuleCompileWarning {
                    index,
                    label: rule.label.clone(),
                    error: err.to_string(),
                }),
            }
        }

        (
            Self {
                process_rules,
                title_rules,
            },
            warnings,
        )
    }

    /// Evaluates `process_name` and `title` for `hwnd`, honoring exact `(hwnd, rule_id)` grants.
    pub fn evaluate(
        &self,
        process_name: &str,
        title: &str,
        grants: &[TemporaryGrant],
        hwnd: WindowId,
    ) -> PrivacyDecision {
        let proc_norm = normalize_process_name(process_name);
        if !proc_norm.is_empty() {
            for rule in &self.process_rules {
                if proc_norm == rule.normalized && !is_granted(grants, hwnd, rule.rule_id) {
                    return PrivacyDecision::Blocked {
                        rule_id: rule.rule_id,
                        label: rule.label.clone(),
                    };
                }
            }
        }

        let nfc_title: String = title.nfc().collect();
        for rule in &self.title_rules {
            if rule.regex.is_match(&nfc_title) && !is_granted(grants, hwnd, rule.rule_id) {
                return PrivacyDecision::Blocked {
                    rule_id: rule.rule_id,
                    label: rule.label.clone(),
                };
            }
        }

        PrivacyDecision::Allowed
    }
}

pub(crate) fn normalize_process_name(raw: &str) -> String {
    raw.rsplit(['\\', '/'])
        .next()
        .unwrap_or(raw)
        .trim()
        .to_lowercase()
}

fn is_granted(grants: &[TemporaryGrant], hwnd: WindowId, rule_id: RuleId) -> bool {
    grants
        .iter()
        .any(|grant| grant.hwnd == hwnd && grant.rule_id == rule_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::NamedRegexRule;

    #[test]
    fn nfd_vietnamese_title_matches_nfc_keyword() {
        let cfg = PrivacyConfig::default();
        let (engine, warnings) = PrivacyRuleEngine::from_config(&cfg);
        assert!(warnings.is_empty());

        let nfd = "Trang qua\u{0309}n ly\u{0301} Mâ\u{0323}t khâ\u{0309}u - Edge";
        let decision = engine.evaluate("msedge.exe", nfd, &[], WindowId(1));
        assert!(matches!(
            decision,
            PrivacyDecision::Blocked {
                rule_id: RuleId::TitleKeyword(_),
                ref label,
            } if label == "Mật khẩu"
        ));
    }

    #[test]
    fn invalid_user_regex_skips_only_broken_rule_without_panic() {
        let mut cfg = PrivacyConfig::default();
        cfg.blocked_title_regexes.push(NamedRegexRule {
            label: "Broken".to_string(),
            pattern: "[unclosed".to_string(),
        });
        cfg.blocked_title_regexes.push(NamedRegexRule {
            label: "Secret".to_string(),
            pattern: "(?i)du an mat".to_string(),
        });

        let (engine, warnings) = PrivacyRuleEngine::from_config(&cfg);
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].index, 0);
        assert_eq!(warnings[0].label, "Broken");
        assert!(!warnings[0].error.is_empty());

        let decision = engine.evaluate("notepad.exe", "Tai lieu Du An Mat", &[], WindowId(2));
        assert!(matches!(
            decision,
            PrivacyDecision::Blocked {
                rule_id: RuleId::TitleRegex(1),
                ref label,
            } if label == "Secret"
        ));
    }

    #[test]
    fn temporary_grant_suppresses_only_exact_hwnd_and_rule_id() {
        let (engine, _) = PrivacyRuleEngine::from_config(&PrivacyConfig::default());
        let hwnd = WindowId(42);

        let gmail_rule = match engine.evaluate("chrome.exe", "Inbox - Gmail", &[], hwnd) {
            PrivacyDecision::Blocked { rule_id, .. } => rule_id,
            PrivacyDecision::Allowed => panic!("expected Gmail to be blocked"),
        };

        let grants = [TemporaryGrant {
            hwnd,
            rule_id: gmail_rule,
        }];

        assert_eq!(
            engine.evaluate("chrome.exe", "Inbox - Gmail", &grants, hwnd),
            PrivacyDecision::Allowed
        );

        let otp_same_hwnd = engine.evaluate("chrome.exe", "Inbox - Gmail - Mã OTP", &grants, hwnd);
        assert!(matches!(
            otp_same_hwnd,
            PrivacyDecision::Blocked {
                rule_id: RuleId::TitleKeyword(_),
                ref label,
            } if label == "OTP"
        ));

        let gmail_other_hwnd =
            engine.evaluate("chrome.exe", "Inbox - Gmail", &grants, WindowId(99));
        assert_eq!(
            gmail_other_hwnd,
            PrivacyDecision::Blocked {
                rule_id: gmail_rule,
                label: "Gmail".to_string(),
            }
        );
    }

    #[test]
    fn process_name_matching_is_case_insensitive_and_respects_grant() {
        let (engine, _) = PrivacyRuleEngine::from_config(&PrivacyConfig::default());
        let hwnd = WindowId(7);

        let decision = engine.evaluate("ZALO.EXE", "Chat", &[], hwnd);
        let rule_id = match decision {
            PrivacyDecision::Blocked {
                rule_id: rule_id @ RuleId::Process(0),
                ref label,
            } if label == "zalo.exe" => rule_id,
            other => panic!("expected Process(0) zalo.exe block, got {other:?}"),
        };

        let grants = [TemporaryGrant { hwnd, rule_id }];
        assert_eq!(
            engine.evaluate("Zalo.exe", "Chat", &grants, hwnd),
            PrivacyDecision::Allowed
        );
        assert!(matches!(
            engine.evaluate("Zalo.exe", "Chat", &grants, WindowId(8)),
            PrivacyDecision::Blocked {
                rule_id: RuleId::Process(0),
                ..
            }
        ));
    }

    #[test]
    fn keyword_word_boundaries_avoid_false_positives_and_match_phrases() {
        let (engine, _) = PrivacyRuleEngine::from_config(&PrivacyConfig::default());
        assert_eq!(
            engine.evaluate("chrome.exe", "MyOTPCode - Photoshop", &[], WindowId(1)),
            PrivacyDecision::Allowed
        );
        assert!(matches!(
            engine.evaluate("chrome.exe", "Mã OTP xác thực", &[], WindowId(1)),
            PrivacyDecision::Blocked {
                rule_id: RuleId::TitleKeyword(_),
                ref label,
            } if label == "OTP"
        ));
    }

    #[test]
    fn blank_title_regex_pattern_is_skipped_with_warning() {
        let mut cfg = PrivacyConfig::default();
        cfg.blocked_title_regexes.push(NamedRegexRule {
            label: "Empty".to_string(),
            pattern: String::new(),
        });
        cfg.blocked_title_regexes.push(NamedRegexRule {
            label: "Whitespace".to_string(),
            pattern: "   \t  ".to_string(),
        });
        cfg.blocked_title_regexes.push(NamedRegexRule {
            label: "Internal".to_string(),
            pattern: r"(?i)\binternal\b".to_string(),
        });

        let (engine, warnings) = PrivacyRuleEngine::from_config(&cfg);
        assert_eq!(warnings.len(), 2);
        assert_eq!(warnings[0].index, 0);
        assert_eq!(warnings[0].label, "Empty");
        assert_eq!(warnings[1].index, 1);
        assert_eq!(warnings[1].label, "Whitespace");

        // Benign titles must NOT be blocked by skipped empty patterns.
        assert_eq!(
            engine.evaluate("powerpnt.exe", "Q4 Roadmap.pptx", &[], WindowId(10)),
            PrivacyDecision::Allowed
        );
        // Valid regex at index 2 still compiles with its exact index.
        assert!(matches!(
            engine.evaluate("notepad.exe", "Internal Notes", &[], WindowId(11)),
            PrivacyDecision::Blocked {
                rule_id: RuleId::TitleRegex(2),
                ref label,
            } if label == "Internal"
        ));
    }
}
