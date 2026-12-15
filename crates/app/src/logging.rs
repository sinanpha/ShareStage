use core_domain::PiiSafeWindowLog;
use parking_lot::Mutex;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tracing_subscriber::fmt::MakeWriter;

pub const LOG_FILE_NAME: &str = "sharestage.log";
pub const MAX_LOG_FILE_BYTES: u64 = 2 * 1024 * 1024;
pub const MAX_LOG_FILES: usize = 5;

#[derive(Debug, thiserror::Error)]
pub enum LoggingError {
    #[error("failed to initialize log directory or file: {0}")]
    Io(#[from] io::Error),
}

struct RotatingState {
    log_dir: PathBuf,
    base_name: String,
    max_file_bytes: u64,
    max_files: usize,
    writer: Option<BufWriter<File>>,
    current_size: u64,
}

impl RotatingState {
    fn new(
        log_dir: PathBuf,
        base_name: String,
        max_file_bytes: u64,
        max_files: usize,
    ) -> Result<Self, io::Error> {
        fs::create_dir_all(&log_dir)?;
        let max_files = max_files.max(1);
        let max_file_bytes = max_file_bytes.max(1);
        prune_excess_rotated(&log_dir, &base_name, max_files);

        let mut state = Self {
            log_dir,
            base_name,
            max_file_bytes,
            max_files,
            writer: None,
            current_size: 0,
        };
        state.open_active(false)?;
        if state.current_size >= state.max_file_bytes {
            state.rotate()?;
        }
        Ok(state)
    }

    fn active_path(&self) -> PathBuf {
        self.log_dir.join(&self.base_name)
    }

    fn backup_path(&self, index: usize) -> PathBuf {
        self.log_dir.join(format!("{}.{index}", self.base_name))
    }

    fn open_active(&mut self, truncate: bool) -> Result<(), io::Error> {
        let path = self.active_path();
        let file = if truncate {
            OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .open(&path)?
        } else {
            OpenOptions::new().create(true).append(true).open(&path)?
        };
        self.current_size = if truncate { 0 } else { file.metadata()?.len() };
        self.writer = Some(BufWriter::new(file));
        Ok(())
    }

    fn rotate(&mut self) -> Result<(), io::Error> {
        if let Some(mut w) = self.writer.take() {
            let _ = w.flush();
        }

        let active = self.active_path();
        if self.max_files <= 1 {
            return self.open_active(true);
        }

        let max_backup = self.max_files - 1;
        let oldest = self.backup_path(max_backup);
        if oldest.exists() {
            let _ = fs::remove_file(&oldest);
        }

        for idx in (1..max_backup).rev() {
            let src = self.backup_path(idx);
            if src.exists() {
                let dst = self.backup_path(idx + 1);
                let _ = fs::rename(&src, &dst);
            }
        }

        if active.exists() {
            let first_backup = self.backup_path(1);
            if first_backup.exists() {
                let _ = fs::remove_file(&first_backup);
            }
            fs::rename(&active, &first_backup)?;
        }

        prune_excess_rotated(&self.log_dir, &self.base_name, self.max_files);
        self.open_active(true)
    }

    fn write_bytes(&mut self, buf: &[u8]) -> Result<usize, io::Error> {
        if buf.is_empty() {
            return Ok(0);
        }
        if self.current_size > 0
            && self.current_size.saturating_add(buf.len() as u64) > self.max_file_bytes
        {
            self.rotate()?;
        }
        if self.writer.is_none() {
            self.open_active(false)?;
        }
        if let Some(w) = self.writer.as_mut() {
            let written = w.write(buf)?;
            self.current_size = self.current_size.saturating_add(written as u64);
            if buf.ends_with(b"\n") {
                let _ = w.flush();
            }
            Ok(written)
        } else {
            Ok(0)
        }
    }

    fn flush(&mut self) -> Result<(), io::Error> {
        if let Some(w) = self.writer.as_mut() {
            w.flush()?;
        }
        Ok(())
    }
}

fn prune_excess_rotated(log_dir: &Path, base_name: &str, max_files: usize) {
    let max_backup = max_files.saturating_sub(1);
    let prefix = format!("{base_name}.");
    let Ok(entries) = fs::read_dir(log_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name_os = entry.file_name();
        let Some(name) = name_os.to_str() else {
            continue;
        };
        let Some(suffix) = name.strip_prefix(&prefix) else {
            continue;
        };
        let keep = suffix
            .parse::<usize>()
            .is_ok_and(|n| n >= 1 && n <= max_backup);
        if !keep {
            let _ = fs::remove_file(entry.path());
        }
    }
}

#[derive(Clone)]
struct SharedRotatingWriter {
    state: Arc<Mutex<RotatingState>>,
}

impl SharedRotatingWriter {
    fn new(
        log_dir: &Path,
        base_name: &str,
        max_file_bytes: u64,
        max_files: usize,
    ) -> Result<Self, io::Error> {
        let state = RotatingState::new(
            log_dir.to_path_buf(),
            base_name.to_string(),
            max_file_bytes,
            max_files,
        )?;
        Ok(Self {
            state: Arc::new(Mutex::new(state)),
        })
    }

    fn flush(&self) {
        let mut guard = self.state.lock();
        let _ = guard.flush();
    }
}

struct RotatingHandle(Arc<Mutex<RotatingState>>);

impl Write for RotatingHandle {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.lock().write_bytes(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.lock().flush()
    }
}

impl<'a> MakeWriter<'a> for SharedRotatingWriter {
    type Writer = RotatingHandle;

    fn make_writer(&'a self) -> Self::Writer {
        RotatingHandle(Arc::clone(&self.state))
    }
}

/// Flushes buffered log records on drop.
pub struct LogGuard {
    writer: SharedRotatingWriter,
}

impl Drop for LogGuard {
    fn drop(&mut self) {
        self.writer.flush();
    }
}

/// Initializes INFO-level rotating file logging (`5 × 2 MB`) at `log_dir\sharestage.log`.
pub fn init_logging(log_dir: &Path) -> Result<LogGuard, LoggingError> {
    let writer =
        SharedRotatingWriter::new(log_dir, LOG_FILE_NAME, MAX_LOG_FILE_BYTES, MAX_LOG_FILES)?;

    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::INFO)
        .with_ansi(false)
        .with_target(true)
        .with_writer(writer.clone())
        .finish();

    if let Err(err) = tracing::subscriber::set_global_default(subscriber) {
        tracing::debug!(error = %err, "global tracing subscriber already installed");
    }

    Ok(LogGuard { writer })
}

/// Emits a strictly PII-redacted window event using `PiiSafeWindowLog`.
pub fn log_pii_safe_window(event: &'static str, entry: &PiiSafeWindowLog) {
    tracing::info!(
        event,
        hwnd = entry.hwnd,
        process_category = entry.process_category,
        title_hash = %entry.title_hash,
        matched_rule = ?entry.matched_rule_id,
        "window_privacy_event"
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use core_domain::{RuleId, WindowId};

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
            fs::create_dir_all(&dir).expect("create temp test dir");
            Self(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn log_rotation_prunes_excess_files_to_max_5() {
        let dir = TempDirGuard::new("log_rotation");
        fs::write(dir.path().join("sharestage.log.5"), b"stale5").expect("seed .5");
        fs::write(dir.path().join("sharestage.log.6"), b"stale6").expect("seed .6");
        fs::write(dir.path().join("sharestage.log.legacy"), b"legacy").expect("seed legacy");

        let writer = SharedRotatingWriter::new(dir.path(), LOG_FILE_NAME, 256, MAX_LOG_FILES)
            .expect("create rotating writer");

        // Excess seeded files must be pruned immediately on open.
        assert!(!dir.path().join("sharestage.log.5").exists());
        assert!(!dir.path().join("sharestage.log.6").exists());
        assert!(!dir.path().join("sharestage.log.legacy").exists());

        // Write enough log lines to trigger 10+ rotations.
        for idx in 0..30u32 {
            let mut handle = writer.make_writer();
            writeln!(
                handle,
                "INFO sharestage::runtime event=tick seq={idx:04} payload=0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
            )
            .expect("write log line");
        }
        writer.flush();

        let log_files: Vec<String> = fs::read_dir(dir.path())
            .expect("read_dir")
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|name| name.starts_with(LOG_FILE_NAME))
            .collect();

        assert_eq!(
            log_files.len(),
            5,
            "expected max 5 log files, got {log_files:?}"
        );
        assert!(dir.path().join("sharestage.log").exists());
        for idx in 1..=4 {
            assert!(
                dir.path().join(format!("sharestage.log.{idx}")).exists(),
                "missing rotated backup .{idx}"
            );
        }
        assert!(!dir.path().join("sharestage.log.5").exists());
        let active_len = fs::metadata(dir.path().join("sharestage.log"))
            .expect("active metadata")
            .len();
        assert!(
            active_len <= 256,
            "active file exceeded max bytes: {active_len}"
        );
    }

    #[test]
    fn pii_safe_logging_never_writes_plaintext_title() {
        let dir = TempDirGuard::new("log_pii");
        let writer = SharedRotatingWriter::new(dir.path(), LOG_FILE_NAME, 4096, MAX_LOG_FILES)
            .expect("create writer");
        let subscriber = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::INFO)
            .with_ansi(false)
            .with_target(true)
            .with_writer(writer.clone())
            .finish();

        tracing::subscriber::with_default(subscriber, || {
            let safe = PiiSafeWindowLog::from_window(
                WindowId(0xDEAD_BEEF),
                "zalo.exe",
                "Sep - Ma OTP 998877 - Gmail",
                Some(RuleId::TitleKeyword(6)),
            );
            log_pii_safe_window("auto_shield", &safe);
        });
        writer.flush();

        let contents =
            fs::read_to_string(dir.path().join(LOG_FILE_NAME)).expect("read sharestage.log");
        assert!(contents.contains("auto_shield"));
        assert!(contents.contains("blocked_app"));
        assert!(contents.contains("keyword:6"));
        assert!(!contents.to_lowercase().contains("gmail"));
        assert!(!contents.to_lowercase().contains("otp"));
        assert!(!contents.to_lowercase().contains("zalo"));
        assert!(!contents.contains("998877"));
    }
}
