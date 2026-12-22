use core_domain::{WindowId, WindowInfo};
use std::ffi::c_void;
use std::mem::size_of;
use std::path::Path;
use windows::core::{BOOL, PWSTR};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_INSUFFICIENT_BUFFER, HANDLE, HWND, LPARAM, RECT,
};
use windows::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, EnumWindows, GetClassNameW, GetWindow, GetWindowLongW, GetWindowPlacement,
    GetWindowRect, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsIconic,
    IsWindow, IsWindowVisible, SetForegroundWindow, SetWindowPos, ShowWindow, GWL_EXSTYLE,
    GWL_STYLE, GW_OWNER, HWND_NOTOPMOST, HWND_TOPMOST, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SW_RESTORE, SW_SHOW, SW_SHOWNA, SW_SHOWNOACTIVATE, WINDOWPLACEMENT,
    WS_CAPTION, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
};

struct OwnedHandle(HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

struct EnumContext<'a> {
    excluded: &'a [WindowId],
    windows: Vec<WindowInfo>,
}

pub(crate) fn window_id_to_hwnd(id: WindowId) -> Option<HWND> {
    if id.0 == 0 {
        None
    } else {
        Some(HWND(id.0 as usize as *mut c_void))
    }
}

pub(crate) fn hwnd_to_window_id(hwnd: HWND) -> WindowId {
    WindowId(hwnd.0 as usize as u64)
}

/// Returns whether `id` still refers to an existing window (`IsWindow`), regardless of
/// visibility, cloaking, or virtual desktop.
pub fn is_window_alive(id: WindowId) -> bool {
    window_id_to_hwnd(id).is_some_and(|hwnd| unsafe { IsWindow(Some(hwnd)).as_bool() })
}

/// Queries the full Win32 executable path for the process owning `hwnd`.
pub(crate) fn query_process_image_path(hwnd: HWND) -> Option<String> {
    let mut pid: u32 = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    if pid == 0 {
        return None;
    }

    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let _guard = OwnedHandle(handle);

    let mut buf = vec![0u16; 512];
    loop {
        let mut len = buf.len() as u32;
        let res = unsafe {
            QueryFullProcessImageNameW(
                handle,
                PROCESS_NAME_FORMAT(0),
                PWSTR(buf.as_mut_ptr()),
                &mut len,
            )
        };
        match res {
            Ok(()) => return Some(String::from_utf16_lossy(&buf[..len as usize])),
            Err(err) if err.code() == ERROR_INSUFFICIENT_BUFFER.into() && buf.len() < 32_768 => {
                buf.resize(buf.len() * 2, 0);
            }
            Err(_) => return None,
        }
    }
}

fn process_basename(hwnd: HWND) -> String {
    let Some(path) = query_process_image_path(hwnd) else {
        return String::new();
    };
    Path::new(&path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("")
        .to_string()
}

fn read_window_title_raw(hwnd: HWND) -> Option<String> {
    unsafe {
        if !IsWindow(Some(hwnd)).as_bool() {
            return None;
        }
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return IsWindow(Some(hwnd)).as_bool().then(String::new);
        }
        let mut buf = vec![0u16; (len as usize) + 2];
        let copied = GetWindowTextW(hwnd, &mut buf);
        if copied <= 0 {
            return IsWindow(Some(hwnd)).as_bool().then(String::new);
        }
        Some(String::from_utf16_lossy(&buf[..copied as usize]))
    }
}

fn read_window_class(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    let len = unsafe { GetClassNameW(hwnd, &mut buf) };
    if len <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..len as usize])
}

fn rect_dimensions(rc: RECT) -> (u32, u32) {
    let width = (rc.right as i64 - rc.left as i64).max(0) as u32;
    let height = (rc.bottom as i64 - rc.top as i64).max(0) as u32;
    (width, height)
}

/// `DWM_CLOAKED_APP`: the window's own process (or a tool acting on it) cloaked it.
const DWM_CLOAKED_APP: u32 = 0x1;

/// The window's `DWMWA_CLOAKED` value; 0 when not cloaked or unreadable.
fn read_cloaked(hwnd: HWND) -> u32 {
    let mut cloaked: u32 = 0;
    let ok = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast(),
            size_of::<u32>() as u32,
        )
    }
    .is_ok();
    if ok {
        cloaked
    } else {
        0
    }
}

/// Whether a window with this cloak state belongs in the list.
///
/// Windows cloaks windows on other virtual desktops and hidden system frames
/// (`DWM_CLOAKED_SHELL` / `DWM_CLOAKED_INHERITED`): those stay out. Tab tools such as OffTab
/// group several app windows under one frame and app-cloak the tabs in the background
/// (`DWM_CLOAKED_APP` only); those are real documents the user can pick, so an app-cloaked
/// window stays in when it looks like a normal top-level window (a caption, no owner).
fn cloak_admits(cloaked: u32, style: u32, has_owner: bool) -> bool {
    match cloaked {
        0 => true,
        DWM_CLOAKED_APP => (style & WS_CAPTION.0) == WS_CAPTION.0 && !has_owner,
        _ => false,
    }
}

unsafe extern "system" fn enum_windows_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    if lparam.0 == 0 {
        return BOOL(0);
    }
    let ctx = &mut *(lparam.0 as *mut EnumContext<'_>);
    let id = hwnd_to_window_id(hwnd);
    if ctx.excluded.contains(&id) {
        return BOOL(1);
    }
    if !IsWindowVisible(hwnd).as_bool() {
        return BOOL(1);
    }
    let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
    if (ex_style & WS_EX_TOOLWINDOW.0) != 0 {
        return BOOL(1);
    }

    let cloaked = read_cloaked(hwnd);
    let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
    let has_owner = GetWindow(hwnd, GW_OWNER).is_ok_and(|owner| !owner.is_invalid());
    if !cloak_admits(cloaked, style, has_owner) {
        return BOOL(1);
    }

    let is_minimized = IsIconic(hwnd).as_bool();
    let (width, height) = if is_minimized {
        let mut placement = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        if GetWindowPlacement(hwnd, &mut placement).is_ok() {
            rect_dimensions(placement.rcNormalPosition)
        } else {
            let mut rect = RECT::default();
            if GetWindowRect(hwnd, &mut rect).is_ok() {
                rect_dimensions(rect)
            } else {
                (0, 0)
            }
        }
    } else {
        let mut rect = RECT::default();
        let got_bounds = DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&raw mut rect).cast(),
            size_of::<RECT>() as u32,
        )
        .is_ok()
            || GetWindowRect(hwnd, &mut rect).is_ok();
        if !got_bounds {
            return BOOL(1);
        }
        let dims = rect_dimensions(rect);
        if dims.0 == 0 || dims.1 == 0 {
            return BOOL(1);
        }
        dims
    };

    let Some(title) = read_window_title_raw(hwnd) else {
        return BOOL(1);
    };
    if title.trim().is_empty() {
        return BOOL(1);
    }

    let class_name = read_window_class(hwnd);
    let process_name = process_basename(hwnd);

    ctx.windows.push(WindowInfo {
        id,
        title,
        process_name,
        class_name,
        width,
        height,
        is_minimized,
    });

    BOOL(1)
}

/// Enumerates visible, non-tool top-level windows (not cloaked, or a tab tool's background tab) excluding any `WindowId` in `excluded`.
pub fn enumerate_shareable_windows(excluded: &[WindowId]) -> Vec<WindowInfo> {
    let mut ctx = EnumContext {
        excluded,
        windows: Vec::new(),
    };
    if let Err(err) = unsafe { EnumWindows(Some(enum_windows_proc), LPARAM(&raw mut ctx as isize)) }
    {
        tracing::warn!(error = ?err, "EnumWindows failed");
    }
    ctx.windows
}

/// Returns the current title of `id`, or `None` if the window handle is no longer valid.
pub fn get_window_title(id: WindowId) -> Option<String> {
    let hwnd = window_id_to_hwnd(id)?;
    read_window_title_raw(hwnd)
}

/// Returns `true` if `id` is a valid minimized (`IsIconic`) window.
pub fn is_window_minimized(id: WindowId) -> bool {
    let Some(hwnd) = window_id_to_hwnd(id) else {
        return false;
    };
    unsafe { IsWindow(Some(hwnd)).as_bool() && IsIconic(hwnd).as_bool() }
}

/// Returns `true` if `id` is a valid window its app has hidden, as when it goes to the tray.
pub fn is_window_hidden(id: WindowId) -> bool {
    window_id_to_hwnd(id).is_some_and(|hwnd| unsafe {
        IsWindow(Some(hwnd)).as_bool() && !IsWindowVisible(hwnd).as_bool()
    })
}

/// Restores a minimized or hidden window and brings it to the foreground.
pub fn restore_window(id: WindowId) {
    let Some(hwnd) = window_id_to_hwnd(id) else {
        return;
    };
    unsafe {
        if IsWindow(Some(hwnd)).as_bool() {
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            } else if !IsWindowVisible(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_SHOW);
            }
            let _ = SetForegroundWindow(hwnd);
        }
    }
}

/// Restores a minimized window without activating it, so the caller (the Quick Switcher) keeps
/// the foreground and is not closed by a deactivation. Does nothing for a window that is not
/// minimized.
pub fn restore_window_no_activate(id: WindowId) {
    let Some(hwnd) = window_id_to_hwnd(id) else {
        return;
    };
    unsafe {
        if IsWindow(Some(hwnd)).as_bool() && IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
    }
}

/// Restores or shows a window and puts it on top of the other apps' windows without activating
/// it, so the caller keeps the keyboard. An always-on-top window stays where it is: raising it
/// would cover the caller.
pub fn raise_window_no_activate(id: WindowId) {
    let Some(hwnd) = window_id_to_hwnd(id) else {
        return;
    };
    unsafe {
        if !IsWindow(Some(hwnd)).as_bool() {
            return;
        }
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        } else if !IsWindowVisible(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_SHOWNA);
        }
        if GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 == 0 {
            // `HWND_TOP` without activation leaves it under the window used just before the
            // caller. Out of the always-on-top group, a window lands above all the others.
            for after in [HWND_TOPMOST, HWND_NOTOPMOST] {
                let _ = SetWindowPos(
                    hwnd,
                    Some(after),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
                );
            }
        }
    }
}

struct UwpChildPidSearch {
    host_pid: u32,
    core_window_pid: Option<u32>,
    fallback_pid: Option<u32>,
}

unsafe extern "system" fn find_uwp_child_pid_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    if lparam.0 == 0 {
        return BOOL(0);
    }
    let state = &mut *(lparam.0 as *mut UwpChildPidSearch);
    let mut child_pid: u32 = 0;
    GetWindowThreadProcessId(hwnd, Some(&mut child_pid));
    if child_pid != 0 {
        if read_window_class(hwnd) == "Windows.UI.Core.CoreWindow" {
            state.core_window_pid = Some(child_pid);
            return BOOL(0);
        }
        if child_pid != state.host_pid && state.fallback_pid.is_none() {
            state.fallback_pid = Some(child_pid);
        }
    }
    BOOL(1)
}

/// Returns the owning process ID for `id`, resolving hosted UWP `ApplicationFrameWindow`
/// instances to their child `CoreWindow` (or non-host child) process ID when present.
pub fn get_window_pid(id: WindowId) -> Option<u32> {
    let hwnd = window_id_to_hwnd(id)?;
    let mut pid: u32 = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    if pid == 0 {
        return None;
    }

    if read_window_class(hwnd) == "ApplicationFrameWindow" {
        let mut search = UwpChildPidSearch {
            host_pid: pid,
            core_window_pid: None,
            fallback_pid: None,
        };
        let _ = unsafe {
            EnumChildWindows(
                Some(hwnd),
                Some(find_uwp_child_pid_proc),
                LPARAM(&raw mut search as isize),
            )
        };
        if let Some(child_pid) = search.core_window_pid.or(search.fallback_pid) {
            return Some(child_pid);
        }
    }

    Some(pid)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cloak_admits_background_tabs_but_not_shell_cloaked_windows() {
        let titled = WS_CAPTION.0 | 0x0004_0000;
        assert!(
            cloak_admits(0, 0, false),
            "uncloaked windows are judged elsewhere"
        );
        assert!(
            cloak_admits(DWM_CLOAKED_APP, titled, false),
            "a tab tool's background tab"
        );
        assert!(
            !cloak_admits(DWM_CLOAKED_APP, 0, false),
            "an app-cloaked frameless helper"
        );
        assert!(
            !cloak_admits(DWM_CLOAKED_APP, titled, true),
            "an app-cloaked owned popup"
        );
        assert!(!cloak_admits(0x2, titled, false), "another virtual desktop");
        assert!(!cloak_admits(0x4, titled, false), "inherited cloak");
        assert!(
            !cloak_admits(0x1 | 0x2, titled, false),
            "app and shell together"
        );
    }

    #[test]
    fn null_window_id_is_handled_safely() {
        assert_eq!(get_window_title(WindowId(0)), None);
        assert!(!is_window_minimized(WindowId(0)));
        restore_window(WindowId(0));
        restore_window_no_activate(WindowId(0));
        raise_window_no_activate(WindowId(0));
    }

    #[test]
    fn get_window_pid_returns_none_for_null_window() {
        assert_eq!(get_window_pid(WindowId(0)), None);
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn get_window_pid_resolves_current_process_for_synthetic_window() {
        let win = crate::hooks::test_support::SyntheticWindow::new("Pid Test");
        assert_eq!(get_window_pid(win.window_id()), Some(std::process::id()));
    }

    /// A tab tool (OffTab) app-cloaks the tabs in the background; they stay pickable.
    #[cfg(feature = "win-integration")]
    #[test]
    fn enumerate_lists_an_app_cloaked_background_tab() {
        use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_CLOAK};
        let win = crate::hooks::test_support::SyntheticWindow::new("Background Tab Test");
        unsafe {
            let _ = ShowWindow(win.hwnd(), SW_SHOWNOACTIVATE);
            let cloak = BOOL(1);
            DwmSetWindowAttribute(
                win.hwnd(),
                DWMWA_CLOAK,
                (&raw const cloak).cast(),
                size_of::<BOOL>() as u32,
            )
            .expect("cloak the window");
        }
        assert_eq!(read_cloaked(win.hwnd()), DWM_CLOAKED_APP);
        let listed = enumerate_shareable_windows(&[]);
        assert!(
            listed.iter().any(|w| w.id == win.window_id()),
            "the app-cloaked window is listed"
        );
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn enumerate_shareable_windows_respects_invariants_and_exclusions() {
        let all = enumerate_shareable_windows(&[]);
        for win in &all {
            assert!(!win.title.trim().is_empty());
            if !win.is_minimized {
                assert!(win.width > 0 && win.height > 0);
            }
        }
        if let Some(first) = all.first() {
            let filtered = enumerate_shareable_windows(&[first.id]);
            assert!(!filtered.iter().any(|w| w.id == first.id));
        }
    }
}
