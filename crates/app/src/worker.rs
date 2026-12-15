use core_domain::{save_config_atomic, AppConfig, WindowId, WindowInfo};
use crossbeam_channel::{Receiver, Sender, TryRecvError, TrySendError};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegGetValueW, RegOpenKeyExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ, RRF_RT_REG_SZ,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

const RUN_SUBKEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const AUTOSTART_VALUE_NAME: PCWSTR = w!("ShareStage");

struct StaComGuard(bool);

impl StaComGuard {
    fn init() -> Self {
        // SAFETY: Called once at background worker thread entry before Shell/COM calls.
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        Self(hr.is_ok())
    }
}

impl Drop for StaComGuard {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: Balances the successful `CoInitializeEx` on this exact worker thread.
            unsafe {
                CoUninitialize();
            }
        }
    }
}

struct RegKeyGuard(HKEY);

impl Drop for RegKeyGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: `self.0` was opened/created via `RegOpenKeyExW` or `RegCreateKeyExW`.
            unsafe {
                let _ = RegCloseKey(self.0);
            }
        }
    }
}

/// Window metadata paired with optional straight-RGBA 32x32 icon extracted off-main-thread.
#[derive(Debug, Clone)]
pub struct EnumeratedWindow {
    pub info: WindowInfo,
    pub icon_rgba: Option<Vec<u8>>,
}

/// Commands dispatched asynchronously from the Main Thread to `BackgroundWorker`.
#[derive(Debug, Clone)]
pub enum WorkerCommand {
    SaveConfig {
        path: PathBuf,
        config: AppConfig,
        busy_key: String,
    },
    SetAutostart {
        enabled: bool,
        config_path: PathBuf,
        config: AppConfig,
    },
    RefreshWindowList {
        excluded_hwnds: Vec<WindowId>,
    },
}

/// Results posted back from `BackgroundWorker` via bounded channel + `WM_APP_WORKER_DONE`.
#[derive(Debug, Clone)]
pub enum WorkerResult {
    ConfigSaved {
        key: String,
        result: Result<AppConfig, String>,
    },
    AutostartUpdated {
        enabled: bool,
        config: Option<AppConfig>,
        error: Option<String>,
    },
    WindowListRefreshed(Vec<EnumeratedWindow>),
}

/// Single background worker thread keeping disk I/O, Registry writes, and icon extraction off the UI thread.
pub struct BackgroundWorker {
    cmd_tx: Option<Sender<WorkerCommand>>,
    res_rx: Receiver<WorkerResult>,
    join_handle: Option<JoinHandle<()>>,
}

impl BackgroundWorker {
    /// Spawns the STA-initialized worker thread that posts `done_msg` to `notify_hwnd` on completion.
    pub fn spawn(notify_hwnd: isize, done_msg: u32) -> std::io::Result<Self> {
        let (cmd_tx, cmd_rx) = crossbeam_channel::bounded::<WorkerCommand>(16);
        let (res_tx, res_rx) = crossbeam_channel::bounded::<WorkerResult>(32);

        let join_handle = std::thread::Builder::new()
            .name("sharestage-worker".to_string())
            .spawn(move || {
                let _com = StaComGuard::init();
                worker_loop(cmd_rx, res_tx, notify_hwnd, done_msg);
            })?;

        Ok(Self {
            cmd_tx: Some(cmd_tx),
            res_rx,
            join_handle: Some(join_handle),
        })
    }

    /// Sends a command to the background worker without blocking the Main Thread.
    pub fn try_send(&self, cmd: WorkerCommand) -> Result<(), String> {
        let Some(tx) = &self.cmd_tx else {
            return Err("background worker has shut down".to_string());
        };
        match tx.try_send(cmd) {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(_)) => Err("background worker queue is busy".to_string()),
            Err(TrySendError::Disconnected(_)) => Err("background worker disconnected".to_string()),
        }
    }

    /// Non-blockingly drains the next completed `WorkerResult` if available.
    pub fn try_recv(&self) -> Result<WorkerResult, TryRecvError> {
        self.res_rx.try_recv()
    }
}

impl Drop for BackgroundWorker {
    fn drop(&mut self) {
        // Closing `cmd_tx` unblocks `cmd_rx.recv()` immediately so the worker cleans up COM and exits.
        drop(self.cmd_tx.take());
        if let Some(handle) = self.join_handle.take() {
            let _ = handle.join();
        }
    }
}

fn worker_loop(
    cmd_rx: Receiver<WorkerCommand>,
    res_tx: Sender<WorkerResult>,
    notify_hwnd: isize,
    done_msg: u32,
) {
    while let Ok(cmd) = cmd_rx.recv() {
        let result = match cmd {
            WorkerCommand::SaveConfig {
                path,
                config,
                busy_key,
            } => {
                let save_res = save_config_atomic(&path, &config).map_err(|e| e.to_string());
                WorkerResult::ConfigSaved {
                    key: busy_key,
                    result: save_res.map(|()| config),
                }
            }
            WorkerCommand::SetAutostart {
                enabled,
                config_path,
                mut config,
            } => match write_autostart_registry(enabled) {
                Ok(()) => {
                    config.general.start_with_windows = enabled;
                    match save_config_atomic(&config_path, &config) {
                        Ok(()) => WorkerResult::AutostartUpdated {
                            enabled,
                            config: Some(config),
                            error: None,
                        },
                        Err(err) => {
                            tracing::warn!(error = %err, "save_config_atomic failed after autostart registry update");
                            WorkerResult::AutostartUpdated {
                                enabled,
                                config: None,
                                error: Some(err.to_string()),
                            }
                        }
                    }
                }
                Err(err) => WorkerResult::AutostartUpdated {
                    enabled: is_autostart_enabled(),
                    config: None,
                    error: Some(err),
                },
            },
            WorkerCommand::RefreshWindowList { excluded_hwnds } => {
                let enumerated = win_platform::enumerate_shareable_windows(&excluded_hwnds);
                let count = enumerated.len();
                let entries = enumerated
                    .into_iter()
                    .map(|info| {
                        let icon_rgba = win_platform::extract_window_icon_rgba(info.id, 32);
                        EnumeratedWindow { info, icon_rgba }
                    })
                    .collect();
                tracing::debug!(window_count = count, "worker_refreshed_window_list");
                WorkerResult::WindowListRefreshed(entries)
            }
        };

        if res_tx.try_send(result).is_ok() && notify_hwnd != 0 {
            let hwnd = HWND(notify_hwnd as *mut c_void);
            // SAFETY: Posting a notification message with zero payload pointers is thread-safe.
            unsafe {
                let _ = PostMessageW(Some(hwnd), done_msg, WPARAM(0), LPARAM(0));
            }
        }
    }
}

/// Formats the quoted Registry `Run` command line used when autostart is enabled.
pub fn format_autostart_command(exe_path: &Path) -> String {
    format!("\"{}\" --minimized", exe_path.display())
}

/// Queries `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\ShareStage` for the real autostart state.
pub fn is_autostart_enabled() -> bool {
    let mut buf = [0u16; 1024];
    let mut size_bytes = (buf.len() * std::mem::size_of::<u16>()) as u32;
    // SAFETY: `buf` is stack-allocated UTF-16 storage matching `size_bytes`.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_SUBKEY,
            AUTOSTART_VALUE_NAME,
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size_bytes),
        )
    };
    status.is_ok() && size_bytes > std::mem::size_of::<u16>() as u32
}

/// Writes or removes `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\ShareStage`.
pub fn write_autostart_registry(enabled: bool) -> Result<(), String> {
    if enabled {
        let exe = std::env::current_exe()
            .map_err(|e| format!("failed to locate current executable: {e}"))?;
        let command = format_autostart_command(&exe);
        let wide: Vec<u16> = command.encode_utf16().chain(std::iter::once(0)).collect();
        let byte_len = wide.len() * std::mem::size_of::<u16>();
        // SAFETY: `wide` is NUL-terminated UTF-16 and `byte_slice` borrows its exact byte length.
        let byte_slice =
            unsafe { std::slice::from_raw_parts(wide.as_ptr().cast::<u8>(), byte_len) };

        let mut hkey = HKEY::default();
        // SAFETY: Valid `HKEY_CURRENT_USER` root and NUL-terminated subkey constant.
        unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                RUN_SUBKEY,
                Some(0),
                None,
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                None,
                &mut hkey,
                None,
            )
            .ok()
            .map_err(|e| format!("RegCreateKeyExW(Run) failed: {e}"))?;
        }
        let _guard = RegKeyGuard(hkey);

        // SAFETY: `hkey` is open for `KEY_SET_VALUE` and `byte_slice` holds NUL-terminated UTF-16.
        unsafe {
            RegSetValueExW(
                hkey,
                AUTOSTART_VALUE_NAME,
                Some(0),
                REG_SZ,
                Some(byte_slice),
            )
            .ok()
            .map_err(|e| format!("RegSetValueExW(ShareStage) failed: {e}"))?;
        }
        Ok(())
    } else {
        let mut hkey = HKEY::default();
        // SAFETY: Opening HKCU\...\Run for deletion does not require admin privileges.
        let open_err = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                RUN_SUBKEY,
                Some(0),
                KEY_SET_VALUE,
                &mut hkey,
            )
        };
        if open_err == ERROR_FILE_NOT_FOUND {
            return Ok(());
        }
        open_err
            .ok()
            .map_err(|e| format!("RegOpenKeyExW(Run) failed: {e}"))?;
        let _guard = RegKeyGuard(hkey);

        // SAFETY: `hkey` is valid and open for `KEY_SET_VALUE`.
        let del_err = unsafe { RegDeleteValueW(hkey, AUTOSTART_VALUE_NAME) };
        if del_err == ERROR_FILE_NOT_FOUND {
            return Ok(());
        }
        del_err
            .ok()
            .map_err(|e| format!("RegDeleteValueW(ShareStage) failed: {e}"))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn autostart_command_quotes_spaces_and_passes_minimized_flag() {
        let cmd =
            format_autostart_command(Path::new(r"C:\Program Files\ShareStage\sharestage.exe"));
        assert_eq!(
            cmd,
            r#""C:\Program Files\ShareStage\sharestage.exe" --minimized"#
        );
    }
}
