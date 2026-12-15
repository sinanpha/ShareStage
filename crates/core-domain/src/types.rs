use sha2::{Digest, Sha256};

/// Opaque platform window handle identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WindowId(pub u64);

/// Metadata describing an enumerated top-level application window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowInfo {
    pub id: WindowId,
    pub title: String,
    pub process_name: String,
    pub class_name: String,
    pub width: u32,
    pub height: u32,
    pub is_minimized: bool,
}

/// Metadata describing an attached display monitor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonitorInfo {
    pub device_name: String,
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
    pub is_primary: bool,
    pub dpi: u32,
}

/// Output presentation sink target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SinkTarget {
    Hdmi,
    TeamsStage,
    PipPreview,
}

/// Computes the first 8 lowercase hex characters of the SHA-256 digest of `title`.
pub fn compute_title_hash(title: &str) -> String {
    let digest = Sha256::digest(title.as_bytes());
    format!(
        "{:02x}{:02x}{:02x}{:02x}",
        digest[0], digest[1], digest[2], digest[3]
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_hash_is_8_hex_chars_and_hides_plaintext() {
        let h = compute_title_hash("Inbox - Gmail - Secret OTP 123456");
        assert_eq!(h.len(), 8);
        assert!(h
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
        assert!(!h.to_lowercase().contains("gmail"));
        assert_eq!(h, compute_title_hash("Inbox - Gmail - Secret OTP 123456"));
    }
}
