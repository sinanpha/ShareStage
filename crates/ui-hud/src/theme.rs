use win_platform::{read_windows_theme, WindowsThemeInfo};

/// Straight (non-premultiplied) RGBA color token (`[R, G, B, A]`).
pub type Rgba = [u8; 4];

/// WinUI 3 color token palette for Light and Dark surfaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub text: Rgba,
    pub text2: Rgba,
    pub text3: Rgba,
    pub text_disabled: Rgba,
    pub card: Rgba,
    pub card_stroke: Rgba,
    pub control: Rgba,
    pub control_stroke: Rgba,
    pub hover: Rgba,
    pub pressed: Rgba,
    pub fallback_bg: Rgba,
    pub text_on_accent: Rgba,
    pub accent_disabled: Rgba,
    pub text_on_accent_disabled: Rgba,
    pub switch_off: Rgba,
    pub focus: Rgba,
    pub dialog: Rgba,
    pub dialog_footer: Rgba,
    pub dialog_stroke: Rgba,
    pub smoke: Rgba,
    pub critical: Rgba,
    pub divider: Rgba,
    pub popup_tint: Rgba,
    pub popup_solid: Rgba,
    pub popup_border: Rgba,
}

impl Palette {
    /// Returns the exact WinUI 3 Dark mode palette tokens (straight RGBA).
    pub const fn dark() -> Self {
        Self {
            text: [255, 255, 255, 255],
            text2: [255, 255, 255, 200],
            text3: [255, 255, 255, 139],
            text_disabled: [255, 255, 255, 93],
            card: [255, 255, 255, 13],
            card_stroke: [0, 0, 0, 26],
            control: [255, 255, 255, 15],
            control_stroke: [255, 255, 255, 18],
            hover: [255, 255, 255, 15],
            pressed: [255, 255, 255, 11],
            fallback_bg: [32, 32, 32, 255],
            text_on_accent: [0, 0, 0, 255],
            accent_disabled: [255, 255, 255, 40],
            text_on_accent_disabled: [255, 255, 255, 135],
            switch_off: [0, 0, 0, 26],
            focus: [255, 255, 255, 255],
            dialog: [43, 43, 43, 255],
            dialog_footer: [32, 32, 32, 255],
            dialog_stroke: [117, 117, 117, 102],
            smoke: [0, 0, 0, 77],
            critical: [255, 153, 164, 255],
            divider: [255, 255, 255, 21],
            popup_tint: [44, 44, 44, 217],
            popup_solid: [44, 44, 44, 255],
            popup_border: [58, 58, 58, 255],
        }
    }

    /// Returns the exact WinUI 3 Light mode palette tokens (straight RGBA).
    pub const fn light() -> Self {
        Self {
            text: [0, 0, 0, 228],
            text2: [0, 0, 0, 158],
            text3: [0, 0, 0, 114],
            text_disabled: [0, 0, 0, 92],
            card: [255, 255, 255, 179],
            card_stroke: [0, 0, 0, 15],
            control: [255, 255, 255, 179],
            control_stroke: [0, 0, 0, 15],
            hover: [0, 0, 0, 9],
            pressed: [0, 0, 0, 6],
            fallback_bg: [243, 243, 243, 255],
            text_on_accent: [255, 255, 255, 255],
            accent_disabled: [0, 0, 0, 55],
            text_on_accent_disabled: [255, 255, 255, 255],
            switch_off: [0, 0, 0, 6],
            focus: [0, 0, 0, 228],
            dialog: [255, 255, 255, 255],
            dialog_footer: [243, 243, 243, 255],
            dialog_stroke: [117, 117, 117, 102],
            smoke: [0, 0, 0, 77],
            critical: [196, 43, 28, 255],
            divider: [0, 0, 0, 15],
            popup_tint: [249, 249, 249, 224],
            popup_solid: [249, 249, 249, 255],
            popup_border: [229, 229, 229, 255],
        }
    }
}

/// Active Windows 11 UI theme combining mode (`is_dark`), `Palette`, and system `accent`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Theme {
    pub is_dark: bool,
    pub palette: Palette,
    pub accent: Rgba,
}

impl Theme {
    /// Builds a dark theme using `accent` (straight RGBA).
    pub const fn dark(accent: Rgba) -> Self {
        Self {
            is_dark: true,
            palette: Palette::dark(),
            accent,
        }
    }

    /// Builds a light theme using `accent` (straight RGBA).
    pub const fn light(accent: Rgba) -> Self {
        Self {
            is_dark: false,
            palette: Palette::light(),
            accent,
        }
    }

    /// Builds a theme from resolved `WindowsThemeInfo`.
    pub const fn from_info(info: WindowsThemeInfo) -> Self {
        if info.is_dark {
            Self::dark(info.accent)
        } else {
            Self::light(info.accent)
        }
    }

    /// Reads the current user's Light/Dark preference and `AccentPalette` from the Registry.
    pub fn from_system() -> Self {
        Self::from_info(read_windows_theme())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use win_platform::parse_accent_palette;

    fn blend(top: Rgba, under: Rgba) -> Rgba {
        let a = top[3] as f32 / 255.0;
        let inv = 1.0 - a;
        [
            (top[0] as f32 * a + under[0] as f32 * inv).round() as u8,
            (top[1] as f32 * a + under[1] as f32 * inv).round() as u8,
            (top[2] as f32 * a + under[2] as f32 * inv).round() as u8,
            255,
        ]
    }

    fn luma(c: Rgba) -> f32 {
        (c[0] as f32 + c[1] as f32 + c[2] as f32) / 3.0
    }

    #[test]
    fn both_palettes_meet_win11_contrast_budgets() {
        for (p, name) in [(Palette::dark(), "dark"), (Palette::light(), "light")] {
            let card_over_bg = blend(p.card, p.fallback_bg);
            let text_luma = luma(blend(p.text, card_over_bg));
            let text2_luma = luma(blend(p.text2, card_over_bg));
            let bg_luma = luma(card_over_bg);
            assert!(
                (text_luma - bg_luma).abs() >= 150.0,
                "{name} text contrast too low: {}",
                (text_luma - bg_luma).abs()
            );
            assert!(
                (text2_luma - bg_luma).abs() >= 100.0,
                "{name} text2 contrast too low: {}",
                (text2_luma - bg_luma).abs()
            );
        }
        assert_eq!(Palette::dark().text_on_accent, [0, 0, 0, 255]);
        assert_eq!(Palette::light().text_on_accent, [255, 255, 255, 255]);
    }

    #[test]
    fn palettes_match_exact_winui3_rgba_tokens() {
        let d = Palette::dark();
        assert_eq!(d.text, [255, 255, 255, 255]);
        assert_eq!(d.text2, [255, 255, 255, 200]);
        assert_eq!(d.text3, [255, 255, 255, 139]);
        assert_eq!(d.text_disabled, [255, 255, 255, 93]);
        assert_eq!(d.card, [255, 255, 255, 13]);
        assert_eq!(d.card_stroke, [0, 0, 0, 26]);
        assert_eq!(d.control, [255, 255, 255, 15]);
        assert_eq!(d.control_stroke, [255, 255, 255, 18]);
        assert_eq!(d.hover, [255, 255, 255, 15]);
        assert_eq!(d.pressed, [255, 255, 255, 11]);
        assert_eq!(d.fallback_bg, [32, 32, 32, 255]);
        assert_eq!(d.text_on_accent, [0, 0, 0, 255]);
        assert_eq!(d.accent_disabled, [255, 255, 255, 40]);
        assert_eq!(d.text_on_accent_disabled, [255, 255, 255, 135]);
        assert_eq!(d.switch_off, [0, 0, 0, 26]);
        assert_eq!(d.focus, [255, 255, 255, 255]);
        assert_eq!(d.dialog, [43, 43, 43, 255]);
        assert_eq!(d.dialog_footer, [32, 32, 32, 255]);
        assert_eq!(d.dialog_stroke, [117, 117, 117, 102]);
        assert_eq!(d.smoke, [0, 0, 0, 77]);
        assert_eq!(d.critical, [255, 153, 164, 255]);
        assert_eq!(d.divider, [255, 255, 255, 21]);
        assert_eq!(d.popup_tint, [44, 44, 44, 217]);
        assert_eq!(d.popup_solid, [44, 44, 44, 255]);
        assert_eq!(d.popup_border, [58, 58, 58, 255]);

        let l = Palette::light();
        assert_eq!(l.text, [0, 0, 0, 228]);
        assert_eq!(l.text2, [0, 0, 0, 158]);
        assert_eq!(l.text3, [0, 0, 0, 114]);
        assert_eq!(l.text_disabled, [0, 0, 0, 92]);
        assert_eq!(l.card, [255, 255, 255, 179]);
        assert_eq!(l.card_stroke, [0, 0, 0, 15]);
        assert_eq!(l.control, [255, 255, 255, 179]);
        assert_eq!(l.control_stroke, [0, 0, 0, 15]);
        assert_eq!(l.hover, [0, 0, 0, 9]);
        assert_eq!(l.pressed, [0, 0, 0, 6]);
        assert_eq!(l.fallback_bg, [243, 243, 243, 255]);
        assert_eq!(l.text_on_accent, [255, 255, 255, 255]);
        assert_eq!(l.accent_disabled, [0, 0, 0, 55]);
        assert_eq!(l.text_on_accent_disabled, [255, 255, 255, 255]);
        assert_eq!(l.switch_off, [0, 0, 0, 6]);
        assert_eq!(l.focus, [0, 0, 0, 228]);
        assert_eq!(l.dialog, [255, 255, 255, 255]);
        assert_eq!(l.dialog_footer, [243, 243, 243, 255]);
        assert_eq!(l.dialog_stroke, [117, 117, 117, 102]);
        assert_eq!(l.smoke, [0, 0, 0, 77]);
        assert_eq!(l.critical, [196, 43, 28, 255]);
        assert_eq!(l.divider, [0, 0, 0, 15]);
        assert_eq!(l.popup_tint, [249, 249, 249, 224]);
        assert_eq!(l.popup_solid, [249, 249, 249, 255]);
        assert_eq!(l.popup_border, [229, 229, 229, 255]);
    }

    #[test]
    fn theme_from_info_and_short_accent_palette_uses_winui_defaults() {
        let dark = Theme::from_info(WindowsThemeInfo {
            is_dark: true,
            accent: parse_accent_palette(&[1, 2, 3], true),
        });
        assert!(dark.is_dark);
        assert_eq!(dark.accent, [0x4C, 0xC2, 0xFF, 0xFF]);
        assert_eq!(dark.palette, Palette::dark());

        let light = Theme::from_info(WindowsThemeInfo {
            is_dark: false,
            accent: parse_accent_palette(&[], false),
        });
        assert!(!light.is_dark);
        assert_eq!(light.accent, [0x00, 0x67, 0xC0, 0xFF]);
        assert_eq!(light.palette, Palette::light());
    }
}
