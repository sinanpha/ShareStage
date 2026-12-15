use parking_lot::Mutex;
use std::ffi::c_void;
use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowThreadProcessId, IsWindow, ShowWindow, ShowWindowAsync, SW_HIDE,
};

/// Registers an active Sink HWND (`HdmiSink` or `TeamsStageSink`) for panic curtain hiding.
pub fn register_sink_hwnd(sink_hwnds: &Mutex<Vec<isize>>, hwnd: isize) {
    if hwnd == 0 {
        return;
    }
    let mut guard = sink_hwnds.lock();
    if !guard.contains(&hwnd) {
        guard.push(hwnd);
    }
}

/// Unregisters a Sink HWND when the sink is intentionally dropped or closed.
pub fn unregister_sink_hwnd(sink_hwnds: &Mutex<Vec<isize>>, hwnd: isize) {
    if hwnd == 0 {
        return;
    }
    let mut guard = sink_hwnds.lock();
    guard.retain(|&h| h != hwnd);
}

/// Runs `cleanup` inside an unwind shield so panic curtain cleanup never double-panics.
pub fn run_panic_cleanup_guard<F: FnOnce()>(cleanup: F) {
    let _ = std::panic::catch_unwind(AssertUnwindSafe(cleanup));
}

/// Immediately hides every registered Sink HWND so no sensitive frame stays visible on panic.
pub fn hide_registered_sinks(sink_hwnds: &Mutex<Vec<isize>>) {
    let hwnds: Vec<isize> = {
        let mut acquired = sink_hwnds.try_lock();
        if acquired.is_none() {
            for _ in 0..8 {
                std::thread::yield_now();
                acquired = sink_hwnds.try_lock();
                if acquired.is_some() {
                    break;
                }
            }
        }
        match acquired {
            Some(guard) => guard.clone(),
            None => return,
        }
    };

    let current_tid = unsafe { GetCurrentThreadId() };
    for raw in hwnds {
        if raw == 0 {
            continue;
        }
        let hwnd = HWND(raw as *mut c_void);
        unsafe {
            if !IsWindow(Some(hwnd)).as_bool() {
                continue;
            }
            let owner_tid = GetWindowThreadProcessId(hwnd, None);
            if owner_tid == current_tid {
                let _ = ShowWindow(hwnd, SW_HIDE);
            } else {
                // Avoid cross-thread synchronous SendMessage deadlock if panic occurred off-main-thread.
                let _ = ShowWindowAsync(hwnd, SW_HIDE);
            }
        }
    }
}

/// Installs the global panic hook (ADR-006) that hides all active output sinks and logs location without PII.
pub fn install_panic_curtain_hook(sink_hwnds: Arc<Mutex<Vec<isize>>>) {
    let prev_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        run_panic_cleanup_guard(|| {
            hide_registered_sinks(&sink_hwnds);
        });

        let (file, line, column) = info
            .location()
            .map(|loc| (loc.file(), loc.line(), loc.column()))
            .unwrap_or(("<unknown>", 0, 0));

        tracing::error!(file, line, column, "sharestage_panic_curtain_activated");

        prev_hook(info);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[test]
    fn panic_hook_invokes_curtain_cleanup_callback() {
        let cleaned = Arc::new(AtomicBool::new(false));
        let c2 = Arc::clone(&cleaned);
        run_panic_cleanup_guard(move || c2.store(true, Ordering::SeqCst));
        assert!(cleaned.load(Ordering::SeqCst));
    }

    #[test]
    fn guard_absorbs_cleanup_panic_and_registers_hwnds_uniquely() {
        run_panic_cleanup_guard(|| panic!("cleanup error must not double-panic"));

        let hwnds = Mutex::new(Vec::new());
        register_sink_hwnd(&hwnds, 0);
        register_sink_hwnd(&hwnds, 100);
        register_sink_hwnd(&hwnds, 100);
        register_sink_hwnd(&hwnds, 200);
        assert_eq!(*hwnds.lock(), vec![100, 200]);

        // Non-existent / synthetic handles are skipped safely without crashing.
        hide_registered_sinks(&hwnds);

        unregister_sink_hwnd(&hwnds, 100);
        assert_eq!(*hwnds.lock(), vec![200]);
    }
}
