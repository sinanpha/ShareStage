#![windows_subsystem = "windows"]

mod logging;
mod panic_hook;
mod runtime;
mod worker;

use directories::BaseDirs;
use parking_lot::Mutex;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};

struct MainStaComGuard(bool);

impl MainStaComGuard {
    fn init() -> Self {
        // SAFETY: Called once at Main Thread startup before WinRT/D3D/Shell initialization.
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        Self(hr.is_ok())
    }
}

impl Drop for MainStaComGuard {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: Balances the successful `CoInitializeEx` on the Main Thread.
            unsafe {
                CoUninitialize();
            }
        }
    }
}

struct TextEngineShutdownGuard;

impl Drop for TextEngineShutdownGuard {
    fn drop(&mut self) {
        ui_hud::shutdown_text_engine();
    }
}

fn resolve_app_paths() -> (PathBuf, PathBuf) {
    if let Some(base) = BaseDirs::new() {
        let config_path = base.config_dir().join("ShareStage").join("config.toml");
        let log_dir = base.data_local_dir().join("ShareStage").join("logs");
        return (config_path, log_dir);
    }

    let appdata = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let local_appdata = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| appdata.clone());
    (
        appdata.join("ShareStage").join("config.toml"),
        local_appdata.join("ShareStage").join("logs"),
    )
}

fn main() -> ExitCode {
    // Defensively enforce PerMonitorV2 DPI awareness at startup so WGC and output sinks
    // always operate in exact physical pixels even if manifest resolution is bypassed.
    // SAFETY: Called once on the main thread before creating any Win32 windows.
    unsafe {
        let _ = windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        );
    }

    let Some(_instance_guard) = win_platform::SingleInstanceGuard::acquire(
        "Local\\ShareStage.UI",
        ui_hud::MAIN_WINDOW_CLASS,
    ) else {
        return ExitCode::SUCCESS;
    };

    // Declaration order ensures clean shutdown drops in reverse:
    // ShareStageRuntime -> TextEngineShutdownGuard -> LogGuard -> MainStaComGuard.
    let _com_guard = MainStaComGuard::init();

    let (config_path, log_dir) = resolve_app_paths();
    let _log_guard = logging::init_logging(&log_dir).ok();
    let _text_engine_guard = TextEngineShutdownGuard;

    let sink_hwnds = Arc::new(Mutex::new(Vec::new()));
    panic_hook::install_panic_curtain_hook(Arc::clone(&sink_hwnds));

    let start_minimized = std::env::args().any(|arg| arg == "--minimized");

    let mut runtime = match runtime::ShareStageRuntime::initialize(
        config_path,
        log_dir,
        sink_hwnds,
        start_minimized,
    ) {
        Ok(rt) => rt,
        Err(err) => {
            tracing::error!(error = %err, "sharestage_startup_failed");
            return ExitCode::FAILURE;
        }
    };

    runtime.run();
    drop(runtime);

    tracing::info!("sharestage_shutdown_clean");
    ExitCode::SUCCESS
}
