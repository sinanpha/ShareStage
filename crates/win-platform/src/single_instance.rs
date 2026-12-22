use std::ffi::c_void;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, SetLastError, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS,
    ERROR_SUCCESS, HANDLE, HWND,
};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, FindWindowW, GetWindowDisplayAffinity, GetWindowThreadProcessId,
    PostMessageW, RegisterWindowMessageW, SetForegroundWindow, SetWindowDisplayAffinity,
    ShowWindow, SW_RESTORE, WDA_EXCLUDEFROMCAPTURE, WDA_NONE, WINDOW_DISPLAY_AFFINITY,
};

/// Named Win32 mutex guard enforcing single-instance execution.
pub struct SingleInstanceGuard {
    handle: HANDLE,
}

impl SingleInstanceGuard {
    /// Attempts to acquire the named mutex.
    ///
    /// If the mutex already exists, sends any matching window for `existing_class_name` the
    /// [`wake_message`] and lets its process come to the front, then returns `None`.
    pub fn acquire(mutex_name: &str, existing_class_name: &str) -> Option<Self> {
        let wide_name = to_wide_nul(mutex_name)?;
        unsafe {
            SetLastError(ERROR_SUCCESS);
        }
        match unsafe { CreateMutexW(None, false, PCWSTR(wide_name.as_ptr())) } {
            Ok(handle) => {
                if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
                    unsafe {
                        let _ = CloseHandle(handle);
                    }
                    wake_existing_window(existing_class_name);
                    None
                } else {
                    Some(Self { handle })
                }
            }
            Err(err) => {
                tracing::warn!(error = ?err, "CreateMutexW failed for single-instance guard");
                if err.code() == ERROR_ACCESS_DENIED.into() {
                    wake_existing_window(existing_class_name);
                }
                None
            }
        }
    }
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        if !self.handle.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.handle);
            }
        }
    }
}

fn to_wide_nul(s: &str) -> Option<Vec<u16>> {
    if s.is_empty() || s.contains('\0') {
        return None;
    }
    Some(s.encode_utf16().chain(std::iter::once(0)).collect())
}

/// The message a second start sends the running app's window: open as on a first start.
/// The same number in every process; 0 when Windows cannot register it.
pub fn wake_message() -> u32 {
    static ID: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *ID.get_or_init(|| unsafe { RegisterWindowMessageW(windows::core::w!("ShareStage.Wake")) })
}

fn wake_existing_window(existing_class_name: &str) {
    let Some(wide_class) = to_wide_nul(existing_class_name) else {
        return;
    };
    if let Ok(hwnd) = unsafe { FindWindowW(PCWSTR(wide_class.as_ptr()), PCWSTR::null()) } {
        if !hwnd.is_invalid() {
            unsafe {
                // The app brings its own window forward. Activating it from here would
                // fold a main window that is already open, only to open it again.
                let mut pid = 0;
                GetWindowThreadProcessId(hwnd, Some(&mut pid));
                let _ = AllowSetForegroundWindow(pid);
                let id = wake_message();
                if id == 0
                    || PostMessageW(Some(hwnd), id, Default::default(), Default::default()).is_err()
                {
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                    let _ = SetForegroundWindow(hwnd);
                }
            }
        }
    }
}

/// Returns the affinity to apply to a window whose current affinity is `current`, or `None`
/// when it already has the one `exclude` asks for.
fn affinity_change(current: u32, exclude: bool) -> Option<WINDOW_DISPLAY_AFFINITY> {
    let wanted = if exclude {
        WDA_EXCLUDEFROMCAPTURE
    } else {
        WDA_NONE
    };
    (current != wanted.0).then_some(wanted)
}

/// Sets whether a top-level window is excluded from screen capture
/// (`WDA_EXCLUDEFROMCAPTURE` when `exclude == true`, `WDA_NONE` when `false`).
///
/// Does nothing when the window already has that affinity. Calling
/// `SetWindowDisplayAffinity(WDA_NONE)` on a hidden window that carries a DWM system
/// backdrop makes DWM paint a stale, contentless "ghost" of it on screen until the window
/// is next shown, so a redundant `WDA_NONE` on a freshly created HUD window must be skipped.
pub fn set_exclude_from_capture(hwnd: isize, exclude: bool) -> windows::core::Result<()> {
    let hwnd = HWND(hwnd as *mut c_void);
    let mut current: u32 = 0;
    unsafe { GetWindowDisplayAffinity(hwnd, &mut current)? };
    match affinity_change(current, exclude) {
        Some(affinity) => unsafe { SetWindowDisplayAffinity(hwnd, affinity) },
        None => Ok(()),
    }
}

/// Marks a top-level window as excluded from screen capture (`WDA_EXCLUDEFROMCAPTURE`).
pub fn apply_exclude_from_capture(hwnd: isize) -> windows::core::Result<()> {
    set_exclude_from_capture(hwnd, true)
}

#[cfg(test)]
mod affinity_tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::WDA_MONITOR;

    #[test]
    fn affinity_change_skips_values_already_set() {
        assert_eq!(affinity_change(WDA_NONE.0, false), None);
        assert_eq!(affinity_change(WDA_EXCLUDEFROMCAPTURE.0, true), None);
        assert_eq!(
            affinity_change(WDA_NONE.0, true),
            Some(WDA_EXCLUDEFROMCAPTURE)
        );
        assert_eq!(
            affinity_change(WDA_EXCLUDEFROMCAPTURE.0, false),
            Some(WDA_NONE)
        );
        assert_eq!(affinity_change(WDA_MONITOR.0, false), Some(WDA_NONE));
    }
}

#[cfg(all(test, feature = "win-integration"))]
mod tests {
    use super::*;
    use std::ffi::c_void;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, GetWindowDisplayAffinity, RegisterClassExW,
        UnregisterClassW, CW_USEDEFAULT, WDA_EXCLUDEFROMCAPTURE, WNDCLASSEXW, WS_OVERLAPPEDWINDOW,
    };

    unsafe extern "system" fn test_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }

    #[test]
    fn single_instance_guard_rejects_duplicate_mutex() {
        let name = format!(
            "Local\\ShareStage.Test.SingleInstance.{}",
            std::process::id()
        );
        let first = SingleInstanceGuard::acquire(&name, "");
        assert!(first.is_some(), "first mutex acquisition should succeed");

        let duplicate = SingleInstanceGuard::acquire(&name, "");
        assert!(
            duplicate.is_none(),
            "duplicate mutex acquisition should be rejected"
        );

        drop(first);
        let reacquired = SingleInstanceGuard::acquire(&name, "");
        assert!(
            reacquired.is_some(),
            "mutex should be acquirable after dropping first guard"
        );
    }

    #[test]
    fn apply_exclude_from_capture_sets_wda_on_synthetic_window() {
        let class_name: Vec<u16> = format!("ShareStageWdaTestClass_{}\0", std::process::id())
            .encode_utf16()
            .collect();
        let title: Vec<u16> = "ShareStageWdaTest\0".encode_utf16().collect();

        let hinstance = unsafe { GetModuleHandleW(None).unwrap() };
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(test_wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        let atom = unsafe { RegisterClassExW(&wc) };
        assert_ne!(atom, 0, "RegisterClassExW should succeed");

        struct ClassCleanup(Vec<u16>, windows::Win32::Foundation::HINSTANCE);
        impl Drop for ClassCleanup {
            fn drop(&mut self) {
                unsafe {
                    let _ = UnregisterClassW(PCWSTR(self.0.as_ptr()), Some(self.1));
                }
            }
        }
        let _class_guard = ClassCleanup(class_name.clone(), hinstance.into());

        let hwnd = unsafe {
            CreateWindowExW(
                Default::default(),
                PCWSTR(class_name.as_ptr()),
                PCWSTR(title.as_ptr()),
                WS_OVERLAPPEDWINDOW,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                160,
                120,
                None,
                None,
                Some(hinstance.into()),
                None::<*const c_void>,
            )
            .expect("CreateWindowExW should succeed")
        };

        struct WindowCleanup(HWND);
        impl Drop for WindowCleanup {
            fn drop(&mut self) {
                unsafe {
                    let _ = DestroyWindow(self.0);
                }
            }
        }
        let _window_guard = WindowCleanup(hwnd);

        apply_exclude_from_capture(hwnd.0 as isize).expect("apply_exclude_from_capture");

        let mut affinity: u32 = 0;
        unsafe {
            GetWindowDisplayAffinity(hwnd, &mut affinity).expect("GetWindowDisplayAffinity");
        }
        assert_eq!(affinity, WDA_EXCLUDEFROMCAPTURE.0);

        set_exclude_from_capture(hwnd.0 as isize, false).expect("disable exclude_from_capture");
        unsafe {
            GetWindowDisplayAffinity(hwnd, &mut affinity).expect("GetWindowDisplayAffinity");
        }
        assert_eq!(affinity, WDA_NONE.0);

        assert!(apply_exclude_from_capture(0).is_err());
    }
}
