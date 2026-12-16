use std::cell::RefCell;

use core_domain::RectF;
use tiny_skia::Pixmap;
use windows::Win32::Foundation::{ERROR_INVALID_WINDOW_HANDLE, E_FAIL, HWND};
use windows::Win32::Graphics::Gdi::{
    CreateBitmap, CreateDIBSection, DeleteObject, GetDC, ReleaseDC, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, DIB_RGB_COLORS,
};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, DestroyIcon, IsWindow, HICON, ICONINFO, WM_APP,
};

use crate::gfx::fill_rounded_rect;
use crate::theme::Theme;

/// Window message delivered to `owner_hwnd` on system tray icon mouse/keyboard events.
pub const WM_APP_TRAY: u32 = WM_APP + 10;

/// Re-posted copy of `WM_APP_TRAY` that the Control Center wndproc queues so the runtime pump
/// (not the sent-message path) handles it. Never re-posted again, so it cannot bounce.
pub const WM_APP_TRAY_REQUEUED: u32 = WM_APP + 12;

const TRAY_ICON_UID: u32 = 1;

fn copy_utf16_z(dst: &mut [u16], text: &str) {
    dst.fill(0);
    let max = dst.len().saturating_sub(1);
    let mut i = 0;
    for ch in text.chars() {
        let mut buf = [0u16; 2];
        let units = ch.encode_utf16(&mut buf);
        if i + units.len() > max {
            break;
        }
        dst[i..i + units.len()].copy_from_slice(units);
        i += units.len();
    }
}

fn make_nid(owner_hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: owner_hwnd,
        uID: TRAY_ICON_UID,
        ..Default::default()
    }
}

/// Renders the ShareStage split-stage badge into a Win32 `HICON` (caller owns via `DestroyIcon`).
pub(crate) fn create_sharestage_hicon(
    size: u32,
    accent: [u8; 4],
    on_accent: [u8; 4],
) -> Option<HICON> {
    let sz = size.clamp(16, 256) as i32;
    let szf = sz as f32;
    let mut pm = Pixmap::new(sz as u32, sz as u32)?;
    let mut pmm = pm.as_mut();
    let rad = (szf * 0.22).max(2.0);
    fill_rounded_rect(
        &mut pmm,
        RectF {
            x: 0.0,
            y: 0.0,
            width: szf,
            height: szf,
        },
        rad,
        accent,
    );
    let pad = (szf * 0.22).round().max(2.0);
    let inner = (szf - pad * 2.0).max(4.0);
    let gap = (szf * 0.09).round().max(1.0);
    let left_w = ((inner - gap) * 0.55).max(2.0);
    let right_x = pad + left_w + gap;
    let right_w = (pad + inner - right_x).max(2.0);
    let inner_rad = (szf * 0.075).max(1.0);
    fill_rounded_rect(
        &mut pmm,
        RectF {
            x: pad,
            y: pad,
            width: left_w,
            height: inner,
        },
        inner_rad,
        on_accent,
    );
    fill_rounded_rect(
        &mut pmm,
        RectF {
            x: right_x,
            y: pad,
            width: right_w,
            height: inner,
        },
        inner_rad,
        on_accent,
    );

    unsafe {
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: sz,
                biHeight: -sz,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let screen = GetDC(None);
        let hbm_color =
            CreateDIBSection(Some(screen), &bmi, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        ReleaseDC(None, screen);
        if bits.is_null() {
            let _ = DeleteObject(hbm_color.into());
            return None;
        }
        let dst = std::slice::from_raw_parts_mut(bits as *mut u8, (sz * sz * 4) as usize);
        let (dst_chunks, _) = dst.as_chunks_mut::<4>();
        let (src_chunks, _) = pm.data().as_chunks::<4>();
        for (d, s) in dst_chunks.iter_mut().zip(src_chunks) {
            let a = s[3] as u32;
            if a == 0 {
                d.copy_from_slice(&[0, 0, 0, 0]);
            } else if a == 255 {
                d[0] = s[2];
                d[1] = s[1];
                d[2] = s[0];
                d[3] = 255;
            } else {
                d[0] = ((s[2] as u32 * 255) / a).min(255) as u8;
                d[1] = ((s[1] as u32 * 255) / a).min(255) as u8;
                d[2] = ((s[0] as u32 * 255) / a).min(255) as u8;
                d[3] = a as u8;
            }
        }
        let stride = (sz as usize).div_ceil(16) * 2;
        let mask = vec![0u8; stride * sz as usize];
        let hbm_mask = CreateBitmap(sz, sz, 1, 1, Some(mask.as_ptr().cast()));
        if hbm_mask.is_invalid() {
            let _ = DeleteObject(hbm_color.into());
            return None;
        }
        let ii = ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: hbm_mask,
            hbmColor: hbm_color,
        };
        let icon = CreateIconIndirect(&ii).ok();
        let _ = DeleteObject(hbm_color.into());
        let _ = DeleteObject(hbm_mask.into());
        icon
    }
}

/// Manages ShareStage's Windows notification area icon and removes it on `Drop`.
pub struct TrayController {
    owner_hwnd: HWND,
    icon: HICON,
    owns_icon: bool,
    tooltip: RefCell<String>,
}

impl TrayController {
    /// Registers the tray icon on `owner_hwnd` with `WM_APP_TRAY` callbacks.
    pub fn create(owner_hwnd: HWND, tooltip: &str, hicon: HICON) -> windows::core::Result<Self> {
        if owner_hwnd.is_invalid() || !unsafe { IsWindow(Some(owner_hwnd)).as_bool() } {
            return Err(windows::core::Error::from(ERROR_INVALID_WINDOW_HANDLE));
        }

        let (icon, owns_icon) = if hicon.is_invalid() {
            let theme = Theme::from_system();
            let fallback = create_sharestage_hicon(32, theme.accent, theme.palette.text_on_accent)
                .unwrap_or_default();
            (fallback, !fallback.is_invalid())
        } else {
            (hicon, false)
        };

        let mut nid = make_nid(owner_hwnd);
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = WM_APP_TRAY;
        nid.hIcon = icon;
        copy_utf16_z(&mut nid.szTip, tooltip);

        let added = unsafe {
            Shell_NotifyIconW(NIM_ADD, &nid).as_bool()
                || Shell_NotifyIconW(NIM_MODIFY, &nid).as_bool()
        };
        if !added {
            if owns_icon && !icon.is_invalid() {
                unsafe {
                    let _ = DestroyIcon(icon);
                }
            }
            return Err(windows::core::Error::new(
                E_FAIL,
                "Shell_NotifyIconW(NIM_ADD) failed",
            ));
        }

        Ok(Self {
            owner_hwnd,
            icon,
            owns_icon,
            tooltip: RefCell::new(tooltip.to_string()),
        })
    }

    /// Updates the tray icon hover tooltip text.
    pub fn update_tooltip(&self, tooltip: &str) {
        *self.tooltip.borrow_mut() = tooltip.to_string();
        let mut nid = make_nid(self.owner_hwnd);
        nid.uFlags = NIF_TIP;
        copy_utf16_z(&mut nid.szTip, tooltip);
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }

    /// Re-registers the tray icon after Explorer restarts (`TaskbarCreated`).
    pub fn re_add(&self) {
        let mut nid = make_nid(self.owner_hwnd);
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = WM_APP_TRAY;
        nid.hIcon = self.icon;
        copy_utf16_z(&mut nid.szTip, &self.tooltip.borrow());
        unsafe {
            if !Shell_NotifyIconW(NIM_ADD, &nid).as_bool() {
                let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
            }
        }
    }
}

impl Drop for TrayController {
    fn drop(&mut self) {
        if !self.owner_hwnd.is_invalid() {
            let nid = make_nid(self.owner_hwnd);
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            }
        }
        if self.owns_icon && !self.icon.is_invalid() {
            unsafe {
                let _ = DestroyIcon(self.icon);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tooltip_utf16_copy_preserves_surrogates_and_nul_termination() {
        let mut buf = [0xFFFFu16; 8];
        let text = "Share🎉Test";
        copy_utf16_z(&mut buf, text);
        // Max 7 UTF-16 code units + NUL: "Share" (5) + "🎉" (2) = 7, 'T' omitted cleanly.
        assert_eq!(buf[7], 0);
        let len = buf.iter().position(|&c| c == 0).unwrap();
        assert_eq!(String::from_utf16(&buf[..len]).unwrap(), "Share🎉");
    }

    #[test]
    fn create_sharestage_hicon_succeeds_and_cleans_up() {
        let icon = create_sharestage_hicon(32, [0x4C, 0xC2, 0xFF, 255], [0, 0, 0, 255])
            .expect("create_sharestage_hicon");
        assert!(!icon.is_invalid());
        unsafe {
            DestroyIcon(icon).expect("DestroyIcon");
        }
    }
}
