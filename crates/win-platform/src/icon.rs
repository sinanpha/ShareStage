use crate::windows_enum::{query_process_image_path, window_id_to_hwnd};
use core_domain::WindowId;
use std::ffi::c_void;
use std::mem::size_of;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GdiFlush, SelectObject,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ,
};
use windows::Win32::UI::Shell::{
    SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGFI_SMALLICON,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, DrawIconEx, GetClassLongPtrW, IsWindow, SendMessageTimeoutW, DI_NORMAL,
    GCLP_HICON, GCLP_HICONSM, GET_CLASS_LONG_INDEX, HICON, ICON_BIG, ICON_SMALL, ICON_SMALL2,
    SMTO_ABORTIFHUNG, WM_GETICON,
};

struct IconRef {
    handle: HICON,
    owned: bool,
}

impl Drop for IconRef {
    fn drop(&mut self) {
        if self.owned && !self.handle.is_invalid() {
            unsafe {
                let _ = DestroyIcon(self.handle);
            }
        }
    }
}

struct OwnedDc(HDC);

impl Drop for OwnedDc {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = DeleteDC(self.0);
            }
        }
    }
}

struct OwnedBitmap(HBITMAP);

impl Drop for OwnedBitmap {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = DeleteObject(self.0.into());
            }
        }
    }
}

struct SelectedBitmap {
    dc: HDC,
    prev: HGDIOBJ,
}

impl Drop for SelectedBitmap {
    fn drop(&mut self) {
        if !self.dc.is_invalid() && !self.prev.is_invalid() {
            unsafe {
                let _ = SelectObject(self.dc, self.prev);
            }
        }
    }
}

fn try_wm_geticon(hwnd: HWND, icon_kind: u32) -> Option<IconRef> {
    let mut result: usize = 0;
    let sent = unsafe {
        SendMessageTimeoutW(
            hwnd,
            WM_GETICON,
            WPARAM(icon_kind as usize),
            LPARAM(0),
            SMTO_ABORTIFHUNG,
            50,
            Some(&mut result),
        )
    };
    if sent.0 != 0 && result != 0 {
        let handle = HICON(result as *mut c_void);
        if !handle.is_invalid() {
            return Some(IconRef {
                handle,
                owned: false,
            });
        }
    }
    None
}

fn try_class_icon(hwnd: HWND, index: GET_CLASS_LONG_INDEX) -> Option<IconRef> {
    let ptr = unsafe { GetClassLongPtrW(hwnd, index) };
    if ptr != 0 {
        let handle = HICON(ptr as *mut c_void);
        if !handle.is_invalid() {
            return Some(IconRef {
                handle,
                owned: false,
            });
        }
    }
    None
}

fn try_shell_file_icon(hwnd: HWND, size: u32) -> Option<IconRef> {
    let exe_path = query_process_image_path(hwnd)?;
    if exe_path.contains('\0') {
        return None;
    }
    let wide: Vec<u16> = exe_path.encode_utf16().chain(std::iter::once(0)).collect();
    let mut shfi = SHFILEINFOW::default();
    let flags = SHGFI_ICON
        | if size <= 20 {
            SHGFI_SMALLICON
        } else {
            SHGFI_LARGEICON
        };
    let ok = unsafe {
        SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            Default::default(),
            Some(&mut shfi),
            size_of::<SHFILEINFOW>() as u32,
            flags,
        )
    };
    if ok != 0 && !shfi.hIcon.is_invalid() {
        Some(IconRef {
            handle: shfi.hIcon,
            owned: true,
        })
    } else {
        if !shfi.hIcon.is_invalid() {
            unsafe {
                let _ = DestroyIcon(shfi.hIcon);
            }
        }
        None
    }
}

fn resolve_window_icon(hwnd: HWND, size: u32) -> Option<IconRef> {
    let wm_order = if size <= 20 {
        [ICON_SMALL2, ICON_SMALL, ICON_BIG]
    } else {
        [ICON_BIG, ICON_SMALL2, ICON_SMALL]
    };
    for kind in wm_order {
        if let Some(icon) = try_wm_geticon(hwnd, kind) {
            return Some(icon);
        }
    }

    let class_order = if size <= 20 {
        [GCLP_HICONSM, GCLP_HICON]
    } else {
        [GCLP_HICON, GCLP_HICONSM]
    };
    for index in class_order {
        if let Some(icon) = try_class_icon(hwnd, index) {
            return Some(icon);
        }
    }

    try_shell_file_icon(hwnd, size)
}

/// Extracts a window's icon rendered at `size` x `size` as straight RGBA bytes (`size * size * 4`).
pub fn extract_window_icon_rgba(id: WindowId, size: u32) -> Option<Vec<u8>> {
    if size == 0 || size > 1024 {
        return None;
    }
    let byte_len = (size as usize).checked_mul(size as usize)?.checked_mul(4)?;
    let hwnd = window_id_to_hwnd(id)?;
    if unsafe { !IsWindow(Some(hwnd)).as_bool() } {
        return None;
    }

    let icon_ref = resolve_window_icon(hwnd, size)?;

    let mem_dc = unsafe { CreateCompatibleDC(None) };
    if mem_dc.is_invalid() {
        return None;
    }
    let _dc_guard = OwnedDc(mem_dc);

    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size as i32,
            biHeight: -(size as i32), // Top-down DIB
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };

    let mut bits_ptr: *mut c_void = std::ptr::null_mut();
    let bitmap =
        unsafe { CreateDIBSection(Some(mem_dc), &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0) }
            .ok()?;
    let _bmp_guard = OwnedBitmap(bitmap);
    if bits_ptr.is_null() {
        return None;
    }

    let prev = unsafe { SelectObject(mem_dc, bitmap.into()) };
    if prev.is_invalid() {
        return None;
    }
    let _sel_guard = SelectedBitmap { dc: mem_dc, prev };

    unsafe {
        std::ptr::write_bytes(bits_ptr.cast::<u8>(), 0, byte_len);
        DrawIconEx(
            mem_dc,
            0,
            0,
            icon_ref.handle,
            size as i32,
            size as i32,
            0,
            None,
            DI_NORMAL,
        )
        .ok()?;
        let _ = GdiFlush();
    }

    let bgra = unsafe { std::slice::from_raw_parts(bits_ptr.cast::<u8>(), byte_len) };
    let mut rgba = vec![0u8; byte_len];
    let mut has_alpha = false;
    let (bgra_chunks, _) = bgra.as_chunks::<4>();
    let (rgba_chunks, _) = rgba.as_chunks_mut::<4>();
    for (src, dst) in bgra_chunks.iter().zip(rgba_chunks.iter_mut()) {
        dst[0] = src[2];
        dst[1] = src[1];
        dst[2] = src[0];
        dst[3] = src[3];
        if src[3] != 0 {
            has_alpha = true;
        }
    }
    if !has_alpha {
        for px in rgba_chunks {
            if px[0] != 0 || px[1] != 0 || px[2] != 0 {
                px[3] = 255;
            }
        }
    }

    Some(rgba)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_window_icon_rejects_invalid_inputs() {
        assert_eq!(extract_window_icon_rgba(WindowId(0), 16), None);
        assert_eq!(extract_window_icon_rgba(WindowId(1), 0), None);
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn extract_window_icon_renders_rgba_without_gdi_leaks() {
        use windows::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows::Win32::System::Threading::{
            GetCurrentProcess, GetGuiResources, GR_GDIOBJECTS, GR_USEROBJECTS,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, LoadIconW, RegisterClassExW,
            SendMessageW, UnregisterClassW, CW_USEDEFAULT, ICON_BIG as WM_ICON_BIG,
            IDI_APPLICATION, WM_SETICON, WNDCLASSEXW, WS_OVERLAPPEDWINDOW,
        };

        unsafe extern "system" fn wnd_proc(
            hwnd: HWND,
            msg: u32,
            wparam: WPARAM,
            lparam: LPARAM,
        ) -> windows::Win32::Foundation::LRESULT {
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }

        let class_name: Vec<u16> = format!("ShareStageIconTestClass_{}\0", std::process::id())
            .encode_utf16()
            .collect();
        let title: Vec<u16> = "ShareStageIconTest\0".encode_utf16().collect();
        let hinstance = unsafe { GetModuleHandleW(None).unwrap() };

        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        let atom = unsafe { RegisterClassExW(&wc) };
        assert_ne!(atom, 0);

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
        let id = WindowId(hwnd.0 as usize as u64);

        // Warm up one-time Win32 shell/system icon caches before taking process handle baseline.
        let _ = extract_window_icon_rgba(id, 32);
        let app_icon = unsafe { LoadIconW(None, IDI_APPLICATION).expect("LoadIconW") };
        let proc_handle = unsafe { GetCurrentProcess() };
        let gdi_before = unsafe { GetGuiResources(proc_handle, GR_GDIOBJECTS) };
        let user_before = unsafe { GetGuiResources(proc_handle, GR_USEROBJECTS) };

        // 1. Test SHGetFileInfoW fallback across 25 iterations (4 handles/iter if leaked -> >=25).
        for _ in 0..25 {
            let rgba = extract_window_icon_rgba(id, 32)
                .expect("SHGetFileInfoW fallback should extract icon");
            assert_eq!(rgba.len(), 32 * 32 * 4);
            assert!(rgba.iter().any(|&b| b != 0));
        }

        // 2. Test WM_GETICON path with standard system IDI_APPLICATION icon across 25 iterations.
        unsafe {
            SendMessageW(
                hwnd,
                WM_SETICON,
                Some(WPARAM(WM_ICON_BIG as usize)),
                Some(LPARAM(app_icon.0 as isize)),
            );
        }
        for _ in 0..25 {
            let rgba_wm =
                extract_window_icon_rgba(id, 32).expect("WM_GETICON path should extract icon");
            assert_eq!(rgba_wm.len(), 32 * 32 * 4);
            assert!(rgba_wm.as_chunks::<4>().0.iter().any(|px| px[3] > 0));
        }

        let gdi_after = unsafe { GetGuiResources(proc_handle, GR_GDIOBJECTS) };
        let user_after = unsafe { GetGuiResources(proc_handle, GR_USEROBJECTS) };
        // Bound below iteration count (50) in case parallel tests briefly allocate a window DC.
        assert!(
            gdi_after.saturating_sub(gdi_before) < 10,
            "GDI objects leaked: before={gdi_before}, after={gdi_after}"
        );
        assert!(
            user_after.saturating_sub(user_before) < 10,
            "USER objects leaked: before={user_before}, after={user_after}"
        );
    }
}
