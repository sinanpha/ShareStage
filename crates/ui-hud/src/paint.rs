//! Pure `tiny-skia` + `DirectWrite` WinUI 3 painter for ShareStage surfaces.
//!
//! Renders Control Center (5 tabs + `ContentDialog`), Floating Control Pill,
//! Live PiP Flyout, and Spotlight Quick Switcher without mutating system theme.

use core_domain::{LiveLayout, RectF, SplitRatio, StageState};
use tiny_skia::{BlendMode, Paint, PixmapMut, Rect, Transform};

use crate::gfx::{
    blit_rgba_rounded, fill_circle, fill_rect, fill_rounded_rect, stroke_rounded_rect,
    stroke_rounded_rect_inset,
};
use crate::layout::{
    compute_control_center_layout, compute_pip_layout, compute_switcher_layout, nav_logical_width,
    LayoutRect,
};
use crate::model::{ControlCenterTab, DialogState, Target, UiModel, HOTKEY_ACTION_IDS};
use crate::strings;
use crate::text::{
    draw_glyph_centered, draw_text_baseline, draw_text_centered, fit_text, text_width, wrap_text,
    FontFace,
};
use crate::text_input::TextInputState;
use crate::theme::{Palette, Rgba, Theme};

const TITLEBAR_HEIGHT: f32 = 32.0;
const CAPTION_BTN_WIDTH: f32 = 46.0;
const NAV_ITEM_HEIGHT: f32 = 40.0;
const NAV_MARGIN: f32 = 4.0;
const CONTENT_MARGIN: f32 = 24.0;
const CARD_PADDING: f32 = 16.0;
const CARD_HEIGHT_DESC: f32 = 64.0;
const CARD_HEIGHT_COMPACT: f32 = 48.0;
const SIBLING_GAP: f32 = 4.0;
const GROUP_GAP: f32 = 16.0;
const SWITCH_WIDTH: f32 = 40.0;
const SWITCH_HEIGHT: f32 = 20.0;
const SWITCH_LABEL_RESERVE: f32 = 52.0;
const BUTTON_HEIGHT: f32 = 32.0;
const BUTTON_MIN_WIDTH: f32 = 120.0;
const DIALOG_PADDING: f32 = 24.0;
const DIALOG_FOOTER_HEIGHT: f32 = 80.0;

const FS_CAPTION: f32 = 12.0;
const FS_BODY: f32 = 14.0;
const FS_SUBTITLE: f32 = 20.0;

const RADIUS_CONTROL: f32 = 4.0;
const RADIUS_CARD: f32 = 6.0;
const RADIUS_OVERLAY: f32 = 8.0;

const CLOSE_RED: Rgba = [196, 43, 28, 255];
const CLOSE_RED_PRESSED: Rgba = [196, 43, 28, 230];
const WHITE: Rgba = [255, 255, 255, 255];
const STATUS_LIVE: Rgba = [76, 194, 120, 255];
const STATUS_FROZEN: Rgba = [252, 185, 0, 255];

const GLYPH_MINIMIZE: char = '\u{E921}';
const GLYPH_MAXIMIZE: char = '\u{E922}';
const GLYPH_RESTORE: char = '\u{E923}';
const GLYPH_CLOSE: char = '\u{E8BB}';
const GLYPH_HAMBURGER: char = '\u{E700}';
const GLYPH_PRESENT: char = '\u{E7F4}';
const GLYPH_PRIVACY: char = '\u{EA18}';
const GLYPH_HOTKEYS: char = '\u{E765}';
const GLYPH_DISPLAY: char = '\u{E7F8}';
const GLYPH_SETTINGS: char = '\u{E713}';
const GLYPH_EXIT: char = '\u{E7E8}';
const GLYPH_SEARCH: char = '\u{E721}';
const GLYPH_LOCK: char = '\u{E72E}';
const GLYPH_CHEVRON_DOWN: char = '\u{E70D}';
const GLYPH_PIN: char = '\u{E718}';
const GLYPH_PINNED: char = '\u{E840}';

/// Borrowed straight-RGBA pixel slice for a live `240x135` PiP preview frame.
#[derive(Debug, Clone, Copy)]
pub struct PipFrameRef<'a> {
    pub width: u32,
    pub height: u32,
    pub rgba: &'a [u8],
}

#[derive(Clone, Copy)]
struct PaintCtx<'a> {
    pal: &'a Palette,
    accent: Rgba,
    is_dark: bool,
    scale: f32,
    hover: Option<Target>,
    pressed: Option<Target>,
    keyboard_focus: Option<Target>,
}

impl<'a> PaintCtx<'a> {
    fn new(theme: &'a Theme, model: &UiModel, scale: f32) -> Self {
        Self {
            pal: &theme.palette,
            accent: theme.accent,
            is_dark: theme.is_dark,
            scale: normalize_scale(scale),
            hover: model.hover,
            pressed: model.pressed,
            keyboard_focus: model.keyboard_focus,
        }
    }

    fn without_interaction(theme: &'a Theme, scale: f32) -> Self {
        Self {
            pal: &theme.palette,
            accent: theme.accent,
            is_dark: theme.is_dark,
            scale: normalize_scale(scale),
            hover: None,
            pressed: None,
            keyboard_focus: None,
        }
    }

    #[inline]
    fn px(&self, v: f32) -> f32 {
        (v * self.scale).round()
    }

    #[inline]
    fn fs(&self, size: f32) -> f32 {
        (size * self.scale).round().max(1.0)
    }

    #[inline]
    fn snap(&self, lx: f32, ly: f32, lw: f32, lh: f32) -> RectF {
        snap_rect(lx, ly, lw, lh, self.scale)
    }

    #[inline]
    fn is_hovered(&self, target: Target) -> bool {
        self.hover == Some(target)
    }

    #[inline]
    fn is_pressed(&self, target: Target) -> bool {
        self.hover == Some(target) && self.pressed == Some(target)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ButtonKind {
    Primary,
    Secondary,
    Disabled,
}

#[inline]
fn normalize_scale(scale: f32) -> f32 {
    if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    }
}

#[inline]
fn snap_rect(lx: f32, ly: f32, lw: f32, lh: f32, scale: f32) -> RectF {
    let x1 = (lx * scale).round();
    let y1 = (ly * scale).round();
    let x2 = ((lx + lw) * scale).round();
    let y2 = ((ly + lh) * scale).round();
    RectF {
        x: x1,
        y: y1,
        width: (x2 - x1).max(0.0),
        height: (y2 - y1).max(0.0),
    }
}

#[inline]
fn find_rect(rects: &[LayoutRect], target: Target) -> Option<RectF> {
    rects.iter().find(|r| r.target == target).map(|r| r.rect)
}

#[inline]
fn snap_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

#[inline]
fn clear_rect_transparent(pm: &mut PixmapMut<'_>, rect: RectF) {
    if rect.width <= 0.0 || rect.height <= 0.0 {
        return;
    }
    if let Some(r) = Rect::from_xywh(rect.x, rect.y, rect.width, rect.height) {
        let paint = Paint {
            blend_mode: BlendMode::Clear,
            anti_alias: false,
            ..Default::default()
        };
        pm.fill_rect(r, &paint, Transform::identity(), None);
    }
}

fn fill_window_backdrop(pm: &mut PixmapMut<'_>, transparent: bool, solid: Rgba) {
    pm.data_mut().fill(0);
    if !transparent {
        let full = RectF {
            x: 0.0,
            y: 0.0,
            width: pm.width() as f32,
            height: pm.height() as f32,
        };
        fill_rect(pm, full, solid);
    }
}

fn fill_popup_backdrop(pm: &mut PixmapMut<'_>, cx: &PaintCtx<'_>, has_acrylic: bool) {
    pm.data_mut().fill(0);
    let full = RectF {
        x: 0.0,
        y: 0.0,
        width: pm.width() as f32,
        height: pm.height() as f32,
    };
    let bg = if has_acrylic {
        cx.pal.popup_tint
    } else {
        cx.pal.popup_solid
    };
    fill_rect(pm, full, bg);
    stroke_rounded_rect_inset(pm, full, RADIUS_OVERLAY * cx.scale, cx.pal.popup_border);
}

fn text_mid(
    pm: &mut PixmapMut<'_>,
    face: FontFace,
    fs: f32,
    x: f32,
    mid_y: f32,
    text: &str,
    color: Rgba,
) -> f32 {
    draw_text_baseline(pm, face, fs, text, x, (mid_y + fs * 0.35).round(), color)
}

fn draw_app_icon(pm: &mut PixmapMut<'_>, cx: &PaintCtx<'_>, x: f32, y: f32, size: f32) {
    let rect = RectF {
        x,
        y,
        width: size,
        height: size,
    };
    fill_rounded_rect(pm, rect, 3.5 * cx.scale, cx.accent);
    let pad = (size * 0.22).round().max(2.0);
    let inner = (size - pad * 2.0).max(4.0);
    let gap = (1.5 * cx.scale).round().max(1.0);
    let left_w = ((inner - gap) * 0.55).max(2.0);
    let right_x = x + pad + left_w + gap;
    let right_w = (x + pad + inner - right_x).max(2.0);
    fill_rounded_rect(
        pm,
        RectF {
            x: x + pad,
            y: y + pad,
            width: left_w,
            height: inner,
        },
        1.2 * cx.scale,
        cx.pal.text_on_accent,
    );
    fill_rounded_rect(
        pm,
        RectF {
            x: right_x,
            y: y + pad,
            width: right_w,
            height: inner,
        },
        1.2 * cx.scale,
        cx.pal.text_on_accent,
    );
}

fn draw_settings_card(pm: &mut PixmapMut<'_>, cx: &PaintCtx<'_>, rect: RectF, hovered: bool) {
    let rad = RADIUS_CARD * cx.scale;
    fill_rounded_rect(pm, rect, rad, cx.pal.card);
    if hovered {
        fill_rounded_rect(pm, rect, rad, cx.pal.hover);
    }
    stroke_rounded_rect_inset(pm, rect, rad, cx.pal.card_stroke);
}

fn draw_card_text(
    pm: &mut PixmapMut<'_>,
    cx: &PaintCtx<'_>,
    x: f32,
    mid_y: f32,
    max_w: f32,
    title: &str,
    desc: Option<(&str, Rgba)>,
) {
    let max_w = max_w.max(20.0);
    let bfs = cx.fs(FS_BODY);
    let cfs = cx.fs(FS_CAPTION);
    let fitted_title = fit_text(FontFace::Regular, bfs, title, max_w);
    match desc {
        None => {
            text_mid(
                pm,
                FontFace::Regular,
                bfs,
                x,
                mid_y,
                &fitted_title,
                cx.pal.text,
            );
        }
        Some((d, d_color)) => {
            let fitted_desc = fit_text(FontFace::Regular, cfs, d, max_w);
            text_mid(
                pm,
                FontFace::Regular,
                bfs,
                x,
                mid_y - cx.px(9.0),
                &fitted_title,
                cx.pal.text,
            );
            text_mid(
                pm,
                FontFace::Regular,
                cfs,
                x,
                mid_y + cx.px(10.0),
                &fitted_desc,
                d_color,
            );
        }
    }
}

fn draw_toggle_switch(
    pm: &mut PixmapMut<'_>,
    cx: &PaintCtx<'_>,
    sw: RectF,
    on: bool,
    enabled: bool,
    target: Target,
) {
    let hovered = enabled && (cx.is_hovered(target) || cx.is_pressed(target));
    let mid_y = sw.y + sw.height * 0.5;
    let rad = sw.height * 0.5;
    let knob_r = if hovered { 7.0 } else { 6.0 } * cx.scale;

    if on {
        let track_fill = if enabled {
            cx.accent
        } else {
            cx.pal.accent_disabled
        };
        fill_rounded_rect(pm, sw, rad, track_fill);
        let knob_color = if enabled {
            cx.pal.text_on_accent
        } else {
            cx.pal.text_on_accent_disabled
        };
        fill_circle(pm, sw.x + sw.width - rad, mid_y, knob_r, knob_color);
    } else {
        let ink = if enabled {
            cx.pal.text2
        } else {
            cx.pal.text_disabled
        };
        fill_rounded_rect(pm, sw, rad, cx.pal.switch_off);
        if hovered {
            fill_rounded_rect(pm, sw, rad, cx.pal.hover);
        }
        stroke_rounded_rect_inset(pm, sw, rad, ink);
        fill_circle(pm, sw.x + rad, mid_y, knob_r, ink);
    }

    let bfs = cx.fs(FS_BODY);
    let label = if on { strings::ON } else { strings::OFF };
    let label_w = text_width(FontFace::Regular, bfs, label);
    let label_color = if enabled {
        cx.pal.text
    } else {
        cx.pal.text_disabled
    };
    text_mid(
        pm,
        FontFace::Regular,
        bfs,
        sw.x - cx.px(12.0) - label_w,
        mid_y,
        label,
        label_color,
    );
}

fn draw_button(
    pm: &mut PixmapMut<'_>,
    cx: &PaintCtx<'_>,
    rect: RectF,
    label: &str,
    kind: ButtonKind,
    target: Target,
) {
    let rad = RADIUS_CONTROL * cx.scale;
    let hovered = kind != ButtonKind::Disabled && cx.is_hovered(target);
    let pressed = kind != ButtonKind::Disabled && cx.is_pressed(target);

    let text_color = match kind {
        ButtonKind::Primary => {
            let a = if pressed {
                204
            } else if hovered {
                230
            } else {
                255
            };
            fill_rounded_rect(pm, rect, rad, [cx.accent[0], cx.accent[1], cx.accent[2], a]);
            cx.pal.text_on_accent
        }
        ButtonKind::Secondary => {
            fill_rounded_rect(pm, rect, rad, cx.pal.control);
            if pressed {
                fill_rounded_rect(pm, rect, rad, cx.pal.pressed);
            } else if hovered {
                fill_rounded_rect(pm, rect, rad, cx.pal.hover);
            }
            stroke_rounded_rect_inset(pm, rect, rad, cx.pal.control_stroke);
            if pressed {
                cx.pal.text2
            } else {
                cx.pal.text
            }
        }
        ButtonKind::Disabled => {
            fill_rounded_rect(pm, rect, rad, cx.pal.accent_disabled);
            cx.pal.text_on_accent_disabled
        }
    };

    let fs = cx.fs(FS_BODY);
    let fitted = fit_text(
        FontFace::Regular,
        fs,
        label,
        (rect.width - cx.px(12.0)).max(8.0),
    );
    draw_text_centered(pm, FontFace::Regular, fs, &fitted, rect, text_color);
}

#[allow(clippy::too_many_arguments)]
fn draw_switch_card(
    pm: &mut PixmapMut<'_>,
    cx: &PaintCtx<'_>,
    content_x: f32,
    content_w: f32,
    y: f32,
    title: &str,
    desc: &str,
    on: bool,
    target: Target,
) {
    let sw_x = content_x + content_w - CARD_PADDING - SWITCH_WIDTH;
    let card_r = cx.snap(content_x, y, content_w, CARD_HEIGHT_DESC);
    draw_settings_card(pm, cx, card_r, false);
    let sw_r = cx.snap(
        sw_x,
        y + (CARD_HEIGHT_DESC - SWITCH_HEIGHT) * 0.5,
        SWITCH_WIDTH,
        SWITCH_HEIGHT,
    );
    let text_x = card_r.x + cx.px(CARD_PADDING);
    let max_w = (sw_r.x - cx.px(SWITCH_LABEL_RESERVE) - text_x).max(20.0);
    draw_card_text(
        pm,
        cx,
        text_x,
        card_r.y + card_r.height * 0.5,
        max_w,
        title,
        Some((desc, cx.pal.text2)),
    );
    draw_toggle_switch(pm, cx, sw_r, on, true, target);
}

#[allow(clippy::too_many_arguments)]
fn draw_action_card(
    pm: &mut PixmapMut<'_>,
    cx: &PaintCtx<'_>,
    content_x: f32,
    content_w: f32,
    y: f32,
    title: &str,
    desc: &str,
    btn_label: &str,
    target: Target,
) {
    let btn_x = content_x + content_w - CARD_PADDING - BUTTON_MIN_WIDTH;
    let card_r = cx.snap(content_x, y, content_w, CARD_HEIGHT_DESC);
    draw_settings_card(pm, cx, card_r, false);
    let btn_r = cx.snap(
        btn_x,
        y + (CARD_HEIGHT_DESC - BUTTON_HEIGHT) * 0.5,
        BUTTON_MIN_WIDTH,
        BUTTON_HEIGHT,
    );
    let text_x = card_r.x + cx.px(CARD_PADDING);
    let max_w = (btn_r.x - cx.px(12.0) - text_x).max(20.0);
    draw_card_text(
        pm,
        cx,
        text_x,
        card_r.y + card_r.height * 0.5,
        max_w,
        title,
        Some((desc, cx.pal.text2)),
    );
    draw_button(pm, cx, btn_r, btn_label, ButtonKind::Secondary, target);
}

fn draw_pip_preview_box(
    pm: &mut PixmapMut<'_>,
    cx: &PaintCtx<'_>,
    preview_r: RectF,
    pip: Option<PipFrameRef<'_>>,
    empty_label: &str,
    placeholder_bg: Rgba,
) {
    let rad = RADIUS_CARD * cx.scale;
    if let Some(frame) = pip {
        blit_rgba_rounded(pm, frame.rgba, frame.width, frame.height, preview_r, rad);
        stroke_rounded_rect_inset(pm, preview_r, rad, cx.pal.card_stroke);
        return;
    }

    fill_rounded_rect(pm, preview_r, rad, placeholder_bg);
    stroke_rounded_rect_inset(pm, preview_r, rad, cx.pal.card_stroke);
    draw_glyph_centered(
        pm,
        cx.fs(22.0),
        GLYPH_PRESENT,
        preview_r.x + preview_r.width * 0.5,
        preview_r.y + preview_r.height * 0.42,
        cx.pal.text2,
    );
    let cfs = cx.fs(FS_CAPTION);
    let fitted = fit_text(
        FontFace::Regular,
        cfs,
        empty_label,
        (preview_r.width - cx.px(16.0)).max(20.0),
    );
    let tw = text_width(FontFace::Regular, cfs, &fitted);
    text_mid(
        pm,
        FontFace::Regular,
        cfs,
        preview_r.x + (preview_r.width - tw) * 0.5,
        preview_r.y + preview_r.height * 0.72,
        &fitted,
        cx.pal.text2,
    );
}

fn draw_text_input(
    pm: &mut PixmapMut<'_>,
    cx: &PaintCtx<'_>,
    rect: RectF,
    state: &TextInputState,
    placeholder: &str,
    left_icon: Option<char>,
    target: Target,
) {
    let rad = RADIUS_CONTROL * cx.scale;
    fill_rounded_rect(pm, rect, rad, cx.pal.control);
    if cx.is_hovered(target) && !state.focused {
        fill_rounded_rect(pm, rect, rad, cx.pal.hover);
    }
    stroke_rounded_rect_inset(pm, rect, rad, cx.pal.control_stroke);

    if state.focused {
        let line_h = cx.px(2.0).max(2.0);
        fill_rect(
            pm,
            RectF {
                x: rect.x + 1.0,
                y: rect.y + rect.height - line_h,
                width: (rect.width - 2.0).max(0.0),
                height: line_h,
            },
            cx.accent,
        );
    }

    let mid_y = rect.y + rect.height * 0.5;
    let pad_x = cx.px(10.0);
    let text_x = if let Some(icon) = left_icon {
        draw_glyph_centered(
            pm,
            cx.fs(14.0),
            icon,
            rect.x + cx.px(18.0),
            mid_y,
            cx.pal.text2,
        );
        rect.x + cx.px(34.0)
    } else {
        rect.x + pad_x
    };
    let max_text_w = (rect.x + rect.width - pad_x - text_x).max(8.0);
    let fs = cx.fs(FS_BODY);
    let baseline = (mid_y + fs * 0.35).round();
    let caret_h = (rect.height - cx.px(12.0)).max(6.0);
    let caret_y = (mid_y - caret_h * 0.5).round();
    let caret_w = cx.px(1.5).max(1.0);

    let (display_str, ime_range) = state.display_text_with_ime();
    if display_str.is_empty() {
        let ph = fit_text(FontFace::Regular, fs, placeholder, max_text_w);
        draw_text_baseline(
            pm,
            FontFace::Regular,
            fs,
            &ph,
            text_x,
            baseline,
            cx.pal.text3,
        );
        if state.focused {
            fill_rect(
                pm,
                RectF {
                    x: text_x.round(),
                    y: caret_y,
                    width: caret_w,
                    height: caret_h,
                },
                cx.pal.text,
            );
        }
        return;
    }

    let ul_y = (baseline + cx.px(2.0))
        .min(rect.y + rect.height - cx.px(4.0))
        .round();
    let ul_h = cx.px(1.5).max(1.0);
    let full_w = text_width(FontFace::Regular, fs, &display_str);

    if full_w <= max_text_w {
        if ime_range.is_none() {
            if let Some((a, b)) = state.selection {
                let sa = snap_char_boundary(&display_str, a.min(b));
                let sb = snap_char_boundary(&display_str, a.max(b));
                if sa < sb {
                    let sx = text_x + text_width(FontFace::Regular, fs, &display_str[..sa]);
                    let ex = text_x + text_width(FontFace::Regular, fs, &display_str[..sb]);
                    let sel_h = (rect.height - cx.px(10.0)).max(8.0);
                    fill_rect(
                        pm,
                        RectF {
                            x: sx,
                            y: (mid_y - sel_h * 0.5).round(),
                            width: (ex - sx).max(1.0),
                            height: sel_h,
                        },
                        [cx.accent[0], cx.accent[1], cx.accent[2], 90],
                    );
                }
            }
        }

        draw_text_baseline(
            pm,
            FontFace::Regular,
            fs,
            &display_str,
            text_x,
            baseline,
            cx.pal.text,
        );

        if let Some((start, end)) = ime_range {
            let s_idx = snap_char_boundary(&display_str, start);
            let e_idx = snap_char_boundary(&display_str, end);
            if s_idx < e_idx {
                let ux0 = text_x + text_width(FontFace::Regular, fs, &display_str[..s_idx]);
                let ux1 = text_x + text_width(FontFace::Regular, fs, &display_str[..e_idx]);
                fill_rect(
                    pm,
                    RectF {
                        x: ux0,
                        y: ul_y,
                        width: (ux1 - ux0).max(2.0),
                        height: ul_h,
                    },
                    cx.pal.text,
                );
            }
        }

        if state.focused {
            let caret_idx = ime_range
                .map(|(_, end)| snap_char_boundary(&display_str, end))
                .unwrap_or_else(|| snap_char_boundary(&display_str, state.cursor));
            let caret_x = text_x + text_width(FontFace::Regular, fs, &display_str[..caret_idx]);
            fill_rect(
                pm,
                RectF {
                    x: caret_x.round(),
                    y: caret_y,
                    width: caret_w,
                    height: caret_h,
                },
                cx.pal.text,
            );
        }
    } else {
        let fitted = fit_text(FontFace::Regular, fs, &display_str, max_text_w);
        let fw = draw_text_baseline(
            pm,
            FontFace::Regular,
            fs,
            &fitted,
            text_x,
            baseline,
            cx.pal.text,
        );
        if ime_range.is_some() {
            fill_rect(
                pm,
                RectF {
                    x: text_x,
                    y: ul_y,
                    width: (fw - text_x).max(2.0),
                    height: ul_h,
                },
                cx.pal.text,
            );
        }
        if state.focused {
            let cx_pos = fw.min(rect.x + rect.width - pad_x).round();
            fill_rect(
                pm,
                RectF {
                    x: cx_pos,
                    y: caret_y,
                    width: caret_w,
                    height: caret_h,
                },
                cx.pal.text,
            );
        }
    }
}

fn is_switch_target(target: Target) -> bool {
    matches!(
        target,
        Target::PresentToggleHdmi
            | Target::PresentToggleTeams
            | Target::ToggleAutoShield
            | Target::ToggleAutoResume
            | Target::ToggleSmartCursor
            | Target::ToggleShowCursor
            | Target::ToggleHideHudFromCapture
            | Target::DisplayToggleHdmiTopmost
            | Target::SettingsToggleAutostart
            | Target::SettingsToggleAutoHdmi
    )
}

fn draw_focus_ring(pm: &mut PixmapMut<'_>, cx: &PaintCtx<'_>, rects: &[LayoutRect]) {
    let Some(target) = cx.keyboard_focus else {
        return;
    };
    let Some(r) = find_rect(rects, target) else {
        return;
    };
    let rad = if is_switch_target(target) {
        r.height * 0.5
    } else {
        RADIUS_CONTROL * cx.scale
    };
    let g = cx.px(2.0).max(2.0);
    let ring = RectF {
        x: r.x - g,
        y: r.y - g,
        width: r.width + 2.0 * g,
        height: r.height + 2.0 * g,
    };
    stroke_rounded_rect(pm, ring, rad + g, cx.pal.focus, g);
}

fn stage_dot_color(pal: &Palette, state: &StageState) -> Rgba {
    match state {
        StageState::Standby => pal.text3,
        StageState::Live(_) => STATUS_LIVE,
        StageState::Frozen { .. } => STATUS_FROZEN,
        StageState::Curtain { .. } => pal.text2,
        StageState::AutoShielded { .. } => pal.critical,
    }
}

fn is_soft_minimized(state: &StageState) -> bool {
    match state {
        StageState::Frozen {
            soft_minimize: true,
            ..
        } => true,
        StageState::Live(LiveLayout::Split { a, b, .. }) => {
            a.feed == core_domain::SlotFeed::SoftFrozen
                || b.feed == core_domain::SlotFeed::SoftFrozen
        }
        _ => false,
    }
}

fn pip_output_label(hdmi: bool, teams: bool) -> &'static str {
    match (hdmi, teams) {
        (true, true) => strings::PIP_OUTPUT_BOTH,
        (true, false) => strings::PIP_OUTPUT_HDMI,
        (false, true) => strings::PIP_OUTPUT_TEAMS,
        (false, false) => strings::PIP_OUTPUT_NONE,
    }
}

// ---------------------------------------------------------------- Control Center

/// Paints the ShareStage Control Center window (titlebar, NavigationView, active tab, optional `ContentDialog`).
pub fn paint_control_center(
    pm: &mut PixmapMut<'_>,
    model: &UiModel,
    rects: &[LayoutRect],
    theme: &Theme,
    pip: Option<PipFrameRef<'_>>,
    has_mica: bool,
    scale: f32,
) {
    let scale = normalize_scale(scale);
    let w = pm.width() as f32;
    let h = pm.height() as f32;

    if !matches!(model.dialog, DialogState::None) {
        let mut under = model.clone();
        under.dialog = DialogState::None;
        under.hover = None;
        under.pressed = None;
        under.keyboard_focus = None;
        let under_rects = compute_control_center_layout(&under, w, h, scale);
        paint_control_center_inner(pm, &under, &under_rects, theme, pip, has_mica, scale);

        fill_rect(
            pm,
            RectF {
                x: 0.0,
                y: 0.0,
                width: w,
                height: h,
            },
            theme.palette.smoke,
        );
        let cx = PaintCtx::new(theme, model, scale);
        paint_content_dialog(pm, &cx, model, rects, w / scale, h / scale);
        draw_focus_ring(pm, &cx, rects);
        return;
    }

    paint_control_center_inner(pm, model, rects, theme, pip, has_mica, scale);
    let cx = PaintCtx::new(theme, model, scale);
    draw_focus_ring(pm, &cx, rects);
}

fn paint_control_center_inner(
    pm: &mut PixmapMut<'_>,
    model: &UiModel,
    rects: &[LayoutRect],
    theme: &Theme,
    pip: Option<PipFrameRef<'_>>,
    has_mica: bool,
    scale: f32,
) {
    fill_window_backdrop(pm, has_mica, theme.palette.fallback_bg);
    let cx = PaintCtx::new(theme, model, scale);
    let pm_w = pm.width() as f32;
    let pm_h = pm.height() as f32;
    let logical_w = pm_w / scale;
    let logical_h = pm_h / scale;

    let nav_w = nav_logical_width(model, logical_w);
    let content_x = nav_w + CONTENT_MARGIN;
    let content_w = (logical_w - nav_w - CONTENT_MARGIN * 2.0).max(160.0);
    let scroll_l = (model.scroll_y / scale).max(0.0);
    let start_y = TITLEBAR_HEIGHT + CONTENT_MARGIN - scroll_l;

    let content_end_y = paint_tab_content(
        pm, &cx, model, pip, content_x, content_w, start_y, logical_h,
    );

    // Thin scrollbar on right edge when content exceeds viewport height below titlebar.
    let total_content_h = (content_end_y + scroll_l) - TITLEBAR_HEIGHT;
    let viewport_h = (logical_h - TITLEBAR_HEIGHT).max(1.0);
    if total_content_h > viewport_h + 0.5 {
        let title_px = cx.px(TITLEBAR_HEIGHT);
        let vp_px = (pm_h - title_px).max(1.0);
        let frac = (viewport_h / total_content_h).clamp(0.05, 1.0);
        let bar_h = (vp_px * frac).max(34.0 * scale).min(vp_px);
        let max_scroll = ((total_content_h - viewport_h) * scale).max(1.0);
        let ratio = (model.scroll_y / max_scroll).clamp(0.0, 1.0);
        let bar_y = title_px + ratio * (vp_px - bar_h);
        let bar_col = if cx.is_dark {
            [255, 255, 255, 84]
        } else {
            [0, 0, 0, 84]
        };
        fill_rounded_rect(
            pm,
            RectF {
                x: pm_w - 6.0 * scale,
                y: bar_y,
                width: 3.0 * scale,
                height: bar_h,
            },
            1.5 * scale,
            bar_col,
        );
    }

    // Clear and repaint the 32 px titlebar strip so scrolled content never bleeds into chrome.
    let title_strip = RectF {
        x: 0.0,
        y: 0.0,
        width: pm_w,
        height: cx.px(TITLEBAR_HEIGHT),
    };
    clear_rect_transparent(pm, title_strip);
    if !has_mica {
        fill_rect(pm, title_strip, cx.pal.fallback_bg);
    }
    paint_titlebar(pm, &cx, model, rects, logical_w);
    paint_navigation_view(pm, &cx, model, rects, nav_w);
}

fn paint_titlebar(
    pm: &mut PixmapMut<'_>,
    cx: &PaintCtx<'_>,
    model: &UiModel,
    rects: &[LayoutRect],
    logical_w: f32,
) {
    let th = cx.px(TITLEBAR_HEIGHT);
    let mid_y = th * 0.5;
    let icon_sz = cx.px(16.0);
    draw_app_icon(pm, cx, cx.px(16.0), ((th - icon_sz) * 0.5).round(), icon_sz);
    text_mid(
        pm,
        FontFace::Regular,
        cx.fs(FS_CAPTION),
        cx.px(44.0),
        mid_y,
        strings::APP_NAME,
        cx.pal.text,
    );

    let min_x = (logical_w - CAPTION_BTN_WIDTH * 3.0).max(0.0);
    let max_x = (logical_w - CAPTION_BTN_WIDTH * 2.0).max(min_x);
    let close_x = (logical_w - CAPTION_BTN_WIDTH).max(max_x);
    let fallback_buttons = [
        (
            Target::Minimize,
            cx.snap(min_x, 0.0, max_x - min_x, TITLEBAR_HEIGHT),
        ),
        (
            Target::Maximize,
            cx.snap(max_x, 0.0, close_x - max_x, TITLEBAR_HEIGHT),
        ),
        (
            Target::Close,
            cx.snap(close_x, 0.0, logical_w - close_x, TITLEBAR_HEIGHT),
        ),
    ];

    for (target, fallback_rect) in fallback_buttons {
        let r = find_rect(rects, target).unwrap_or(fallback_rect);
        let hovered = cx.is_hovered(target);
        let pressed = cx.is_pressed(target);
        let is_close = target == Target::Close;
        let bg = match (is_close, hovered, pressed) {
            (_, false, _) => None,
            (true, true, false) => Some(CLOSE_RED),
            (true, true, true) => Some(CLOSE_RED_PRESSED),
            (false, true, false) => Some(cx.pal.hover),
            (false, true, true) => Some(cx.pal.pressed),
        };
        if let Some(col) = bg {
            fill_rect(pm, r, col);
        }
        let glyph_col = if is_close && hovered {
            WHITE
        } else if pressed {
            cx.pal.text2
        } else {
            cx.pal.text
        };
        let glyph = match target {
            Target::Minimize => GLYPH_MINIMIZE,
            Target::Maximize if model.maximized => GLYPH_RESTORE,
            Target::Maximize => GLYPH_MAXIMIZE,
            Target::Close => GLYPH_CLOSE,
            _ => continue,
        };
        draw_glyph_centered(
            pm,
            cx.fs(10.0),
            glyph,
            r.x + r.width * 0.5,
            r.y + r.height * 0.5,
            glyph_col,
        );
    }
}

fn paint_navigation_view(
    pm: &mut PixmapMut<'_>,
    cx: &PaintCtx<'_>,
    model: &UiModel,
    rects: &[LayoutRect],
    nav_w: f32,
) {
    let expanded = nav_w > 100.0;
    let rad = RADIUS_CONTROL * cx.scale;
    let icon_sz = cx.fs(16.0);
    let body_fs = cx.fs(FS_BODY);
    let icon_cx = cx.px(24.0);
    let label_x = cx.px(48.0);

    let toggle_rect = find_rect(rects, Target::NavToggle)
        .unwrap_or_else(|| cx.snap(NAV_MARGIN, TITLEBAR_HEIGHT + NAV_MARGIN, 40.0, 36.0));
    if cx.is_pressed(Target::NavToggle) {
        fill_rounded_rect(pm, toggle_rect, rad, cx.pal.pressed);
    } else if cx.is_hovered(Target::NavToggle) {
        fill_rounded_rect(pm, toggle_rect, rad, cx.pal.hover);
    }
    draw_glyph_centered(
        pm,
        icon_sz,
        GLYPH_HAMBURGER,
        toggle_rect.x + toggle_rect.width * 0.5,
        toggle_rect.y + toggle_rect.height * 0.5,
        cx.pal.text,
    );

    let nav_items = [
        (
            Target::NavItem(ControlCenterTab::Present),
            GLYPH_PRESENT,
            strings::NAV_PRESENT,
        ),
        (
            Target::NavItem(ControlCenterTab::Privacy),
            GLYPH_PRIVACY,
            strings::NAV_PRIVACY,
        ),
        (
            Target::NavItem(ControlCenterTab::Hotkeys),
            GLYPH_HOTKEYS,
            strings::NAV_HOTKEYS,
        ),
        (
            Target::NavItem(ControlCenterTab::Display),
            GLYPH_DISPLAY,
            strings::NAV_DISPLAY,
        ),
    ];

    let item_w = (nav_w - NAV_MARGIN * 2.0).max(16.0);
    let mut nav_y = TITLEBAR_HEIGHT + NAV_MARGIN + 36.0 + 8.0;
    for (target, glyph, label) in nav_items {
        let r = find_rect(rects, target)
            .unwrap_or_else(|| cx.snap(NAV_MARGIN, nav_y, item_w, NAV_ITEM_HEIGHT));
        draw_nav_item(
            pm,
            cx,
            r,
            target,
            glyph,
            label,
            target == Target::NavItem(model.tab),
            expanded,
            icon_sz,
            body_fs,
            icon_cx,
            label_x,
        );
        nav_y += NAV_ITEM_HEIGHT + NAV_MARGIN;
    }

    if let Some(settings_r) = find_rect(rects, Target::NavItem(ControlCenterTab::Settings)) {
        let div_y = (settings_r.y - cx.px(6.0)).round();
        fill_rect(
            pm,
            RectF {
                x: settings_r.x,
                y: div_y,
                width: settings_r.width,
                height: 1.0,
            },
            cx.pal.divider,
        );
        draw_nav_item(
            pm,
            cx,
            settings_r,
            Target::NavItem(ControlCenterTab::Settings),
            GLYPH_SETTINGS,
            strings::NAV_SETTINGS,
            model.tab == ControlCenterTab::Settings,
            expanded,
            icon_sz,
            body_fs,
            icon_cx,
            label_x,
        );
    }
    if let Some(exit_r) = find_rect(rects, Target::NavExit) {
        draw_nav_item(
            pm,
            cx,
            exit_r,
            Target::NavExit,
            GLYPH_EXIT,
            strings::NAV_EXIT,
            false,
            expanded,
            icon_sz,
            body_fs,
            icon_cx,
            label_x,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_nav_item(
    pm: &mut PixmapMut<'_>,
    cx: &PaintCtx<'_>,
    r: RectF,
    target: Target,
    glyph: char,
    label: &str,
    selected: bool,
    expanded: bool,
    icon_sz: f32,
    body_fs: f32,
    icon_cx: f32,
    label_x: f32,
) {
    let rad = RADIUS_CONTROL * cx.scale;
    let hovered = cx.is_hovered(target);
    let pressed = cx.is_pressed(target);
    if pressed {
        fill_rounded_rect(pm, r, rad, cx.pal.pressed);
    } else if selected || hovered {
        fill_rounded_rect(pm, r, rad, cx.pal.hover);
    }

    if selected {
        let pill_w = cx.px(3.0).max(2.0);
        let pill_h = cx.px(16.0);
        fill_rounded_rect(
            pm,
            RectF {
                x: r.x,
                y: r.y + ((r.height - pill_h) * 0.5).round(),
                width: pill_w,
                height: pill_h,
            },
            1.5 * cx.scale,
            cx.accent,
        );
    }

    let ink = if pressed { cx.pal.text2 } else { cx.pal.text };
    draw_glyph_centered(pm, icon_sz, glyph, icon_cx, r.y + r.height * 0.5, ink);
    if expanded {
        let max_w = (r.x + r.width - cx.px(12.0) - label_x).max(16.0);
        let fitted = fit_text(FontFace::Regular, body_fs, label, max_w);
        text_mid(
            pm,
            FontFace::Regular,
            body_fs,
            label_x,
            r.y + r.height * 0.5,
            &fitted,
            ink,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_tab_content(
    pm: &mut PixmapMut<'_>,
    cx: &PaintCtx<'_>,
    model: &UiModel,
    pip: Option<PipFrameRef<'_>>,
    content_x: f32,
    content_w: f32,
    mut y: f32,
    logical_h: f32,
) -> f32 {
    let title = match model.tab {
        ControlCenterTab::Present => strings::PRESENT_TITLE,
        ControlCenterTab::Privacy => strings::PRIVACY_TITLE,
        ControlCenterTab::Hotkeys => strings::HOTKEYS_TITLE,
        ControlCenterTab::Display => strings::DISPLAY_TITLE,
        ControlCenterTab::Settings => strings::SETTINGS_TITLE,
    };

    let title_rect = cx.snap(content_x, y, content_w, 28.0);
    let title_mid = title_rect.y + title_rect.height * 0.5;
    let title_end_x = text_mid(
        pm,
        FontFace::Display,
        cx.fs(FS_SUBTITLE),
        title_rect.x,
        title_mid,
        title,
        cx.pal.text,
    );

    if let Some(banner) = &model.status_banner {
        let cfs = cx.fs(FS_CAPTION);
        let avail = (title_rect.x + title_rect.width - title_end_x - cx.px(16.0)).max(0.0);
        if avail > 60.0 {
            let txt = fit_text(FontFace::Regular, cfs, banner, avail - cx.px(16.0));
            let bw = text_width(FontFace::Regular, cfs, &txt) + cx.px(16.0);
            let bh = cx.px(24.0);
            let br = RectF {
                x: title_rect.x + title_rect.width - bw,
                y: (title_mid - bh * 0.5).round(),
                width: bw,
                height: bh,
            };
            fill_rounded_rect(pm, br, RADIUS_CONTROL * cx.scale, cx.pal.card);
            stroke_rounded_rect_inset(pm, br, RADIUS_CONTROL * cx.scale, cx.pal.card_stroke);
            draw_text_centered(pm, FontFace::Regular, cfs, &txt, br, cx.pal.text2);
        }
    }

    y += 28.0 + GROUP_GAP;

    match model.tab {
        ControlCenterTab::Present => paint_tab_present(pm, cx, model, pip, content_x, content_w, y),
        ControlCenterTab::Privacy => {
            paint_tab_privacy(pm, cx, model, content_x, content_w, y, logical_h)
        }
        ControlCenterTab::Hotkeys => paint_tab_hotkeys(pm, cx, model, content_x, content_w, y),
        ControlCenterTab::Display => paint_tab_display(pm, cx, model, content_x, content_w, y),
        ControlCenterTab::Settings => paint_tab_settings(pm, cx, model, content_x, content_w, y),
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_tab_present(
    pm: &mut PixmapMut<'_>,
    cx: &PaintCtx<'_>,
    model: &UiModel,
    pip: Option<PipFrameRef<'_>>,
    content_x: f32,
    content_w: f32,
    mut y: f32,
) -> f32 {
    // 1. Hero live-preview & status card (152 px).
    let hero_r = cx.snap(content_x, y, content_w, 152.0);
    draw_settings_card(pm, cx, hero_r, false);

    let prev_w_l = 213.0_f32.min(((content_w - CARD_PADDING * 2.0) * 0.45).max(120.0));
    let prev_h_l = (prev_w_l * 9.0 / 16.0).round();
    let prev_r = cx.snap(
        content_x + CARD_PADDING,
        y + (152.0 - prev_h_l) * 0.5,
        prev_w_l,
        prev_h_l,
    );
    let placeholder_bg = if cx.is_dark {
        [20, 24, 32, 255]
    } else {
        [228, 232, 238, 255]
    };
    draw_pip_preview_box(
        pm,
        cx,
        prev_r,
        pip,
        strings::PRESENT_NO_SOURCE,
        placeholder_bg,
    );

    let info_x = prev_r.x + prev_r.width + cx.px(16.0);
    let info_w = (hero_r.x + hero_r.width - cx.px(16.0) - info_x).max(40.0);
    let heading = fit_text(
        FontFace::SemiBold,
        cx.fs(FS_BODY),
        strings::PRESENT_PREVIEW_HEADING,
        info_w,
    );
    text_mid(
        pm,
        FontFace::SemiBold,
        cx.fs(FS_BODY),
        info_x,
        hero_r.y + cx.px(26.0),
        &heading,
        cx.pal.text,
    );

    let status_text = match &model.stage_state {
        StageState::Standby => strings::PRESENT_STATUS_STANDBY,
        StageState::Live(LiveLayout::Single(_)) => strings::PRESENT_STATUS_LIVE_SINGLE,
        StageState::Live(LiveLayout::Split { .. }) => strings::PRESENT_STATUS_LIVE_SPLIT,
        StageState::Frozen {
            soft_minimize: true,
            ..
        } => strings::PRESENT_STATUS_SOFT_MINIMIZED,
        StageState::Frozen {
            soft_minimize: false,
            ..
        } => strings::PRESENT_STATUS_FROZEN,
        StageState::Curtain { .. } => strings::PRESENT_STATUS_CURTAIN,
        StageState::AutoShielded { .. } => strings::PRESENT_STATUS_AUTO_SHIELDED,
    };
    let dot_r = 4.5 * cx.scale;
    let status_mid = hero_r.y + cx.px(56.0);
    fill_circle(
        pm,
        info_x + dot_r,
        status_mid,
        dot_r,
        stage_dot_color(cx.pal, &model.stage_state),
    );
    let fitted_status = fit_text(
        FontFace::Regular,
        cx.fs(FS_BODY),
        status_text,
        (info_w - dot_r * 2.0 - cx.px(8.0)).max(20.0),
    );
    text_mid(
        pm,
        FontFace::Regular,
        cx.fs(FS_BODY),
        info_x + dot_r * 2.0 + cx.px(8.0),
        status_mid,
        &fitted_status,
        cx.pal.text,
    );

    let (source_line, source_col) = match &model.stage_state {
        StageState::Standby | StageState::Curtain { previous: None } => {
            (strings::PRESENT_NO_SOURCE.to_string(), cx.pal.text2)
        }
        StageState::Live(LiveLayout::Single(s))
        | StageState::Frozen {
            previous: LiveLayout::Single(s),
            ..
        }
        | StageState::Curtain {
            previous: Some(LiveLayout::Single(s)),
        } => (format!("{} ({})", s.title, s.process_name), cx.pal.text2),
        StageState::Live(LiveLayout::Split { a, b, .. })
        | StageState::Frozen {
            previous: LiveLayout::Split { a, b, .. },
            ..
        }
        | StageState::Curtain {
            previous: Some(LiveLayout::Split { a, b, .. }),
        } => (format!("{}  |  {}", a.title, b.title), cx.pal.text2),
        StageState::AutoShielded { rule_label, .. } => (rule_label.clone(), cx.pal.critical),
    };
    let fitted_source = fit_text(FontFace::Regular, cx.fs(FS_CAPTION), &source_line, info_w);
    text_mid(
        pm,
        FontFace::Regular,
        cx.fs(FS_CAPTION),
        info_x,
        hero_r.y + cx.px(84.0),
        &fitted_source,
        source_col,
    );

    let out_label = fit_text(
        FontFace::Regular,
        cx.fs(FS_CAPTION),
        pip_output_label(model.hdmi_enabled, model.teams_enabled),
        info_w,
    );
    text_mid(
        pm,
        FontFace::Regular,
        cx.fs(FS_CAPTION),
        info_x,
        hero_r.y + cx.px(110.0),
        &out_label,
        cx.pal.text2,
    );

    y += 152.0 + 12.0;

    // 2. Primary action buttons row.
    let mut actions = vec![
        Target::PresentOpenSwitcher,
        Target::PresentFreeze,
        Target::PresentCurtain,
    ];
    if matches!(model.stage_state, StageState::AutoShielded { .. }) {
        actions.push(Target::PresentResumeShield);
    } else if is_soft_minimized(&model.stage_state) {
        actions.push(Target::PresentRestoreMinimized);
    }
    let btn_w = BUTTON_MIN_WIDTH.min(content_w);
    let mut bx = content_x;
    for target in actions {
        if bx > content_x && bx + btn_w > content_x + content_w {
            bx = content_x;
            y += BUTTON_HEIGHT + 8.0;
        }
        let br = cx.snap(bx, y, btn_w, BUTTON_HEIGHT);
        let (kind, label) = match target {
            Target::PresentOpenSwitcher => (ButtonKind::Primary, strings::ACTION_SWITCH_WINDOW),
            Target::PresentFreeze => match &model.stage_state {
                StageState::Frozen { .. } => (ButtonKind::Secondary, strings::ACTION_UNFREEZE),
                StageState::Live(_) => (ButtonKind::Secondary, strings::ACTION_FREEZE),
                _ => (ButtonKind::Disabled, strings::ACTION_FREEZE),
            },
            Target::PresentCurtain => {
                if matches!(model.stage_state, StageState::Curtain { .. }) {
                    (ButtonKind::Primary, strings::ACTION_CURTAIN_OFF)
                } else {
                    (ButtonKind::Secondary, strings::ACTION_CURTAIN_ON)
                }
            }
            Target::PresentResumeShield => (ButtonKind::Primary, strings::ACTION_RESUME_SHIELD),
            Target::PresentRestoreMinimized => {
                (ButtonKind::Secondary, strings::ACTION_RESTORE_WINDOW)
            }
            _ => continue,
        };
        draw_button(pm, cx, br, label, kind, target);
        bx += btn_w + 8.0;
    }
    y += BUTTON_HEIGHT + 12.0;

    // 3. Layout selector SettingsCard (48 px).
    let layout_card = cx.snap(content_x, y, content_w, CARD_HEIGHT_COMPACT);
    draw_settings_card(pm, cx, layout_card, false);

    let seg_gap = 6.0;
    let seg_w = ((content_w - CARD_PADDING * 2.0 - 110.0) / 4.0 - seg_gap).clamp(44.0, 84.0);
    let total_seg_w = seg_w * 4.0 + seg_gap * 3.0;
    let mut sx = content_x + content_w - CARD_PADDING - total_seg_w;
    let sy = y + (CARD_HEIGHT_COMPACT - BUTTON_HEIGHT) * 0.5;

    let active_seg = match &model.stage_state {
        StageState::Live(LiveLayout::Split { ratio, .. })
        | StageState::Frozen {
            previous: LiveLayout::Split { ratio, .. },
            ..
        }
        | StageState::Curtain {
            previous: Some(LiveLayout::Split { ratio, .. }),
        }
        | StageState::AutoShielded {
            previous: LiveLayout::Split { ratio, .. },
            ..
        } => Target::PresentRatio(*ratio),
        _ => Target::PresentSingleLayout,
    };

    let card_text_x = layout_card.x + cx.px(CARD_PADDING);
    draw_card_text(
        pm,
        cx,
        card_text_x,
        layout_card.y + layout_card.height * 0.5,
        (cx.px(sx) - card_text_x - cx.px(12.0)).max(20.0),
        strings::LAYOUT_SPLIT,
        None,
    );

    for (seg, label) in [
        (Target::PresentSingleLayout, strings::LAYOUT_SINGLE),
        (
            Target::PresentRatio(SplitRatio::Even50),
            strings::LAYOUT_SPLIT_50_50,
        ),
        (
            Target::PresentRatio(SplitRatio::Left60),
            strings::LAYOUT_SPLIT_60_40,
        ),
        (
            Target::PresentRatio(SplitRatio::Left40),
            strings::LAYOUT_SPLIT_40_60,
        ),
    ] {
        let sr = cx.snap(sx, sy, seg_w, BUTTON_HEIGHT);
        let kind = if seg == active_seg {
            ButtonKind::Primary
        } else {
            ButtonKind::Secondary
        };
        draw_button(pm, cx, sr, label, kind, seg);
        sx += seg_w + seg_gap;
    }
    y += CARD_HEIGHT_COMPACT + GROUP_GAP;

    // 4. HDMI SettingsCard (64 px).
    let hdmi_desc = if model.hdmi_enabled || model.monitors.iter().any(|m| !m.is_primary) {
        strings::HDMI_CARD_DESC_CONNECTED
    } else {
        strings::HDMI_CARD_DESC_DISCONNECTED
    };
    draw_switch_card(
        pm,
        cx,
        content_x,
        content_w,
        y,
        strings::HDMI_CARD_TITLE,
        hdmi_desc,
        model.hdmi_enabled,
        Target::PresentToggleHdmi,
    );
    y += CARD_HEIGHT_DESC + SIBLING_GAP;

    // 5. Teams / Meet SettingsCard (64 px with optional Tuck button).
    let sw_x = content_x + content_w - CARD_PADDING - SWITCH_WIDTH;
    let teams_card = cx.snap(content_x, y, content_w, CARD_HEIGHT_DESC);
    draw_settings_card(pm, cx, teams_card, false);
    let teams_sw = cx.snap(
        sw_x,
        y + (CARD_HEIGHT_DESC - SWITCH_HEIGHT) * 0.5,
        SWITCH_WIDTH,
        SWITCH_HEIGHT,
    );
    let mut right_limit = teams_sw.x - cx.px(SWITCH_LABEL_RESERVE);
    if model.teams_enabled {
        let tuck_w =
            BUTTON_MIN_WIDTH.min((sw_x - content_x - SWITCH_LABEL_RESERVE - 16.0).max(60.0));
        let tuck_r = cx.snap(
            sw_x - SWITCH_LABEL_RESERVE - tuck_w,
            y + (CARD_HEIGHT_DESC - BUTTON_HEIGHT) * 0.5,
            tuck_w,
            BUTTON_HEIGHT,
        );
        draw_button(
            pm,
            cx,
            tuck_r,
            strings::TEAMS_TUCK_BUTTON,
            ButtonKind::Secondary,
            Target::PresentTuckTeams,
        );
        right_limit = tuck_r.x - cx.px(12.0);
    }
    let teams_desc = if model.teams_enabled {
        strings::TEAMS_CARD_DESC_ON
    } else {
        strings::TEAMS_CARD_DESC_OFF
    };
    draw_card_text(
        pm,
        cx,
        card_text_x,
        teams_card.y + teams_card.height * 0.5,
        (right_limit - card_text_x).max(20.0),
        strings::TEAMS_CARD_TITLE,
        Some((teams_desc, cx.pal.text2)),
    );
    draw_toggle_switch(
        pm,
        cx,
        teams_sw,
        model.teams_enabled,
        true,
        Target::PresentToggleTeams,
    );

    y + CARD_HEIGHT_DESC + CONTENT_MARGIN
}

#[allow(clippy::too_many_arguments)]
fn paint_manage_list_section(
    pm: &mut PixmapMut<'_>,
    cx: &PaintCtx<'_>,
    content_x: f32,
    content_w: f32,
    mut y: f32,
    logical_h: f32,
    heading: &str,
    items: &[String],
    target_fn: impl Fn(usize) -> Target,
) -> f32 {
    if y + 24.0 > TITLEBAR_HEIGHT && y < logical_h {
        let sec_r = cx.snap(content_x, y, content_w, 24.0);
        text_mid(
            pm,
            FontFace::SemiBold,
            cx.fs(FS_BODY),
            sec_r.x,
            sec_r.y + sec_r.height * 0.5,
            heading,
            cx.pal.text,
        );
    }
    y += 24.0 + 8.0;

    let rm_x = content_x + content_w - CARD_PADDING - BUTTON_MIN_WIDTH;
    let card_text_x = cx.px(content_x + CARD_PADDING);
    for (idx, item) in items.iter().enumerate() {
        if y + CARD_HEIGHT_COMPACT > TITLEBAR_HEIGHT && y < logical_h {
            let card_r = cx.snap(content_x, y, content_w, CARD_HEIGHT_COMPACT);
            draw_settings_card(pm, cx, card_r, false);
            let btn_r = cx.snap(
                rm_x,
                y + (CARD_HEIGHT_COMPACT - BUTTON_HEIGHT) * 0.5,
                BUTTON_MIN_WIDTH,
                BUTTON_HEIGHT,
            );
            draw_card_text(
                pm,
                cx,
                card_text_x,
                card_r.y + card_r.height * 0.5,
                (btn_r.x - cx.px(12.0) - card_text_x).max(20.0),
                item,
                None,
            );
            draw_button(
                pm,
                cx,
                btn_r,
                strings::REMOVE,
                ButtonKind::Secondary,
                target_fn(idx),
            );
        }
        y += CARD_HEIGHT_COMPACT + SIBLING_GAP;
    }
    y
}

fn paint_tab_privacy(
    pm: &mut PixmapMut<'_>,
    cx: &PaintCtx<'_>,
    model: &UiModel,
    content_x: f32,
    content_w: f32,
    mut y: f32,
    logical_h: f32,
) -> f32 {
    if !model.privacy_manage_open {
        let cards = [
            (
                Target::ToggleAutoShield,
                strings::PRIVACY_AUTO_SHIELD_TITLE,
                strings::PRIVACY_AUTO_SHIELD_DESC,
                model.config.privacy.auto_shield_on_title_change,
            ),
            (
                Target::ToggleAutoResume,
                strings::PRIVACY_AUTO_RESUME_TITLE,
                strings::PRIVACY_AUTO_RESUME_DESC,
                model.config.privacy.auto_resume_after_shield,
            ),
            (
                Target::ToggleSmartCursor,
                strings::PRIVACY_SMART_CURSOR_TITLE,
                strings::PRIVACY_SMART_CURSOR_DESC,
                model.config.stage.smart_cursor_privacy,
            ),
            (
                Target::ToggleShowCursor,
                strings::PRIVACY_SHOW_CURSOR_TITLE,
                strings::PRIVACY_SHOW_CURSOR_DESC,
                model.config.stage.show_cursor_when_live,
            ),
            (
                Target::ToggleHideHudFromCapture,
                strings::PRIVACY_HIDE_HUD_TITLE,
                strings::PRIVACY_HIDE_HUD_DESC,
                model.config.privacy.hide_hud_from_capture,
            ),
        ];
        for (target, title, desc, on) in cards {
            draw_switch_card(pm, cx, content_x, content_w, y, title, desc, on, target);
            y += CARD_HEIGHT_DESC + SIBLING_GAP;
        }

        y += GROUP_GAP - SIBLING_GAP;
        let summary = strings::privacy_blocklist_desc(
            model.config.privacy.blocked_processes.len(),
            model.config.privacy.blocked_title_keywords.len(),
        );
        draw_action_card(
            pm,
            cx,
            content_x,
            content_w,
            y,
            strings::PRIVACY_BLOCKLIST_TITLE,
            &summary,
            strings::PRIVACY_MANAGE_BUTTON,
            Target::PrivacyManageToggle,
        );
        return y + CARD_HEIGHT_DESC + CONTENT_MARGIN;
    }

    let reset_w = 168.0_f32.min((content_w - BUTTON_MIN_WIDTH - 8.0).max(120.0));
    draw_button(
        pm,
        cx,
        cx.snap(content_x, y, BUTTON_MIN_WIDTH, BUTTON_HEIGHT),
        strings::PRIVACY_BACK_BUTTON,
        ButtonKind::Secondary,
        Target::PrivacyManageToggle,
    );
    draw_button(
        pm,
        cx,
        cx.snap(content_x + content_w - reset_w, y, reset_w, BUTTON_HEIGHT),
        strings::RESTORE_DEFAULTS,
        ButtonKind::Secondary,
        Target::PrivacyResetDefaults,
    );
    y += BUTTON_HEIGHT + GROUP_GAP;

    let input_w = (content_w - BUTTON_MIN_WIDTH - 8.0).max(80.0);
    draw_text_input(
        pm,
        cx,
        cx.snap(content_x, y, input_w, BUTTON_HEIGHT),
        &model.privacy_add_input,
        strings::PRIVACY_PROCESS_INPUT_HINT,
        None,
        Target::PrivacyAddInput,
    );
    draw_button(
        pm,
        cx,
        cx.snap(
            content_x + content_w - BUTTON_MIN_WIDTH,
            y,
            BUTTON_MIN_WIDTH,
            BUTTON_HEIGHT,
        ),
        strings::ADD,
        ButtonKind::Primary,
        Target::PrivacyAddSubmit,
    );
    y += BUTTON_HEIGHT + GROUP_GAP;

    y = paint_manage_list_section(
        pm,
        cx,
        content_x,
        content_w,
        y,
        logical_h,
        strings::PRIVACY_PROCESSES_SECTION,
        &model.config.privacy.blocked_processes,
        Target::PrivacyRemoveProcess,
    );
    y += GROUP_GAP;
    y = paint_manage_list_section(
        pm,
        cx,
        content_x,
        content_w,
        y,
        logical_h,
        strings::PRIVACY_KEYWORDS_SECTION,
        &model.config.privacy.blocked_title_keywords,
        Target::PrivacyRemoveKeyword,
    );

    y += 8.0;
    if y + 20.0 > TITLEBAR_HEIGHT && y < logical_h {
        let note_r = cx.snap(content_x, y, content_w, 20.0);
        let note = fit_text(
            FontFace::Regular,
            cx.fs(FS_CAPTION),
            strings::PRIVACY_REGEX_NOTE,
            note_r.width,
        );
        text_mid(
            pm,
            FontFace::Regular,
            cx.fs(FS_CAPTION),
            note_r.x,
            note_r.y + note_r.height * 0.5,
            &note,
            cx.pal.text2,
        );
    }

    y + 20.0 + CONTENT_MARGIN
}

fn hotkey_meta<'a>(model: &'a UiModel, action_id: &str) -> (&'static str, &'a str) {
    let hk = &model.config.hotkeys;
    match action_id {
        "quick_switcher" => (strings::HK_QUICK_SWITCHER, &hk.quick_switcher),
        "toggle_freeze" => (strings::HK_TOGGLE_FREEZE, &hk.toggle_freeze),
        "toggle_curtain" => (strings::HK_TOGGLE_CURTAIN, &hk.toggle_curtain),
        "toggle_hdmi" => (strings::HK_TOGGLE_HDMI, &hk.toggle_hdmi),
        "toggle_teams_stage" => (strings::HK_TOGGLE_TEAMS, &hk.toggle_teams_stage),
        "toggle_split" => (strings::HK_TOGGLE_SPLIT, &hk.toggle_split),
        "resume_shield" => (strings::HK_RESUME_SHIELD, &hk.resume_shield),
        _ => ("", ""),
    }
}

fn paint_tab_hotkeys(
    pm: &mut PixmapMut<'_>,
    cx: &PaintCtx<'_>,
    model: &UiModel,
    content_x: f32,
    content_w: f32,
    mut y: f32,
) -> f32 {
    let btn_x = content_x + content_w - CARD_PADDING - BUTTON_MIN_WIDTH;
    let card_text_x = cx.px(content_x + CARD_PADDING);

    for (idx, action_id) in HOTKEY_ACTION_IDS.iter().enumerate() {
        let conflict = model
            .hotkey_conflicts
            .iter()
            .find(|(act, _)| act == action_id)
            .map(|(_, msg)| msg.as_str());
        let is_recording = model.recorder.action_id.as_deref() == Some(*action_id);
        let card_h = if conflict.is_some() || is_recording {
            CARD_HEIGHT_DESC
        } else {
            CARD_HEIGHT_COMPACT
        };

        let card_r = cx.snap(content_x, y, content_w, card_h);
        draw_settings_card(pm, cx, card_r, false);

        let btn_r = cx.snap(
            btn_x,
            y + (card_h - BUTTON_HEIGHT) * 0.5,
            BUTTON_MIN_WIDTH,
            BUTTON_HEIGHT,
        );
        let (title, chord) = hotkey_meta(model, action_id);

        let chord_fs = cx.fs(FS_CAPTION);
        let chord_text = if is_recording { "…" } else { chord };
        let chord_w = (text_width(FontFace::SemiBold, chord_fs, chord_text) + cx.px(20.0))
            .clamp(cx.px(56.0), cx.px(160.0));
        let chord_h = cx.px(26.0);
        let chord_r = RectF {
            x: btn_r.x - cx.px(10.0) - chord_w,
            y: card_r.y + ((card_r.height - chord_h) * 0.5).round(),
            width: chord_w,
            height: chord_h,
        };
        fill_rounded_rect(pm, chord_r, RADIUS_CONTROL * cx.scale, cx.pal.control);
        stroke_rounded_rect_inset(
            pm,
            chord_r,
            RADIUS_CONTROL * cx.scale,
            cx.pal.control_stroke,
        );
        draw_text_centered(
            pm,
            FontFace::SemiBold,
            chord_fs,
            chord_text,
            chord_r,
            if is_recording { cx.accent } else { cx.pal.text },
        );

        let conflict_buf;
        let desc_owned = if is_recording {
            Some((strings::HOTKEYS_RECORDING_PROMPT, cx.accent))
        } else if let Some(msg) = conflict {
            conflict_buf = format!("{}: {msg}", strings::HOTKEYS_CONFLICT_PREFIX);
            Some((conflict_buf.as_str(), cx.pal.critical))
        } else {
            None
        };

        draw_card_text(
            pm,
            cx,
            card_text_x,
            card_r.y + card_r.height * 0.5,
            (chord_r.x - cx.px(12.0) - card_text_x).max(20.0),
            title,
            desc_owned,
        );

        let (btn_kind, btn_label) = if is_recording {
            (ButtonKind::Primary, strings::CANCEL)
        } else {
            (ButtonKind::Secondary, strings::HOTKEYS_CHANGE_BUTTON)
        };
        draw_button(pm, cx, btn_r, btn_label, btn_kind, Target::HotkeyRow(idx));
        y += card_h + SIBLING_GAP;
    }

    y + CONTENT_MARGIN
}

fn paint_tab_display(
    pm: &mut PixmapMut<'_>,
    cx: &PaintCtx<'_>,
    model: &UiModel,
    content_x: f32,
    content_w: f32,
    mut y: f32,
) -> f32 {
    let hdmi_mon_desc = if model.config.general.preferred_hdmi_device.is_empty() {
        strings::DISPLAY_HDMI_TARGET_AUTO.to_string()
    } else if let Some(mon) = model
        .monitors
        .iter()
        .find(|m| m.device_name == model.config.general.preferred_hdmi_device)
    {
        format!("{} ({} × {})", mon.device_name, mon.width, mon.height)
    } else {
        model.config.general.preferred_hdmi_device.clone()
    };
    draw_action_card(
        pm,
        cx,
        content_x,
        content_w,
        y,
        strings::DISPLAY_HDMI_TARGET_TITLE,
        &hdmi_mon_desc,
        strings::CHANGE,
        Target::DisplayCycleMonitor,
    );
    y += CARD_HEIGHT_DESC + SIBLING_GAP;

    let res_desc = match model.config.general.teams_stage_resolution.as_str() {
        "1920x1080" => strings::DISPLAY_TEAMS_RES_1080P,
        "1280x720" => strings::DISPLAY_TEAMS_RES_720P,
        _ => strings::DISPLAY_TEAMS_RES_NATIVE,
    };
    draw_action_card(
        pm,
        cx,
        content_x,
        content_w,
        y,
        strings::DISPLAY_TEAMS_RES_TITLE,
        res_desc,
        strings::CHANGE,
        Target::DisplayCycleTeamsRes,
    );
    y += CARD_HEIGHT_DESC + SIBLING_GAP;

    draw_switch_card(
        pm,
        cx,
        content_x,
        content_w,
        y,
        strings::DISPLAY_HDMI_TOPMOST_TITLE,
        strings::DISPLAY_HDMI_TOPMOST_DESC,
        model.hdmi_topmost,
        Target::DisplayToggleHdmiTopmost,
    );
    y += CARD_HEIGHT_DESC + SIBLING_GAP;

    let style_desc = if matches!(
        model.config.stage.curtain_style.as_str(),
        "pure_black" | "solid_black"
    ) {
        strings::DISPLAY_CURTAIN_BLACK
    } else {
        strings::DISPLAY_CURTAIN_SLATE
    };
    draw_action_card(
        pm,
        cx,
        content_x,
        content_w,
        y,
        strings::DISPLAY_CURTAIN_STYLE_TITLE,
        style_desc,
        strings::CHANGE,
        Target::DisplayCycleCurtainStyle,
    );
    y += CARD_HEIGHT_DESC + GROUP_GAP;

    let c5 = cx.snap(content_x, y, content_w, 84.0);
    draw_settings_card(pm, cx, c5, false);
    let card_text_x = c5.x + cx.px(CARD_PADDING);
    let title_lbl = fit_text(
        FontFace::Regular,
        cx.fs(FS_BODY),
        strings::DISPLAY_CURTAIN_MSG_TITLE,
        (c5.width - cx.px(CARD_PADDING * 2.0)).max(20.0),
    );
    text_mid(
        pm,
        FontFace::Regular,
        cx.fs(FS_BODY),
        card_text_x,
        c5.y + cx.px(22.0),
        &title_lbl,
        cx.pal.text,
    );

    let btn_x = content_x + content_w - CARD_PADDING - BUTTON_MIN_WIDTH;
    let msg_y = y + 40.0;
    let msg_input_w = (btn_x - 8.0 - (content_x + CARD_PADDING)).max(40.0);
    draw_text_input(
        pm,
        cx,
        cx.snap(content_x + CARD_PADDING, msg_y, msg_input_w, BUTTON_HEIGHT),
        &model.curtain_msg_input,
        strings::DISPLAY_CURTAIN_MSG_HINT,
        None,
        Target::DisplayCurtainMsgInput,
    );
    draw_button(
        pm,
        cx,
        cx.snap(btn_x, msg_y, BUTTON_MIN_WIDTH, BUTTON_HEIGHT),
        strings::DONE,
        ButtonKind::Primary,
        Target::DisplayCurtainMsgSave,
    );

    y + 84.0 + CONTENT_MARGIN
}

fn paint_tab_settings(
    pm: &mut PixmapMut<'_>,
    cx: &PaintCtx<'_>,
    model: &UiModel,
    content_x: f32,
    content_w: f32,
    mut y: f32,
) -> f32 {
    draw_switch_card(
        pm,
        cx,
        content_x,
        content_w,
        y,
        strings::SETTINGS_AUTOSTART_TITLE,
        strings::SETTINGS_AUTOSTART_DESC,
        model.config.general.start_with_windows,
        Target::SettingsToggleAutostart,
    );
    y += CARD_HEIGHT_DESC + SIBLING_GAP;

    draw_switch_card(
        pm,
        cx,
        content_x,
        content_w,
        y,
        strings::SETTINGS_AUTO_HDMI_TITLE,
        strings::SETTINGS_AUTO_HDMI_DESC,
        model.config.general.auto_attach_hdmi,
        Target::SettingsToggleAutoHdmi,
    );
    y += CARD_HEIGHT_DESC + GROUP_GAP;

    draw_action_card(
        pm,
        cx,
        content_x,
        content_w,
        y,
        strings::SETTINGS_OPEN_CONFIG,
        strings::SETTINGS_OPEN_CONFIG_DESC,
        "Mở",
        Target::SettingsOpenConfig,
    );
    y += CARD_HEIGHT_DESC + SIBLING_GAP;

    draw_action_card(
        pm,
        cx,
        content_x,
        content_w,
        y,
        strings::SETTINGS_OPEN_LOGS,
        strings::SETTINGS_OPEN_LOGS_DESC,
        "Mở",
        Target::SettingsOpenLogs,
    );
    y += CARD_HEIGHT_DESC + GROUP_GAP;

    let c5 = cx.snap(content_x, y, content_w, CARD_HEIGHT_DESC);
    draw_settings_card(pm, cx, c5, false);
    let about_title = format!(
        "{}  ·  {}",
        strings::SETTINGS_ABOUT_TITLE,
        strings::version(env!("CARGO_PKG_VERSION"))
    );
    draw_card_text(
        pm,
        cx,
        c5.x + cx.px(CARD_PADDING),
        c5.y + c5.height * 0.5,
        (c5.width - cx.px(CARD_PADDING * 2.0)).max(20.0),
        &about_title,
        Some((strings::SETTINGS_PRIVACY_PLEDGE, cx.pal.text2)),
    );

    y + CARD_HEIGHT_DESC + CONTENT_MARGIN
}

// ---------------------------------------------------------------- ContentDialog

fn paint_content_dialog(
    pm: &mut PixmapMut<'_>,
    cx: &PaintCtx<'_>,
    model: &UiModel,
    rects: &[LayoutRect],
    logical_w: f32,
    logical_h: f32,
) {
    let (title, body, primary_label) = match &model.dialog {
        DialogState::None => return,
        DialogState::UnlockConfirm {
            app_name,
            resume_shield,
            ..
        } => (
            strings::unlock_confirm_title(app_name),
            if *resume_shield {
                strings::unlock_confirm_body(app_name)
            } else {
                strings::unlock_to_list_body(app_name)
            },
            strings::DIALOG_UNLOCK_PRIMARY,
        ),
        DialogState::CloseTeamsConfirm => (
            strings::DIALOG_CLOSE_TEAMS_TITLE.to_string(),
            strings::DIALOG_CLOSE_TEAMS_BODY.to_string(),
            strings::DIALOG_CLOSE_TEAMS_PRIMARY,
        ),
    };

    let dlg_w = (logical_w - DIALOG_PADDING * 2.0).clamp(280.0, 460.0);
    let dlg_h = 220.0_f32.min((logical_h - DIALOG_PADDING * 2.0).max(160.0));
    let dlg_x = ((logical_w - dlg_w) * 0.5).max(0.0);
    let dlg_y = ((logical_h - dlg_h) * 0.5).max(0.0);

    let dlg_r = cx.snap(dlg_x, dlg_y, dlg_w, dlg_h);
    let foot_r = cx.snap(
        dlg_x,
        dlg_y + dlg_h - DIALOG_FOOTER_HEIGHT,
        dlg_w,
        DIALOG_FOOTER_HEIGHT,
    );
    let rad = RADIUS_OVERLAY * cx.scale;

    fill_rounded_rect(pm, dlg_r, rad, cx.pal.dialog);
    fill_rounded_rect(pm, foot_r, rad, cx.pal.dialog_footer);
    fill_rect(
        pm,
        RectF {
            x: foot_r.x,
            y: foot_r.y,
            width: foot_r.width,
            height: rad.ceil().min(foot_r.height),
        },
        cx.pal.dialog_footer,
    );
    stroke_rounded_rect_inset(pm, dlg_r, rad, cx.pal.dialog_stroke);

    let pad_px = cx.px(DIALOG_PADDING);
    let text_x = dlg_r.x + pad_px;
    let max_text_w = (dlg_r.width - pad_px * 2.0).max(40.0);

    let t_fs = cx.fs(FS_SUBTITLE);
    let fitted_title = fit_text(FontFace::Display, t_fs, &title, max_text_w);
    text_mid(
        pm,
        FontFace::Display,
        t_fs,
        text_x,
        dlg_r.y + pad_px + cx.px(12.0),
        &fitted_title,
        cx.pal.text,
    );

    let b_fs = cx.fs(FS_BODY);
    let mut body_y = dlg_r.y + pad_px + cx.px(44.0);
    for line in wrap_text(FontFace::Regular, b_fs, &body, max_text_w, 3) {
        text_mid(
            pm,
            FontFace::Regular,
            b_fs,
            text_x,
            body_y,
            &line,
            cx.pal.text2,
        );
        body_y += cx.px(20.0);
    }

    if let Some(primary_r) = find_rect(rects, Target::DialogPrimary) {
        draw_button(
            pm,
            cx,
            primary_r,
            primary_label,
            ButtonKind::Primary,
            Target::DialogPrimary,
        );
    }
    if let Some(cancel_r) = find_rect(rects, Target::DialogCancel) {
        draw_button(
            pm,
            cx,
            cancel_r,
            strings::DIALOG_CANCEL,
            ButtonKind::Secondary,
            Target::DialogCancel,
        );
    }
}

// ---------------------------------------------------------------- Floating Pill

/// Paints the compact Floating Control Pill.
pub fn paint_floating_pill(
    pm: &mut PixmapMut<'_>,
    model: &UiModel,
    rects: &[LayoutRect],
    theme: &Theme,
    has_acrylic: bool,
    scale: f32,
) {
    let cx = PaintCtx::new(theme, model, scale);
    fill_popup_backdrop(pm, &cx, has_acrylic);

    if let Some(dot_r) = find_rect(rects, Target::PillStatusDot) {
        let rad = RADIUS_CONTROL * cx.scale;
        fill_rounded_rect(pm, dot_r, rad, cx.pal.control);
        if cx.is_pressed(Target::PillStatusDot) {
            fill_rounded_rect(pm, dot_r, rad, cx.pal.pressed);
        } else if cx.is_hovered(Target::PillStatusDot) {
            fill_rounded_rect(pm, dot_r, rad, cx.pal.hover);
        }
        stroke_rounded_rect_inset(pm, dot_r, rad, cx.pal.control_stroke);

        let mid_y = dot_r.y + dot_r.height * 0.5;
        let r_dot = 4.0 * cx.scale;
        let dot_cx = dot_r.x + cx.px(12.0);
        fill_circle(
            pm,
            dot_cx,
            mid_y,
            r_dot,
            stage_dot_color(cx.pal, &model.stage_state),
        );

        let (status_label, label_col) = match &model.stage_state {
            StageState::Standby => (strings::PILL_PICK_WINDOW.to_string(), cx.pal.text2),
            StageState::Live(LiveLayout::Single(s)) => {
                let lbl = if !s.title.trim().is_empty() {
                    s.title.clone()
                } else if !s.process_name.is_empty() {
                    s.process_name.clone()
                } else {
                    strings::PILL_LIVE_PREFIX.to_string()
                };
                (lbl, cx.pal.text)
            }
            StageState::Live(LiveLayout::Split { a, b, .. }) => {
                (format!("{} + {}", a.title, b.title), cx.pal.text)
            }
            StageState::Frozen {
                soft_minimize: true,
                ..
            } => (strings::PILL_SOFT_MINIMIZED.to_string(), cx.pal.text),
            StageState::Frozen {
                soft_minimize: false,
                ..
            } => (strings::PILL_FROZEN.to_string(), cx.pal.text),
            StageState::Curtain { .. } => (strings::PILL_CURTAIN.to_string(), cx.pal.text),
            StageState::AutoShielded { .. } => {
                (strings::PILL_AUTO_SHIELDED.to_string(), cx.pal.text)
            }
        };

        let label_x = dot_cx + r_dot + cx.px(7.0);
        let max_w = (dot_r.x + dot_r.width - cx.px(22.0) - label_x).max(16.0);
        let fitted = fit_text(FontFace::Regular, cx.fs(FS_BODY), &status_label, max_w);
        text_mid(
            pm,
            FontFace::Regular,
            cx.fs(FS_BODY),
            label_x,
            mid_y,
            &fitted,
            label_col,
        );

        draw_glyph_centered(
            pm,
            cx.fs(10.0),
            GLYPH_CHEVRON_DOWN,
            dot_r.x + dot_r.width - cx.px(12.0),
            mid_y,
            cx.pal.text2,
        );
    }

    if let Some(r) = find_rect(rects, Target::PillFreeze) {
        let (kind, lbl) = match &model.stage_state {
            StageState::Frozen { .. } => (ButtonKind::Primary, strings::PILL_BTN_RESUME),
            StageState::Live(_) => (ButtonKind::Secondary, strings::PILL_BTN_FREEZE),
            _ => (ButtonKind::Disabled, strings::PILL_BTN_FREEZE),
        };
        draw_button(pm, &cx, r, lbl, kind, Target::PillFreeze);
    }
    if let Some(r) = find_rect(rects, Target::PillCurtain) {
        let kind = if matches!(model.stage_state, StageState::Curtain { .. }) {
            ButtonKind::Primary
        } else {
            ButtonKind::Secondary
        };
        draw_button(
            pm,
            &cx,
            r,
            strings::PILL_BTN_CURTAIN,
            kind,
            Target::PillCurtain,
        );
    }
    if let Some(r) = find_rect(rects, Target::PillResumeShield) {
        draw_button(
            pm,
            &cx,
            r,
            strings::PILL_BTN_RESUME,
            ButtonKind::Primary,
            Target::PillResumeShield,
        );
    }
    if let Some(r) = find_rect(rects, Target::PillRestoreMinimized) {
        draw_button(
            pm,
            &cx,
            r,
            strings::ACTION_RESTORE_WINDOW,
            ButtonKind::Secondary,
            Target::PillRestoreMinimized,
        );
    }

    if let Some(hdmi_r) = find_rect(rects, Target::PillHdmi) {
        let div_h = cx.px(20.0);
        fill_rect(
            pm,
            RectF {
                x: (hdmi_r.x - cx.px(6.0)).round(),
                y: ((pm.height() as f32 - div_h) * 0.5).round(),
                width: 1.0,
                height: div_h,
            },
            cx.pal.divider,
        );
        draw_button(
            pm,
            &cx,
            hdmi_r,
            strings::PILL_BTN_HDMI,
            if model.hdmi_enabled {
                ButtonKind::Primary
            } else {
                ButtonKind::Secondary
            },
            Target::PillHdmi,
        );
    }
    if let Some(teams_r) = find_rect(rects, Target::PillTeams) {
        draw_button(
            pm,
            &cx,
            teams_r,
            strings::PILL_BTN_TEAMS,
            if model.teams_enabled {
                ButtonKind::Primary
            } else {
                ButtonKind::Secondary
            },
            Target::PillTeams,
        );
    }
    if let Some(pin_r) = find_rect(rects, Target::PillPin) {
        draw_pin_toggle(
            pm,
            &cx,
            pin_r,
            model.config.general.pill_pinned,
            Target::PillPin,
        );
    }
    if let Some(set_r) = find_rect(rects, Target::PillSettings) {
        let rad = RADIUS_CONTROL * cx.scale;
        fill_rounded_rect(pm, set_r, rad, cx.pal.control);
        if cx.is_pressed(Target::PillSettings) {
            fill_rounded_rect(pm, set_r, rad, cx.pal.pressed);
        } else if cx.is_hovered(Target::PillSettings) {
            fill_rounded_rect(pm, set_r, rad, cx.pal.hover);
        }
        stroke_rounded_rect_inset(pm, set_r, rad, cx.pal.control_stroke);
        draw_glyph_centered(
            pm,
            cx.fs(14.0),
            GLYPH_SETTINGS,
            set_r.x + set_r.width * 0.5,
            set_r.y + set_r.height * 0.5,
            if cx.is_pressed(Target::PillSettings) {
                cx.pal.text2
            } else {
                cx.pal.text
            },
        );
    }

    draw_focus_ring(pm, &cx, rects);
}

// ---------------------------------------------------------------- PiP Flyout

/// Paints the Live PiP Flyout (`256x175` logical with `240x135` rounded preview and status bar).
pub fn paint_pip_flyout(
    pm: &mut PixmapMut<'_>,
    status_text: &str,
    pip: Option<PipFrameRef<'_>>,
    theme: &Theme,
    has_acrylic: bool,
    scale: f32,
) {
    let scale = normalize_scale(scale);
    let cx = PaintCtx::without_interaction(theme, scale);
    fill_popup_backdrop(pm, &cx, has_acrylic);

    let (_, _, preview_r) = compute_pip_layout(scale);
    draw_pip_preview_box(
        pm,
        &cx,
        preview_r,
        pip,
        strings::PIP_UNAVAILABLE,
        cx.pal.card,
    );

    let bar_top = preview_r.y + preview_r.height;
    let bar_h = (pm.height() as f32 - bar_top).max(16.0);
    let bar_mid = bar_top + bar_h * 0.5;
    let dot_r = 3.5 * scale;
    let dot_cx = preview_r.x + cx.px(6.0);
    let dot_col = if pip.is_some() {
        STATUS_LIVE
    } else {
        cx.pal.text3
    };
    fill_circle(pm, dot_cx, bar_mid, dot_r, dot_col);

    let tx = dot_cx + dot_r + cx.px(8.0);
    let max_w = (preview_r.x + preview_r.width - tx).max(20.0);
    let fitted = fit_text(FontFace::Regular, cx.fs(FS_CAPTION), status_text, max_w);
    text_mid(
        pm,
        FontFace::Regular,
        cx.fs(FS_CAPTION),
        tx,
        bar_mid,
        &fitted,
        cx.pal.text,
    );
}

// ---------------------------------------------------------------- Spotlight Quick Switcher

/// Paints the Spotlight Quick Switcher (search input, safe/blocked window rows, optional `ContentDialog`).
pub fn paint_quick_switcher(
    pm: &mut PixmapMut<'_>,
    model: &UiModel,
    rects: &[LayoutRect],
    theme: &Theme,
    has_acrylic: bool,
    scale: f32,
) {
    let scale = normalize_scale(scale);
    let w = pm.width() as f32;
    let h = pm.height() as f32;

    if !matches!(model.dialog, DialogState::None) {
        let mut under = model.clone();
        under.dialog = DialogState::None;
        under.hover = None;
        under.pressed = None;
        under.keyboard_focus = None;
        let (_, _, under_rects) = compute_switcher_layout(&under, scale);
        paint_quick_switcher_inner(pm, &under, &under_rects, theme, has_acrylic, scale);

        fill_rect(
            pm,
            RectF {
                x: 0.0,
                y: 0.0,
                width: w,
                height: h,
            },
            theme.palette.smoke,
        );
        let cx = PaintCtx::new(theme, model, scale);
        paint_content_dialog(pm, &cx, model, rects, w / scale, h / scale);
        draw_focus_ring(pm, &cx, rects);
        return;
    }

    paint_quick_switcher_inner(pm, model, rects, theme, has_acrylic, scale);
    let cx = PaintCtx::new(theme, model, scale);
    draw_focus_ring(pm, &cx, rects);
}

/// Draws a square pin/unpin toggle (shared by the Floating Pill and the Quick Switcher rows).
fn draw_pin_toggle(
    pm: &mut PixmapMut<'_>,
    cx: &PaintCtx<'_>,
    rect: RectF,
    pinned: bool,
    target: Target,
) {
    let rad = RADIUS_CONTROL * cx.scale;
    fill_rounded_rect(pm, rect, rad, cx.pal.control);
    if pinned {
        fill_rounded_rect(
            pm,
            rect,
            rad,
            [cx.accent[0], cx.accent[1], cx.accent[2], 38],
        );
    }
    if cx.is_pressed(target) {
        fill_rounded_rect(pm, rect, rad, cx.pal.pressed);
    } else if cx.is_hovered(target) {
        fill_rounded_rect(pm, rect, rad, cx.pal.hover);
    }
    let stroke = if pinned {
        [cx.accent[0], cx.accent[1], cx.accent[2], 140]
    } else {
        cx.pal.control_stroke
    };
    stroke_rounded_rect_inset(pm, rect, rad, stroke);
    let (glyph, ink) = if pinned {
        (GLYPH_PINNED, cx.accent)
    } else if cx.is_pressed(target) {
        (GLYPH_PIN, cx.pal.text)
    } else {
        (GLYPH_PIN, cx.pal.text2)
    };
    draw_glyph_centered(
        pm,
        cx.fs(13.0),
        glyph,
        rect.x + rect.width * 0.5,
        rect.y + rect.height * 0.5,
        ink,
    );
}

fn paint_quick_switcher_inner(
    pm: &mut PixmapMut<'_>,
    model: &UiModel,
    rects: &[LayoutRect],
    theme: &Theme,
    has_acrylic: bool,
    scale: f32,
) {
    let cx = PaintCtx::new(theme, model, scale);
    fill_popup_backdrop(pm, &cx, has_acrylic);

    let pm_w = pm.width() as f32;
    let pm_h = pm.height() as f32;
    let logical_w = pm_w / scale;
    let pad = 16.0;

    let search_r = find_rect(rects, Target::SwitcherSearchInput)
        .unwrap_or_else(|| cx.snap(pad, 12.0, logical_w - pad * 2.0, 36.0));
    draw_text_input(
        pm,
        &cx,
        search_r,
        &model.switcher_search,
        strings::SWITCHER_SEARCH_PLACEHOLDER,
        Some(GLYPH_SEARCH),
        Target::SwitcherSearchInput,
    );

    let safe = model.filtered_safe_windows();
    if safe.is_empty() {
        let empty_r = cx.snap(pad, 60.0, logical_w - pad * 2.0, 44.0);
        let msg = fit_text(
            FontFace::Regular,
            cx.fs(FS_BODY),
            strings::SWITCHER_EMPTY,
            empty_r.width,
        );
        draw_text_centered(
            pm,
            FontFace::Regular,
            cx.fs(FS_BODY),
            &msg,
            empty_r,
            cx.pal.text2,
        );
    } else {
        let rad = RADIUS_CONTROL * scale;
        let cfs = cx.fs(FS_CAPTION);
        let bfs = cx.fs(FS_BODY);
        for (i, entry) in safe.iter().take(9).enumerate() {
            let target = Target::SwitcherSelectSafe(i);
            if let Some(row_r) = find_rect(rects, target) {
                fill_rounded_rect(pm, row_r, rad, cx.pal.card);
                if cx.is_pressed(target) {
                    fill_rounded_rect(pm, row_r, rad, cx.pal.pressed);
                } else if cx.is_hovered(target) {
                    fill_rounded_rect(pm, row_r, rad, cx.pal.hover);
                }
                stroke_rounded_rect_inset(pm, row_r, rad, cx.pal.card_stroke);

                let mid_y = row_r.y + row_r.height * 0.5;
                let num_sz = cx.px(22.0);
                let num_r = RectF {
                    x: row_r.x + cx.px(8.0),
                    y: (mid_y - num_sz * 0.5).round(),
                    width: num_sz,
                    height: num_sz,
                };
                fill_rounded_rect(pm, num_r, rad, cx.pal.control);
                stroke_rounded_rect_inset(pm, num_r, rad, cx.pal.control_stroke);
                draw_text_centered(
                    pm,
                    FontFace::SemiBold,
                    cfs,
                    &(i + 1).to_string(),
                    num_r,
                    cx.pal.text2,
                );

                let is_active = entry.is_active_primary || entry.is_active_secondary;
                let unlocked = model.session_unlock_rule(entry).is_some();
                // Session-unlocked rows carry the "Ẩn nhanh" button instead of the "An toàn"
                // badge; a live row still shows "Đang chiếu".
                let badge_txt = if is_active {
                    Some(strings::SWITCHER_BADGE_LIVE)
                } else if unlocked {
                    None
                } else {
                    Some(strings::SWITCHER_BADGE_SAFE)
                };
                let text_right = match badge_txt {
                    Some(badge_txt) => {
                        let badge_w = text_width(FontFace::SemiBold, cfs, badge_txt) + cx.px(14.0);
                        let badge_h = cx.px(22.0);
                        let badge_r = RectF {
                            x: row_r.x + row_r.width - cx.px(8.0) - badge_w,
                            y: (mid_y - badge_h * 0.5).round(),
                            width: badge_w,
                            height: badge_h,
                        };
                        let (badge_bg, badge_fg) = if is_active {
                            (cx.accent, cx.pal.text_on_accent)
                        } else {
                            (cx.pal.control, cx.pal.text2)
                        };
                        fill_rounded_rect(pm, badge_r, rad, badge_bg);
                        draw_text_centered(
                            pm,
                            FontFace::SemiBold,
                            cfs,
                            badge_txt,
                            badge_r,
                            badge_fg,
                        );
                        badge_r.x
                    }
                    None => row_r.x + row_r.width,
                };

                let title_x = num_r.x + num_r.width + cx.px(10.0);
                let title_str = format!("{}  ·  {}", entry.info.title, entry.info.process_name);
                let fitted = fit_text(
                    FontFace::Regular,
                    bfs,
                    &title_str,
                    (text_right - cx.px(10.0) - title_x).max(20.0),
                );
                text_mid(
                    pm,
                    FontFace::Regular,
                    bfs,
                    title_x,
                    mid_y,
                    &fitted,
                    cx.pal.text,
                );
            }

            if let Some(relock_r) = find_rect(rects, Target::SwitcherRelock(i)) {
                draw_button(
                    pm,
                    &cx,
                    relock_r,
                    strings::SWITCHER_QUICK_HIDE,
                    ButtonKind::Secondary,
                    Target::SwitcherRelock(i),
                );
            }

            if let Some(pin_r) = find_rect(rects, Target::SwitcherTogglePin(i)) {
                draw_pin_toggle(
                    pm,
                    &cx,
                    pin_r,
                    model.is_pinned(entry.info.id),
                    Target::SwitcherTogglePin(i),
                );
            }

            if let Some(split_r) = find_rect(rects, Target::SwitcherSplitSafe(i)) {
                draw_button(
                    pm,
                    &cx,
                    split_r,
                    strings::SWITCHER_ADD_SECOND,
                    ButtonKind::Secondary,
                    Target::SwitcherSplitSafe(i),
                );
            }
        }

        if let Some(pinned_visible) = model.pinned_divider_after() {
            if let (Some(above), Some(below)) = (
                find_rect(rects, Target::SwitcherSelectSafe(pinned_visible - 1)),
                find_rect(rects, Target::SwitcherSelectSafe(pinned_visible)),
            ) {
                let top = above.y + above.height;
                let mid = ((top + below.y) * 0.5).floor();
                fill_rect(
                    pm,
                    RectF {
                        x: cx.px(pad),
                        y: mid,
                        width: (pm_w - cx.px(pad * 2.0)).max(0.0),
                        height: 1.0,
                    },
                    cx.pal.divider,
                );
            }
        }
    }

    let blocked = model.filtered_blocked_windows();
    if !blocked.is_empty() {
        if let Some(toggle_r) = find_rect(rects, Target::SwitcherToggleBlocked) {
            let hdr_mid = toggle_r.y + toggle_r.height * 0.5;
            let icon_x = cx.px(pad) + cx.px(8.0);
            draw_glyph_centered(
                pm,
                cx.fs(14.0),
                GLYPH_PRIVACY,
                icon_x,
                hdr_mid,
                cx.pal.text2,
            );
            let hdr_txt = strings::switcher_locked_section(blocked.len());
            let tx = icon_x + cx.px(16.0);
            let fitted_hdr = fit_text(
                FontFace::Regular,
                cx.fs(FS_BODY),
                &hdr_txt,
                (toggle_r.x - cx.px(10.0) - tx).max(20.0),
            );
            text_mid(
                pm,
                FontFace::Regular,
                cx.fs(FS_BODY),
                tx,
                hdr_mid,
                &fitted_hdr,
                cx.pal.text2,
            );

            let btn_lbl = if model.privacy_show_blocked_in_switcher {
                strings::SWITCHER_HIDE_LOCKED
            } else {
                strings::SWITCHER_SHOW_LOCKED
            };
            draw_button(
                pm,
                &cx,
                toggle_r,
                btn_lbl,
                ButtonKind::Secondary,
                Target::SwitcherToggleBlocked,
            );
        }

        if model.privacy_show_blocked_in_switcher {
            let rad = RADIUS_CONTROL * scale;
            for (j, entry) in blocked.iter().take(6).enumerate() {
                if let Some(unlock_r) = find_rect(rects, Target::SwitcherUnlockBlocked(j)) {
                    let row_x = cx.px(pad);
                    let row_r = RectF {
                        x: row_x,
                        y: unlock_r.y - cx.px(4.0),
                        width: (unlock_r.x - cx.px(8.0) - row_x).max(40.0),
                        height: cx.px(40.0),
                    };
                    fill_rounded_rect(pm, row_r, rad, cx.pal.card);
                    stroke_rounded_rect_inset(pm, row_r, rad, cx.pal.card_stroke);

                    let mid_y = row_r.y + row_r.height * 0.5;
                    draw_glyph_centered(
                        pm,
                        cx.fs(14.0),
                        GLYPH_LOCK,
                        row_r.x + cx.px(16.0),
                        mid_y,
                        cx.pal.critical,
                    );
                    let title_x = row_r.x + cx.px(32.0);
                    let row_lbl = format!("{} ({})", entry.info.title, entry.info.process_name);
                    let fitted = fit_text(
                        FontFace::Regular,
                        cx.fs(FS_BODY),
                        &row_lbl,
                        (row_r.x + row_r.width - cx.px(10.0) - title_x).max(20.0),
                    );
                    text_mid(
                        pm,
                        FontFace::Regular,
                        cx.fs(FS_BODY),
                        title_x,
                        mid_y,
                        &fitted,
                        cx.pal.text2,
                    );

                    draw_button(
                        pm,
                        &cx,
                        unlock_r,
                        strings::SWITCHER_TEMP_UNLOCK,
                        ButtonKind::Secondary,
                        Target::SwitcherUnlockBlocked(j),
                    );
                }
            }
        }
    }

    let foot_h = cx.px(36.0);
    let foot_y = (pm_h - foot_h).max(0.0);
    fill_rect(
        pm,
        RectF {
            x: cx.px(pad),
            y: foot_y,
            width: (pm_w - cx.px(pad * 2.0)).max(0.0),
            height: 1.0,
        },
        cx.pal.divider,
    );
    let foot_r = RectF {
        x: cx.px(pad),
        y: foot_y,
        width: (pm_w - cx.px(pad * 2.0)).max(20.0),
        height: foot_h,
    };
    let fitted_hint = fit_text(
        FontFace::Regular,
        cx.fs(FS_CAPTION),
        strings::SWITCHER_FOOTER_HINT,
        foot_r.width,
    );
    draw_text_centered(
        pm,
        FontFace::Regular,
        cx.fs(FS_CAPTION),
        &fitted_hint,
        foot_r,
        cx.pal.text2,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{
        compute_control_center_layout, compute_pill_layout, compute_pip_layout,
        compute_switcher_layout,
    };
    use crate::model::{ControlCenterTab, DialogState, Target};
    use core_domain::{LiveLayout, RuleId, SlotFeed, SlotId, SlotState, StageState, WindowId};
    use tiny_skia::Pixmap;

    const DARK_ACCENT: Rgba = [0x4C, 0xC2, 0xFF, 0xFF];
    const LIGHT_ACCENT: Rgba = [0x00, 0x67, 0xC0, 0xFF];

    fn make_mock_pip() -> Vec<u8> {
        let mut rgba = Vec::with_capacity(240 * 135 * 4);
        for y in 0..135u32 {
            for x in 0..240u32 {
                let r = ((x * 255) / 239) as u8;
                let g = ((y * 255) / 134) as u8;
                rgba.extend_from_slice(&[r, g, 200, 255]);
            }
        }
        rgba
    }

    #[test]
    fn paint_all_screens_both_themes_no_panic_and_close_hover_is_red() {
        let pip_bytes = make_mock_pip();
        let pip = PipFrameRef {
            width: 240,
            height: 135,
            rgba: &pip_bytes,
        };
        let themes = [Theme::dark(DARK_ACCENT), Theme::light(LIGHT_ACCENT)];

        for theme in themes {
            let mut m = UiModel::new_for_test();
            m.teams_enabled = true;
            m.hdmi_enabled = true;
            m.stage_state = StageState::Live(LiveLayout::Single(SlotState {
                hwnd: WindowId(101),
                process_name: "excel.exe".to_string(),
                title: "Bao_cao_Q4.xlsx - Excel".to_string(),
                feed: SlotFeed::Live,
            }));

            for tab in [
                ControlCenterTab::Present,
                ControlCenterTab::Privacy,
                ControlCenterTab::Hotkeys,
                ControlCenterTab::Display,
                ControlCenterTab::Settings,
            ] {
                let mut mt = m.clone();
                mt.tab = tab;
                let rects = compute_control_center_layout(&mt, 960.0, 640.0, 1.0);
                let mut pm = Pixmap::new(960, 640).unwrap();
                paint_control_center(&mut pm.as_mut(), &mt, &rects, &theme, Some(pip), false, 1.0);
                let drawn = pm.pixels().iter().filter(|p| p.alpha() > 0).count();
                assert!(drawn > 50_000, "tab {tab:?} rendered too few pixels");
            }

            let mut m_manage = m.clone();
            m_manage.tab = ControlCenterTab::Privacy;
            m_manage.privacy_manage_open = true;
            m_manage.privacy_add_input.focused = true;
            m_manage
                .privacy_add_input
                .set_ime_composition("baos".to_string());
            let manage_rects = compute_control_center_layout(&m_manage, 960.0, 640.0, 1.0);
            let mut pm_manage = Pixmap::new(960, 640).unwrap();
            paint_control_center(
                &mut pm_manage.as_mut(),
                &m_manage,
                &manage_rects,
                &theme,
                Some(pip),
                false,
                1.0,
            );

            for dlg in [
                DialogState::UnlockConfirm {
                    hwnd: WindowId(103),
                    rule_id: RuleId::Process(0),
                    app_name: "Zalo".to_string(),
                    rule_label: "zalo.exe".to_string(),
                    resume_shield: false,
                },
                DialogState::CloseTeamsConfirm,
            ] {
                let mut md = m.clone();
                md.dialog = dlg;
                let rects = compute_control_center_layout(&md, 960.0, 640.0, 1.0);
                let mut pm = Pixmap::new(960, 640).unwrap();
                paint_control_center(&mut pm.as_mut(), &md, &rects, &theme, Some(pip), false, 1.0);
                assert!(pm.pixels().iter().filter(|p| p.alpha() > 0).count() > 50_000);
            }

            let (pw, ph, pill_rects) = compute_pill_layout(&m, 1.0);
            let mut pill_pm = Pixmap::new(pw as u32, ph as u32).unwrap();
            paint_floating_pill(&mut pill_pm.as_mut(), &m, &pill_rects, &theme, false, 1.0);
            assert!(pill_pm.pixels().iter().all(|p| p.alpha() == 255));

            let mut m_shield = m.clone();
            m_shield.stage_state = StageState::AutoShielded {
                previous: LiveLayout::Single(SlotState {
                    hwnd: WindowId(102),
                    process_name: "chrome.exe".to_string(),
                    title: "Gmail".to_string(),
                    feed: SlotFeed::Live,
                }),
                slot: SlotId::A,
                rule_id: RuleId::TitleKeyword(0),
                rule_label: "Gmail".to_string(),
            };
            let (pw2, ph2, pill_rects2) = compute_pill_layout(&m_shield, 1.0);
            let mut pill_pm2 = Pixmap::new(pw2 as u32, ph2 as u32).unwrap();
            paint_floating_pill(
                &mut pill_pm2.as_mut(),
                &m_shield,
                &pill_rects2,
                &theme,
                false,
                1.0,
            );

            let (pip_w, pip_h, _) = compute_pip_layout(1.0);
            let mut pip_pm = Pixmap::new(pip_w as u32, pip_h as u32).unwrap();
            paint_pip_flyout(
                &mut pip_pm.as_mut(),
                "Đang phát tới HDMI và Teams",
                Some(pip),
                &theme,
                false,
                1.0,
            );
            assert!(pip_pm.pixels().iter().all(|p| p.alpha() == 255));

            let mut m_sw = m.clone();
            m_sw.privacy_show_blocked_in_switcher = true;
            m_sw.switcher_search.focused = true;
            m_sw.switcher_search.set_ime_composition("baos".to_string());
            let (sw_w, sw_h, sw_rects) = compute_switcher_layout(&m_sw, 1.0);
            let mut sw_pm = Pixmap::new(sw_w as u32, sw_h as u32).unwrap();
            paint_quick_switcher(&mut sw_pm.as_mut(), &m_sw, &sw_rects, &theme, false, 1.0);

            m_sw.dialog = DialogState::UnlockConfirm {
                hwnd: WindowId(103),
                rule_id: RuleId::Process(0),
                app_name: "Zalo".to_string(),
                rule_label: "zalo.exe".to_string(),
                resume_shield: false,
            };
            let (sw_dw, sw_dh, sw_drects) = compute_switcher_layout(&m_sw, 1.0);
            let mut sw_dpm = Pixmap::new(sw_dw as u32, sw_dh as u32).unwrap();
            paint_quick_switcher(&mut sw_dpm.as_mut(), &m_sw, &sw_drects, &theme, false, 1.0);

            // Close hover must be #C42B1C with white glyph in BOTH Dark and Light.
            let mut m_close = m.clone();
            m_close.hover = Some(Target::Close);
            let cc_rects = compute_control_center_layout(&m_close, 960.0, 640.0, 1.0);
            let close_rect = cc_rects
                .iter()
                .find(|r| r.target == Target::Close)
                .unwrap()
                .rect;
            let mut close_pm = Pixmap::new(960, 640).unwrap();
            paint_control_center(
                &mut close_pm.as_mut(),
                &m_close,
                &cc_rects,
                &theme,
                None,
                false,
                1.0,
            );
            let bg_px = close_pm
                .pixel((close_rect.x + 4.0) as u32, (close_rect.y + 4.0) as u32)
                .unwrap();
            assert_eq!(
                (bg_px.red(), bg_px.green(), bg_px.blue(), bg_px.alpha()),
                (196, 43, 28, 255)
            );
            let cx_px = (960 - 23) as u32;
            let cy_px = 16u32;
            assert!(((cx_px - 6)..=(cx_px + 6)).any(|gx| {
                ((cy_px - 6)..=(cy_px + 6)).any(|gy| {
                    let p = close_pm.pixel(gx, gy).unwrap();
                    p.red() > 235 && p.green() > 235 && p.blue() > 235
                })
            }));

            // ToggleSwitch ON thumb must be black in Dark and white in Light.
            let mut m_priv = m.clone();
            m_priv.tab = ControlCenterTab::Privacy;
            m_priv.config.privacy.auto_shield_on_title_change = true;
            let priv_rects = compute_control_center_layout(&m_priv, 960.0, 640.0, 1.0);
            let sw_rect = priv_rects
                .iter()
                .find(|r| r.target == Target::ToggleAutoShield)
                .unwrap()
                .rect;
            let mut priv_pm = Pixmap::new(960, 640).unwrap();
            paint_control_center(
                &mut priv_pm.as_mut(),
                &m_priv,
                &priv_rects,
                &theme,
                None,
                false,
                1.0,
            );
            let thumb_px = priv_pm
                .pixel(
                    (sw_rect.x + sw_rect.width - sw_rect.height * 0.5).round() as u32,
                    (sw_rect.y + sw_rect.height * 0.5).round() as u32,
                )
                .unwrap();
            let expected_rgb = if theme.is_dark {
                (0u8, 0u8, 0u8)
            } else {
                (255u8, 255u8, 255u8)
            };
            assert_eq!(
                (thumb_px.red(), thumb_px.green(), thumb_px.blue()),
                expected_rgb
            );
        }
    }

    #[test]
    fn mica_transparent_acrylic_tint_focus_ring_and_pip_clip_behave_per_spec() {
        let dark = Theme::dark(DARK_ACCENT);
        let light = Theme::light(LIGHT_ACCENT);
        let mut m = UiModel::new_for_test();
        m.teams_enabled = true;

        let rects = compute_control_center_layout(&m, 960.0, 640.0, 1.0);
        let mut mica_pm = Pixmap::new(960, 640).unwrap();
        paint_control_center(&mut mica_pm.as_mut(), &m, &rects, &dark, None, true, 1.0);
        assert_eq!(mica_pm.pixel(900, 620).unwrap().alpha(), 0);

        // PresentTuckTeams leaves clear room for the "Bật"/"Tắt" switch label.
        let tuck_r = find_rect(&rects, Target::PresentTuckTeams).unwrap();
        let teams_sw = find_rect(&rects, Target::PresentToggleTeams).unwrap();
        assert!(teams_sw.x - (tuck_r.x + tuck_r.width) >= 48.0);

        let (pw, ph, pill_rects) = compute_pill_layout(&m, 1.0);
        let mut pill_dark = Pixmap::new(pw as u32, ph as u32).unwrap();
        paint_floating_pill(&mut pill_dark.as_mut(), &m, &pill_rects, &dark, true, 1.0);
        assert_eq!(pill_dark.pixel(4, 22).unwrap().alpha(), 217);

        let mut pill_light = Pixmap::new(pw as u32, ph as u32).unwrap();
        paint_floating_pill(&mut pill_light.as_mut(), &m, &pill_rects, &light, true, 1.0);
        assert_eq!(pill_light.pixel(4, 22).unwrap().alpha(), 224);

        let mut m_focus = m.clone();
        m_focus.keyboard_focus = Some(Target::PresentOpenSwitcher);
        let btn_r = find_rect(&rects, Target::PresentOpenSwitcher).unwrap();
        let mut no_focus_pm = Pixmap::new(960, 640).unwrap();
        paint_control_center(
            &mut no_focus_pm.as_mut(),
            &m,
            &rects,
            &dark,
            None,
            false,
            1.0,
        );
        let mut focus_pm = Pixmap::new(960, 640).unwrap();
        paint_control_center(
            &mut focus_pm.as_mut(),
            &m_focus,
            &rects,
            &dark,
            None,
            false,
            1.0,
        );
        let ring_px = focus_pm
            .pixel((btn_r.x + btn_r.width * 0.5) as u32, (btn_r.y - 2.0) as u32)
            .unwrap();
        let base_px = no_focus_pm
            .pixel((btn_r.x + btn_r.width * 0.5) as u32, (btn_r.y - 2.0) as u32)
            .unwrap();
        assert_ne!(ring_px, base_px);
        assert_eq!(
            (ring_px.red(), ring_px.green(), ring_px.blue()),
            (255, 255, 255)
        );

        let pip_bytes = make_mock_pip();
        let pip = PipFrameRef {
            width: 240,
            height: 135,
            rgba: &pip_bytes,
        };
        let (pip_w, pip_h, prev_r) = compute_pip_layout(1.0);
        let mut pip_pm = Pixmap::new(pip_w as u32, pip_h as u32).unwrap();
        paint_pip_flyout(&mut pip_pm.as_mut(), "Live", Some(pip), &dark, false, 1.0);
        let corner_px = pip_pm.pixel(prev_r.x as u32, prev_r.y as u32).unwrap();
        assert!(corner_px.blue() < 120);
    }
}
