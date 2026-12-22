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
    compute_control_center_layout, compute_pip_layout, compute_switcher_layout, dialog_card_rect,
    nav_logical_width, record_confirm_card_rect, switcher_plan, switcher_row_parts, LayoutRect,
    SwitcherHeading, SwitcherItem, SwitcherPlan, NAV_TOP, PILL_COMPACT_GRIP_W, PILL_COMPACT_GRIP_X,
    PILL_GRIP_W, PILL_GRIP_X, SETTINGS_RECORD_BTN_W, SWITCHER_FOOTER_H, SWITCHER_GROUP_H,
    SWITCHER_OUTPUT_ROW_H, SWITCHER_ROW_BTN, SWITCHER_SAVED_LINE_MID, TITLEBAR_HEIGHT,
};
use crate::model::{
    ControlCenterTab, DialogState, PickerWindowEntry, RecordUiStatus, SwitcherMode, Target,
    UiModel, HOTKEY_ACTION_IDS,
};
use crate::preview::{placeholder_text, PreviewState};
use crate::strings;
use crate::text::{
    draw_glyph_centered, draw_text_baseline, draw_text_centered, fit_text, text_width, wrap_text,
    FontFace,
};
use crate::text_input::TextInputState;
use crate::theme::{Palette, Rgba, Theme};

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

/// The Record tab's confirm card: inner padding (shared with its layout) and title size.
const CONFIRM_CARD_PAD: f32 = crate::layout::RECORD_CONFIRM_PAD;
const CONFIRM_TITLE_FS: f32 = 15.0;

const CLOSE_RED: Rgba = [196, 43, 28, 255];
const CLOSE_RED_PRESSED: Rgba = [196, 43, 28, 230];
const WHITE: Rgba = [255, 255, 255, 255];
const STATUS_LIVE: Rgba = [76, 194, 120, 255];
const STATUS_FROZEN: Rgba = [252, 185, 0, 255];
const RECORD_RED: Rgba = [196, 43, 28, 255];
const RECORD_RED_DARK_DOT: Rgba = [255, 107, 107, 255];
const CAUTION_AMBER_LIGHT: Rgba = [157, 93, 0, 255];
const SUCCESS_GREEN_LIGHT: Rgba = [15, 123, 15, 255];

const GLYPH_MINIMIZE: char = '\u{E921}';
const GLYPH_CLOSE: char = '\u{E8BB}';
const GLYPH_PRESENT: char = '\u{E7F4}';
const GLYPH_PRIVACY: char = '\u{EA18}';
const GLYPH_SETTINGS: char = '\u{E713}';
const GLYPH_SEARCH: char = '\u{E721}';
const GLYPH_LOCK: char = '\u{E72E}';
const GLYPH_CHEVRON_DOWN: char = '\u{E70D}';
const GLYPH_CHEVRON_UP: char = '\u{E70E}';
const GLYPH_SPLIT: char = '\u{E89A}';
const GLYPH_PIN: char = '\u{E718}';
const GLYPH_PINNED: char = '\u{E840}';
const GLYPH_PAUSE: char = '\u{E769}';
const GLYPH_PLAY: char = '\u{E768}';
const GLYPH_HIDE: char = '\u{ED1A}';
const GLYPH_MIC: char = '\u{E720}';
const GLYPH_LINK: char = '\u{E71B}';
const GLYPH_CHECK: char = '\u{E73E}';
const GLYPH_FOLDER: char = '\u{E8B7}';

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

/// The Quick Switcher's one hint line and its color: a one-off output notice, the explanation of
/// the output toggle under the pointer or keyboard focus, the next step once Meet is on (share
/// the stage window by its exact title), HDMI's follow-up, or what to do first. A toggle is
/// explained under the pointer or focus only while it is off, so right after turning one on (the
/// pointer or focus still on it) the next step shows instead.
fn switcher_header_hint(model: &UiModel, cx: &PaintCtx<'_>) -> (String, Rgba) {
    if let Some(notice) = &model.output_notice {
        return (notice.clone(), cx.pal.text);
    }
    match model.hover.or(model.keyboard_focus) {
        Some(Target::SwitcherHdmi) if !model.hdmi_enabled && !model.hdmi_waiting => {
            return (strings::SWITCHER_HINT_HDMI.get().to_string(), cx.pal.text2)
        }
        Some(Target::SwitcherTeams) if !model.teams_enabled => {
            return (strings::SWITCHER_HINT_MEET.get().to_string(), cx.pal.text2)
        }
        _ => {}
    }
    if model.teams_enabled {
        let next = strings::SWITCHER_MEET_NEXT_TEMPLATE
            .get()
            .replace("{window}", strings::TEAMS_STAGE_WINDOW_TITLE.get());
        return (next, cx.pal.text2);
    }
    if model.hdmi_enabled {
        return (
            strings::SWITCHER_HINT_HDMI_ON.get().to_string(),
            cx.pal.text2,
        );
    }
    if model.hdmi_waiting {
        return (strings::NOTICE_HDMI_WAITING.get().to_string(), cx.pal.text2);
    }
    (strings::SWITCHER_HINT_IDLE.get().to_string(), cx.pal.text3)
}

/// Whether the user pause's blink is in its off phase (the elapsed text is skipped).
fn timer_blinked_off(model: &UiModel) -> bool {
    model.record_user_paused
        && !model.record_blink_on
        && matches!(model.record_status, RecordUiStatus::Recording { .. })
}

/// A recording timer's ink: `normal`, or transparent in the blink's off phase so the layout holds.
fn timer_ink(model: &UiModel, normal: Rgba) -> Rgba {
    if timer_blinked_off(model) {
        [0, 0, 0, 0]
    } else {
        normal
    }
}

/// The `Record` half of the switcher's mode tabs: its name, or the recording's state in its place
/// (elapsed time while recording or auto-paused, "saving" while finalizing), so the state stays
/// visible from the `Present` tab too.
fn record_tab_label(status: &RecordUiStatus) -> String {
    match status {
        RecordUiStatus::Recording { elapsed_ms, .. }
        | RecordUiStatus::AutoPausedPrivacy { elapsed_ms, .. } => {
            strings::format_elapsed_hms(*elapsed_ms)
        }
        RecordUiStatus::Finalizing => strings::PILL_RECORD_FINALIZING.get().to_string(),
        RecordUiStatus::Idle | RecordUiStatus::Saved { .. } => {
            strings::SWITCHER_TAB_RECORD.get().to_string()
        }
    }
}

/// The Record tab's hint line and its color: the recording status (window and elapsed time)
/// while active, the privacy pause status while auto-paused, saving while finalizing, and what an
/// independent recording does otherwise.
fn switcher_record_hint(model: &UiModel, cx: &PaintCtx<'_>) -> (String, Rgba) {
    // A one-off notice (e.g. a failed window switch) shows where the user clicked.
    if let Some(notice) = &model.output_notice {
        return (notice.clone(), cx.pal.text);
    }
    if chain_tip_shown(model) {
        return (strings::TIP_CHAIN_TOGGLE.get().to_string(), cx.pal.text2);
    }
    if let Some(name) = saved_file_name(model) {
        return (
            strings::SWITCHER_SAVED_LINE.get().replace("{name}", &name),
            cx.pal.text,
        );
    }
    match &model.record_status {
        RecordUiStatus::Recording {
            title, elapsed_ms, ..
        } if model.record_user_paused => (
            strings::switcher_record_user_paused_status(
                title,
                &strings::format_elapsed_hms(*elapsed_ms),
            ),
            cx.pal.text2,
        ),
        RecordUiStatus::Recording {
            title, elapsed_ms, ..
        } => (
            strings::switcher_recording_status(title, &strings::format_elapsed_hms(*elapsed_ms)),
            cx.pal.text,
        ),
        RecordUiStatus::AutoPausedPrivacy {
            title, elapsed_ms, ..
        } => (
            strings::switcher_record_paused_status(
                title,
                &strings::format_elapsed_hms(*elapsed_ms),
            ),
            cx.pal.text2,
        ),
        RecordUiStatus::Finalizing => (
            strings::SWITCHER_RECORD_FINALIZING.get().to_string(),
            cx.pal.text2,
        ),
        RecordUiStatus::Idle | RecordUiStatus::Saved { .. } => (
            strings::SWITCHER_RECORD_DESC.get().to_string(),
            cx.pal.text3,
        ),
    }
}

/// The chain toggle explains itself under the pointer or focus while it is off (once on, the
/// status comes back so the result of the click shows).
fn chain_tip_shown(model: &UiModel) -> bool {
    model.hover.or(model.keyboard_focus) == Some(Target::SwitcherToggleChain)
        && !model.config.recording.chain_mode
}

/// The file name of the last saved recording while the Record tab's status line shows it (from
/// the save until the next recording starts).
fn saved_file_name(model: &UiModel) -> Option<String> {
    if model.record_status.is_active() {
        return None;
    }
    let path = model.last_saved_path.as_ref()?;
    Some(
        path.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string_lossy().into_owned()),
    )
}

/// The mark leading the Record tab's status line: a green check after a save, the recording
/// dot / privacy shield while active, nothing for a hint.
fn record_hint_mark(model: &UiModel, cx: &PaintCtx<'_>) -> Option<LeadingMark> {
    if model.output_notice.is_some() || chain_tip_shown(model) {
        return None;
    }
    if saved_file_name(model).is_some() {
        return Some(LeadingMark::Glyph {
            ch: GLYPH_CHECK,
            fs: cx.fs(12.0),
            color: if cx.is_dark {
                STATUS_LIVE
            } else {
                SUCCESS_GREEN_LIGHT
            },
        });
    }
    record_status_mark(model, cx, 4.0 * cx.scale)
}

/// What a Record-tab row's button does: stop the recording on its own row; with chain mode on
/// while recording (or privacy-paused), join the recording on other rows; record otherwise.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RecordRowButton {
    Record,
    Join,
    Stop,
}

fn record_row_button(model: &UiModel, is_rec_row: bool) -> RecordRowButton {
    if is_rec_row {
        RecordRowButton::Stop
    } else if model.config.recording.chain_mode && model.record_status.active_hwnd().is_some() {
        RecordRowButton::Join
    } else {
        RecordRowButton::Record
    }
}

/// The confirm card's question, its sub-line (the recorded window for Stop, the window to record
/// for Replace) and its "yes" label, while the card is open.
fn confirm_card_text(model: &UiModel) -> Option<(&'static str, String, &'static str)> {
    use crate::model::RecordConfirm;
    match model.record_confirm.as_ref()? {
        RecordConfirm::Stop => {
            let title = match &model.record_status {
                RecordUiStatus::Recording { title, .. }
                | RecordUiStatus::AutoPausedPrivacy { title, .. } => title.clone(),
                _ => String::new(),
            };
            Some((
                strings::RECORD_CONFIRM_STOP_TITLE.get(),
                title,
                strings::RECORD_CONFIRM_STOP_YES.get(),
            ))
        }
        RecordConfirm::Replace { title, .. } => Some((
            strings::RECORD_CONFIRM_REPLACE_TITLE.get(),
            title.clone(),
            strings::RECORD_CONFIRM_REPLACE_YES.get(),
        )),
    }
}

/// A two-state toggle button (mic, chain): lit (accent fill, on-accent ink) when on, a plain
/// button with a dimmed glyph when off, the disabled look while the file is saving.
#[allow(clippy::too_many_arguments)]
fn draw_lit_toggle(
    pm: &mut PixmapMut<'_>,
    cx: &PaintCtx<'_>,
    r: RectF,
    target: Target,
    on: bool,
    disabled: bool,
    glyph: char,
    label: &str,
) {
    let (kind, fg, icon) = if disabled {
        (
            ButtonKind::Disabled,
            cx.pal.text_on_accent_disabled,
            cx.pal.text_on_accent_disabled,
        )
    } else if on {
        (
            ButtonKind::Primary,
            cx.pal.text_on_accent,
            cx.pal.text_on_accent,
        )
    } else {
        (ButtonKind::Secondary, cx.pal.text, cx.pal.text2)
    };
    draw_button(pm, cx, r, "", kind, target);
    let mark = LeadingMark::Glyph {
        ch: glyph,
        fs: cx.fs(13.0),
        color: icon,
    };
    if label.is_empty() {
        draw_glyph_centered(
            pm,
            cx.fs(13.0),
            glyph,
            r.x + r.width * 0.5,
            r.y + r.height * 0.5,
            icon,
        );
    } else {
        draw_leading_mark_text_centered(pm, cx, r, cx.fs(FS_BODY), mark, label, fg);
    }
}

/// The modal confirm card in the middle of the Record tab: question, the window it is about,
/// then the red "yes" and the plain "keep recording" buttons.
fn paint_record_confirm_card(
    pm: &mut PixmapMut<'_>,
    cx: &PaintCtx<'_>,
    model: &UiModel,
    rects: &[LayoutRect],
) {
    let Some((title, sub, yes_label)) = confirm_card_text(model) else {
        return;
    };
    let card_l =
        record_confirm_card_rect(pm.width() as f32 / cx.scale, pm.height() as f32 / cx.scale);
    let card = cx.snap(card_l.x, card_l.y, card_l.width, card_l.height);
    let foot = cx.snap(
        card_l.x,
        card_l.y + card_l.height - crate::layout::RECORD_CONFIRM_FOOTER_H,
        card_l.width,
        crate::layout::RECORD_CONFIRM_FOOTER_H,
    );
    let rad = RADIUS_OVERLAY * cx.scale;
    fill_rounded_rect(pm, card, rad, cx.pal.dialog);
    fill_rounded_rect(pm, foot, rad, cx.pal.dialog_footer);
    fill_rect(
        pm,
        RectF {
            x: foot.x,
            y: foot.y,
            width: foot.width,
            height: rad.ceil().min(foot.height),
        },
        cx.pal.dialog_footer,
    );
    stroke_rounded_rect_inset(pm, card, rad, cx.pal.dialog_stroke);

    let pad = cx.px(CONFIRM_CARD_PAD);
    let text_x = card.x + pad;
    let text_w = (card.width - pad * 2.0).max(20.0);
    let tfs = cx.fs(CONFIRM_TITLE_FS);
    let title_fit = fit_text(FontFace::SemiBold, tfs, title, text_w);
    text_mid(
        pm,
        FontFace::SemiBold,
        tfs,
        text_x,
        card.y + pad + cx.px(10.0),
        &title_fit,
        cx.pal.text,
    );
    if !sub.is_empty() {
        let bfs = cx.fs(FS_BODY);
        let sub_fit = fit_text(FontFace::Regular, bfs, &sub, text_w);
        text_mid(
            pm,
            FontFace::Regular,
            bfs,
            text_x,
            card.y + pad + cx.px(34.0),
            &sub_fit,
            cx.pal.text2,
        );
    }

    if let Some(r) = find_rect(rects, Target::RecordConfirmYes) {
        draw_solid_colored_button_frame(pm, cx, r, RECORD_RED, Target::RecordConfirmYes);
        let bfs = cx.fs(FS_BODY);
        let fitted = fit_text(
            FontFace::Regular,
            bfs,
            yes_label,
            (r.width - cx.px(12.0)).max(8.0),
        );
        draw_text_centered(pm, FontFace::Regular, bfs, &fitted, r, WHITE);
    }
    if let Some(r) = find_rect(rects, Target::RecordConfirmNo) {
        draw_button(
            pm,
            cx,
            r,
            strings::RECORD_CONFIRM_CANCEL.get(),
            ButtonKind::Secondary,
            Target::RecordConfirmNo,
        );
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
    let label = if on {
        strings::ON.get()
    } else {
        strings::OFF.get()
    };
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

fn draw_tinted_pill(
    pm: &mut PixmapMut<'_>,
    cx: &PaintCtx<'_>,
    rect: RectF,
    bg: Rgba,
    border: Rgba,
    target: Target,
) {
    let rad = RADIUS_CONTROL * cx.scale;
    fill_rounded_rect(pm, rect, rad, bg);
    if cx.is_pressed(target) {
        fill_rounded_rect(pm, rect, rad, cx.pal.pressed);
    } else if cx.is_hovered(target) {
        fill_rounded_rect(pm, rect, rad, cx.pal.hover);
    }
    stroke_rounded_rect_inset(pm, rect, rad, border);
}

fn draw_solid_colored_button_frame(
    pm: &mut PixmapMut<'_>,
    cx: &PaintCtx<'_>,
    rect: RectF,
    rgb: Rgba,
    target: Target,
) {
    let rad = RADIUS_CONTROL * cx.scale;
    let a = if cx.is_pressed(target) {
        204
    } else if cx.is_hovered(target) {
        230
    } else {
        255
    };
    fill_rounded_rect(pm, rect, rad, [rgb[0], rgb[1], rgb[2], a]);
}

fn draw_stop_square(
    pm: &mut PixmapMut<'_>,
    center_x: f32,
    center_y: f32,
    side: f32,
    rad: f32,
    color: Rgba,
) {
    let half = side * 0.5;
    fill_rounded_rect(
        pm,
        RectF {
            x: (center_x - half).round(),
            y: (center_y - half).round(),
            width: side.round().max(2.0),
            height: side.round().max(2.0),
        },
        rad,
        color,
    );
}

#[derive(Clone, Copy)]
enum LeadingMark {
    Dot { radius: f32, color: Rgba },
    Glyph { ch: char, fs: f32, color: Rgba },
    StopSquare { side: f32, color: Rgba },
}

fn draw_leading_mark_text_centered(
    pm: &mut PixmapMut<'_>,
    cx: &PaintCtx<'_>,
    rect: RectF,
    fs: f32,
    mark: LeadingMark,
    label: &str,
    text_color: Rgba,
) {
    let (mark_w, gap) = match mark {
        LeadingMark::Dot { radius, .. } => (radius * 2.0, cx.px(5.0)),
        LeadingMark::Glyph { fs: g_fs, .. } => (g_fs, cx.px(5.0)),
        LeadingMark::StopSquare { side, .. } => (side, cx.px(6.0)),
    };
    let max_text_w = (rect.width - cx.px(12.0) - mark_w - gap).max(8.0);
    let fitted = fit_text(FontFace::Regular, fs, label, max_text_w);
    let tw = text_width(FontFace::Regular, fs, &fitted);
    let total_w = mark_w + gap + tw;
    let start_x = rect.x + (rect.width - total_w) * 0.5;
    let mid_y = rect.y + rect.height * 0.5;
    let mark_cx = start_x + mark_w * 0.5;
    match mark {
        LeadingMark::Dot { radius, color } => fill_circle(pm, mark_cx, mid_y, radius, color),
        LeadingMark::Glyph {
            ch,
            fs: g_fs,
            color,
        } => draw_glyph_centered(pm, g_fs, ch, mark_cx, mid_y, color),
        LeadingMark::StopSquare { side, color } => {
            draw_stop_square(pm, mark_cx, mid_y, side, 1.5 * cx.scale, color);
        }
    }
    let text_r = RectF {
        x: start_x + mark_w + gap,
        y: rect.y,
        width: tw,
        height: rect.height,
    };
    draw_text_centered(pm, FontFace::Regular, fs, &fitted, text_r, text_color);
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

fn draw_record_dir_card(
    pm: &mut PixmapMut<'_>,
    cx: &PaintCtx<'_>,
    content_x: f32,
    content_w: f32,
    y: f32,
    desc: &str,
) {
    let card_r = cx.snap(content_x, y, content_w, CARD_HEIGHT_DESC);
    draw_settings_card(pm, cx, card_r, false);

    let open_x = content_x + content_w - CARD_PADDING - SETTINGS_RECORD_BTN_W;
    let change_x = open_x - 8.0 - SETTINGS_RECORD_BTN_W;
    let btn_y = y + (CARD_HEIGHT_DESC - BUTTON_HEIGHT) * 0.5;
    let change_r = cx.snap(change_x, btn_y, SETTINGS_RECORD_BTN_W, BUTTON_HEIGHT);
    let open_r = cx.snap(open_x, btn_y, SETTINGS_RECORD_BTN_W, BUTTON_HEIGHT);

    let text_x = card_r.x + cx.px(CARD_PADDING);
    let max_w = (change_r.x - cx.px(12.0) - text_x).max(20.0);
    draw_card_text(
        pm,
        cx,
        text_x,
        card_r.y + card_r.height * 0.5,
        max_w,
        strings::SETTINGS_RECORD_DIR_TITLE.get(),
        Some((desc, cx.pal.text2)),
    );
    draw_button(
        pm,
        cx,
        change_r,
        strings::SETTINGS_CHANGE_BUTTON.get(),
        ButtonKind::Secondary,
        Target::SettingsChangeRecordDir,
    );
    draw_button(
        pm,
        cx,
        open_r,
        strings::SETTINGS_OPEN_BUTTON.get(),
        ButtonKind::Secondary,
        Target::SettingsOpenRecordDir,
    );
}

/// A settings card whose value is picked from a list: title and description, and a
/// button showing the current option with a chevron; a click opens the list.
#[allow(clippy::too_many_arguments)]
fn draw_choice_card(
    pm: &mut PixmapMut<'_>,
    cx: &PaintCtx<'_>,
    model: &UiModel,
    content_x: f32,
    content_w: f32,
    y: f32,
    title: &str,
    desc: &str,
    target: Target,
) {
    let card_r = cx.snap(content_x, y, content_w, CARD_HEIGHT_DESC);
    draw_settings_card(pm, cx, card_r, false);
    let b = crate::layout::choice_rect(content_x, content_w, y);
    let btn_r = cx.snap(b.x, b.y, b.width, b.height);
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
    // The button frame and hover/press states, then the current option left-aligned.
    draw_button(pm, cx, btn_r, "", ButtonKind::Secondary, target);
    let fs = cx.fs(FS_BODY);
    let label = model.current_choice_label(target);
    let label_w = (btn_r.width - cx.px(12.0 + 32.0)).max(8.0);
    let fitted = fit_text(FontFace::Regular, fs, &label, label_w);
    let w = text_width(FontFace::Regular, fs, &fitted);
    let text_r = RectF {
        x: btn_r.x + cx.px(12.0),
        y: btn_r.y,
        width: w,
        height: btn_r.height,
    };
    draw_text_centered(pm, FontFace::Regular, fs, &fitted, text_r, cx.pal.text);
    draw_glyph_centered(
        pm,
        cx.fs(10.0),
        GLYPH_CHEVRON_DOWN,
        btn_r.x + btn_r.width - cx.px(18.0),
        btn_r.y + btn_r.height * 0.5,
        cx.pal.text2,
    );
}

/// The bar-opacity card: title and description, a slider and the value in percent.
fn draw_opacity_slider_card(
    pm: &mut PixmapMut<'_>,
    cx: &PaintCtx<'_>,
    model: &UiModel,
    content_x: f32,
    content_w: f32,
    y: f32,
) {
    let target = Target::DisplayPillOpacitySlider;
    let card_r = cx.snap(content_x, y, content_w, CARD_HEIGHT_DESC);
    draw_settings_card(pm, cx, card_r, false);
    let hit = crate::layout::pill_opacity_slider_rect(content_x, content_w, y);
    let hit_r = cx.snap(hit.x, hit.y, hit.width, hit.height);
    let text_x = card_r.x + cx.px(CARD_PADDING);
    let max_w = (hit_r.x - cx.px(12.0) - text_x).max(20.0);
    draw_card_text(
        pm,
        cx,
        text_x,
        card_r.y + card_r.height * 0.5,
        max_w,
        strings::DISPLAY_PILL_OPACITY_TITLE.get(),
        Some((strings::DISPLAY_PILL_OPACITY_DESC.get(), cx.pal.text2)),
    );

    let value = model.pill_opacity();
    let min = crate::model::PILL_OPACITY_MIN as f32;
    let t = ((value as f32 - min) / (100.0 - min)).clamp(0.0, 1.0);
    // Same inset as the value mapping, so the knob sits where the pointer is.
    let inset = (hit_r.width * 0.06).min(cx.px(10.0));
    let track_x = hit_r.x + inset;
    let track_w = (hit_r.width - inset * 2.0).max(1.0);
    let mid_y = hit_r.y + hit_r.height * 0.5;
    let track_h = cx.px(4.0);
    let track = RectF {
        x: track_x,
        y: mid_y - track_h * 0.5,
        width: track_w,
        height: track_h,
    };
    fill_rounded_rect(pm, track, track_h * 0.5, cx.pal.switch_off);
    stroke_rounded_rect_inset(pm, track, track_h * 0.5, cx.pal.control_stroke);
    let knob_x = track_x + track_w * t;
    fill_rounded_rect(
        pm,
        RectF {
            width: (knob_x - track_x).max(track_h),
            ..track
        },
        track_h * 0.5,
        cx.accent,
    );
    let active = cx.is_hovered(target) || cx.is_pressed(target);
    let outer = cx.px(10.0);
    let inner = if cx.is_pressed(target) {
        cx.px(5.0)
    } else if active {
        cx.px(7.0)
    } else {
        cx.px(6.0)
    };
    fill_circle(pm, knob_x, mid_y, outer, cx.pal.control_stroke);
    fill_circle(pm, knob_x, mid_y, outer - cx.px(1.0), cx.pal.control);
    fill_circle(pm, knob_x, mid_y, inner, cx.accent);

    let label = format!("{value}%");
    let value_r = RectF {
        x: hit_r.x + hit_r.width,
        y: hit_r.y,
        width: cx.px(crate::layout::OPACITY_VALUE_W),
        height: hit_r.height,
    };
    draw_text_centered(
        pm,
        FontFace::Regular,
        cx.fs(FS_BODY),
        &label,
        value_r,
        cx.pal.text,
    );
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
        (true, true) => strings::PIP_OUTPUT_BOTH.get(),
        (true, false) => strings::PIP_OUTPUT_HDMI.get(),
        (false, true) => strings::PIP_OUTPUT_TEAMS.get(),
        (false, false) => strings::PIP_OUTPUT_NONE.get(),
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

    if !matches!(model.dialog, DialogState::None) && model.dialog_fills_window {
        // The dialog alone: its window is the card, and nothing is under it.
        let cx = PaintCtx::new(theme, model, scale);
        paint_content_dialog(pm, &cx, model, rects, w / scale, h / scale, true);
        draw_focus_ring(pm, &cx, rects);
        return;
    }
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
        paint_content_dialog(pm, &cx, model, rects, w / scale, h / scale, false);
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
    paint_titlebar(pm, &cx, model, rects);
    paint_navigation_view(pm, &cx, model, rects, nav_w);
}

fn paint_titlebar(
    pm: &mut PixmapMut<'_>,
    cx: &PaintCtx<'_>,
    model: &UiModel,
    rects: &[LayoutRect],
) {
    paint_pill_controls(pm, cx, model, rects, false);
}

fn paint_navigation_view(
    pm: &mut PixmapMut<'_>,
    cx: &PaintCtx<'_>,
    model: &UiModel,
    rects: &[LayoutRect],
    nav_w: f32,
) {
    let nav_items = [
        (ControlCenterTab::Present, strings::NAV_PRESENT.get()),
        (ControlCenterTab::Privacy, strings::NAV_PRIVACY.get()),
        (ControlCenterTab::Hotkeys, strings::NAV_HOTKEYS.get()),
        (ControlCenterTab::Display, strings::NAV_DISPLAY.get()),
    ];

    let item_w = (nav_w - NAV_MARGIN * 2.0).max(16.0);
    let mut nav_y = NAV_TOP;
    for (tab, label) in nav_items {
        let target = Target::NavItem(tab);
        let r = find_rect(rects, target)
            .unwrap_or_else(|| cx.snap(NAV_MARGIN, nav_y, item_w, NAV_ITEM_HEIGHT));
        draw_nav_item(pm, cx, r, target, label, model.tab == tab);
        nav_y += NAV_ITEM_HEIGHT + NAV_MARGIN;
    }

    // Footer: a divider, then the language switch (named in the other language), Settings.
    let lang_r = find_rect(rects, Target::NavLanguage);
    let settings_r = find_rect(rects, Target::NavItem(ControlCenterTab::Settings));
    if let Some(top) = lang_r.or(settings_r) {
        fill_rect(
            pm,
            RectF {
                x: top.x,
                y: (top.y - cx.px(6.0)).round(),
                width: top.width,
                height: 1.0,
            },
            cx.pal.divider,
        );
    }
    if let Some(r) = lang_r {
        // The current language, with a chevron: a click opens the language list.
        let current = strings::language().native_name();
        draw_nav_item(pm, cx, r, Target::NavLanguage, current, false);
        draw_glyph_centered(
            pm,
            cx.fs(10.0),
            GLYPH_CHEVRON_DOWN,
            r.x + r.width - cx.px(16.0),
            r.y + r.height * 0.5,
            cx.pal.text2,
        );
    }
    if let Some(settings_r) = settings_r {
        draw_nav_item(
            pm,
            cx,
            settings_r,
            Target::NavItem(ControlCenterTab::Settings),
            strings::NAV_SETTINGS.get(),
            model.tab == ControlCenterTab::Settings,
        );
    }

    if let Some(exit_r) = find_rect(rects, Target::NavExit) {
        draw_nav_item(
            pm,
            cx,
            exit_r,
            Target::NavExit,
            strings::NAV_EXIT.get(),
            false,
        );
    }
}

/// A text-only navigation item: hover/selected fill, accent marker when selected.
fn draw_nav_item(
    pm: &mut PixmapMut<'_>,
    cx: &PaintCtx<'_>,
    r: RectF,
    target: Target,
    label: &str,
    selected: bool,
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
    let body_fs = cx.fs(FS_BODY);
    let label_x = r.x + cx.px(12.0);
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
        ControlCenterTab::Present => strings::PRESENT_TITLE.get(),
        ControlCenterTab::Privacy => strings::PRIVACY_TITLE.get(),
        ControlCenterTab::Hotkeys => strings::HOTKEYS_TITLE.get(),
        ControlCenterTab::Display => strings::DISPLAY_TITLE.get(),
        ControlCenterTab::Settings => strings::SETTINGS_TITLE.get(),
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
        strings::PRESENT_NO_SOURCE.get(),
        placeholder_bg,
    );

    let info_x = prev_r.x + prev_r.width + cx.px(16.0);
    let info_w = (hero_r.x + hero_r.width - cx.px(16.0) - info_x).max(40.0);
    let heading = fit_text(
        FontFace::SemiBold,
        cx.fs(FS_BODY),
        strings::PRESENT_PREVIEW_HEADING.get(),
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
        StageState::Standby => strings::PRESENT_STATUS_STANDBY.get(),
        StageState::Live(LiveLayout::Single(_)) => strings::PRESENT_STATUS_LIVE_SINGLE.get(),
        StageState::Live(LiveLayout::Split { .. }) => strings::PRESENT_STATUS_LIVE_SPLIT.get(),
        StageState::Frozen {
            soft_minimize: true,
            ..
        } => strings::PRESENT_STATUS_SOFT_MINIMIZED.get(),
        StageState::Frozen {
            soft_minimize: false,
            ..
        } => strings::PRESENT_STATUS_FROZEN.get(),
        StageState::Curtain { .. } => strings::PRESENT_STATUS_CURTAIN.get(),
        StageState::AutoShielded { .. } => strings::PRESENT_STATUS_AUTO_SHIELDED.get(),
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
            (strings::PRESENT_NO_SOURCE.get().to_string(), cx.pal.text2)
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
            Target::PresentOpenSwitcher => {
                (ButtonKind::Primary, strings::ACTION_SWITCH_WINDOW.get())
            }
            Target::PresentFreeze => match &model.stage_state {
                StageState::Frozen { .. } => {
                    (ButtonKind::Secondary, strings::ACTION_UNFREEZE.get())
                }
                StageState::Live(_) => (ButtonKind::Secondary, strings::ACTION_FREEZE.get()),
                _ => (ButtonKind::Disabled, strings::ACTION_FREEZE.get()),
            },
            Target::PresentCurtain => {
                if matches!(model.stage_state, StageState::Curtain { .. }) {
                    (ButtonKind::Primary, strings::ACTION_CURTAIN_OFF.get())
                } else {
                    (ButtonKind::Secondary, strings::ACTION_CURTAIN_ON.get())
                }
            }
            Target::PresentResumeShield => {
                (ButtonKind::Primary, strings::ACTION_RESUME_SHIELD.get())
            }
            Target::PresentRestoreMinimized => {
                (ButtonKind::Secondary, strings::ACTION_RESTORE_WINDOW.get())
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
        strings::LAYOUT_SPLIT.get(),
        None,
    );

    for (seg, label) in [
        (Target::PresentSingleLayout, strings::LAYOUT_SINGLE.get()),
        (
            Target::PresentRatio(SplitRatio::Even50),
            strings::LAYOUT_SPLIT_50_50.get(),
        ),
        (
            Target::PresentRatio(SplitRatio::Left60),
            strings::LAYOUT_SPLIT_60_40.get(),
        ),
        (
            Target::PresentRatio(SplitRatio::Left40),
            strings::LAYOUT_SPLIT_40_60.get(),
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
    let hdmi_desc = if model.hdmi_waiting {
        strings::HDMI_CARD_DESC_WAITING.get()
    } else if model.hdmi_enabled || model.monitors.iter().any(|m| !m.is_primary) {
        strings::HDMI_CARD_DESC_CONNECTED.get()
    } else {
        strings::HDMI_CARD_DESC_DISCONNECTED.get()
    };
    draw_switch_card(
        pm,
        cx,
        content_x,
        content_w,
        y,
        strings::HDMI_CARD_TITLE.get(),
        hdmi_desc,
        model.hdmi_enabled || model.hdmi_waiting,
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
            strings::TEAMS_TUCK_BUTTON.get(),
            ButtonKind::Secondary,
            Target::PresentTuckTeams,
        );
        right_limit = tuck_r.x - cx.px(12.0);
    }
    let teams_desc = if model.teams_enabled {
        strings::TEAMS_CARD_DESC_ON.get()
    } else {
        strings::TEAMS_CARD_DESC_OFF.get()
    };
    draw_card_text(
        pm,
        cx,
        card_text_x,
        teams_card.y + teams_card.height * 0.5,
        (right_limit - card_text_x).max(20.0),
        strings::TEAMS_CARD_TITLE.get(),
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
                strings::REMOVE.get(),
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
                Target::ToggleSmartCursor,
                strings::PRIVACY_SMART_CURSOR_TITLE.get(),
                strings::PRIVACY_SMART_CURSOR_DESC.get(),
                model.config.stage.smart_cursor_privacy,
            ),
            (
                Target::ToggleShowCursor,
                strings::PRIVACY_SHOW_CURSOR_TITLE.get(),
                strings::PRIVACY_SHOW_CURSOR_DESC.get(),
                model.config.stage.show_cursor_when_live,
            ),
            (
                Target::ToggleHideHudFromCapture,
                strings::PRIVACY_HIDE_HUD_TITLE.get(),
                strings::PRIVACY_HIDE_HUD_DESC.get(),
                model.config.privacy.hide_hud_from_capture,
            ),
        ];
        for (target, title, desc, on) in cards {
            draw_switch_card(pm, cx, content_x, content_w, y, title, desc, on, target);
            y += CARD_HEIGHT_DESC + SIBLING_GAP;
        }

        y += GROUP_GAP - SIBLING_GAP;
        let summary = strings::privacy_blocklist_desc(model.config.privacy.blocked_processes.len());
        draw_action_card(
            pm,
            cx,
            content_x,
            content_w,
            y,
            strings::PRIVACY_BLOCKLIST_TITLE.get(),
            &summary,
            strings::PRIVACY_MANAGE_BUTTON.get(),
            Target::PrivacyManageToggle,
        );
        return y + CARD_HEIGHT_DESC + CONTENT_MARGIN;
    }

    let reset_w = 168.0_f32.min((content_w - BUTTON_MIN_WIDTH - 8.0).max(120.0));
    draw_button(
        pm,
        cx,
        cx.snap(content_x, y, BUTTON_MIN_WIDTH, BUTTON_HEIGHT),
        strings::PRIVACY_BACK_BUTTON.get(),
        ButtonKind::Secondary,
        Target::PrivacyManageToggle,
    );
    draw_button(
        pm,
        cx,
        cx.snap(content_x + content_w - reset_w, y, reset_w, BUTTON_HEIGHT),
        strings::RESTORE_DEFAULTS.get(),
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
        strings::PRIVACY_PROCESS_INPUT_HINT.get(),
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
        strings::ADD.get(),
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
        strings::PRIVACY_PROCESSES_SECTION.get(),
        &model.config.privacy.blocked_processes,
        Target::PrivacyRemoveProcess,
    );

    y += 8.0;
    if y + 20.0 > TITLEBAR_HEIGHT && y < logical_h {
        let note_r = cx.snap(content_x, y, content_w, 20.0);
        let note = fit_text(
            FontFace::Regular,
            cx.fs(FS_CAPTION),
            strings::PRIVACY_REGEX_NOTE.get(),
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
        "quick_switcher" => (strings::HK_QUICK_SWITCHER.get(), &hk.quick_switcher),
        "toggle_freeze" => (strings::HK_TOGGLE_FREEZE.get(), &hk.toggle_freeze),
        "toggle_curtain" => (strings::HK_TOGGLE_CURTAIN.get(), &hk.toggle_curtain),
        "toggle_hdmi" => (strings::HK_TOGGLE_HDMI.get(), &hk.toggle_hdmi),
        "toggle_teams_stage" => (strings::HK_TOGGLE_TEAMS.get(), &hk.toggle_teams_stage),
        "toggle_split" => (strings::HK_TOGGLE_SPLIT.get(), &hk.toggle_split),
        "resume_shield" => (strings::HK_RESUME_SHIELD.get(), &hk.resume_shield),
        "toggle_record" => (strings::HK_TOGGLE_RECORD.get(), &hk.toggle_record),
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

        // The shortcut itself is the button (click to change it), which leaves the label room
        // to show in full. A conflict shows as a short line; the system's reason is in the log.
        let desc_owned = if is_recording {
            Some((strings::HOTKEYS_RECORDING_PROMPT.get(), cx.accent))
        } else if conflict.is_some() {
            Some((strings::HOTKEYS_CONFLICT_PREFIX.get(), cx.pal.critical))
        } else {
            None
        };

        draw_card_text(
            pm,
            cx,
            card_text_x,
            card_r.y + card_r.height * 0.5,
            (btn_r.x - cx.px(12.0) - card_text_x).max(20.0),
            title,
            desc_owned,
        );

        let (btn_kind, btn_label) = if is_recording {
            (ButtonKind::Primary, strings::CANCEL.get())
        } else {
            (ButtonKind::Secondary, chord)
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
    for (title, desc, target) in [
        (
            strings::DISPLAY_HDMI_TARGET_TITLE.get(),
            strings::DISPLAY_HDMI_TARGET_DESC.get(),
            Target::DisplayChooseMonitor,
        ),
        (
            strings::DISPLAY_TEAMS_RES_TITLE.get(),
            strings::DISPLAY_TEAMS_RES_DESC.get(),
            Target::DisplayChooseTeamsRes,
        ),
    ] {
        draw_choice_card(pm, cx, model, content_x, content_w, y, title, desc, target);
        y += CARD_HEIGHT_DESC + SIBLING_GAP;
    }

    draw_switch_card(
        pm,
        cx,
        content_x,
        content_w,
        y,
        strings::DISPLAY_HDMI_TOPMOST_TITLE.get(),
        strings::DISPLAY_HDMI_TOPMOST_DESC.get(),
        model.hdmi_topmost,
        Target::DisplayToggleHdmiTopmost,
    );
    y += CARD_HEIGHT_DESC + SIBLING_GAP;

    draw_opacity_slider_card(pm, cx, model, content_x, content_w, y);
    y += CARD_HEIGHT_DESC + SIBLING_GAP;

    draw_choice_card(
        pm,
        cx,
        model,
        content_x,
        content_w,
        y,
        strings::DISPLAY_CURTAIN_STYLE_TITLE.get(),
        strings::DISPLAY_CURTAIN_STYLE_DESC.get(),
        Target::DisplayChooseCurtainStyle,
    );
    y += CARD_HEIGHT_DESC + GROUP_GAP;

    let c5 = cx.snap(content_x, y, content_w, 84.0);
    draw_settings_card(pm, cx, c5, false);
    let card_text_x = c5.x + cx.px(CARD_PADDING);
    let title_lbl = fit_text(
        FontFace::Regular,
        cx.fs(FS_BODY),
        strings::DISPLAY_CURTAIN_MSG_TITLE.get(),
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
        strings::DISPLAY_CURTAIN_MSG_HINT.get(),
        None,
        Target::DisplayCurtainMsgInput,
    );
    draw_button(
        pm,
        cx,
        cx.snap(btn_x, msg_y, BUTTON_MIN_WIDTH, BUTTON_HEIGHT),
        strings::DONE.get(),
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
        strings::SETTINGS_AUTOSTART_TITLE.get(),
        strings::SETTINGS_AUTOSTART_DESC.get(),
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
        strings::SETTINGS_AUTO_HDMI_TITLE.get(),
        strings::SETTINGS_AUTO_HDMI_DESC.get(),
        model.config.general.auto_attach_hdmi,
        Target::SettingsToggleAutoHdmi,
    );
    y += CARD_HEIGHT_DESC + GROUP_GAP;

    draw_choice_card(
        pm,
        cx,
        model,
        content_x,
        content_w,
        y,
        strings::SETTINGS_LANGUAGE_TITLE.get(),
        strings::SETTINGS_LANGUAGE_DESC.get(),
        Target::SettingsLanguage,
    );
    y += CARD_HEIGHT_DESC + GROUP_GAP;

    let rec_dir_desc = if model.config.recording.output_dir.trim().is_empty() {
        strings::SETTINGS_RECORD_DIR_DEFAULT.get()
    } else {
        model.config.recording.output_dir.as_str()
    };
    draw_record_dir_card(pm, cx, content_x, content_w, y, rec_dir_desc);
    y += CARD_HEIGHT_DESC + GROUP_GAP;

    draw_action_card(
        pm,
        cx,
        content_x,
        content_w,
        y,
        strings::SETTINGS_OPEN_CONFIG.get(),
        strings::SETTINGS_OPEN_CONFIG_DESC.get(),
        strings::SETTINGS_OPEN_BUTTON.get(),
        Target::SettingsOpenConfig,
    );
    y += CARD_HEIGHT_DESC + SIBLING_GAP;

    draw_action_card(
        pm,
        cx,
        content_x,
        content_w,
        y,
        strings::SETTINGS_OPEN_LOGS.get(),
        strings::SETTINGS_OPEN_LOGS_DESC.get(),
        strings::SETTINGS_OPEN_BUTTON.get(),
        Target::SettingsOpenLogs,
    );
    y += CARD_HEIGHT_DESC + GROUP_GAP;

    let c5 = cx.snap(content_x, y, content_w, CARD_HEIGHT_DESC);
    draw_settings_card(pm, cx, c5, false);
    let about_title = format!(
        "{}  ·  {}",
        strings::SETTINGS_ABOUT_TITLE.get(),
        strings::version(env!("CARGO_PKG_VERSION"))
    );
    draw_card_text(
        pm,
        cx,
        c5.x + cx.px(CARD_PADDING),
        c5.y + c5.height * 0.5,
        (c5.width - cx.px(CARD_PADDING * 2.0)).max(20.0),
        &about_title,
        Some((strings::SETTINGS_PRIVACY_PLEDGE.get(), cx.pal.text2)),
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
    fills_window: bool,
) {
    let (title, body, primary_label) = match &model.dialog {
        DialogState::None => return,
        DialogState::UnlockConfirm {
            app_name,
            resume_shield,
            for_recording,
            ..
        } => (
            if *for_recording {
                strings::record_unlock_confirm_title(app_name)
            } else if *resume_shield {
                strings::unlock_confirm_title(app_name)
            } else {
                strings::unlock_to_list_title(app_name)
            },
            if *for_recording {
                strings::record_unlock_confirm_body(app_name)
            } else if *resume_shield {
                strings::unlock_confirm_body(app_name)
            } else {
                strings::unlock_to_list_body(app_name)
            },
            strings::DIALOG_UNLOCK_PRIMARY.get(),
        ),
        DialogState::CloseTeamsConfirm => (
            strings::DIALOG_CLOSE_TEAMS_TITLE.get().to_string(),
            strings::DIALOG_CLOSE_TEAMS_BODY.get().to_string(),
            strings::DIALOG_CLOSE_TEAMS_PRIMARY.get(),
        ),
    };

    let card = dialog_card_rect(logical_w, logical_h, fills_window);
    let (dlg_x, dlg_y, dlg_w, dlg_h) = (card.x, card.y, card.width, card.height);

    let dlg_r = cx.snap(dlg_x, dlg_y, dlg_w, dlg_h);
    let foot_r = cx.snap(
        dlg_x,
        dlg_y + dlg_h - DIALOG_FOOTER_HEIGHT,
        dlg_w,
        DIALOG_FOOTER_HEIGHT,
    );
    // On its own window, the window's corners (rounded by the system) are the card's.
    let rad = if fills_window {
        0.0
    } else {
        RADIUS_OVERLAY * cx.scale
    };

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
            strings::DIALOG_CANCEL.get(),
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

    paint_pill_controls(pm, &cx, model, rects, true);

    draw_focus_ring(pm, &cx, rects);
}

/// The bar chip's text and colour: the recorded window while a recording is running or
/// paused for privacy (whatever is on stage), otherwise the stage state.
fn pill_status_label(model: &UiModel, compact: bool, pal: &Palette) -> (String, Rgba) {
    if let Some(text) = model.recording_status_text() {
        return (text, pal.text);
    }
    match &model.stage_state {
        StageState::Standby => (strings::PILL_PICK_WINDOW.get().to_string(), pal.text2),
        StageState::Live(LiveLayout::Single(s)) => {
            let lbl = if !s.title.trim().is_empty() {
                s.title.clone()
            } else if !s.process_name.is_empty() {
                s.process_name.clone()
            } else {
                strings::PILL_LIVE_PREFIX.get().to_string()
            };
            (lbl, pal.text)
        }
        StageState::Live(LiveLayout::Split { a, b, .. }) => {
            (format!("{} + {}", a.title, b.title), pal.text)
        }
        StageState::Frozen {
            soft_minimize: true,
            ..
        } if compact => (
            strings::PILL_SHORT_SOFT_MINIMIZED.get().to_string(),
            pal.text,
        ),
        StageState::Frozen {
            soft_minimize: true,
            ..
        } => (strings::PILL_SOFT_MINIMIZED.get().to_string(), pal.text),
        StageState::Frozen {
            soft_minimize: false,
            ..
        } => (strings::PILL_FROZEN.get().to_string(), pal.text),
        StageState::Curtain { .. } => (strings::PILL_CURTAIN.get().to_string(), pal.text),
        StageState::AutoShielded { .. } if compact => (
            strings::PILL_SHORT_AUTO_SHIELDED.get().to_string(),
            pal.text,
        ),
        StageState::AutoShielded { .. } => {
            (strings::PILL_AUTO_SHIELDED.get().to_string(), pal.text)
        }
    }
}

/// The bar chip's dot: record red while recording, amber while auto-paused for privacy,
/// otherwise the stage state's colour.
fn pill_status_dot_color(model: &UiModel, cx: &PaintCtx<'_>) -> Rgba {
    match &model.record_status {
        RecordUiStatus::Recording { .. } if !model.record_user_paused => {
            if cx.is_dark {
                RECORD_RED_DARK_DOT
            } else {
                RECORD_RED
            }
        }
        RecordUiStatus::Recording { .. } | RecordUiStatus::AutoPausedPrivacy { .. } => {
            if cx.is_dark {
                STATUS_FROZEN
            } else {
                CAUTION_AMBER_LIGHT
            }
        }
        _ => stage_dot_color(cx.pal, &model.stage_state),
    }
}

/// Paints a control row: the compact floating bar (`compact`) or the Control Center header.
fn paint_pill_controls(
    pm: &mut PixmapMut<'_>,
    cx: &PaintCtx<'_>,
    model: &UiModel,
    rects: &[LayoutRect],
    compact: bool,
) {
    // Drag grip: two columns of three dots, centered on the row.
    let (grip_x, grip_w, dx, dy) = if compact {
        (PILL_COMPACT_GRIP_X, PILL_COMPACT_GRIP_W, 2.5, 4.0)
    } else {
        (PILL_GRIP_X, PILL_GRIP_W, 3.0, 5.0)
    };
    let grip_cx = cx.px(grip_x + grip_w * 0.5);
    let mid_y = find_rect(rects, Target::PillStatusDot)
        .map_or(cx.px(TITLEBAR_HEIGHT * 0.5), |r| r.y + r.height * 0.5);
    let r_dot = (1.5 * cx.scale).max(1.0);
    for col in [-1.0f32, 1.0] {
        for row in [-1.0f32, 0.0, 1.0] {
            fill_circle(
                pm,
                grip_cx + col * cx.px(dx),
                mid_y + row * cx.px(dy),
                r_dot,
                cx.pal.text2,
            );
        }
    }
    let label_fs = if compact { FS_CAPTION } else { FS_BODY };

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
        fill_circle(pm, dot_cx, mid_y, r_dot, pill_status_dot_color(model, cx));

        let (status_label, label_col) = pill_status_label(model, compact, cx.pal);

        let label_x = dot_cx + r_dot + cx.px(7.0);
        let max_w = (dot_r.x + dot_r.width - cx.px(22.0) - label_x).max(16.0);
        let fitted = fit_text(FontFace::Regular, cx.fs(label_fs), &status_label, max_w);
        text_mid(
            pm,
            FontFace::Regular,
            cx.fs(label_fs),
            label_x,
            mid_y,
            &fitted,
            label_col,
        );

        draw_glyph_centered(
            pm,
            cx.fs(10.0),
            if model.switcher_open {
                GLYPH_CHEVRON_UP
            } else {
                GLYPH_CHEVRON_DOWN
            },
            dot_r.x + dot_r.width - cx.px(12.0),
            mid_y,
            cx.pal.text2,
        );
    }

    if let Some(r) = find_rect(rects, Target::PillFreeze) {
        let (kind, lbl, glyph) = match &model.stage_state {
            StageState::Frozen { .. } => (
                ButtonKind::Primary,
                strings::PILL_BTN_RESUME.get(),
                GLYPH_PLAY,
            ),
            StageState::Live(_) => (
                ButtonKind::Secondary,
                strings::PILL_BTN_FREEZE.get(),
                GLYPH_PAUSE,
            ),
            _ => (
                ButtonKind::Disabled,
                strings::PILL_BTN_FREEZE.get(),
                GLYPH_PAUSE,
            ),
        };
        if compact {
            draw_glyph_button(pm, cx, r, glyph, kind, Target::PillFreeze);
        } else {
            draw_button(pm, cx, r, lbl, kind, Target::PillFreeze);
        }
    }
    if let Some(r) = find_rect(rects, Target::PillCurtain) {
        let kind = if matches!(model.stage_state, StageState::Curtain { .. }) {
            ButtonKind::Primary
        } else {
            ButtonKind::Secondary
        };
        if compact {
            draw_glyph_button(pm, cx, r, GLYPH_HIDE, kind, Target::PillCurtain);
        } else {
            draw_button(
                pm,
                cx,
                r,
                strings::PILL_BTN_CURTAIN.get(),
                kind,
                Target::PillCurtain,
            );
        }
    }
    if let Some(r) = find_rect(rects, Target::PillResumeShield) {
        draw_button(
            pm,
            cx,
            r,
            strings::PILL_BTN_RESUME.get(),
            ButtonKind::Primary,
            Target::PillResumeShield,
        );
    }
    if let Some(r) = find_rect(rects, Target::PillRestoreMinimized) {
        draw_button(
            pm,
            cx,
            r,
            strings::ACTION_RESTORE_WINDOW.get(),
            ButtonKind::Secondary,
            Target::PillRestoreMinimized,
        );
    }

    if let Some(r) = find_rect(rects, Target::PillRecordChip) {
        let fs = cx.fs(label_fs);
        let (red_fg, amber_fg) = if cx.is_dark {
            (RECORD_RED_DARK_DOT, STATUS_FROZEN)
        } else {
            (RECORD_RED, CAUTION_AMBER_LIGHT)
        };
        match &model.record_status {
            RecordUiStatus::Recording { elapsed_ms, .. } => {
                let tint_bg = if cx.is_dark {
                    [196, 43, 28, 48]
                } else {
                    [196, 43, 28, 24]
                };
                let tint_border = if cx.is_dark {
                    [255, 107, 107, 120]
                } else {
                    [196, 43, 28, 110]
                };
                draw_tinted_pill(pm, cx, r, tint_bg, tint_border, Target::PillRecordChip);
                let elapsed = strings::format_elapsed_hms(*elapsed_ms);
                draw_leading_mark_text_centered(
                    pm,
                    cx,
                    r,
                    fs,
                    LeadingMark::Dot {
                        radius: 3.5 * cx.scale,
                        color: red_fg,
                    },
                    &elapsed,
                    timer_ink(model, cx.pal.text),
                );
            }
            RecordUiStatus::AutoPausedPrivacy { elapsed_ms, .. } => {
                let tint_bg = [252, 185, 0, 36];
                let tint_border = if cx.is_dark {
                    [252, 185, 0, 120]
                } else {
                    [157, 93, 0, 110]
                };
                draw_tinted_pill(pm, cx, r, tint_bg, tint_border, Target::PillRecordChip);
                let elapsed = strings::format_elapsed_hms(*elapsed_ms);
                draw_leading_mark_text_centered(
                    pm,
                    cx,
                    r,
                    fs,
                    LeadingMark::Glyph {
                        ch: GLYPH_PRIVACY,
                        fs: cx.fs(if compact { 11.5 } else { 13.0 }),
                        color: amber_fg,
                    },
                    &elapsed,
                    cx.pal.text,
                );
            }
            RecordUiStatus::Finalizing => {
                draw_tinted_pill(
                    pm,
                    cx,
                    r,
                    cx.pal.control,
                    cx.pal.control_stroke,
                    Target::PillRecordChip,
                );
                let fitted = fit_text(
                    FontFace::Regular,
                    fs,
                    strings::PILL_RECORD_FINALIZING.get(),
                    (r.width - cx.px(10.0)).max(8.0),
                );
                draw_text_centered(pm, FontFace::Regular, fs, &fitted, r, cx.pal.text2);
            }
            RecordUiStatus::Idle | RecordUiStatus::Saved { .. } => {}
        }
    }

    if let Some(r) = find_rect(rects, Target::PillRecordPause) {
        draw_lit_toggle(
            pm,
            cx,
            r,
            Target::PillRecordPause,
            model.record_user_paused,
            matches!(model.record_status, RecordUiStatus::Finalizing),
            if model.record_user_paused {
                GLYPH_PLAY
            } else {
                GLYPH_PAUSE
            },
            "",
        );
    }

    if let Some(r) = find_rect(rects, Target::PillRecordMic) {
        // A lit toggle: accent fill when on, a plain button with a dimmed mic when off.
        draw_lit_toggle(
            pm,
            cx,
            r,
            Target::PillRecordMic,
            model.config.recording.capture_mic,
            matches!(model.record_status, RecordUiStatus::Finalizing),
            GLYPH_MIC,
            "",
        );
    }

    if let Some(r) = find_rect(rects, Target::PillRecordStop) {
        let finalizing = matches!(model.record_status, RecordUiStatus::Finalizing);
        let kind = if finalizing {
            ButtonKind::Disabled
        } else {
            ButtonKind::Secondary
        };
        draw_button(pm, cx, r, "", kind, Target::PillRecordStop);
        let sq_side = cx.px(if compact { 9.0 } else { 10.0 }).max(4.0);
        let sq_col = if finalizing {
            cx.pal.text_on_accent_disabled
        } else if cx.is_dark {
            RECORD_RED_DARK_DOT
        } else {
            RECORD_RED
        };
        draw_stop_square(
            pm,
            r.x + r.width * 0.5,
            r.y + r.height * 0.5,
            sq_side,
            1.5 * cx.scale,
            sq_col,
        );
    }

    if let Some(pin_r) = find_rect(rects, Target::PillPin) {
        let div_h = cx.px(if compact { 16.0 } else { 20.0 });
        fill_rect(
            pm,
            RectF {
                x: (pin_r.x - cx.px(if compact { 4.0 } else { 6.0 })).round(),
                // Centered on the button row, not the surface: in the expanded window the
                // row is only the header.
                y: (pin_r.y + (pin_r.height - div_h) * 0.5).round(),
                width: 1.0,
                height: div_h,
            },
            cx.pal.divider,
        );
    }
    if let Some(pin_r) = find_rect(rects, Target::PillPin) {
        draw_pin_toggle(
            pm,
            cx,
            pin_r,
            model.config.general.pill_pinned,
            Target::PillPin,
            compact,
        );
    }
    for (target, glyph) in [
        (Target::PillSettings, GLYPH_SETTINGS),
        (Target::PillCollapse, GLYPH_MINIMIZE),
        (Target::Close, GLYPH_CLOSE),
    ] {
        draw_pill_icon_button(pm, cx, rects, target, glyph, compact);
    }
}

/// An icon-only Freeze or Cover button on the compact bar, in the labelled button's colors.
fn draw_glyph_button(
    pm: &mut PixmapMut<'_>,
    cx: &PaintCtx<'_>,
    rect: RectF,
    glyph: char,
    kind: ButtonKind,
    target: Target,
) {
    draw_button(pm, cx, rect, "", kind, target);
    let ink = match kind {
        ButtonKind::Primary => cx.pal.text_on_accent,
        ButtonKind::Disabled => cx.pal.text_on_accent_disabled,
        ButtonKind::Secondary if cx.is_pressed(target) => cx.pal.text2,
        ButtonKind::Secondary => cx.pal.text,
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

/// Paints a square icon-only button on the Floating Control Pill. `flat` (the compact bar)
/// drops the resting fill and outline so only the glyph shows until hovered.
fn draw_pill_icon_button(
    pm: &mut PixmapMut<'_>,
    cx: &PaintCtx<'_>,
    rects: &[LayoutRect],
    target: Target,
    glyph: char,
    flat: bool,
) {
    let Some(r) = find_rect(rects, target) else {
        return;
    };
    let rad = RADIUS_CONTROL * cx.scale;
    let is_close = target == Target::Close;
    if !flat {
        fill_rounded_rect(pm, r, rad, cx.pal.control);
    }
    match (cx.is_pressed(target), cx.is_hovered(target)) {
        (true, _) if is_close => fill_rounded_rect(pm, r, rad, CLOSE_RED_PRESSED),
        (false, true) if is_close => fill_rounded_rect(pm, r, rad, CLOSE_RED),
        (true, _) => fill_rounded_rect(pm, r, rad, cx.pal.pressed),
        (false, true) => fill_rounded_rect(pm, r, rad, cx.pal.hover),
        _ => {}
    }
    if !flat {
        stroke_rounded_rect_inset(pm, r, rad, cx.pal.control_stroke);
    }
    let glyph_col = if is_close && (cx.is_hovered(target) || cx.is_pressed(target)) {
        WHITE
    } else if cx.is_pressed(target) {
        cx.pal.text2
    } else {
        cx.pal.text
    };
    let glyph_size = match (is_close, flat) {
        (true, true) => 10.0,
        (true, false) => 11.0,
        (false, true) => 13.0,
        (false, false) => 14.0,
    };
    draw_glyph_centered(
        pm,
        cx.fs(glyph_size),
        glyph,
        r.x + r.width * 0.5,
        r.y + r.height * 0.5,
        glyph_col,
    );
}

// ---------------------------------------------------------------- PiP Flyout

/// The PiP status bar's dot: record red (as on the bar) while the flyout shows the recorded
/// window (`overlay` is set only while recording); otherwise live green with an output frame.
fn pip_status_dot_color(has_frame: bool, overlay: Option<PreviewState>, cx: &PaintCtx<'_>) -> Rgba {
    match overlay {
        Some(_) if cx.is_dark => RECORD_RED_DARK_DOT,
        Some(_) => RECORD_RED,
        None if has_frame => STATUS_LIVE,
        None => cx.pal.text3,
    }
}

/// Paints the Live PiP Flyout (`256x175` logical with `240x135` rounded preview and status bar).
pub fn paint_pip_flyout(
    pm: &mut PixmapMut<'_>,
    status_text: &str,
    pip: Option<PipFrameRef<'_>>,
    theme: &Theme,
    has_acrylic: bool,
    scale: f32,
    overlay: Option<PreviewState>,
) {
    let scale = normalize_scale(scale);
    let cx = PaintCtx::without_interaction(theme, scale);
    fill_popup_backdrop(pm, &cx, has_acrylic);

    let (_, _, preview_r) = compute_pip_layout(scale);
    match overlay {
        // Windows composes the live window over this black box; no frame is blitted.
        Some(PreviewState::Live) => {
            let rad = RADIUS_CARD * scale;
            fill_rounded_rect(pm, preview_r, rad, [0, 0, 0, 255]);
            stroke_rounded_rect_inset(pm, preview_r, rad, cx.pal.card_stroke);
        }
        Some(state) => draw_pip_preview_box(
            pm,
            &cx,
            preview_r,
            None,
            placeholder_text(state).unwrap_or_default(),
            cx.pal.card,
        ),
        None => draw_pip_preview_box(
            pm,
            &cx,
            preview_r,
            pip,
            strings::PIP_UNAVAILABLE.get(),
            cx.pal.card,
        ),
    }

    let bar_top = preview_r.y + preview_r.height;
    let bar_h = (pm.height() as f32 - bar_top).max(16.0);
    let bar_mid = bar_top + bar_h * 0.5;
    let dot_r = 3.5 * scale;
    let dot_cx = preview_r.x + cx.px(6.0);
    let dot_col = pip_status_dot_color(pip.is_some(), overlay, &cx);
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

// ---------------------------------------------------------------- Preview flyout

/// Paints the Quick Switcher's preview flyout: the `image` box (black while `Live`, where
/// Windows composes the window; otherwise a card with the placeholder text) and the window
/// title in the `caption` box below (both from the flyout's placement, client px).
#[allow(clippy::too_many_arguments)]
pub fn paint_preview_flyout(
    pm: &mut PixmapMut<'_>,
    title: &str,
    state: PreviewState,
    image: RectF,
    caption: RectF,
    theme: &Theme,
    has_acrylic: bool,
    scale: f32,
) {
    let scale = normalize_scale(scale);
    let cx = PaintCtx::without_interaction(theme, scale);
    fill_popup_backdrop(pm, &cx, has_acrylic);

    let rad = RADIUS_CARD * scale;
    let cfs = cx.fs(FS_CAPTION);
    match placeholder_text(state) {
        None => fill_rounded_rect(pm, image, rad, [0, 0, 0, 255]),
        Some(text) => {
            fill_rounded_rect(pm, image, rad, cx.pal.card);
            let fitted = fit_text(
                FontFace::Regular,
                cfs,
                text,
                (image.width - cx.px(16.0)).max(20.0),
            );
            draw_text_centered(pm, FontFace::Regular, cfs, &fitted, image, cx.pal.text2);
        }
    }
    stroke_rounded_rect_inset(pm, image, rad, cx.pal.card_stroke);

    let fitted = fit_text(FontFace::Regular, cfs, title, caption.width.max(20.0));
    draw_text_centered(pm, FontFace::Regular, cfs, &fitted, caption, cx.pal.text2);
}

// ---------------------------------------------------------------- Bar hover hint

/// Physical `(width, height)` of the hover hint showing `text` at `scale`.
pub fn tooltip_size(text: &str, scale: f32) -> (f32, f32) {
    let scale = normalize_scale(scale);
    let fs = (FS_CAPTION * scale).round().max(1.0);
    let w = text_width(FontFace::Regular, fs, text) + 20.0 * scale;
    (w.ceil(), (26.0 * scale).round())
}

/// Paints the small hover hint under a compact-bar icon button.
pub fn paint_tooltip(
    pm: &mut PixmapMut<'_>,
    text: &str,
    theme: &Theme,
    has_acrylic: bool,
    scale: f32,
) {
    let scale = normalize_scale(scale);
    let cx = PaintCtx::without_interaction(theme, scale);
    fill_popup_backdrop(pm, &cx, has_acrylic);
    let r = RectF {
        x: 0.0,
        y: 0.0,
        width: pm.width() as f32,
        height: pm.height() as f32,
    };
    draw_text_centered(
        pm,
        FontFace::Regular,
        cx.fs(FS_CAPTION),
        text,
        r,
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
    record_thumb_state: Option<PreviewState>,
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
        paint_quick_switcher_inner(
            pm,
            &under,
            &under_rects,
            theme,
            has_acrylic,
            scale,
            record_thumb_state,
        );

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
        paint_content_dialog(pm, &cx, model, rects, w / scale, h / scale, false);
        draw_focus_ring(pm, &cx, rects);
        return;
    }

    if model.record_confirm.is_some() {
        // Modal card: the tab behind it without hover/press feedback, dimmed, then the card.
        let mut under = model.clone();
        under.hover = None;
        under.pressed = None;
        under.keyboard_focus = None;
        paint_quick_switcher_inner(
            pm,
            &under,
            rects,
            theme,
            has_acrylic,
            scale,
            record_thumb_state,
        );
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
        let mut cx = PaintCtx::new(theme, model, scale);
        if !matches!(
            cx.keyboard_focus,
            Some(Target::RecordConfirmYes | Target::RecordConfirmNo)
        ) {
            cx.keyboard_focus = None;
        }
        paint_record_confirm_card(pm, &cx, model, rects);
        draw_focus_ring(pm, &cx, rects);
        return;
    }

    paint_quick_switcher_inner(
        pm,
        model,
        rects,
        theme,
        has_acrylic,
        scale,
        record_thumb_state,
    );
    let mut cx = PaintCtx::new(theme, model, scale);
    // The list draws its own ring, cut to the part of it on screen.
    cx.keyboard_focus = cx.keyboard_focus.filter(|t| !t.is_in_switcher_list());
    draw_focus_ring(pm, &cx, rects);
}

/// Draws a square pin/unpin toggle (shared by the Floating Pill and the Quick Switcher rows).
fn draw_pin_toggle(
    pm: &mut PixmapMut<'_>,
    cx: &PaintCtx<'_>,
    rect: RectF,
    pinned: bool,
    target: Target,
    flat: bool,
) {
    let rad = RADIUS_CONTROL * cx.scale;
    if !flat {
        fill_rounded_rect(pm, rect, rad, cx.pal.control);
    }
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
    if pinned {
        stroke_rounded_rect_inset(
            pm,
            rect,
            rad,
            [cx.accent[0], cx.accent[1], cx.accent[2], 140],
        );
    } else if !flat {
        stroke_rounded_rect_inset(pm, rect, rad, cx.pal.control_stroke);
    }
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

/// The badge on the recorded window's row: red "recording", or the amber "paused" badge while
/// privacy has paused it or the user has.
fn record_row_badge(model: &UiModel) -> (&'static strings::Text, Rgba, Rgba) {
    match &model.record_status {
        RecordUiStatus::AutoPausedPrivacy { .. } => (
            &strings::SWITCHER_BADGE_RECORD_PAUSED,
            STATUS_FROZEN,
            [0, 0, 0, 255],
        ),
        RecordUiStatus::Recording { .. } if model.record_user_paused => (
            &strings::SWITCHER_BADGE_RECORD_PAUSED,
            STATUS_FROZEN,
            [0, 0, 0, 255],
        ),
        _ => (&strings::SWITCHER_BADGE_RECORDING, RECORD_RED, WHITE),
    }
}

/// The mark that leads the recording state wherever the switcher shows it (the `Record` tab half
/// and the Record hint line): a red dot while recording, the amber privacy shield while
/// auto-paused, nothing otherwise.
fn record_status_mark(model: &UiModel, cx: &PaintCtx<'_>, dot_radius: f32) -> Option<LeadingMark> {
    match &model.record_status {
        RecordUiStatus::Recording { .. } if model.record_user_paused => Some(LeadingMark::Dot {
            radius: dot_radius,
            color: if cx.is_dark {
                STATUS_FROZEN
            } else {
                CAUTION_AMBER_LIGHT
            },
        }),
        RecordUiStatus::Recording { .. } => Some(LeadingMark::Dot {
            radius: dot_radius,
            color: if cx.is_dark {
                RECORD_RED_DARK_DOT
            } else {
                RECORD_RED
            },
        }),
        RecordUiStatus::AutoPausedPrivacy { .. } => Some(LeadingMark::Glyph {
            ch: GLYPH_PRIVACY,
            fs: cx.fs(12.5),
            color: if cx.is_dark {
                STATUS_FROZEN
            } else {
                CAUTION_AMBER_LIGHT
            },
        }),
        RecordUiStatus::Idle | RecordUiStatus::Finalizing | RecordUiStatus::Saved { .. } => None,
    }
}

/// Draws the switcher's `Present | Record` mode tabs as one segmented control: an inset track
/// spanning both halves, the selected half raised (lighter fill, stroke, primary text). The
/// `Record` half shows the recording state in place of its name (red dot + time, amber shield +
/// time while auto-paused, "saving" while finalizing) so it stays visible from either tab.
fn draw_mode_tabs(
    pm: &mut PixmapMut<'_>,
    cx: &PaintCtx<'_>,
    model: &UiModel,
    rects: &[LayoutRect],
) {
    let (Some(present_r), Some(record_r)) = (
        find_rect(rects, Target::SwitcherTabPresent),
        find_rect(rects, Target::SwitcherTabRecord),
    ) else {
        return;
    };
    let rad = RADIUS_CONTROL * cx.scale;
    let track = RectF {
        x: present_r.x,
        y: present_r.y,
        width: record_r.x + record_r.width - present_r.x,
        height: present_r.height,
    };
    // The track sits a step darker than the popup so the raised selected half stands out on it.
    let (track_fill, selected_fill, selected_stroke) = if cx.is_dark {
        ([0, 0, 0, 40], [255, 255, 255, 30], [255, 255, 255, 24])
    } else {
        ([0, 0, 0, 14], [255, 255, 255, 255], [0, 0, 0, 30])
    };
    fill_rounded_rect(pm, track, rad, track_fill);
    stroke_rounded_rect_inset(pm, track, rad, cx.pal.control_stroke);

    let selected = match model.switcher_mode {
        SwitcherMode::Present => Target::SwitcherTabPresent,
        SwitcherMode::Record => Target::SwitcherTabRecord,
    };
    let bfs = cx.fs(FS_BODY);
    let inset = cx.px(2.0);
    for (target, r) in [
        (Target::SwitcherTabPresent, present_r),
        (Target::SwitcherTabRecord, record_r),
    ] {
        let half = RectF {
            x: r.x + inset,
            y: r.y + inset,
            width: (r.width - inset * 2.0).max(0.0),
            height: (r.height - inset * 2.0).max(0.0),
        };
        let is_selected = target == selected;
        if is_selected {
            fill_rounded_rect(pm, half, rad, selected_fill);
            stroke_rounded_rect_inset(pm, half, rad, selected_stroke);
        } else if cx.is_pressed(target) {
            fill_rounded_rect(pm, half, rad, cx.pal.pressed);
        } else if cx.is_hovered(target) {
            fill_rounded_rect(pm, half, rad, cx.pal.hover);
        }

        let ink = if is_selected {
            cx.pal.text
        } else {
            cx.pal.text2
        };
        let mark = if target == Target::SwitcherTabRecord {
            record_status_mark(model, cx, 3.5 * cx.scale)
        } else {
            None
        };
        let label = if target == Target::SwitcherTabPresent {
            strings::SWITCHER_TAB_PRESENT.get().to_string()
        } else {
            record_tab_label(&model.record_status)
        };
        // While the user pause blinks the timer off, the mark stays and the digits go.
        let ink = if target == Target::SwitcherTabRecord {
            timer_ink(model, ink)
        } else {
            ink
        };
        match mark {
            Some(mark) => draw_leading_mark_text_centered(pm, cx, half, bfs, mark, &label, ink),
            None => {
                let fitted = fit_text(
                    FontFace::Regular,
                    bfs,
                    &label,
                    (half.width - cx.px(12.0)).max(8.0),
                );
                draw_text_centered(pm, FontFace::Regular, bfs, &fitted, half, ink);
            }
        }
    }
}

/// The heading above the list: the group its first visible row is in.
fn paint_switcher_heading(
    pm: &mut PixmapMut<'_>,
    cx: &PaintCtx<'_>,
    model: &UiModel,
    plan: &SwitcherPlan,
) {
    let mid = cx.px(plan.heading_y + SWITCHER_GROUP_H * 0.5);
    match plan.heading {
        SwitcherHeading::Pinned => draw_group_heading(
            pm,
            cx,
            mid,
            plan.logical_w,
            strings::SWITCHER_GROUP_PINNED.get(),
        ),
        SwitcherHeading::Open => draw_group_heading(
            pm,
            cx,
            mid,
            plan.logical_w,
            strings::SWITCHER_GROUP_OPEN.get(),
        ),
        SwitcherHeading::Locked => {
            draw_locked_heading(pm, cx, model, mid, cx.px(plan.logical_w - 16.0));
        }
    }
}

fn draw_group_heading(
    pm: &mut PixmapMut<'_>,
    cx: &PaintCtx<'_>,
    mid_y: f32,
    logical_w: f32,
    text: &str,
) {
    let fs = cx.fs(FS_CAPTION);
    let fitted = fit_text(FontFace::SemiBold, fs, text, cx.px(logical_w - 32.0));
    text_mid(
        pm,
        FontFace::SemiBold,
        fs,
        cx.px(16.0),
        mid_y,
        &fitted,
        cx.pal.text2,
    );
}

fn draw_locked_heading(
    pm: &mut PixmapMut<'_>,
    cx: &PaintCtx<'_>,
    model: &UiModel,
    mid_y: f32,
    right: f32,
) {
    let fs = cx.fs(FS_CAPTION);
    draw_glyph_centered(
        pm,
        cx.fs(12.0),
        GLYPH_PRIVACY,
        cx.px(22.0),
        mid_y,
        cx.pal.text2,
    );
    let x = cx.px(34.0);
    let text = strings::switcher_locked_section(model.filtered_blocked_windows().len());
    let fitted = fit_text(FontFace::SemiBold, fs, &text, (right - x).max(20.0));
    text_mid(pm, FontFace::SemiBold, fs, x, mid_y, &fitted, cx.pal.text2);
}

/// A row's two lines: the window's title, and its app under it.
fn draw_row_text(
    pm: &mut PixmapMut<'_>,
    cx: &PaintCtx<'_>,
    entry: &PickerWindowEntry,
    row: RectF,
    x: f32,
    right: f32,
    ink: Rgba,
) {
    let max_w = (right - x).max(20.0);
    let app = entry.info.process_name.trim();
    let mid = row.y + row.height * 0.5;
    let (title_mid, app_mid) = if app.is_empty() {
        (mid, mid)
    } else {
        (mid - cx.px(8.0), mid + cx.px(9.0))
    };
    let (tfs, afs) = (cx.fs(FS_BODY), cx.fs(FS_CAPTION));
    let title = fit_text(FontFace::Regular, tfs, &entry.info.title, max_w);
    text_mid(pm, FontFace::Regular, tfs, x, title_mid, &title, ink);
    let app = fit_text(FontFace::Regular, afs, app, max_w);
    text_mid(pm, FontFace::Regular, afs, x, app_mid, &app, cx.pal.text2);
}

/// The scrolling list. It draws on just the list's rows of the surface, so whatever is
/// scrolled past its edges is cut there.
fn paint_switcher_list(
    pm: &mut PixmapMut<'_>,
    cx: &PaintCtx<'_>,
    model: &UiModel,
    plan: &SwitcherPlan,
) {
    let view = cx.snap(0.0, plan.list_y, plan.logical_w, plan.list_h);
    let (w, top) = (pm.width(), (view.y as u32).min(pm.height()));
    let bottom = ((view.y + view.height) as u32).min(pm.height());
    let row_bytes = w as usize * 4;
    let bytes = &mut pm.data_mut()[top as usize * row_bytes..bottom as usize * row_bytes];
    let Some(mut layer) = PixmapMut::from_bytes(bytes, w, bottom - top) else {
        return;
    };
    let pm = &mut layer;

    let safe = model.filtered_safe_windows();
    let locked = model.filtered_blocked_windows();
    let parts = switcher_row_parts(model.switcher_mode, plan.logical_w);
    let bfs = cx.fs(FS_BODY);
    let cfs = cx.fs(FS_CAPTION);
    let rad = RADIUS_CONTROL * cx.scale;
    let btn = SWITCHER_ROW_BTN;
    // What the focus ring may go around, where it is drawn.
    let mut rings: Vec<LayoutRect> = Vec::new();

    for &(item, y, h) in &plan.items {
        let line_y = plan.list_y + y - plan.scroll;
        if line_y + h <= plan.list_y || line_y >= plan.list_y + plan.list_h {
            continue;
        }
        let at = |x: f32, dy: f32, w: f32, h: f32| {
            let mut r = cx.snap(x, line_y + dy, w, h);
            r.y -= view.y;
            r
        };
        let mut ring = |target: Target, rect: RectF| {
            rings.push(LayoutRect {
                target,
                rect,
                focusable: true,
            });
        };
        let line = at(parts.row_x, 1.0, parts.row_right - parts.row_x, h - 2.0);
        let mid_y = line.y + line.height * 0.5;
        match item {
            SwitcherItem::OpenHeading => draw_group_heading(
                pm,
                cx,
                mid_y,
                plan.logical_w,
                strings::SWITCHER_GROUP_OPEN.get(),
            ),
            SwitcherItem::Empty => {
                let msg = fit_text(
                    FontFace::Regular,
                    bfs,
                    strings::SWITCHER_EMPTY.get(),
                    line.width,
                );
                draw_text_centered(pm, FontFace::Regular, bfs, &msg, line, cx.pal.text2);
            }
            SwitcherItem::LockedHeading => {
                fill_rect(
                    pm,
                    at(16.0, 2.0, plan.logical_w - 32.0, 1.0 / cx.scale),
                    cx.pal.divider,
                );
                let toggle = at(plan.logical_w - 16.0 - 88.0, 6.0, 88.0, 28.0);
                let has_toggle = !model.is_searching_switcher();
                let right = if has_toggle {
                    toggle.x - cx.px(10.0)
                } else {
                    cx.px(plan.logical_w - 16.0)
                };
                draw_locked_heading(pm, cx, model, mid_y, right);
                if has_toggle {
                    let label = if model.show_blocked_in_switcher() {
                        strings::SWITCHER_HIDE_LOCKED.get()
                    } else {
                        strings::SWITCHER_SHOW_LOCKED.get()
                    };
                    let target = Target::SwitcherToggleBlocked;
                    draw_button(pm, cx, toggle, label, ButtonKind::Secondary, target);
                    ring(target, toggle);
                }
            }
            SwitcherItem::Locked(j) => {
                let Some(entry) = locked.get(j) else { continue };
                let target = Target::SwitcherUnlockBlocked(j);
                let unlock = at(
                    plan.logical_w - 16.0 - BUTTON_MIN_WIDTH,
                    (h - BUTTON_HEIGHT) * 0.5,
                    BUTTON_MIN_WIDTH,
                    BUTTON_HEIGHT,
                );
                draw_glyph_centered(
                    pm,
                    cx.fs(13.0),
                    GLYPH_LOCK,
                    line.x + cx.px(19.0),
                    mid_y,
                    cx.pal.text2,
                );
                draw_row_text(
                    pm,
                    cx,
                    entry,
                    line,
                    line.x + cx.px(40.0),
                    unlock.x - cx.px(10.0),
                    cx.pal.text2,
                );
                draw_button(
                    pm,
                    cx,
                    unlock,
                    strings::SWITCHER_TEMP_UNLOCK.get(),
                    ButtonKind::Secondary,
                    target,
                );
                ring(target, unlock);
            }
            SwitcherItem::Safe(i) => {
                let Some(entry) = safe.get(i) else { continue };
                let target = Target::SwitcherSelectSafe(i);
                let record_tab = model.switcher_mode == SwitcherMode::Record;
                let is_rec_row =
                    record_tab && model.record_status.active_hwnd() == Some(entry.info.id);
                let is_live = !record_tab && (entry.is_active_primary || entry.is_active_secondary);
                let of_row = |t: Option<Target>| t.and_then(Target::switcher_row) == Some(i);
                let pointed = of_row(model.hover);
                let shows_buttons = pointed || of_row(cx.keyboard_focus);

                if is_live {
                    let [r, g, b, _] = cx.accent;
                    fill_rounded_rect(pm, line, rad, [r, g, b, 36]);
                } else if is_rec_row {
                    let [r, g, b, _] = RECORD_RED;
                    fill_rounded_rect(pm, line, rad, [r, g, b, 36]);
                }
                if cx.is_pressed(target) && !record_tab {
                    fill_rounded_rect(pm, line, rad, cx.pal.pressed);
                } else if pointed {
                    fill_rounded_rect(pm, line, rad, cx.pal.hover);
                }
                if !record_tab {
                    let g = cx.px(2.0).max(2.0);
                    ring(
                        target,
                        RectF {
                            x: line.x + g,
                            y: line.y + g,
                            width: line.width - 2.0 * g,
                            height: line.height - 2.0 * g,
                        },
                    );
                }

                // Keys 1–9 pick the first nine rows.
                if i < 9 {
                    let side = cx.px(22.0);
                    let num = RectF {
                        x: line.x + cx.px(8.0),
                        y: (mid_y - side * 0.5).round(),
                        width: side,
                        height: side,
                    };
                    stroke_rounded_rect_inset(pm, num, rad, cx.pal.control_stroke);
                    draw_text_centered(
                        pm,
                        FontFace::Regular,
                        cfs,
                        &(i + 1).to_string(),
                        num,
                        cx.pal.text2,
                    );
                }

                // The badge takes the place of the row's icon buttons until they show.
                let icons_x = if record_tab {
                    parts.hide_x
                } else {
                    parts.hide_x + 2.0
                };
                let mut text_right = cx.px(icons_x) - cx.px(8.0);
                let badge = if is_live {
                    Some((
                        strings::SWITCHER_BADGE_LIVE.get(),
                        cx.accent,
                        cx.pal.text_on_accent,
                    ))
                } else if is_rec_row {
                    let (text, bg, fg) = record_row_badge(model);
                    Some((text.get(), bg, fg))
                } else {
                    None
                };
                if let Some((text, bg, fg)) = badge {
                    let (bw, bh) = (
                        text_width(FontFace::SemiBold, cfs, text) + cx.px(14.0),
                        cx.px(22.0),
                    );
                    let right = if record_tab {
                        cx.px(parts.action_x)
                    } else {
                        line.x + line.width
                    };
                    let r = RectF {
                        x: (right - cx.px(8.0) - bw).round(),
                        y: (mid_y - bh * 0.5).round(),
                        width: bw,
                        height: bh,
                    };
                    text_right = text_right.min(r.x - cx.px(8.0));
                    if !shows_buttons {
                        fill_rounded_rect(pm, r, rad, bg);
                        draw_text_centered(pm, FontFace::SemiBold, cfs, text, r, fg);
                    }
                }
                draw_row_text(
                    pm,
                    cx,
                    entry,
                    line,
                    line.x + cx.px(40.0),
                    text_right,
                    cx.pal.text,
                );

                let btn_y = (h - btn) * 0.5;
                if shows_buttons {
                    let hide = Target::SwitcherQuickHide(i);
                    let hide_r = at(parts.hide_x + 2.0, btn_y, btn, btn);
                    draw_row_icon(pm, cx, hide_r, GLYPH_HIDE, hide);
                    ring(hide, hide_r);
                    let pin = Target::SwitcherTogglePin(i);
                    let pin_r = at(parts.pin_x + 2.0, btn_y, btn, btn);
                    draw_pin_toggle(pm, cx, pin_r, model.is_pinned(entry.info.id), pin, true);
                    ring(pin, pin_r);
                }
                let action_r = at(parts.action_x + 2.0, btn_y, parts.action_w, btn);
                if record_tab {
                    let target = Target::SwitcherRecordSafe(i);
                    draw_record_row_button(pm, cx, action_r, model, is_rec_row, target);
                    ring(target, action_r);
                } else if shows_buttons {
                    let split = Target::SwitcherSplitSafe(i);
                    draw_row_icon(pm, cx, action_r, GLYPH_SPLIT, split);
                    ring(split, action_r);
                }
            }
        }
    }
    draw_focus_ring(pm, cx, &rings);

    let max_scroll = plan.max_scroll();
    if max_scroll > 0.5 {
        let view_h = pm.height() as f32;
        let bar_h = (view_h * plan.list_h / plan.content_h).max(cx.px(28.0));
        fill_rounded_rect(
            pm,
            RectF {
                x: cx.px(plan.logical_w - 6.0),
                y: (view_h - bar_h) * plan.scroll / max_scroll,
                width: cx.px(3.0),
                height: bar_h,
            },
            cx.px(1.5),
            if cx.is_dark {
                [255, 255, 255, 84]
            } else {
                [0, 0, 0, 84]
            },
        );
    }
}

/// An icon-only row button: just the glyph until hovered.
fn draw_row_icon(
    pm: &mut PixmapMut<'_>,
    cx: &PaintCtx<'_>,
    rect: RectF,
    glyph: char,
    target: Target,
) {
    let rad = RADIUS_CONTROL * cx.scale;
    if cx.is_pressed(target) {
        fill_rounded_rect(pm, rect, rad, cx.pal.pressed);
    } else if cx.is_hovered(target) {
        fill_rounded_rect(pm, rect, rad, cx.pal.hover);
    }
    draw_glyph_centered(
        pm,
        cx.fs(14.0),
        glyph,
        rect.x + rect.width * 0.5,
        rect.y + rect.height * 0.5,
        cx.pal.text,
    );
}

/// The Record tab's row button: record this window, stop it, or carry on in the same file.
fn draw_record_row_button(
    pm: &mut PixmapMut<'_>,
    cx: &PaintCtx<'_>,
    r: RectF,
    model: &UiModel,
    is_rec_row: bool,
    target: Target,
) {
    let kind = record_row_button(model, is_rec_row);
    let (mark, label, ink) = match kind {
        RecordRowButton::Stop => (
            LeadingMark::StopSquare {
                side: cx.px(9.0),
                color: WHITE,
            },
            strings::BTN_STOP.get(),
            WHITE,
        ),
        RecordRowButton::Join => (
            LeadingMark::Glyph {
                ch: GLYPH_LINK,
                fs: cx.fs(13.0),
                color: cx.accent,
            },
            strings::SWITCHER_RECORD_JOIN.get(),
            cx.pal.text,
        ),
        RecordRowButton::Record => (
            LeadingMark::Dot {
                radius: 3.5 * cx.scale,
                color: if cx.is_dark {
                    RECORD_RED_DARK_DOT
                } else {
                    RECORD_RED
                },
            },
            strings::BTN_RECORD.get(),
            cx.pal.text,
        ),
    };
    if matches!(kind, RecordRowButton::Stop) {
        draw_solid_colored_button_frame(pm, cx, r, RECORD_RED, target);
    } else {
        draw_button(pm, cx, r, "", ButtonKind::Secondary, target);
    }
    draw_leading_mark_text_centered(pm, cx, r, cx.fs(FS_BODY), mark, label, ink);
}

fn paint_quick_switcher_inner(
    pm: &mut PixmapMut<'_>,
    model: &UiModel,
    rects: &[LayoutRect],
    theme: &Theme,
    has_acrylic: bool,
    scale: f32,
    record_thumb_state: Option<PreviewState>,
) {
    let cx = PaintCtx::new(theme, model, scale);
    fill_popup_backdrop(pm, &cx, has_acrylic);

    let pm_w = pm.width() as f32;
    let pad = 16.0;

    let plan = switcher_plan(model);
    let search_r = find_rect(rects, Target::SwitcherSearchInput)
        .unwrap_or_else(|| cx.snap(pad, plan.search_y, plan.logical_w - pad * 2.0, 36.0));
    let bfs = cx.fs(FS_BODY);
    let cfs = cx.fs(FS_CAPTION);
    let row_top = plan.header_y * scale;

    draw_mode_tabs(pm, &cx, model, rects);

    match model.switcher_mode {
        SwitcherMode::Present => {
            if let Some(hdmi_r) = find_rect(rects, Target::SwitcherHdmi) {
                let label_right = hdmi_r.x - cx.px(10.0);
                let label_left = find_rect(rects, Target::SwitcherTabRecord)
                    .map_or(cx.px(pad), |r| r.x + r.width + cx.px(12.0));
                let label = fit_text(
                    FontFace::Regular,
                    cfs,
                    strings::SWITCHER_OUTPUTS_LABEL.get(),
                    (label_right - label_left).max(0.0),
                );
                let label_w = text_width(FontFace::Regular, cfs, &label);
                // Centered on the toggles the same way their own labels are.
                let label_r = RectF {
                    x: label_right - label_w,
                    y: hdmi_r.y,
                    width: label_w,
                    height: hdmi_r.height,
                };
                draw_text_centered(pm, FontFace::Regular, cfs, &label, label_r, cx.pal.text2);
            }

            for (target, label, on) in [
                (
                    Target::SwitcherHdmi,
                    strings::PILL_BTN_HDMI.get(),
                    model.hdmi_enabled || model.hdmi_waiting,
                ),
                (
                    Target::SwitcherTeams,
                    strings::PILL_BTN_TEAMS.get(),
                    model.teams_enabled,
                ),
            ] {
                if let Some(r) = find_rect(rects, target) {
                    // The dot says on/off without relying on the fill color alone.
                    let (kind, ink, dot) = if on {
                        (
                            ButtonKind::Primary,
                            cx.pal.text_on_accent,
                            cx.pal.text_on_accent,
                        )
                    } else {
                        (ButtonKind::Secondary, cx.pal.text, cx.pal.text3)
                    };
                    draw_button(pm, &cx, r, "", kind, target);
                    draw_leading_mark_text_centered(
                        pm,
                        &cx,
                        r,
                        bfs,
                        LeadingMark::Dot {
                            radius: 3.5 * scale,
                            color: dot,
                        },
                        label,
                        ink,
                    );
                }
            }
        }
        SwitcherMode::Record => {
            if let Some(stop_r) = find_rect(rects, Target::SwitcherHeaderStopRecord) {
                draw_solid_colored_button_frame(
                    pm,
                    &cx,
                    stop_r,
                    RECORD_RED,
                    Target::SwitcherHeaderStopRecord,
                );
                draw_leading_mark_text_centered(
                    pm,
                    &cx,
                    stop_r,
                    bfs,
                    LeadingMark::StopSquare {
                        side: cx.px(9.0),
                        color: WHITE,
                    },
                    strings::BTN_STOP.get(),
                    WHITE,
                );
            }

            let saving = matches!(model.record_status, RecordUiStatus::Finalizing);
            if let Some(pause_r) = find_rect(rects, Target::SwitcherHeaderPauseRecord) {
                let paused = model.record_user_paused;
                draw_lit_toggle(
                    pm,
                    &cx,
                    pause_r,
                    Target::SwitcherHeaderPauseRecord,
                    paused,
                    saving,
                    if paused { GLYPH_PLAY } else { GLYPH_PAUSE },
                    if paused {
                        strings::RECORD_RESUME.get()
                    } else {
                        strings::RECORD_PAUSE.get()
                    },
                );
            }
            if let Some(mic_r) = find_rect(rects, Target::SwitcherToggleMic) {
                let mic_on = model.config.recording.capture_mic;
                let label = if mic_on {
                    strings::SWITCHER_MIC_ON.get()
                } else {
                    strings::SWITCHER_MIC_OFF.get()
                };
                draw_lit_toggle(
                    pm,
                    &cx,
                    mic_r,
                    Target::SwitcherToggleMic,
                    mic_on,
                    saving,
                    GLYPH_MIC,
                    label,
                );
            }
            if let Some(chain_r) = find_rect(rects, Target::SwitcherToggleChain) {
                draw_lit_toggle(
                    pm,
                    &cx,
                    chain_r,
                    Target::SwitcherToggleChain,
                    model.config.recording.chain_mode,
                    saving,
                    GLYPH_LINK,
                    strings::SWITCHER_CHAIN_TOGGLE.get(),
                );
            }
            if let Some(open_r) = find_rect(rects, Target::SwitcherOpenSavedFolder) {
                draw_button(
                    pm,
                    &cx,
                    open_r,
                    "",
                    ButtonKind::Secondary,
                    Target::SwitcherOpenSavedFolder,
                );
                draw_leading_mark_text_centered(
                    pm,
                    &cx,
                    open_r,
                    cfs,
                    LeadingMark::Glyph {
                        ch: GLYPH_FOLDER,
                        fs: cx.fs(12.0),
                        color: cx.pal.text2,
                    },
                    strings::PILL_RECORD_SAVED_OPEN.get(),
                    cx.pal.text,
                );
            }
        }
    }

    // One context hint line under the header row, across the full width, aligned with the
    // search box; while a recording is active it leads with the record dot or privacy shield.
    let (hint, hint_color, hint_mark) = match model.switcher_mode {
        SwitcherMode::Present => {
            let (hint, color) = switcher_header_hint(model, &cx);
            (hint, color, None)
        }
        SwitcherMode::Record => {
            let (hint, color) = switcher_record_hint(model, &cx);
            (hint, color, record_hint_mark(model, &cx))
        }
    };
    let hint_fs = cx.fs(11.5);
    // The saved line sits 2 px lower, centred on its `[Open folder]` button.
    let hint_drop = if find_rect(rects, Target::SwitcherOpenSavedFolder).is_some() {
        SWITCHER_SAVED_LINE_MID - 10.0
    } else {
        0.0
    };
    let mut hint_baseline = (row_top + (SWITCHER_OUTPUT_ROW_H + 14.0 + hint_drop) * scale).round();
    let mut hint_x = search_r.x;
    // While recording the line sits right of the thumbnail box, centred on it. DWM composes the
    // live window over the black box; any other state shows a glyph on it instead.
    if let Some(thumb_r) = find_rect(rects, Target::SwitcherRecordPreview) {
        fill_rounded_rect(pm, thumb_r, RADIUS_CARD * scale, [0, 0, 0, 255]);
        stroke_rounded_rect_inset(pm, thumb_r, RADIUS_CARD * scale, cx.pal.card_stroke);
        if record_thumb_state != Some(PreviewState::Live) {
            let glyph = if record_thumb_state == Some(PreviewState::PrivacyPaused) {
                GLYPH_PRIVACY
            } else {
                GLYPH_PRESENT
            };
            draw_glyph_centered(
                pm,
                cx.fs(20.0),
                glyph,
                thumb_r.x + thumb_r.width * 0.5,
                thumb_r.y + thumb_r.height * 0.5,
                [255, 255, 255, 190],
            );
        }
        hint_x = thumb_r.x + thumb_r.width + cx.px(10.0);
        hint_baseline = (thumb_r.y + thumb_r.height * 0.5 + hint_fs * 0.35).round();
    }
    let hint_mid = hint_baseline - hint_fs * 0.35;
    // After a save the line ends with `[Open folder]`; the file name is cut to fit before it.
    let hint_right = find_rect(rects, Target::SwitcherOpenSavedFolder)
        .map_or(pm_w - pad * scale, |r| r.x - cx.px(10.0));
    match hint_mark {
        Some(LeadingMark::Dot { radius, color }) => {
            fill_circle(pm, hint_x + radius, hint_mid, radius, color);
            hint_x += radius * 2.0 + cx.px(6.0);
        }
        Some(LeadingMark::Glyph { ch, fs, color }) => {
            draw_glyph_centered(pm, fs, ch, hint_x + fs * 0.5, hint_mid, color);
            hint_x += fs + cx.px(6.0);
        }
        Some(LeadingMark::StopSquare { .. }) | None => {}
    }
    let hint_fit = fit_text(
        FontFace::Regular,
        hint_fs,
        &hint,
        (hint_right - hint_x).max(0.0),
    );
    draw_text_baseline(
        pm,
        FontFace::Regular,
        hint_fs,
        &hint_fit,
        hint_x,
        hint_baseline,
        hint_color,
    );

    let search_placeholder = match model.switcher_mode {
        SwitcherMode::Present => strings::SWITCHER_SEARCH_PLACEHOLDER.get(),
        SwitcherMode::Record => strings::SWITCHER_RECORD_SEARCH_PLACEHOLDER.get(),
    };
    draw_text_input(
        pm,
        &cx,
        search_r,
        &model.switcher_search,
        search_placeholder,
        Some(GLYPH_SEARCH),
        Target::SwitcherSearchInput,
    );

    paint_switcher_heading(pm, &cx, model, &plan);
    paint_switcher_list(pm, &cx, model, &plan);

    // The bar's own row, a line apart from the rest.
    fill_rect(
        pm,
        RectF {
            x: 0.0,
            y: if model.switcher_bar_bottom {
                cx.px(plan.bar_y).round()
            } else {
                (cx.px(plan.header_y - 12.0) - 1.0).round()
            },
            width: pm_w,
            height: 1.0,
        },
        cx.pal.divider,
    );
    paint_pill_controls(pm, &cx, model, rects, true);

    let foot_h = cx.px(SWITCHER_FOOTER_H);
    let foot_y = cx.px(plan.footer_y).round();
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
    // Key hints on the left, the shortcut button (click to change it) on the right.
    let shortcut_r = find_rect(rects, Target::SwitcherChangeShortcut);
    let hint_w = match shortcut_r {
        Some(r) => (r.x - cx.px(12.0) - foot_r.x).max(20.0),
        None => foot_r.width,
    };
    let footer_hint = match model.switcher_mode {
        SwitcherMode::Present => strings::SWITCHER_FOOTER_HINT.get(),
        SwitcherMode::Record => strings::SWITCHER_RECORD_FOOTER_HINT.get(),
    };
    let fitted_hint = fit_text(FontFace::Regular, cx.fs(FS_CAPTION), footer_hint, hint_w);
    text_mid(
        pm,
        FontFace::Regular,
        cx.fs(FS_CAPTION),
        foot_r.x,
        foot_r.y + foot_r.height * 0.5,
        &fitted_hint,
        cx.pal.text2,
    );
    if let Some(r) = shortcut_r {
        let label = match model.switcher_mode {
            SwitcherMode::Present => {
                strings::switcher_shortcut(&model.config.hotkeys.quick_switcher)
            }
            SwitcherMode::Record => {
                strings::switcher_record_shortcut(&model.config.hotkeys.toggle_record)
            }
        };
        draw_button(
            pm,
            &cx,
            r,
            &label,
            ButtonKind::Secondary,
            Target::SwitcherChangeShortcut,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{
        compute_control_center_layout, compute_pill_layout, compute_pip_layout,
        compute_switcher_layout,
    };
    use crate::model::{ControlCenterTab, DialogState, Target};
    use crate::preview::PreviewState;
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
    fn switcher_hint_says_the_next_step_and_explains_the_toggle_under_the_pointer() {
        let theme = Theme::dark(DARK_ACCENT);
        let mut m = UiModel::new_for_test();
        let hint = |m: &UiModel| {
            let cx = PaintCtx::new(&theme, m, 1.0);
            switcher_header_hint(m, &cx)
        };
        // Nothing on: what to do next, quiet color.
        assert_eq!(hint(&m).0, strings::SWITCHER_HINT_IDLE.get());
        assert_eq!(hint(&m).1, theme.palette.text3);
        // HDMI turned on before the cable is in: says so, also under the pointer.
        m.hdmi_waiting = true;
        for hover in [None, Some(Target::SwitcherHdmi)] {
            m.hover = hover;
            assert_eq!(hint(&m).0, strings::NOTICE_HDMI_WAITING.get());
        }
        m.hover = None;
        m.hdmi_waiting = false;
        // HDMI on, Meet off.
        m.hdmi_enabled = true;
        assert_eq!(hint(&m).0, strings::SWITCHER_HINT_HDMI_ON.get());
        // Meet on: the existing next step naming the stage window.
        m.teams_enabled = true;
        let next = hint(&m).0;
        assert!(
            next.contains(strings::TEAMS_STAGE_WINDOW_TITLE.get()),
            "{next}"
        );
        assert!(!next.contains("{window}"), "{next}");
        let pal = theme.palette;
        // Pointer (or keyboard focus) explains a toggle only while that toggle is off.
        // Meet on + hover on Meet (just clicked): the next step stays.
        m.hover = Some(Target::SwitcherTeams);
        let h = hint(&m);
        assert!(
            h.0.contains(strings::TEAMS_STAGE_WINDOW_TITLE.get()),
            "{}",
            h.0
        );
        assert_eq!(h.1, pal.text2);
        // Meet on + hover on HDMI (still off): HDMI's explanation shows.
        m.hdmi_enabled = false;
        m.hover = Some(Target::SwitcherHdmi);
        assert_eq!(
            hint(&m),
            (strings::SWITCHER_HINT_HDMI.get().to_string(), pal.text2)
        );
        // Meet off + hover on Meet.
        m.hdmi_enabled = false;
        m.teams_enabled = false;
        m.hover = Some(Target::SwitcherTeams);
        assert_eq!(
            hint(&m),
            (strings::SWITCHER_HINT_MEET.get().to_string(), pal.text2)
        );
        // HDMI off + keyboard focus on HDMI.
        m.hover = None;
        m.keyboard_focus = Some(Target::SwitcherHdmi);
        assert_eq!(
            hint(&m),
            (strings::SWITCHER_HINT_HDMI.get().to_string(), pal.text2)
        );
        // HDMI on (Meet off) + focus on HDMI: the follow-up, not the explanation.
        m.hdmi_enabled = true;
        assert_eq!(
            hint(&m),
            (strings::SWITCHER_HINT_HDMI_ON.get().to_string(), pal.text2)
        );
        m.keyboard_focus = None;
        m.teams_enabled = true;
        // A one-off notice wins over everything, in the primary text color.
        m.hover = Some(Target::SwitcherHdmi);
        m.output_notice = Some("no second display".into());
        assert_eq!(
            hint(&m),
            ("no second display".to_string(), theme.palette.text)
        );
    }

    #[test]
    fn record_tab_shows_the_recording_state_in_place_of_its_name() {
        assert_eq!(
            record_tab_label(&RecordUiStatus::Idle),
            strings::SWITCHER_TAB_RECORD.get()
        );
        let rec = RecordUiStatus::Recording {
            hwnd: WindowId(1),
            title: "A".into(),
            elapsed_ms: 125_000,
        };
        assert_eq!(record_tab_label(&rec), strings::format_elapsed_hms(125_000));
        let paused = RecordUiStatus::AutoPausedPrivacy {
            hwnd: WindowId(1),
            title: "A".into(),
            elapsed_ms: 3_665_000,
            rule_label: "x".into(),
        };
        assert_eq!(
            record_tab_label(&paused),
            strings::format_elapsed_hms(3_665_000)
        );
        assert_eq!(
            record_tab_label(&RecordUiStatus::Finalizing),
            strings::PILL_RECORD_FINALIZING.get()
        );
    }

    #[test]
    fn record_hint_is_the_status_while_recording_and_the_description_otherwise() {
        let theme = Theme::dark(DARK_ACCENT);
        let mut m = UiModel::new_for_test();
        let hint = |m: &UiModel| {
            let cx = PaintCtx::new(&theme, m, 1.0);
            switcher_record_hint(m, &cx)
        };
        // Idle: what recording does, quiet color.
        assert_eq!(
            hint(&m),
            (
                strings::SWITCHER_RECORD_DESC.get().to_string(),
                theme.palette.text3
            )
        );
        // Recording: which window and for how long.
        m.record_status = RecordUiStatus::Recording {
            hwnd: WindowId(1),
            title: "Book1 - Excel".into(),
            elapsed_ms: 83_000,
        };
        assert_eq!(
            hint(&m).0,
            strings::switcher_recording_status(
                "Book1 - Excel",
                &strings::format_elapsed_hms(83_000)
            )
        );
        // Auto-paused for privacy: the paused status, secondary color.
        m.record_status = RecordUiStatus::AutoPausedPrivacy {
            hwnd: WindowId(1),
            title: "Book1 - Excel".into(),
            elapsed_ms: 83_000,
            rule_label: "x".into(),
        };
        assert_eq!(
            hint(&m),
            (
                strings::switcher_record_paused_status(
                    "Book1 - Excel",
                    &strings::format_elapsed_hms(83_000)
                ),
                theme.palette.text2
            )
        );
        // Finalizing: saving the file.
        m.record_status = RecordUiStatus::Finalizing;
        assert_eq!(hint(&m).0, strings::SWITCHER_RECORD_FINALIZING.get());
    }

    #[test]
    #[ignore = "manual: prints whether the compact bar's labels and hints fit"]
    fn compact_bar_labels_fit_in_every_language() {
        use crate::strings::{set_language, Lang};
        use crate::text::text_width;
        // The chip's label room at 1x: chip minus dot, gaps and chevron.
        let avail = crate::layout::PILL_COMPACT_SOURCE_W - 12.0 - 4.0 - 7.0 - 22.0;
        for lang in [Lang::Vi, Lang::En, Lang::Zh, Lang::Ja, Lang::Ko] {
            set_language(lang);
            for s in [
                strings::PILL_PICK_WINDOW.get(),
                strings::PILL_FROZEN.get(),
                strings::PILL_CURTAIN.get(),
                strings::PILL_SHORT_SOFT_MINIMIZED.get(),
                strings::PILL_SHORT_AUTO_SHIELDED.get(),
            ] {
                let w = text_width(FontFace::Regular, FS_CAPTION, s);
                println!("{lang:?} chip fits={} {w:.0}/{avail:.0} {s}", w <= avail);
            }
            for s in [
                strings::ACTION_RESTORE_WINDOW.get(),
                strings::PILL_BTN_RESUME.get(),
            ] {
                let w = text_width(FontFace::Regular, FS_BODY, s);
                println!("{lang:?} button fits={} {w:.0}/62 {s}", w <= 62.0);
            }
        }
        set_language(Lang::Vi);
    }

    #[test]
    #[ignore = "manual: prints whether each language's switcher hints fit on one line"]
    fn switcher_hints_fit_in_every_language() {
        use crate::strings::{set_language, Lang};
        use crate::text::text_width;
        let theme = Theme::dark(DARK_ACCENT);
        for lang in [Lang::Vi, Lang::En, Lang::Zh, Lang::Ja, Lang::Ko] {
            set_language(lang);
            let m = UiModel::new_for_test();
            for scale in [1.0f32, 1.5, 2.0] {
                let avail = (760.0 - 32.0) * scale;
                let cx = PaintCtx::new(&theme, &m, scale);
                let mut models = Vec::new();
                models.push(m.clone()); // idle
                let mut hdmi_on = m.clone();
                hdmi_on.hdmi_enabled = true;
                models.push(hdmi_on);
                let mut meet = m.clone();
                meet.teams_enabled = true;
                models.push(meet);
                let mut hdmi_hover = m.clone();
                hdmi_hover.hover = Some(Target::SwitcherHdmi);
                models.push(hdmi_hover);
                let mut meet_hover = m.clone();
                meet_hover.hover = Some(Target::SwitcherTeams);
                models.push(meet_hover);
                for mm in &models {
                    let (hint, _) = switcher_header_hint(mm, &cx);
                    let tw = text_width(FontFace::Regular, cx.fs(11.5), &hint);
                    println!(
                        "{lang:?} x{scale} fits={} {tw:.0}/{avail:.0} {hint}",
                        tw <= avail
                    );
                }
                // Record hints lead with a dot or shield (~14 px) while active.
                let title = "Bao_cao_Q4_tong_hop_doanh_thu.xlsx - Excel".to_string();
                for status in [
                    RecordUiStatus::Idle,
                    RecordUiStatus::Recording {
                        hwnd: WindowId(1),
                        title: title.clone(),
                        elapsed_ms: 3_665_000,
                    },
                    RecordUiStatus::AutoPausedPrivacy {
                        hwnd: WindowId(1),
                        title: title.clone(),
                        elapsed_ms: 3_665_000,
                        rule_label: "x".into(),
                    },
                    RecordUiStatus::Finalizing,
                ] {
                    let mut mm = m.clone();
                    mm.record_status = status;
                    let (hint, _) = switcher_record_hint(&mm, &cx);
                    let room = avail - 14.0 * scale;
                    let tw = text_width(FontFace::Regular, cx.fs(11.5), &hint);
                    println!(
                        "{lang:?} x{scale} record fits={} {tw:.0}/{room:.0} {hint}",
                        tw <= room
                    );
                }
                // Each tab half: its width minus the 2 px inset and 6 px text margin per side.
                let tab_room = (crate::layout::SWITCHER_TAB_W - 16.0) * scale;
                for label in [
                    strings::SWITCHER_TAB_PRESENT.get().to_string(),
                    strings::SWITCHER_TAB_RECORD.get().to_string(),
                    strings::PILL_RECORD_FINALIZING.get().to_string(),
                ] {
                    let tw = text_width(FontFace::Regular, cx.fs(FS_BODY), &label);
                    println!(
                        "{lang:?} x{scale} tab fits={} {tw:.0}/{tab_room:.0} {label}",
                        tw <= tab_room
                    );
                }
                let label = strings::SWITCHER_OUTPUTS_LABEL.get();
                // Between the tabs' right edge + 12 and HDMI - 10 (760 - 16 - 84 - 6 - 84).
                let label_room = (570.0 - 10.0 - 240.0 - 12.0) * scale;
                let tw = text_width(FontFace::Regular, cx.fs(FS_CAPTION), label);
                println!(
                    "{lang:?} x{scale} outputs label fits={} {tw:.0}/{label_room:.0} {label}",
                    tw <= label_room
                );
            }
        }
        set_language(Lang::Vi);
    }

    #[test]
    fn bar_divider_stays_in_the_header_of_the_expanded_window() {
        let m = UiModel::new_for_test();
        let theme = Theme::dark([0x4C, 0xC2, 0xFF, 0xFF]);
        let (w, h) = (960u32, 640u32);
        let rects = compute_control_center_layout(&m, w as f32, h as f32, 1.0);
        let pin = rects
            .iter()
            .find(|r| r.target == Target::PillPin)
            .unwrap()
            .rect;
        let mut pm = Pixmap::new(w, h).unwrap();
        paint_control_center(&mut pm.as_mut(), &m, &rects, &theme, None, false, 1.0);

        // A 1 px divider shows as a pixel that differs from both horizontal neighbours.
        let x = (pin.x - 6.0).round() as u32;
        let luma = |px: u32, py: u32| {
            let p = pm.pixel(px, py).unwrap();
            p.red() as i32 + p.green() as i32 + p.blue() as i32
        };
        let is_line = |y: u32| {
            let c = luma(x, y);
            (c - luma(x - 2, y)).abs() > 12 && (c - luma(x + 2, y)).abs() > 12
        };
        // The divider is an unbroken run of such pixels (text glyphs only make short ones).
        let longest_run = |ys: std::ops::Range<u32>| {
            let (mut best, mut cur) = (0, 0);
            for y in ys {
                cur = if is_line(y) { cur + 1 } else { 0 };
                best = best.max(cur);
            }
            best
        };
        assert!(
            longest_run(0..TITLEBAR_HEIGHT as u32) >= 12,
            "divider drawn in the header"
        );
        assert!(
            longest_run(TITLEBAR_HEIGHT as u32..h) < 12,
            "no divider below the header"
        );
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
                    for_recording: false,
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
                rule_id: RuleId::TitleRegex(0),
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
                strings::PIP_OUTPUT_BOTH.get(),
                Some(pip),
                &theme,
                false,
                1.0,
                None,
            );
            assert!(pip_pm.pixels().iter().all(|p| p.alpha() == 255));

            let mut m_sw = m.clone();
            m_sw.config.privacy.switcher_show_blocked = true;
            m_sw.switcher_search.focused = true;
            m_sw.switcher_search.set_ime_composition("baos".to_string());
            let (sw_w, sw_h, sw_rects) = compute_switcher_layout(&m_sw, 1.0);
            let mut sw_pm = Pixmap::new(sw_w as u32, sw_h as u32).unwrap();
            paint_quick_switcher(
                &mut sw_pm.as_mut(),
                &m_sw,
                &sw_rects,
                &theme,
                false,
                1.0,
                None,
            );

            m_sw.dialog = DialogState::UnlockConfirm {
                hwnd: WindowId(103),
                rule_id: RuleId::Process(0),
                app_name: "Zalo".to_string(),
                rule_label: "zalo.exe".to_string(),
                resume_shield: false,
                for_recording: false,
            };
            let (sw_dw, sw_dh, sw_drects) = compute_switcher_layout(&m_sw, 1.0);
            let mut sw_dpm = Pixmap::new(sw_dw as u32, sw_dh as u32).unwrap();
            paint_quick_switcher(
                &mut sw_dpm.as_mut(),
                &m_sw,
                &sw_drects,
                &theme,
                false,
                1.0,
                None,
            );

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
            let cx_px = (close_rect.x + close_rect.width * 0.5) as u32;
            let cy_px = (close_rect.y + close_rect.height * 0.5) as u32;
            assert!(((cx_px - 6)..=(cx_px + 6)).any(|gx| {
                ((cy_px - 6)..=(cy_px + 6)).any(|gy| {
                    let p = close_pm.pixel(gx, gy).unwrap();
                    p.red() > 235 && p.green() > 235 && p.blue() > 235
                })
            }));

            // ToggleSwitch ON thumb must be black in Dark and white in Light.
            let mut m_priv = m.clone();
            m_priv.tab = ControlCenterTab::Privacy;
            m_priv.config.privacy.hide_hud_from_capture = true;
            let priv_rects = compute_control_center_layout(&m_priv, 960.0, 640.0, 1.0);
            let sw_rect = priv_rects
                .iter()
                .find(|r| r.target == Target::ToggleHideHudFromCapture)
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
        paint_pip_flyout(
            &mut pip_pm.as_mut(),
            "Live",
            Some(pip),
            &dark,
            false,
            1.0,
            None,
        );
        let corner_px = pip_pm.pixel(prev_r.x as u32, prev_r.y as u32).unwrap();
        assert!(corner_px.blue() < 120);
    }

    #[test]
    fn recording_surfaces_paint_cleanly_in_both_themes() {
        use std::path::PathBuf;

        let themes = [Theme::dark(DARK_ACCENT), Theme::light(LIGHT_ACCENT)];
        let statuses = [
            RecordUiStatus::Idle,
            RecordUiStatus::Recording {
                hwnd: WindowId(101),
                title: "Bao_cao_Q4.xlsx - Excel".to_string(),
                elapsed_ms: 83_000,
            },
            RecordUiStatus::AutoPausedPrivacy {
                hwnd: WindowId(101),
                title: "Zalo".to_string(),
                elapsed_ms: 3_665_000,
                rule_label: "zalo.exe".to_string(),
            },
            RecordUiStatus::Finalizing,
            RecordUiStatus::Saved {
                path: PathBuf::from(r"C:\Users\Demo\Videos\ShareStage\demo.mp4"),
            },
        ];

        for theme in themes {
            for status in &statuses {
                let mut m = UiModel::new_for_test();
                m.record_status = status.clone();
                m.config.recording.capture_mic = true;

                for mode in [SwitcherMode::Present, SwitcherMode::Record] {
                    m.switcher_mode = mode;
                    let (sw, sh, srects) = compute_switcher_layout(&m, 1.0);
                    let mut spm = Pixmap::new(sw as u32, sh as u32).unwrap();
                    paint_quick_switcher(&mut spm.as_mut(), &m, &srects, &theme, false, 1.0, None);
                }

                let (pw, ph, prects) = compute_pill_layout(&m, 1.0);
                let mut ppm = Pixmap::new(pw as u32, ph as u32).unwrap();
                paint_floating_pill(&mut ppm.as_mut(), &m, &prects, &theme, false, 1.0);

                m.tab = ControlCenterTab::Settings;
                m.config.recording.output_dir =
                    r"D:\Very\Long\Custom\Recording\Directory\Path\For\ShareStage\Videos"
                        .to_string();
                let cw = crate::layout::control_center_logical_width(&m);
                let crects = compute_control_center_layout(&m, cw, 640.0, 1.0);
                let mut cpm = Pixmap::new(cw as u32, 640).unwrap();
                paint_control_center(&mut cpm.as_mut(), &m, &crects, &theme, None, false, 1.0);
            }
        }
    }

    fn recording(hwnd: u64) -> RecordUiStatus {
        RecordUiStatus::Recording {
            hwnd: WindowId(hwnd),
            title: "Bao_cao_Q4.xlsx - Excel".to_string(),
            elapsed_ms: 83_000,
        }
    }

    fn near(p: tiny_skia::PremultipliedColorU8, want: Rgba) -> bool {
        let d = |a: u8, b: u8| (a as i32 - b as i32).abs() <= 12;
        d(p.red(), want[0]) && d(p.green(), want[1]) && d(p.blue(), want[2])
    }

    #[test]
    fn record_tab_labels_fit_their_buttons_in_every_language() {
        use crate::model::RecordConfirm;
        use crate::strings::Lang;
        let theme = Theme::dark(DARK_ACCENT);
        for scale in [1.0f32, 1.25, 1.5, 2.0] {
            let mut m = UiModel::new_for_test();
            m.switcher_mode = SwitcherMode::Record;
            m.record_status = recording(101);
            m.config.recording.chain_mode = true;
            let (_, _, rects) = compute_switcher_layout(&m, scale);
            let row_btn = find_rect(&rects, Target::SwitcherRecordSafe(1)).unwrap();
            let chain = find_rect(&rects, Target::SwitcherToggleChain).unwrap();
            let mic = find_rect(&rects, Target::SwitcherToggleMic).unwrap();
            let stop = find_rect(&rects, Target::SwitcherHeaderStopRecord).unwrap();
            m.record_confirm = Some(RecordConfirm::Stop);
            let (w, h, rects) = compute_switcher_layout(&m, scale);
            let yes = find_rect(&rects, Target::RecordConfirmYes).unwrap();
            let no = find_rect(&rects, Target::RecordConfirmNo).unwrap();
            let card = crate::layout::record_confirm_card_rect(w / scale, h / scale);
            let mut saved = UiModel::new_for_test();
            saved.switcher_mode = SwitcherMode::Record;
            saved.last_saved_path = Some("C:\\v\\demo.mp4".into());
            let (_, _, rects) = compute_switcher_layout(&saved, scale);
            let open = find_rect(&rects, Target::SwitcherOpenSavedFolder).unwrap();

            let cx = PaintCtx::without_interaction(&theme, scale);
            let bfs = cx.fs(FS_BODY);
            // A label led by a mark of `mark` px and a 5 px gap, 6 px margins each side.
            let room = |r: RectF, mark: f32| r.width - cx.px(12.0) - mark - cx.px(6.0);
            let title_room = (card.width - CONFIRM_CARD_PAD * 2.0) * scale;
            for lang in Lang::ALL {
                let fits = |face: FontFace, fs: f32, text: &str, w: f32| {
                    let tw = text_width(face, fs, text);
                    assert!(tw <= w, "{lang:?} x{scale}: {text:?} {tw:.0} > {w:.0}");
                };
                let r = FontFace::Regular;
                fits(
                    r,
                    bfs,
                    strings::SWITCHER_RECORD_JOIN.in_lang(lang),
                    room(row_btn, cx.fs(13.0)),
                );
                fits(
                    r,
                    bfs,
                    strings::BTN_RECORD.in_lang(lang),
                    room(row_btn, 7.0 * scale),
                );
                fits(
                    r,
                    bfs,
                    strings::BTN_STOP.in_lang(lang),
                    room(row_btn, cx.px(9.0)),
                );
                fits(
                    r,
                    bfs,
                    strings::BTN_STOP.in_lang(lang),
                    room(stop, cx.px(9.0)),
                );
                fits(
                    r,
                    bfs,
                    strings::SWITCHER_CHAIN_TOGGLE.in_lang(lang),
                    room(chain, cx.fs(13.0)),
                );
                fits(
                    r,
                    bfs,
                    strings::SWITCHER_MIC_ON.in_lang(lang),
                    room(mic, cx.fs(13.0)),
                );
                fits(
                    r,
                    bfs,
                    strings::SWITCHER_MIC_OFF.in_lang(lang),
                    room(mic, cx.fs(13.0)),
                );
                let tfs = cx.fs(CONFIRM_TITLE_FS);
                for t in [
                    strings::RECORD_CONFIRM_STOP_TITLE,
                    strings::RECORD_CONFIRM_REPLACE_TITLE,
                ] {
                    fits(FontFace::SemiBold, tfs, t.in_lang(lang), title_room);
                }
                for t in [
                    strings::RECORD_CONFIRM_STOP_YES,
                    strings::RECORD_CONFIRM_REPLACE_YES,
                ] {
                    fits(r, bfs, t.in_lang(lang), yes.width - cx.px(12.0));
                }
                fits(
                    r,
                    bfs,
                    strings::RECORD_CONFIRM_CANCEL.in_lang(lang),
                    no.width - cx.px(12.0),
                );
                fits(
                    r,
                    cx.fs(FS_CAPTION),
                    strings::PILL_RECORD_SAVED_OPEN.in_lang(lang),
                    room(open, cx.fs(12.0)),
                );
            }
        }
    }

    #[test]
    fn rows_say_join_only_with_chain_on_while_recording() {
        let mut m = UiModel::new_for_test();
        m.switcher_mode = SwitcherMode::Record;
        assert_eq!(record_row_button(&m, false), RecordRowButton::Record);
        m.config.recording.chain_mode = true;
        assert_eq!(record_row_button(&m, false), RecordRowButton::Record);
        m.record_status = recording(101);
        assert_eq!(record_row_button(&m, true), RecordRowButton::Stop);
        assert_eq!(record_row_button(&m, false), RecordRowButton::Join);
        m.record_status = RecordUiStatus::AutoPausedPrivacy {
            hwnd: WindowId(101),
            title: "Zalo".into(),
            elapsed_ms: 1,
            rule_label: "zalo.exe".into(),
        };
        assert_eq!(record_row_button(&m, false), RecordRowButton::Join);
        m.config.recording.chain_mode = false;
        assert_eq!(record_row_button(&m, false), RecordRowButton::Record);
        m.config.recording.chain_mode = true;
        m.record_status = RecordUiStatus::Finalizing;
        assert_eq!(record_row_button(&m, false), RecordRowButton::Record);
    }

    #[test]
    fn mic_and_chain_toggles_are_lit_only_when_on() {
        for theme in [Theme::dark(DARK_ACCENT), Theme::light(LIGHT_ACCENT)] {
            for on in [true, false] {
                let mut m = UiModel::new_for_test();
                m.record_status = recording(101);
                m.config.recording.capture_mic = on;
                m.config.recording.chain_mode = on;
                // The bar's mic button.
                let (pw, ph, prects) = compute_pill_layout(&m, 1.0);
                let mut ppm = Pixmap::new(pw as u32, ph as u32).unwrap();
                paint_floating_pill(&mut ppm.as_mut(), &m, &prects, &theme, false, 1.0);
                let r = find_rect(&prects, Target::PillRecordMic).unwrap();
                let edge = |pm: &Pixmap, r: RectF| {
                    pm.pixel((r.x + 4.0) as u32, (r.y + r.height * 0.5) as u32)
                        .unwrap()
                };
                assert_eq!(near(edge(&ppm, r), theme.accent), on, "bar mic on={on}");
                // The Record tab's mic and chain toggles.
                m.switcher_mode = SwitcherMode::Record;
                let (sw, sh, srects) = compute_switcher_layout(&m, 1.0);
                let mut spm = Pixmap::new(sw as u32, sh as u32).unwrap();
                paint_quick_switcher(&mut spm.as_mut(), &m, &srects, &theme, false, 1.0, None);
                for t in [Target::SwitcherToggleMic, Target::SwitcherToggleChain] {
                    let r = find_rect(&srects, t).unwrap();
                    assert_eq!(near(edge(&spm, r), theme.accent), on, "{t:?} on={on}");
                }
            }
        }
    }

    #[test]
    fn confirm_card_dims_the_switcher_and_sits_in_the_middle() {
        use crate::model::RecordConfirm;
        for theme in [Theme::dark(DARK_ACCENT), Theme::light(LIGHT_ACCENT)] {
            let mut m = UiModel::new_for_test();
            m.switcher_mode = SwitcherMode::Record;
            m.record_status = recording(101);
            let paint = |m: &UiModel| {
                let (sw, sh, rects) = compute_switcher_layout(m, 1.0);
                let mut pm = Pixmap::new(sw as u32, sh as u32).unwrap();
                paint_quick_switcher(&mut pm.as_mut(), m, &rects, &theme, false, 1.0, None);
                (pm, rects, sh)
            };
            let (plain, _, _) = paint(&m);
            m.record_confirm = Some(RecordConfirm::Stop);
            let (pm, rects, sh) = paint(&m);
            let luma = |pm: &Pixmap, x: u32, y: u32| {
                let p = pm.pixel(x, y).unwrap();
                p.red() as i32 + p.green() as i32 + p.blue() as i32
            };
            // Behind the card (a corner of the switcher): dimmed.
            assert!(luma(&pm, 6, 6) < luma(&plain, 6, 6));
            assert!(luma(&pm, 6, sh as u32 - 6) < luma(&plain, 6, sh as u32 - 6));
            // The card itself: the dialog surface, in the middle.
            let card = crate::layout::record_confirm_card_rect(pm.width() as f32, sh);
            let p = pm
                .pixel((card.x + 8.0) as u32, (card.y + card.height * 0.5) as u32)
                .unwrap();
            assert!(near(p, theme.palette.dialog), "card surface");
            // [Stop and save] is the red one.
            let yes = find_rect(&rects, Target::RecordConfirmYes).unwrap();
            let p = pm
                .pixel((yes.x + 4.0) as u32, (yes.y + yes.height * 0.5) as u32)
                .unwrap();
            assert!(near(p, RECORD_RED), "danger button");
        }
    }

    #[test]
    fn confirm_card_names_the_window_it_asks_about() {
        use crate::model::RecordConfirm;
        let mut m = UiModel::new_for_test();
        m.switcher_mode = SwitcherMode::Record;
        m.record_status = recording(101);
        assert_eq!(confirm_card_text(&m), None);
        m.record_confirm = Some(RecordConfirm::Stop);
        assert_eq!(
            confirm_card_text(&m),
            Some((
                strings::RECORD_CONFIRM_STOP_TITLE.get(),
                "Bao_cao_Q4.xlsx - Excel".to_string(),
                strings::RECORD_CONFIRM_STOP_YES.get(),
            ))
        );
        m.record_confirm = Some(RecordConfirm::Replace {
            hwnd: WindowId(102),
            process_name: "chrome.exe".into(),
            title: "Google Slides".into(),
        });
        assert_eq!(
            confirm_card_text(&m),
            Some((
                strings::RECORD_CONFIRM_REPLACE_TITLE.get(),
                "Google Slides".to_string(),
                strings::RECORD_CONFIRM_REPLACE_YES.get(),
            ))
        );
    }

    #[test]
    fn record_hint_shows_the_saved_file_until_the_next_recording() {
        let theme = Theme::dark(DARK_ACCENT);
        let mut m = UiModel::new_for_test();
        m.switcher_mode = SwitcherMode::Record;
        m.last_saved_path = Some(r"C:\Users\Demo\Videos\ShareStage\excel_2026-12-19.mp4".into());
        let cx = PaintCtx::new(&theme, &m, 1.0);
        let saved = strings::SWITCHER_SAVED_LINE
            .get()
            .replace("{name}", "excel_2026-12-19.mp4");
        for status in [
            RecordUiStatus::Idle,
            RecordUiStatus::Saved {
                path: "C:\\x.mp4".into(),
            },
        ] {
            m.record_status = status;
            assert_eq!(switcher_record_hint(&m, &cx).0, saved);
            assert!(matches!(
                record_hint_mark(&m, &cx),
                Some(LeadingMark::Glyph {
                    ch: GLYPH_CHECK,
                    ..
                })
            ));
        }
        m.record_status = recording(101);
        assert_ne!(switcher_record_hint(&m, &cx).0, saved);
        // The chain toggle under the pointer explains itself.
        m.record_status = RecordUiStatus::Idle;
        m.hover = Some(Target::SwitcherToggleChain);
        let cx = PaintCtx::new(&theme, &m, 1.0);
        assert_eq!(
            switcher_record_hint(&m, &cx).0,
            strings::TIP_CHAIN_TOGGLE.get()
        );
        assert!(record_hint_mark(&m, &cx).is_none());
    }

    #[test]
    fn record_hint_shows_a_one_off_notice_over_the_status() {
        let theme = Theme::dark(DARK_ACCENT);
        let mut m = UiModel::new_for_test();
        m.switcher_mode = SwitcherMode::Record;
        m.record_status = recording(101);
        m.output_notice = Some(strings::NOTICE_RECORD_SWITCH_FAILED.get().to_string());
        let cx = PaintCtx::new(&theme, &m, 1.0);
        assert_eq!(
            switcher_record_hint(&m, &cx).0,
            strings::NOTICE_RECORD_SWITCH_FAILED.get()
        );
        assert!(record_hint_mark(&m, &cx).is_none());
        m.output_notice = None;
        let cx = PaintCtx::new(&theme, &m, 1.0);
        assert_ne!(
            switcher_record_hint(&m, &cx).0,
            strings::NOTICE_RECORD_SWITCH_FAILED.get()
        );
    }

    #[test]
    fn bar_label_names_the_recorded_window_even_while_presenting() {
        let theme = Theme::dark(DARK_ACCENT);
        let slide = |title: &str| SlotState {
            hwnd: WindowId(7),
            process_name: "p.exe".to_string(),
            title: title.to_string(),
            feed: SlotFeed::Live,
        };
        let rec = |title: &str| RecordUiStatus::Recording {
            hwnd: WindowId(1),
            title: title.to_string(),
            elapsed_ms: 1000,
        };
        let mut m = UiModel::new_for_test();
        // Standby while recording.
        m.record_status = rec("Deck");
        let (label, col) = pill_status_label(&m, false, &theme.palette);
        assert!(label.contains("Deck"), "{label}");
        assert_eq!(col, theme.palette.text);
        // Presenting another window while recording: still the recorded window.
        m.stage_state = StageState::Live(LiveLayout::Single(slide("Slides")));
        let (label, _) = pill_status_label(&m, true, &theme.palette);
        assert!(
            label.contains("Deck") && !label.contains("Slides"),
            "{label}"
        );
        // Auto-paused for privacy: still named.
        m.record_status = RecordUiStatus::AutoPausedPrivacy {
            hwnd: WindowId(1),
            title: "Deck".to_string(),
            elapsed_ms: 1000,
            rule_label: "x".to_string(),
        };
        let (label, _) = pill_status_label(&m, false, &theme.palette);
        assert!(label.contains("Deck"), "{label}");
        // Not recording: unchanged stage label.
        m.record_status = RecordUiStatus::Idle;
        m.stage_state = StageState::Standby;
        let (label, col) = pill_status_label(&m, false, &theme.palette);
        assert!(!label.contains("Deck"));
        assert!(!label.is_empty());
        assert_eq!(col, theme.palette.text2);
        m.stage_state = StageState::Live(LiveLayout::Single(slide("Slides")));
        assert_eq!(pill_status_label(&m, false, &theme.palette).0, "Slides");
    }

    #[test]
    fn bar_dot_is_red_while_recording() {
        let light = Theme::light(LIGHT_ACCENT);
        let dark = Theme::dark(DARK_ACCENT);
        let mut m = UiModel::new_for_test();
        let cx = PaintCtx::new(&light, &m, 1.0);
        assert_eq!(
            pill_status_dot_color(&m, &cx),
            stage_dot_color(&light.palette, &m.stage_state)
        );
        m.record_status = recording(1);
        let cx = PaintCtx::new(&light, &m, 1.0);
        assert_eq!(pill_status_dot_color(&m, &cx), RECORD_RED);
        let cx = PaintCtx::new(&dark, &m, 1.0);
        assert_eq!(pill_status_dot_color(&m, &cx), RECORD_RED_DARK_DOT);
        m.record_status = RecordUiStatus::AutoPausedPrivacy {
            hwnd: WindowId(1),
            title: "Deck".to_string(),
            elapsed_ms: 1,
            rule_label: "x".to_string(),
        };
        let cx = PaintCtx::new(&light, &m, 1.0);
        assert_eq!(pill_status_dot_color(&m, &cx), CAUTION_AMBER_LIGHT);
        let cx = PaintCtx::new(&dark, &m, 1.0);
        assert_eq!(pill_status_dot_color(&m, &cx), STATUS_FROZEN);
    }

    #[test]
    fn preview_flyout_paints_black_image_box_when_live_and_text_when_minimized() {
        let theme = Theme::dark(DARK_ACCENT);
        let (w, h, image, caption) = crate::layout::compute_preview_flyout_layout(1.0);
        let (cxp, cyp) = (
            (image.x + image.width * 0.5) as u32,
            (image.y + image.height * 0.5) as u32,
        );
        let mut pm = Pixmap::new(w as u32, h as u32).unwrap();
        paint_preview_flyout(
            &mut pm.as_mut(),
            "Deck",
            PreviewState::Live,
            image,
            caption,
            &theme,
            false,
            1.0,
        );
        let p = pm.pixel(cxp, cyp).unwrap();
        assert_eq!((p.red(), p.green(), p.blue()), (0, 0, 0));
        paint_preview_flyout(
            &mut pm.as_mut(),
            "Deck",
            PreviewState::Minimized,
            image,
            caption,
            &theme,
            false,
            1.0,
        );
        let p = pm.pixel(cxp, cyp).unwrap();
        assert_ne!((p.red(), p.green(), p.blue()), (0, 0, 0));
    }

    #[test]
    fn pip_flyout_overlay_live_is_black_and_placeholder_is_not() {
        let theme = Theme::dark(DARK_ACCENT);
        let (pw, ph, prev) = compute_pip_layout(1.0);
        let (x, y) = ((prev.x + 12.0) as u32, (prev.y + 12.0) as u32);
        let mut pm = Pixmap::new(pw as u32, ph as u32).unwrap();
        let rgba = make_mock_pip();
        let pip = PipFrameRef {
            rgba: &rgba,
            width: 240,
            height: 135,
        };
        paint_pip_flyout(
            &mut pm.as_mut(),
            "s",
            Some(pip),
            &theme,
            false,
            1.0,
            Some(PreviewState::Live),
        );
        let p = pm.pixel(x, y).unwrap();
        assert_eq!((p.red(), p.green(), p.blue()), (0, 0, 0));
        paint_pip_flyout(
            &mut pm.as_mut(),
            "s",
            None,
            &theme,
            false,
            1.0,
            Some(PreviewState::PrivacyPaused),
        );
        let p = pm.pixel(x, y).unwrap();
        assert_ne!((p.red(), p.green(), p.blue()), (0, 0, 0));
    }

    #[test]
    fn pip_status_dot_is_record_red_while_showing_the_recorded_window() {
        let (pw, ph, prev) = compute_pip_layout(1.0);
        let bar_top = prev.y + prev.height;
        let bar_mid = bar_top + (ph - bar_top).max(16.0) * 0.5;
        let (x, y) = ((prev.x + 6.0).round() as u32, bar_mid.round() as u32);
        let rgba = make_mock_pip();
        let dot = |theme: &Theme, overlay: Option<PreviewState>| {
            let mut pm = Pixmap::new(pw as u32, ph as u32).unwrap();
            let pip = PipFrameRef {
                rgba: &rgba,
                width: 240,
                height: 135,
            };
            paint_pip_flyout(&mut pm.as_mut(), "s", Some(pip), theme, false, 1.0, overlay);
            let p = pm.pixel(x, y).unwrap();
            [p.red(), p.green(), p.blue(), 255]
        };
        let (dark, light) = (Theme::dark(DARK_ACCENT), Theme::light(LIGHT_ACCENT));
        for overlay in [
            PreviewState::Live,
            PreviewState::Unavailable,
            PreviewState::PrivacyPaused,
        ] {
            assert_eq!(
                dot(&dark, Some(overlay)),
                RECORD_RED_DARK_DOT,
                "{overlay:?}"
            );
            assert_eq!(dot(&light, Some(overlay)), RECORD_RED, "{overlay:?}");
        }
        // Not recording: unchanged, live green with an output frame.
        assert_eq!(dot(&dark, None), STATUS_LIVE);
    }

    #[test]
    fn record_tab_line_text_moves_right_of_the_thumbnail() {
        let theme = Theme::dark(DARK_ACCENT);
        let mut m = UiModel::new_for_test();
        m.switcher_mode = SwitcherMode::Record;
        m.record_status = recording(101);
        let (w, h, rects) = compute_switcher_layout(&m, 1.0);
        let r = find_rect(&rects, Target::SwitcherRecordPreview).unwrap();
        assert_eq!((r.width, r.height), (96.0, 54.0));
        let mut pm = Pixmap::new(w as u32, h as u32).unwrap();
        paint_quick_switcher(
            &mut pm.as_mut(),
            &m,
            &rects,
            &theme,
            false,
            1.0,
            Some(PreviewState::Live),
        );
        let p = pm
            .pixel((r.x + r.width * 0.5) as u32, (r.y + r.height * 0.5) as u32)
            .unwrap();
        assert_eq!((p.red(), p.green(), p.blue()), (0, 0, 0));
        // The hint text is drawn right of the box: nothing but the black box lies left of
        // r.right + 10 inside the box rows' text colour region -> text pixels exist right of it.
        let right = (r.x + r.width + 10.0) as u32;
        let mid = (r.y + r.height * 0.5) as u32;
        let backdrop = pm.pixel(w as u32 - 2, mid).unwrap();
        let text_found = (right..w as u32 - 40).any(|x| {
            (mid - 8..mid + 8).any(|y| {
                let p = pm.pixel(x, y).unwrap();
                (p.red(), p.green(), p.blue())
                    != (backdrop.red(), backdrop.green(), backdrop.blue())
            })
        });
        assert!(text_found, "hint text should start right of the thumbnail");
    }

    fn paused_deck() -> UiModel {
        let mut m = UiModel::new_for_test();
        m.record_status = RecordUiStatus::Recording {
            hwnd: WindowId(7),
            title: "Deck".to_string(),
            elapsed_ms: 83_000,
        };
        m.record_user_paused = true;
        m
    }

    #[test]
    fn bar_label_and_dot_show_the_user_pause() {
        use crate::strings::Lang;
        for theme in [Theme::dark(DARK_ACCENT), Theme::light(LIGHT_ACCENT)] {
            let mut m = paused_deck();
            let cx = PaintCtx::new(&theme, &m, 1.0);
            // One read, compared against some language's copy (the language is global).
            let (label, _) = pill_status_label(&m, false, &theme.palette);
            assert!(
                Lang::ALL.iter().any(|&l| label
                    == strings::PILL_RECORD_PAUSED_TEMPLATE
                        .in_lang(l)
                        .replace("{title}", "Deck")),
                "paused label: {label}"
            );
            let amber = if theme.is_dark {
                STATUS_FROZEN
            } else {
                CAUTION_AMBER_LIGHT
            };
            assert_eq!(pill_status_dot_color(&m, &cx), amber);
            // Without the pause the dot is record red.
            m.record_user_paused = false;
            let cx = PaintCtx::new(&theme, &m, 1.0);
            assert_ne!(pill_status_dot_color(&m, &cx), amber);
            // Privacy wins: the label and dot are the privacy ones, pause or not.
            let privacy = |paused: bool| {
                let mut p = UiModel::new_for_test();
                p.record_status = RecordUiStatus::AutoPausedPrivacy {
                    hwnd: WindowId(7),
                    title: "Deck".to_string(),
                    elapsed_ms: 1,
                    rule_label: "r".to_string(),
                };
                p.record_user_paused = paused;
                p
            };
            let (a, b) = (privacy(false), privacy(true));
            assert_eq!(
                pill_status_label(&a, false, &theme.palette),
                pill_status_label(&b, false, &theme.palette)
            );
            assert_eq!(
                pill_status_dot_color(&a, &PaintCtx::new(&theme, &a, 1.0)),
                pill_status_dot_color(&b, &PaintCtx::new(&theme, &b, 1.0))
            );
        }
    }

    fn paint_bar(m: &UiModel, theme: &Theme) -> (Pixmap, Vec<LayoutRect>) {
        let (pw, ph, rects) = compute_pill_layout(m, 1.0);
        let mut pm = Pixmap::new(pw as u32, ph as u32).unwrap();
        paint_floating_pill(&mut pm.as_mut(), m, &rects, theme, false, 1.0);
        (pm, rects)
    }

    fn region(pm: &Pixmap, r: RectF) -> Vec<u8> {
        let mut out = Vec::new();
        for y in (r.y as u32)..((r.y + r.height) as u32) {
            for x in (r.x as u32)..((r.x + r.width) as u32) {
                let p = pm.pixel(x, y).unwrap();
                out.extend([p.red(), p.green(), p.blue(), p.alpha()]);
            }
        }
        out
    }

    #[test]
    fn paused_timer_blinks_off_on_the_off_phase() {
        for theme in [Theme::dark(DARK_ACCENT), Theme::light(LIGHT_ACCENT)] {
            let mut m = paused_deck();
            m.record_blink_on = true;
            let (on, rects) = paint_bar(&m, &theme);
            let chip = find_rect(&rects, Target::PillRecordChip).unwrap();
            m.record_blink_on = false;
            let (off, _) = paint_bar(&m, &theme);
            assert_ne!(region(&on, chip), region(&off, chip), "text blinks off");
            // Not paused: the blink phase changes nothing.
            m.record_user_paused = false;
            m.record_blink_on = true;
            let (a, _) = paint_bar(&m, &theme);
            m.record_blink_on = false;
            let (b, _) = paint_bar(&m, &theme);
            assert_eq!(region(&a, chip), region(&b, chip));
        }
    }

    #[test]
    fn record_tab_timer_blinks_off_on_the_off_phase() {
        for theme in [Theme::dark(DARK_ACCENT), Theme::light(LIGHT_ACCENT)] {
            let mut m = paused_deck();
            m.switcher_mode = SwitcherMode::Record;
            let (sw, sh, rects) = compute_switcher_layout(&m, 1.0);
            let tab = find_rect(&rects, Target::SwitcherTabRecord).unwrap();
            let paint = |m: &UiModel| {
                let mut pm = Pixmap::new(sw as u32, sh as u32).unwrap();
                paint_quick_switcher(&mut pm.as_mut(), m, &rects, &theme, false, 1.0, None);
                region(&pm, tab)
            };
            m.record_blink_on = true;
            let on = paint(&m);
            m.record_blink_on = false;
            let off = paint(&m);
            assert_ne!(on, off, "the tab's timer blinks off");
            // Not paused: the blink phase changes nothing.
            m.record_user_paused = false;
            m.record_blink_on = true;
            let a = paint(&m);
            m.record_blink_on = false;
            let b = paint(&m);
            assert_eq!(a, b);
        }
    }

    #[test]
    fn pause_button_glyph_switches_to_play_while_paused() {
        for theme in [Theme::dark(DARK_ACCENT), Theme::light(LIGHT_ACCENT)] {
            let mut m = paused_deck();
            m.record_user_paused = false;
            let (running, rects) = paint_bar(&m, &theme);
            let r = find_rect(&rects, Target::PillRecordPause).unwrap();
            m.record_user_paused = true;
            let (paused, _) = paint_bar(&m, &theme);
            assert_ne!(region(&running, r), region(&paused, r));
            // The Record tab header button changes the same way, and its status line too.
            m.switcher_mode = SwitcherMode::Record;
            let (sw, sh, srects) = compute_switcher_layout(&m, 1.0);
            let sr = find_rect(&srects, Target::SwitcherHeaderPauseRecord).unwrap();
            let paint = |m: &UiModel| {
                let mut pm = Pixmap::new(sw as u32, sh as u32).unwrap();
                paint_quick_switcher(&mut pm.as_mut(), m, &srects, &theme, false, 1.0, None);
                pm
            };
            let p_paused = paint(&m);
            m.record_user_paused = false;
            let p_running = paint(&m);
            assert_ne!(region(&p_paused, sr), region(&p_running, sr));
        }
    }

    #[test]
    fn record_hint_reads_the_user_pause_in_text2() {
        use crate::strings::Lang;
        let theme = Theme::dark(DARK_ACCENT);
        let mut m = paused_deck();
        let cx = PaintCtx::new(&theme, &m, 1.0);
        let (hint, color) = switcher_record_hint(&m, &cx);
        assert_eq!(color, theme.palette.text2);
        assert!(
            Lang::ALL.iter().any(|&l| hint
                == strings::SWITCHER_RECORD_USER_PAUSED_TEMPLATE
                    .in_lang(l)
                    .replace("{elapsed}", &strings::format_elapsed_hms(83_000))
                    .replace("{title}", "Deck")),
            "hint: {hint}"
        );
        m.record_user_paused = false;
        let cx = PaintCtx::new(&theme, &m, 1.0);
        assert_eq!(switcher_record_hint(&m, &cx).1, theme.palette.text);
    }

    #[test]
    fn status_dot_turns_amber_while_user_paused() {
        for theme in [Theme::dark(DARK_ACCENT), Theme::light(LIGHT_ACCENT)] {
            let mut m = paused_deck();
            let amber = if theme.is_dark {
                STATUS_FROZEN
            } else {
                CAUTION_AMBER_LIGHT
            };
            let dot = |m: &UiModel| {
                let cx = PaintCtx::new(&theme, m, 1.0);
                match record_status_mark(m, &cx, 4.0) {
                    Some(LeadingMark::Dot { color, .. }) => color,
                    _ => panic!("expected a dot"),
                }
            };
            assert_eq!(dot(&m), amber);
            m.record_user_paused = false;
            assert_ne!(dot(&m), amber);
        }
    }

    #[test]
    fn record_row_badge_is_paused_amber_for_user_pause() {
        let mut m = paused_deck();
        let (t, bg, _) = record_row_badge(&m);
        assert!(std::ptr::eq(t, &strings::SWITCHER_BADGE_RECORD_PAUSED));
        assert_eq!(bg, STATUS_FROZEN);
        m.record_user_paused = false;
        let (t, bg, _) = record_row_badge(&m);
        assert!(std::ptr::eq(t, &strings::SWITCHER_BADGE_RECORDING));
        assert_eq!(bg, RECORD_RED);
    }
}
