use windows::core::{w, PCWSTR};
use windows::Win32::System::Registry::{
    RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_BINARY, RRF_RT_REG_DWORD,
};

const PERSONALIZE_SUBKEY: PCWSTR =
    w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
const ACCENT_SUBKEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent");

/// Default WinUI 3 dark-mode accent color (`#4CC2FF`).
pub const DEFAULT_DARK_ACCENT: [u8; 4] = [0x4C, 0xC2, 0xFF, 0xFF];
/// Default WinUI 3 light-mode accent color (`#0067C0`).
pub const DEFAULT_LIGHT_ACCENT: [u8; 4] = [0x00, 0x67, 0xC0, 0xFF];

/// Windows theme mode and WinUI 3 accent color resolved from the Registry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowsThemeInfo {
    pub is_dark: bool,
    pub accent: [u8; 4],
}

/// Parses the 32-byte Windows `AccentPalette` binary blob into an RGBA accent color.
///
/// Dark mode uses `Light2` (index 1, bytes `4..8`) and light mode uses `Dark1` (index 4, bytes `16..20`),
/// forcing alpha to `255`. Falls back to WinUI 3 defaults if `bytes` has fewer than 32 bytes.
pub fn parse_accent_palette(bytes: &[u8], is_dark: bool) -> [u8; 4] {
    let fallback = if is_dark {
        DEFAULT_DARK_ACCENT
    } else {
        DEFAULT_LIGHT_ACCENT
    };
    if bytes.len() < 32 {
        return fallback;
    }
    let offset = if is_dark { 4 } else { 16 };
    [bytes[offset], bytes[offset + 1], bytes[offset + 2], 255]
}

/// Reads the current user's light/dark preference and accent color from the Windows Registry.
pub fn read_windows_theme() -> WindowsThemeInfo {
    let mut apps_use_light: u32 = 1;
    let mut dword_size = std::mem::size_of::<u32>() as u32;
    let theme_res = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PERSONALIZE_SUBKEY,
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut apps_use_light).cast()),
            Some(&mut dword_size),
        )
    };
    let is_dark = theme_res.is_ok() && apps_use_light == 0;

    let mut palette_buf = [0u8; 64];
    let mut palette_size = palette_buf.len() as u32;
    let accent_res = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            ACCENT_SUBKEY,
            w!("AccentPalette"),
            RRF_RT_REG_BINARY,
            None,
            Some(palette_buf.as_mut_ptr().cast()),
            Some(&mut palette_size),
        )
    };
    let accent = if accent_res.is_ok() {
        let len = (palette_size as usize).min(palette_buf.len());
        parse_accent_palette(&palette_buf[..len], is_dark)
    } else {
        parse_accent_palette(&[], is_dark)
    };

    WindowsThemeInfo { is_dark, accent }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accent_palette_handles_valid_and_truncated_bytes() {
        let mut raw = [0u8; 32];
        raw[4..8].copy_from_slice(&[10, 20, 30, 0]); // index 1 = Light2
        raw[16..20].copy_from_slice(&[40, 50, 60, 128]); // index 4 = Dark1
        assert_eq!(parse_accent_palette(&raw, true), [10, 20, 30, 255]);
        assert_eq!(parse_accent_palette(&raw, false), [40, 50, 60, 255]);
        // Missing or truncated (< 32 bytes) -> WinUI 3 defaults
        assert_eq!(
            parse_accent_palette(&[1, 2, 3], true),
            [0x4C, 0xC2, 0xFF, 0xFF]
        );
        assert_eq!(
            parse_accent_palette(&raw[..16], true),
            [0x4C, 0xC2, 0xFF, 0xFF]
        );
        assert_eq!(parse_accent_palette(&[], false), [0x00, 0x67, 0xC0, 0xFF]);
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn read_windows_theme_returns_opaque_accent() {
        let info = read_windows_theme();
        assert_eq!(info.accent[3], 255);
    }
}
