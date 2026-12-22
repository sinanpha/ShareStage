use core_domain::{RectF, SlotFeed, SplitRatio, StageState};

use crate::model::{
    ControlCenterTab, DialogState, RecordUiStatus, SwitcherMode, Target, UiModel, HOTKEY_ACTION_IDS,
};

/// Height of the Control Center header, which is the floating bar's control row.
pub const TITLEBAR_HEIGHT: f32 = PILL_HEIGHT;
/// Logical height of the floating bar.
pub const PILL_HEIGHT: f32 = 44.0;
/// The drag grip at the start of the floating bar (logical x and width).
pub const PILL_GRIP_X: f32 = 4.0;
pub const PILL_GRIP_W: f32 = 16.0;
/// The window-name chip on the bar. HDMI and Meet live in the switcher, so the name gets
/// their room and the bar keeps its width.
pub const PILL_SOURCE_W: f32 = 304.0;
/// The compact floating bar shown on screen while presenting: icon-only Freeze and Cover,
/// small pin / settings / minimize / close. The expanded window keeps the full row.
pub const PILL_COMPACT_HEIGHT: f32 = 36.0;
pub const PILL_COMPACT_GRIP_X: f32 = 4.0;
pub const PILL_COMPACT_GRIP_W: f32 = 12.0;
pub const PILL_COMPACT_SOURCE_W: f32 = 150.0;
/// The pick-list button of a settings card whose top is at `y`.
pub fn choice_rect(content_x: f32, content_w: f32, y: f32) -> RectF {
    RectF {
        x: content_x + content_w - CARD_PADDING - CHOICE_WIDTH,
        y: y + (CARD_HEIGHT_DESC - BUTTON_HEIGHT) * 0.5,
        width: CHOICE_WIDTH,
        height: BUTTON_HEIGHT,
    }
}

/// Width of the text-only navigation column.
const NAV_WIDTH: f32 = 150.0;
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
const BUTTON_HEIGHT: f32 = 32.0;
const BUTTON_MIN_WIDTH: f32 = 120.0;
/// Width of a pick-list button (the current option and a chevron; a click opens the list).
pub const CHOICE_WIDTH: f32 = 200.0;
const DIALOG_PADDING: f32 = 24.0;
const DIALOG_FOOTER_HEIGHT: f32 = 80.0;

/// Interactive bounding box produced by the pure layout engine for hit-testing, focus rings, and painting.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayoutRect {
    pub target: Target,
    pub rect: RectF,
    pub focusable: bool,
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

/// Returns the logical width of the `NavigationView` pane (`280` expanded or `48` collapsed).
pub fn nav_logical_width(_model: &UiModel, _logical_w: f32) -> f32 {
    NAV_WIDTH
}

/// Width of the switcher footer's shortcut button.
pub const SWITCHER_SHORTCUT_W: f32 = 212.0;
/// Height of the Quick Switcher's top row (`Present | Record` mode tabs on the left; HDMI/Meet
/// output toggles, or Stop/Mic in the Record tab, on the right).
pub const SWITCHER_OUTPUT_ROW_H: f32 = 40.0;
/// Width of each HDMI/Meet toggle in the Quick Switcher.
pub const SWITCHER_OUTPUT_W: f32 = 84.0;
/// Width of each half of the `Present | Record` mode tab control in the Quick Switcher header.
pub const SWITCHER_TAB_W: f32 = 112.0;
/// Height of the context hint line under the Quick Switcher header row.
pub const SWITCHER_HINT_ROW_H: f32 = 20.0;
/// Flyout padding around the preview image and caption.
pub const PREVIEW_PAD: f32 = 8.0;
/// Logical width of the switcher preview flyout's image area.
pub const PREVIEW_IMAGE_W: f32 = 320.0;
/// Logical height of the switcher preview flyout's image area.
pub const PREVIEW_IMAGE_H: f32 = 180.0;
/// Logical height of the caption line under the preview image.
pub const PREVIEW_CAPTION_H: f32 = 24.0;
/// Logical gap between the switcher and its preview flyout.
pub const PREVIEW_GAP: f32 = 8.0;
/// Width of the live thumbnail in the Record tab.
pub const SWITCHER_RECORD_PREVIEW_W: f32 = 96.0;
/// Height of the live thumbnail in the Record tab.
pub const SWITCHER_RECORD_PREVIEW_H: f32 = 54.0;
/// Height of the Record tab's status row while it carries the thumbnail.
pub const SWITCHER_RECORD_PREVIEW_ROW_H: f32 = 62.0;
/// Width of the `[Mic: Off/On]` toggle in the Record tab of the Quick Switcher.
pub const SWITCHER_MIC_W: f32 = 132.0;
/// Width of the `[Stop]` header button in the Record tab of the Quick Switcher.
pub const SWITCHER_STOP_HEADER_W: f32 = 68.0;
/// Width of the Record tab header's pause/resume button.
pub const SWITCHER_PAUSE_HEADER_W: f32 = 104.0;
/// Width of the per-row `[● Record]` / `[⛓ Join]` / `[■ Stop]` action button in the Record tab
/// (room for the longest "Join" label, Japanese).
pub const SWITCHER_RECORD_ROW_BTN_W: f32 = 104.0;
/// Width of the `[⛓ Chain]` toggle beside the mic toggle in the Record tab header.
pub const SWITCHER_CHAIN_W: f32 = 104.0;
/// The `[Open folder]` button at the right end of the Record tab's status line after a save.
pub const SWITCHER_SAVED_OPEN_W: f32 = 136.0;
pub const SWITCHER_SAVED_OPEN_H: f32 = 22.0;
/// Where the saved line (text and `[Open folder]`) is centred below the header row: 2 px lower
/// than the plain hint line, so the button keeps clear of the header toggles above it.
pub const SWITCHER_SAVED_LINE_MID: f32 = 12.0;
/// The modal confirm card inside the Record tab (stop / replace the recording): logical size,
/// inner padding, and the footer band holding its two buttons.
pub const RECORD_CONFIRM_W: f32 = 460.0;
pub const RECORD_CONFIRM_H: f32 = 156.0;
pub const RECORD_CONFIRM_PAD: f32 = 24.0;
pub const RECORD_CONFIRM_FOOTER_H: f32 = 64.0;
const SWITCHER_LOGICAL_W: f32 = 704.0;
/// Row height of the switcher's window list, and of its group headers.
pub const SWITCHER_ROW_H: f32 = 44.0;
pub const SWITCHER_GROUP_H: f32 = 28.0;
const SWITCHER_LOCKED_HEADER_H: f32 = 40.0;
/// The list is as tall as its windows, between these two; past the second it scrolls.
const SWITCHER_LIST_MIN_H: f32 = 132.0;
const SWITCHER_LIST_MAX_H: f32 = 430.0;
/// Side margin of the list's rows (their content then lines up with the search box).
const SWITCHER_ROW_X: f32 = 8.0;
/// A row's icon buttons: the square drawn, and the wider strip that takes the click (the
/// strips touch, so the row stays hovered while the pointer crosses from one to the next).
pub const SWITCHER_ROW_BTN: f32 = 32.0;
const SWITCHER_ROW_BTN_HIT_W: f32 = 36.0;
pub const SWITCHER_FOOTER_H: f32 = 36.0;
/// Width of each button (`[Change]` and `[Open]`) on the Recording folder Settings card.
pub const SETTINGS_RECORD_BTN_W: f32 = 84.0;

/// Logical y of the first navigation item (level with the page title).
pub const NAV_TOP: f32 = TITLEBAR_HEIGHT + 16.0;

struct ContentCtx<'a> {
    out: &'a mut Vec<LayoutRect>,
    scale: f32,
    viewport_top_px: f32,
    viewport_bottom_px: f32,
}

impl<'a> ContentCtx<'a> {
    fn push(&mut self, target: Target, logical: RectF, focusable: bool) {
        let r = snap_rect(
            logical.x,
            logical.y,
            logical.width,
            logical.height,
            self.scale,
        );
        if r.width <= 0.0
            || r.height <= 0.0
            || r.y + r.height <= self.viewport_top_px
            || r.y >= self.viewport_bottom_px
        {
            return;
        }
        let top = r.y.max(self.viewport_top_px);
        let bottom = (r.y + r.height).min(self.viewport_bottom_px);
        if bottom - top >= 1.0 {
            self.out.push(LayoutRect {
                target,
                rect: RectF {
                    x: r.x,
                    y: top,
                    width: r.width,
                    height: bottom - top,
                },
                focusable,
            });
        }
    }
}

/// The dialog card's size (logical px) when it is shown on its own window.
pub const DIALOG_ALONE_SIZE: (f32, f32) = (460.0, 220.0);

/// The dialog card (logical px) in a `logical_w × logical_h` window: centred over the window's
/// content, or the whole window when the dialog is shown on its own.
pub fn dialog_card_rect(logical_w: f32, logical_h: f32, fills_window: bool) -> RectF {
    if fills_window {
        return RectF {
            x: 0.0,
            y: 0.0,
            width: logical_w,
            height: logical_h,
        };
    }
    let width = (logical_w - DIALOG_PADDING * 2.0).clamp(280.0, 460.0);
    let height = 220.0_f32.min((logical_h - DIALOG_PADDING * 2.0).max(160.0));
    RectF {
        x: ((logical_w - width) * 0.5).max(0.0),
        y: ((logical_h - height) * 0.5).max(0.0),
        width,
        height,
    }
}

fn layout_dialog_buttons(
    logical_w: f32,
    logical_h: f32,
    fills_window: bool,
    scale: f32,
) -> Vec<LayoutRect> {
    let card = dialog_card_rect(logical_w, logical_h, fills_window);
    let (dlg_x, dlg_y, dlg_w, dlg_h) = (card.x, card.y, card.width, card.height);
    let footer_y = dlg_y + dlg_h - DIALOG_FOOTER_HEIGHT;
    let btn_y = footer_y + (DIALOG_FOOTER_HEIGHT - BUTTON_HEIGHT) * 0.5;
    let btn_gap = 8.0;
    let max_btn_w = ((dlg_w - DIALOG_PADDING * 2.0 - btn_gap) * 0.5).max(60.0);
    let btn_w = BUTTON_MIN_WIDTH.min(max_btn_w);
    let cancel_x = dlg_x + dlg_w - DIALOG_PADDING - btn_w;
    let primary_x = cancel_x - btn_gap - btn_w;

    vec![
        LayoutRect {
            target: Target::DialogPrimary,
            rect: snap_rect(primary_x, btn_y, btn_w, BUTTON_HEIGHT, scale),
            focusable: true,
        },
        LayoutRect {
            target: Target::DialogCancel,
            rect: snap_rect(cancel_x, btn_y, btn_w, BUTTON_HEIGHT, scale),
            focusable: true,
        },
    ]
}

fn is_soft_minimized(state: &StageState) -> bool {
    match state {
        StageState::Frozen {
            soft_minimize: true,
            ..
        } => true,
        StageState::Live(core_domain::LiveLayout::Split { a, b, .. }) => {
            a.feed == SlotFeed::SoftFrozen || b.feed == SlotFeed::SoftFrozen
        }
        _ => false,
    }
}

/// Computes the maximum vertical scroll offset in physical pixels for the active Control Center tab.
///
/// Returns `0.0` when all content fits within the viewport below the custom titlebar.
pub fn compute_control_center_max_scroll(model: &UiModel, w: f32, h: f32, scale: f32) -> f32 {
    if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
        return 0.0;
    }
    let scale = normalize_scale(scale);
    let logical_w = w / scale;
    let logical_h = h / scale;
    let nav_w = nav_logical_width(model, logical_w);
    let content_x = nav_w + CONTENT_MARGIN;
    let content_w = (logical_w - nav_w - CONTENT_MARGIN * 2.0).max(160.0);

    // Content starts `CONTENT_MARGIN` below `TITLEBAR_HEIGHT`; title + group gap come first.
    let mut y = CONTENT_MARGIN + 28.0 + GROUP_GAP;
    match model.tab {
        ControlCenterTab::Present => {
            y += 152.0 + 12.0;
            let mut action_count = 3usize;
            if matches!(model.stage_state, StageState::AutoShielded { .. })
                || is_soft_minimized(&model.stage_state)
            {
                action_count += 1;
            }
            let btn_w = BUTTON_MIN_WIDTH.min(content_w);
            let btn_gap = 8.0;
            let mut bx = content_x;
            for _ in 0..action_count {
                if bx > content_x && bx + btn_w > content_x + content_w {
                    bx = content_x;
                    y += BUTTON_HEIGHT + 8.0;
                }
                bx += btn_w + btn_gap;
            }
            y += BUTTON_HEIGHT + 12.0;
            y += CARD_HEIGHT_COMPACT + GROUP_GAP;
            y += CARD_HEIGHT_DESC + SIBLING_GAP;
            y += CARD_HEIGHT_DESC + CONTENT_MARGIN;
        }
        ControlCenterTab::Privacy => {
            if !model.privacy_manage_open {
                y += 3.0 * (CARD_HEIGHT_DESC + SIBLING_GAP)
                    + (GROUP_GAP - SIBLING_GAP)
                    + CARD_HEIGHT_DESC
                    + CONTENT_MARGIN;
            } else {
                y += BUTTON_HEIGHT + GROUP_GAP;
                y += BUTTON_HEIGHT + GROUP_GAP;
                y += 24.0
                    + 8.0
                    + (model.config.privacy.blocked_processes.len() as f32)
                        * (CARD_HEIGHT_COMPACT + SIBLING_GAP);
                y += 8.0 + 20.0 + CONTENT_MARGIN;
            }
        }
        ControlCenterTab::Hotkeys => {
            for action_id in HOTKEY_ACTION_IDS {
                let has_conflict = model
                    .hotkey_conflicts
                    .iter()
                    .any(|(act, _)| act == action_id);
                let is_recording = model.recorder.action_id.as_deref() == Some(action_id);
                let card_h = if has_conflict || is_recording {
                    CARD_HEIGHT_DESC
                } else {
                    CARD_HEIGHT_COMPACT
                };
                y += card_h + SIBLING_GAP;
            }
            y += CONTENT_MARGIN;
        }
        ControlCenterTab::Display => {
            y += 4.0 * (CARD_HEIGHT_DESC + SIBLING_GAP)
                + (CARD_HEIGHT_DESC + GROUP_GAP)
                + 84.0
                + CONTENT_MARGIN;
        }
        ControlCenterTab::Settings => {
            y += (CARD_HEIGHT_DESC + SIBLING_GAP)
                + (CARD_HEIGHT_DESC + GROUP_GAP)
                + (CARD_HEIGHT_DESC + GROUP_GAP)
                + (CARD_HEIGHT_DESC + GROUP_GAP)
                + (CARD_HEIGHT_DESC + SIBLING_GAP)
                + (CARD_HEIGHT_DESC + GROUP_GAP)
                + (CARD_HEIGHT_DESC + CONTENT_MARGIN);
        }
    }

    let viewport_h = (logical_h - TITLEBAR_HEIGHT).max(1.0);
    if y > viewport_h + 0.5 {
        (y - viewport_h) * scale
    } else {
        0.0
    }
}

/// Computes the Control Center hit-test layout in physical pixels for client size `w x h` at DPI `scale`.
pub fn compute_control_center_layout(
    model: &UiModel,
    w: f32,
    h: f32,
    scale: f32,
) -> Vec<LayoutRect> {
    if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
        return Vec::new();
    }
    let scale = normalize_scale(scale);
    let logical_w = w / scale;
    let logical_h = h / scale;

    if !matches!(model.dialog, DialogState::None) {
        return layout_dialog_buttons(logical_w, logical_h, model.dialog_fills_window, scale);
    }

    let mut out = Vec::with_capacity(32);

    // 1. Header: exactly the floating bar's control row.
    out.extend(pill_row(model, scale, false, 0.0).1);

    // 2. Text-only navigation column.
    let nav_w = nav_logical_width(model, logical_w);
    let item_w = (nav_w - NAV_MARGIN * 2.0).max(16.0);
    let mut nav_y = NAV_TOP;
    for tab in [
        ControlCenterTab::Present,
        ControlCenterTab::Privacy,
        ControlCenterTab::Hotkeys,
        ControlCenterTab::Display,
    ] {
        out.push(LayoutRect {
            target: Target::NavItem(tab),
            rect: snap_rect(NAV_MARGIN, nav_y, item_w, NAV_ITEM_HEIGHT, scale),
            focusable: true,
        });
        nav_y += NAV_ITEM_HEIGHT + NAV_MARGIN;
    }

    let min_footer_top = nav_y + GROUP_GAP;
    let exit_y = (logical_h - NAV_MARGIN - NAV_ITEM_HEIGHT)
        .max(min_footer_top + NAV_ITEM_HEIGHT + NAV_MARGIN);
    let settings_y = exit_y - NAV_ITEM_HEIGHT - NAV_MARGIN;
    if exit_y + NAV_ITEM_HEIGHT <= logical_h + 0.01 {
        // Quick language switch: a navigation item just above Settings, when it fits.
        let lang_y = settings_y - NAV_ITEM_HEIGHT - NAV_MARGIN;
        if lang_y >= min_footer_top {
            out.push(LayoutRect {
                target: Target::NavLanguage,
                rect: snap_rect(NAV_MARGIN, lang_y, item_w, NAV_ITEM_HEIGHT, scale),
                focusable: true,
            });
        }
        out.push(LayoutRect {
            target: Target::NavItem(ControlCenterTab::Settings),
            rect: snap_rect(NAV_MARGIN, settings_y, item_w, NAV_ITEM_HEIGHT, scale),
            focusable: true,
        });
        out.push(LayoutRect {
            target: Target::NavExit,
            rect: snap_rect(NAV_MARGIN, exit_y, item_w, NAV_ITEM_HEIGHT, scale),
            focusable: true,
        });
    }

    // 3. Active tab content area (starts after 24 px margin below titlebar).
    let content_x = nav_w + CONTENT_MARGIN;
    let content_w = (logical_w - nav_w - CONTENT_MARGIN * 2.0).max(160.0);
    let viewport_top_px = (TITLEBAR_HEIGHT * scale).round();
    let viewport_bottom_px = (logical_h * scale).round();
    let scroll_l = (model.scroll_y / scale).max(0.0);
    let mut y = TITLEBAR_HEIGHT + CONTENT_MARGIN - scroll_l;
    let mut ctx = ContentCtx {
        out: &mut out,
        scale,
        viewport_top_px,
        viewport_bottom_px,
    };

    // Page title (Subtitle 20, ~28 px tall) + 16 px group gap.
    y += 28.0 + GROUP_GAP;

    match model.tab {
        ControlCenterTab::Present => {
            // Hero live-preview & status card (visual only, 152 px) + 12 px gap.
            y += 152.0 + 12.0;

            // Primary action buttons row (32 px tall, min-width 120 px, wraps if narrow).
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
            let btn_gap = 8.0;
            let mut bx = content_x;
            for target in actions {
                if bx > content_x && bx + btn_w > content_x + content_w {
                    bx = content_x;
                    y += BUTTON_HEIGHT + 8.0;
                }
                ctx.push(
                    target,
                    RectF {
                        x: bx,
                        y,
                        width: btn_w,
                        height: BUTTON_HEIGHT,
                    },
                    true,
                );
                bx += btn_w + btn_gap;
            }
            y += BUTTON_HEIGHT + 12.0;

            // Layout selector SettingsCard (48 px compact).
            let seg_gap = 6.0;
            let seg_w =
                ((content_w - CARD_PADDING * 2.0 - 110.0) / 4.0 - seg_gap).clamp(44.0, 84.0);
            let total_seg_w = seg_w * 4.0 + seg_gap * 3.0;
            let mut sx = content_x + content_w - CARD_PADDING - total_seg_w;
            let sy = y + (CARD_HEIGHT_COMPACT - BUTTON_HEIGHT) * 0.5;
            for seg in [
                Target::PresentSingleLayout,
                Target::PresentRatio(SplitRatio::Even50),
                Target::PresentRatio(SplitRatio::Left60),
                Target::PresentRatio(SplitRatio::Left40),
            ] {
                ctx.push(
                    seg,
                    RectF {
                        x: sx,
                        y: sy,
                        width: seg_w,
                        height: BUTTON_HEIGHT,
                    },
                    true,
                );
                sx += seg_w + seg_gap;
            }
            y += CARD_HEIGHT_COMPACT + GROUP_GAP;

            // HDMI SettingsCard (64 px with description).
            let sw_x = content_x + content_w - CARD_PADDING - SWITCH_WIDTH;
            ctx.push(
                Target::PresentToggleHdmi,
                RectF {
                    x: sw_x,
                    y: y + (CARD_HEIGHT_DESC - SWITCH_HEIGHT) * 0.5,
                    width: SWITCH_WIDTH,
                    height: SWITCH_HEIGHT,
                },
                true,
            );
            y += CARD_HEIGHT_DESC + SIBLING_GAP;

            // Teams / Meet SettingsCard (64 px with optional Tuck button).
            ctx.push(
                Target::PresentToggleTeams,
                RectF {
                    x: sw_x,
                    y: y + (CARD_HEIGHT_DESC - SWITCH_HEIGHT) * 0.5,
                    width: SWITCH_WIDTH,
                    height: SWITCH_HEIGHT,
                },
                true,
            );
            if model.teams_enabled {
                let switch_label_reserve = 52.0;
                let tuck_w = BUTTON_MIN_WIDTH
                    .min((sw_x - content_x - switch_label_reserve - 16.0).max(60.0));
                ctx.push(
                    Target::PresentTuckTeams,
                    RectF {
                        x: sw_x - switch_label_reserve - tuck_w,
                        y: y + (CARD_HEIGHT_DESC - BUTTON_HEIGHT) * 0.5,
                        width: tuck_w,
                        height: BUTTON_HEIGHT,
                    },
                    true,
                );
            }
        }

        ControlCenterTab::Privacy => {
            if !model.privacy_manage_open {
                let sw_x = content_x + content_w - CARD_PADDING - SWITCH_WIDTH;
                for target in [
                    Target::ToggleSmartCursor,
                    Target::ToggleShowCursor,
                    Target::ToggleHideHudFromCapture,
                ] {
                    ctx.push(
                        target,
                        RectF {
                            x: sw_x,
                            y: y + (CARD_HEIGHT_DESC - SWITCH_HEIGHT) * 0.5,
                            width: SWITCH_WIDTH,
                            height: SWITCH_HEIGHT,
                        },
                        true,
                    );
                    y += CARD_HEIGHT_DESC + SIBLING_GAP;
                }
                y += GROUP_GAP - SIBLING_GAP;
                let btn_x = content_x + content_w - CARD_PADDING - BUTTON_MIN_WIDTH;
                ctx.push(
                    Target::PrivacyManageToggle,
                    RectF {
                        x: btn_x,
                        y: y + (CARD_HEIGHT_DESC - BUTTON_HEIGHT) * 0.5,
                        width: BUTTON_MIN_WIDTH,
                        height: BUTTON_HEIGHT,
                    },
                    true,
                );
            } else {
                // Manage view top bar: Back + Restore Defaults.
                let reset_w = 168.0_f32.min((content_w - BUTTON_MIN_WIDTH - 8.0).max(120.0));
                ctx.push(
                    Target::PrivacyManageToggle,
                    RectF {
                        x: content_x,
                        y,
                        width: BUTTON_MIN_WIDTH,
                        height: BUTTON_HEIGHT,
                    },
                    true,
                );
                ctx.push(
                    Target::PrivacyResetDefaults,
                    RectF {
                        x: content_x + content_w - reset_w,
                        y,
                        width: reset_w,
                        height: BUTTON_HEIGHT,
                    },
                    true,
                );
                y += BUTTON_HEIGHT + GROUP_GAP;

                // Add input + Add submit button.
                let input_w = (content_w - BUTTON_MIN_WIDTH - 8.0).max(80.0);
                ctx.push(
                    Target::PrivacyAddInput,
                    RectF {
                        x: content_x,
                        y,
                        width: input_w,
                        height: BUTTON_HEIGHT,
                    },
                    true,
                );
                ctx.push(
                    Target::PrivacyAddSubmit,
                    RectF {
                        x: content_x + content_w - BUTTON_MIN_WIDTH,
                        y,
                        width: BUTTON_MIN_WIDTH,
                        height: BUTTON_HEIGHT,
                    },
                    true,
                );
                y += BUTTON_HEIGHT + GROUP_GAP;

                // Section 1: Blocked processes.
                y += 24.0 + 8.0;
                let rm_x = content_x + content_w - CARD_PADDING - BUTTON_MIN_WIDTH;
                for idx in 0..model.config.privacy.blocked_processes.len() {
                    ctx.push(
                        Target::PrivacyRemoveProcess(idx),
                        RectF {
                            x: rm_x,
                            y: y + (CARD_HEIGHT_COMPACT - BUTTON_HEIGHT) * 0.5,
                            width: BUTTON_MIN_WIDTH,
                            height: BUTTON_HEIGHT,
                        },
                        true,
                    );
                    y += CARD_HEIGHT_COMPACT + SIBLING_GAP;
                }
            }
        }

        ControlCenterTab::Hotkeys => {
            let btn_x = content_x + content_w - CARD_PADDING - BUTTON_MIN_WIDTH;
            for (idx, action_id) in HOTKEY_ACTION_IDS.iter().enumerate() {
                let has_conflict = model
                    .hotkey_conflicts
                    .iter()
                    .any(|(act, _)| act == action_id);
                let is_recording = model.recorder.action_id.as_deref() == Some(action_id);
                let card_h = if has_conflict || is_recording {
                    CARD_HEIGHT_DESC
                } else {
                    CARD_HEIGHT_COMPACT
                };
                ctx.push(
                    Target::HotkeyRow(idx),
                    RectF {
                        x: btn_x,
                        y: y + (card_h - BUTTON_HEIGHT) * 0.5,
                        width: BUTTON_MIN_WIDTH,
                        height: BUTTON_HEIGHT,
                    },
                    true,
                );
                y += card_h + SIBLING_GAP;
            }
        }

        ControlCenterTab::Display => {
            let btn_x = content_x + content_w - CARD_PADDING - BUTTON_MIN_WIDTH;
            let sw_x = content_x + content_w - CARD_PADDING - SWITCH_WIDTH;

            ctx.push(
                Target::DisplayChooseMonitor,
                choice_rect(content_x, content_w, y),
                true,
            );
            y += CARD_HEIGHT_DESC + SIBLING_GAP;

            ctx.push(
                Target::DisplayChooseTeamsRes,
                choice_rect(content_x, content_w, y),
                true,
            );
            y += CARD_HEIGHT_DESC + SIBLING_GAP;

            ctx.push(
                Target::DisplayToggleHdmiTopmost,
                RectF {
                    x: sw_x,
                    y: y + (CARD_HEIGHT_DESC - SWITCH_HEIGHT) * 0.5,
                    width: SWITCH_WIDTH,
                    height: SWITCH_HEIGHT,
                },
                true,
            );
            y += CARD_HEIGHT_DESC + SIBLING_GAP;

            ctx.push(
                Target::DisplayPillOpacitySlider,
                pill_opacity_slider_rect(content_x, content_w, y),
                true,
            );
            y += CARD_HEIGHT_DESC + SIBLING_GAP;

            ctx.push(
                Target::DisplayChooseCurtainStyle,
                choice_rect(content_x, content_w, y),
                true,
            );
            y += CARD_HEIGHT_DESC + GROUP_GAP;

            // Curtain message card (84 px tall: label on top, input + save button below).
            let msg_y = y + 40.0;
            let msg_input_w = (btn_x - 8.0 - (content_x + CARD_PADDING)).max(40.0);
            ctx.push(
                Target::DisplayCurtainMsgInput,
                RectF {
                    x: content_x + CARD_PADDING,
                    y: msg_y,
                    width: msg_input_w,
                    height: BUTTON_HEIGHT,
                },
                true,
            );
            ctx.push(
                Target::DisplayCurtainMsgSave,
                RectF {
                    x: btn_x,
                    y: msg_y,
                    width: BUTTON_MIN_WIDTH,
                    height: BUTTON_HEIGHT,
                },
                true,
            );
        }

        ControlCenterTab::Settings => {
            let sw_x = content_x + content_w - CARD_PADDING - SWITCH_WIDTH;
            let btn_x = content_x + content_w - CARD_PADDING - BUTTON_MIN_WIDTH;

            ctx.push(
                Target::SettingsToggleAutostart,
                RectF {
                    x: sw_x,
                    y: y + (CARD_HEIGHT_DESC - SWITCH_HEIGHT) * 0.5,
                    width: SWITCH_WIDTH,
                    height: SWITCH_HEIGHT,
                },
                true,
            );
            y += CARD_HEIGHT_DESC + SIBLING_GAP;

            ctx.push(
                Target::SettingsToggleAutoHdmi,
                RectF {
                    x: sw_x,
                    y: y + (CARD_HEIGHT_DESC - SWITCH_HEIGHT) * 0.5,
                    width: SWITCH_WIDTH,
                    height: SWITCH_HEIGHT,
                },
                true,
            );
            y += CARD_HEIGHT_DESC + GROUP_GAP;

            ctx.push(
                Target::SettingsLanguage,
                choice_rect(content_x, content_w, y),
                true,
            );
            y += CARD_HEIGHT_DESC + GROUP_GAP;

            let rec_btn_w = SETTINGS_RECORD_BTN_W;
            let rec_open_x = content_x + content_w - CARD_PADDING - rec_btn_w;
            let rec_change_x = rec_open_x - 8.0 - rec_btn_w;
            let rec_btn_y = y + (CARD_HEIGHT_DESC - BUTTON_HEIGHT) * 0.5;
            ctx.push(
                Target::SettingsChangeRecordDir,
                RectF {
                    x: rec_change_x,
                    y: rec_btn_y,
                    width: rec_btn_w,
                    height: BUTTON_HEIGHT,
                },
                true,
            );
            ctx.push(
                Target::SettingsOpenRecordDir,
                RectF {
                    x: rec_open_x,
                    y: rec_btn_y,
                    width: rec_btn_w,
                    height: BUTTON_HEIGHT,
                },
                true,
            );
            y += CARD_HEIGHT_DESC + GROUP_GAP;

            ctx.push(
                Target::SettingsOpenConfig,
                RectF {
                    x: btn_x,
                    y: y + (CARD_HEIGHT_DESC - BUTTON_HEIGHT) * 0.5,
                    width: BUTTON_MIN_WIDTH,
                    height: BUTTON_HEIGHT,
                },
                true,
            );
            y += CARD_HEIGHT_DESC + SIBLING_GAP;

            ctx.push(
                Target::SettingsOpenLogs,
                RectF {
                    x: btn_x,
                    y: y + (CARD_HEIGHT_DESC - BUTTON_HEIGHT) * 0.5,
                    width: BUTTON_MIN_WIDTH,
                    height: BUTTON_HEIGHT,
                },
                true,
            );
        }
    }

    out
}

/// Computes `(width_px, height_px, rects)` for the compact Floating Control Pill at DPI `scale`.
pub fn compute_pill_layout(model: &UiModel, scale: f32) -> (f32, f32, Vec<LayoutRect>) {
    let scale = normalize_scale(scale);
    let (row_end, rects) = pill_row(model, scale, true, 0.0);
    let logical_w = row_end + 2.0;
    (
        (logical_w * scale).round(),
        (PILL_COMPACT_HEIGHT * scale).round(),
        rects,
    )
}

/// Logical width of the expanded window: the full control row (labelled Freeze and Cover,
/// the long window name), wider than the compact bar it opens from.
pub fn control_center_logical_width(model: &UiModel) -> f32 {
    pill_row(model, 1.0, false, 0.0).0 + 2.0
}

/// One control row: `compact` for the floating bar (icon-only Freeze and Cover, small window
/// buttons), full for the Control Center header. Returns the logical x where a next button
/// would start, and the rects. The window chooser is `extra_source_w` wider than usual.
fn pill_row(
    model: &UiModel,
    scale: f32,
    compact: bool,
    extra_source_w: f32,
) -> (f32, Vec<LayoutRect>) {
    struct Row {
        btn_y: f32,
        btn_h: f32,
        grip_end: f32,
        source_w: f32,
        freeze_w: f32,
        curtain_w: f32,
        extra_w: f32,
        rec_chip_w: f32,
        rec_mic_w: f32,
        rec_stop_w: f32,
        gap: f32,
        divider_gap: f32,
        icon_y: f32,
        icon: f32,
        icon_gap: f32,
    }
    let mut r = if compact {
        Row {
            btn_y: 4.0,
            btn_h: 28.0,
            grip_end: PILL_COMPACT_GRIP_X + PILL_COMPACT_GRIP_W + 2.0,
            source_w: PILL_COMPACT_SOURCE_W,
            freeze_w: 28.0,
            curtain_w: 28.0,
            extra_w: 74.0,
            rec_chip_w: 74.0,
            rec_mic_w: 28.0,
            rec_stop_w: 28.0,
            gap: 3.0,
            divider_gap: 6.0,
            icon_y: 5.0,
            icon: 26.0,
            icon_gap: 2.0,
        }
    } else {
        Row {
            btn_y: 6.0,
            btn_h: BUTTON_HEIGHT,
            grip_end: PILL_GRIP_X + PILL_GRIP_W + 2.0,
            source_w: PILL_SOURCE_W,
            freeze_w: 84.0,
            curtain_w: 50.0,
            extra_w: 74.0,
            rec_chip_w: 88.0,
            rec_mic_w: 32.0,
            rec_stop_w: 32.0,
            gap: 4.0,
            divider_gap: 7.0,
            icon_y: 6.0,
            icon: 32.0,
            icon_gap: 4.0,
        }
    };

    r.source_w += extra_source_w;

    let mut rects = Vec::with_capacity(9);
    // The drag grip comes first: no button there, so pressing it moves the window.
    let mut x = r.grip_end;

    // Clickable source-selector chip (opens Quick Switcher on click, drags Pill on drag >= 4px, shows PiP on hover).
    rects.push(LayoutRect {
        target: Target::PillStatusDot,
        rect: snap_rect(x, r.btn_y, r.source_w, r.btn_h, scale),
        focusable: true,
    });
    x += r.source_w + r.gap + 2.0;

    for (target, w) in [
        (Target::PillFreeze, r.freeze_w),
        (Target::PillCurtain, r.curtain_w),
    ] {
        rects.push(LayoutRect {
            target,
            rect: snap_rect(x, r.btn_y, w, r.btn_h, scale),
            focusable: true,
        });
        x += w + r.gap;
    }

    let extra = if matches!(model.stage_state, StageState::AutoShielded { .. }) {
        Some(Target::PillResumeShield)
    } else if is_soft_minimized(&model.stage_state) {
        Some(Target::PillRestoreMinimized)
    } else {
        None
    };
    if let Some(target) = extra {
        rects.push(LayoutRect {
            target,
            rect: snap_rect(x, r.btn_y, r.extra_w, r.btn_h, scale),
            focusable: true,
        });
        x += r.extra_w + r.gap;
    }

    match &model.record_status {
        // "Saved" lives in the Record tab of the switcher: the bar looks like Idle.
        RecordUiStatus::Idle | RecordUiStatus::Saved { .. } => {}
        RecordUiStatus::Recording { .. }
        | RecordUiStatus::AutoPausedPrivacy { .. }
        | RecordUiStatus::Finalizing => {
            rects.push(LayoutRect {
                target: Target::PillRecordChip,
                rect: snap_rect(x, r.btn_y, r.rec_chip_w, r.btn_h, scale),
                focusable: true,
            });
            x += r.rec_chip_w + r.gap;
            let saving = matches!(model.record_status, RecordUiStatus::Finalizing);
            rects.push(LayoutRect {
                target: Target::PillRecordPause,
                rect: snap_rect(x, r.btn_y, r.rec_mic_w, r.btn_h, scale),
                focusable: !saving,
            });
            x += r.rec_mic_w + r.gap;
            rects.push(LayoutRect {
                target: Target::PillRecordMic,
                rect: snap_rect(x, r.btn_y, r.rec_mic_w, r.btn_h, scale),
                focusable: !saving,
            });
            x += r.rec_mic_w + r.gap;
            rects.push(LayoutRect {
                target: Target::PillRecordStop,
                rect: snap_rect(x, r.btn_y, r.rec_stop_w, r.btn_h, scale),
                focusable: !saving,
            });
            x += r.rec_stop_w + r.gap;
        }
    }

    x += r.divider_gap; // Room for the divider before the window buttons.

    for target in [
        Target::PillPin,
        Target::PillSettings,
        Target::PillCollapse,
        Target::Close,
    ] {
        rects.push(LayoutRect {
            target,
            rect: snap_rect(x, r.icon_y, r.icon, r.icon, scale),
            focusable: target != Target::Close,
        });
        x += r.icon + r.icon_gap;
    }

    (x, rects)
}

/// Width of the bar-opacity slider's track area and of the percentage beside it.
pub const OPACITY_SLIDER_W: f32 = 150.0;
pub const OPACITY_VALUE_W: f32 = 48.0;

/// The bar-opacity slider (its hit area) in a settings card at `y`, logical units.
pub fn pill_opacity_slider_rect(content_x: f32, content_w: f32, y: f32) -> RectF {
    RectF {
        x: content_x + content_w - CARD_PADDING - OPACITY_VALUE_W - OPACITY_SLIDER_W,
        y: y + (CARD_HEIGHT_DESC - BUTTON_HEIGHT) * 0.5,
        width: OPACITY_SLIDER_W,
        height: BUTTON_HEIGHT,
    }
}

/// One line of the switcher's scrolling list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwitcherItem {
    /// Heading of the windows that are not pinned (only between the two groups).
    OpenHeading,
    /// A window that can be shown: index into `filtered_safe_windows`.
    Safe(usize),
    /// "No matching windows".
    Empty,
    /// Heading of the private windows, with its show/hide button.
    LockedHeading,
    /// A private window: index into `filtered_blocked_windows`.
    Locked(usize),
}

/// The heading that stays above the scrolling list: the group its first visible row is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwitcherHeading {
    Pinned,
    Open,
    Locked,
}

/// Where everything in the switcher goes (logical units), shared by its layout and its paint.
/// The bar's own row sits at one end; between it and the footer only the list scrolls.
#[derive(Debug, Clone)]
pub struct SwitcherPlan {
    pub logical_w: f32,
    pub logical_h: f32,
    /// Top of the bar's row.
    pub bar_y: f32,
    /// Top of the tabs row.
    pub header_y: f32,
    pub search_y: f32,
    /// Top of the heading that stays above the list.
    pub heading_y: f32,
    /// The list's viewport.
    pub list_y: f32,
    pub list_h: f32,
    pub content_h: f32,
    /// How far the list is scrolled, within `0..=max_scroll()`.
    pub scroll: f32,
    /// Top and height of each line from the top of the content.
    pub items: Vec<(SwitcherItem, f32, f32)>,
    /// Top of the footer.
    pub footer_y: f32,
    pub heading: SwitcherHeading,
}

impl SwitcherPlan {
    pub fn max_scroll(&self) -> f32 {
        (self.content_h - self.list_h).max(0.0)
    }

    /// The scroll position that shows `target`'s line whole, moving as little as possible.
    /// `None` when `target` is not in the list.
    pub fn scroll_to_show(&self, target: Target) -> Option<f32> {
        let wanted = match target {
            Target::SwitcherUnlockBlocked(j) => SwitcherItem::Locked(j),
            Target::SwitcherToggleBlocked => SwitcherItem::LockedHeading,
            t => SwitcherItem::Safe(t.switcher_row()?),
        };
        let (_, y, h) = *self.items.iter().find(|(item, ..)| *item == wanted)?;
        Some(
            self.scroll
                .min(y)
                .max(y + h - self.list_h)
                .clamp(0.0, self.max_scroll()),
        )
    }
}

/// Left edges (logical) of a row's buttons, right to left, and the action button's width.
#[derive(Debug, Clone, Copy)]
pub struct SwitcherRowParts {
    pub row_x: f32,
    pub row_right: f32,
    pub hide_x: f32,
    pub pin_x: f32,
    pub action_x: f32,
    pub action_w: f32,
}

pub fn switcher_row_parts(mode: SwitcherMode, logical_w: f32) -> SwitcherRowParts {
    let row_right = logical_w - SWITCHER_ROW_X;
    let (action_w, action_hit) = match mode {
        SwitcherMode::Present => (SWITCHER_ROW_BTN, SWITCHER_ROW_BTN_HIT_W + 2.0),
        SwitcherMode::Record => (SWITCHER_RECORD_ROW_BTN_W, SWITCHER_RECORD_ROW_BTN_W + 10.0),
    };
    let action_x = row_right - action_hit;
    let pin_x = action_x - SWITCHER_ROW_BTN_HIT_W;
    SwitcherRowParts {
        row_x: SWITCHER_ROW_X,
        row_right,
        hide_x: pin_x - SWITCHER_ROW_BTN_HIT_W,
        pin_x,
        action_x,
        action_w,
    }
}

/// Works out the switcher's geometry for `model`.
pub fn switcher_plan(model: &UiModel) -> SwitcherPlan {
    let logical_w = SWITCHER_LOGICAL_W.max(pill_row(model, 1.0, true, 0.0).0 + 2.0);
    let safe_count = model.filtered_safe_windows().len();
    let pinned = model.visible_pinned_count();
    let locked = model.filtered_blocked_windows().len();

    let mut items = Vec::with_capacity(safe_count + locked + 2);
    let mut y = 0.0;
    let mut push = |item: SwitcherItem, h: f32| {
        items.push((item, y, h));
        y += h;
    };
    if safe_count == 0 {
        push(SwitcherItem::Empty, SWITCHER_ROW_H);
    }
    for i in 0..safe_count {
        if i == pinned && pinned > 0 {
            push(SwitcherItem::OpenHeading, SWITCHER_GROUP_H);
        }
        push(SwitcherItem::Safe(i), SWITCHER_ROW_H);
    }
    if locked > 0 {
        push(SwitcherItem::LockedHeading, SWITCHER_LOCKED_HEADER_H);
        if model.locked_rows_shown() {
            for j in 0..locked {
                push(SwitcherItem::Locked(j), SWITCHER_ROW_H);
            }
        }
    }
    let content_h = y;

    // The list is sized by every listed window, not by what the search leaves: the window
    // keeps still while typing.
    let all = model.switcher_group_counts();
    let mut full_h = all.safe.max(1) as f32 * SWITCHER_ROW_H;
    if all.pinned > 0 && all.pinned < all.safe {
        full_h += SWITCHER_GROUP_H;
    }
    if all.locked > 0 {
        full_h += SWITCHER_LOCKED_HEADER_H;
        if model.show_blocked_in_switcher() {
            full_h += all.locked as f32 * SWITCHER_ROW_H;
        }
    }
    let hint_row_h =
        if model.switcher_mode == SwitcherMode::Record && model.recording_preview().is_some() {
            SWITCHER_RECORD_PREVIEW_ROW_H
        } else {
            SWITCHER_HINT_ROW_H
        };
    let above_list =
        12.0 + SWITCHER_OUTPUT_ROW_H + hint_row_h + 10.0 + 36.0 + 8.0 + SWITCHER_GROUP_H;
    let around_list = PILL_COMPACT_HEIGHT + above_list + 8.0 + SWITCHER_FOOTER_H;
    let mut list_h = full_h.clamp(SWITCHER_LIST_MIN_H, SWITCHER_LIST_MAX_H);
    if let Some(max_h) = model.switcher_max_h {
        list_h = list_h.min(max_h - around_list).max(SWITCHER_LIST_MIN_H);
    }

    let logical_h = around_list + list_h;
    let (bar_y, body_y) = if model.switcher_bar_bottom {
        (logical_h - PILL_COMPACT_HEIGHT, 0.0)
    } else {
        (0.0, PILL_COMPACT_HEIGHT)
    };
    let header_y = body_y + 12.0;
    let search_y = header_y + SWITCHER_OUTPUT_ROW_H + hint_row_h + 10.0;
    let heading_y = search_y + 36.0 + 8.0;
    let list_y = heading_y + SWITCHER_GROUP_H;
    let scroll = if model.switcher_scroll.is_finite() {
        model
            .switcher_scroll
            .clamp(0.0, (content_h - list_h).max(0.0))
    } else {
        0.0
    };
    let first = if pinned > 0 {
        SwitcherHeading::Pinned
    } else {
        SwitcherHeading::Open
    };
    let heading = items
        .iter()
        .take_while(|(_, y, _)| *y < scroll + 0.5)
        .filter(|(_, y, _)| *y > 0.0)
        .filter_map(|(item, ..)| match item {
            SwitcherItem::OpenHeading => Some(SwitcherHeading::Open),
            SwitcherItem::LockedHeading => Some(SwitcherHeading::Locked),
            _ => None,
        })
        .last()
        .unwrap_or(first);
    SwitcherPlan {
        logical_w,
        logical_h,
        bar_y,
        header_y,
        search_y,
        heading_y,
        list_y,
        list_h,
        content_h,
        scroll,
        items,
        footer_y: list_y + list_h + 8.0,
        heading,
    }
}

/// Computes `(width_px, height_px, rects)` for the Spotlight Quick Switcher at DPI `scale`.
/// Lines scrolled out of view keep a rect with no height at the list's edge: they cannot be
/// clicked, but Tab still reaches them (and scrolls them in).
pub fn compute_switcher_layout(model: &UiModel, scale: f32) -> (f32, f32, Vec<LayoutRect>) {
    let scale = normalize_scale(scale);
    let plan = switcher_plan(model);
    let (logical_w, logical_h) = (plan.logical_w, plan.logical_h);
    let pad = 16.0;
    let mut rects = Vec::with_capacity(20 + plan.items.len() * 4);
    let y = plan.header_y;

    // Top row: mode-specific status/actions on left and right; pushed after the window list so
    // Tab from the search box still goes to the windows first.
    let mut header_controls = Vec::with_capacity(5);
    header_controls.push(LayoutRect {
        target: Target::SwitcherTabPresent,
        rect: snap_rect(pad, y + 4.0, SWITCHER_TAB_W, 32.0, scale),
        focusable: true,
    });
    header_controls.push(LayoutRect {
        target: Target::SwitcherTabRecord,
        rect: snap_rect(pad + SWITCHER_TAB_W, y + 4.0, SWITCHER_TAB_W, 32.0, scale),
        focusable: true,
    });
    match model.switcher_mode {
        SwitcherMode::Present => {
            let teams_w = SWITCHER_OUTPUT_W;
            let hdmi_w = SWITCHER_OUTPUT_W;
            let teams_x = logical_w - pad - teams_w;
            let hdmi_x = teams_x - 6.0 - hdmi_w;
            header_controls.push(LayoutRect {
                target: Target::SwitcherHdmi,
                rect: snap_rect(hdmi_x, y + 4.0, hdmi_w, 32.0, scale),
                focusable: true,
            });
            header_controls.push(LayoutRect {
                target: Target::SwitcherTeams,
                rect: snap_rect(teams_x, y + 4.0, teams_w, 32.0, scale),
                focusable: true,
            });
        }
        SwitcherMode::Record => {
            // `[■ Stop] [⏸ Pause] [Mic] [⛓ Chain]`, right-aligned.
            let saving = matches!(model.record_status, RecordUiStatus::Finalizing);
            let chain_x = logical_w - pad - SWITCHER_CHAIN_W;
            let mic_x = chain_x - 6.0 - SWITCHER_MIC_W;
            if matches!(
                model.record_status,
                RecordUiStatus::Recording { .. } | RecordUiStatus::AutoPausedPrivacy { .. }
            ) {
                let pause_x = mic_x - 6.0 - SWITCHER_PAUSE_HEADER_W;
                let stop_x = pause_x - 6.0 - SWITCHER_STOP_HEADER_W;
                header_controls.push(LayoutRect {
                    target: Target::SwitcherHeaderStopRecord,
                    rect: snap_rect(stop_x, y + 4.0, SWITCHER_STOP_HEADER_W, 32.0, scale),
                    focusable: true,
                });
                header_controls.push(LayoutRect {
                    target: Target::SwitcherHeaderPauseRecord,
                    rect: snap_rect(pause_x, y + 4.0, SWITCHER_PAUSE_HEADER_W, 32.0, scale),
                    focusable: !saving,
                });
            }
            header_controls.push(LayoutRect {
                target: Target::SwitcherToggleMic,
                rect: snap_rect(mic_x, y + 4.0, SWITCHER_MIC_W, 32.0, scale),
                focusable: !saving,
            });
            header_controls.push(LayoutRect {
                target: Target::SwitcherToggleChain,
                rect: snap_rect(chain_x, y + 4.0, SWITCHER_CHAIN_W, 32.0, scale),
                focusable: !saving,
            });
            // After a save, the status line under the tabs ends with `[Open folder]`, until the
            // next recording starts.
            if model.last_saved_path.is_some() && !model.record_status.is_active() {
                let hint_mid = y + SWITCHER_OUTPUT_ROW_H + SWITCHER_SAVED_LINE_MID;
                header_controls.push(LayoutRect {
                    target: Target::SwitcherOpenSavedFolder,
                    rect: snap_rect(
                        logical_w - pad - SWITCHER_SAVED_OPEN_W,
                        hint_mid - SWITCHER_SAVED_OPEN_H * 0.5,
                        SWITCHER_SAVED_OPEN_W,
                        SWITCHER_SAVED_OPEN_H,
                        scale,
                    ),
                    focusable: true,
                });
            }
        }
    }
    // While recording, the Record tab's status row grows to hold the live thumbnail. Keyed on
    // the status (not on the confirm card) so the row never jumps when a card opens.
    let record_thumb =
        model.switcher_mode == SwitcherMode::Record && model.recording_preview().is_some();
    if record_thumb {
        rects.push(LayoutRect {
            target: Target::SwitcherRecordPreview,
            rect: snap_rect(
                pad,
                y + SWITCHER_OUTPUT_ROW_H + 4.0,
                SWITCHER_RECORD_PREVIEW_W,
                SWITCHER_RECORD_PREVIEW_H,
                scale,
            ),
            focusable: false,
        });
    }

    // Then the search box across the full width.
    rects.push(LayoutRect {
        target: Target::SwitcherSearchInput,
        rect: snap_rect(pad, plan.search_y, logical_w - pad * 2.0, 36.0, scale),
        focusable: true,
    });

    let view = snap_rect(0.0, plan.list_y, logical_w, plan.list_h, scale);
    // `y` from the top of the content; cut to the part of the list on screen.
    let in_list = |x: f32, y: f32, w: f32, h: f32| {
        let mut r = snap_rect(x, plan.list_y + y - plan.scroll, w, h, scale);
        let bottom = (r.y + r.height).clamp(view.y, view.y + view.height);
        r.y = r.y.clamp(view.y, view.y + view.height);
        r.height = bottom - r.y;
        r
    };
    let parts = switcher_row_parts(model.switcher_mode, logical_w);
    for &(item, y, h) in &plan.items {
        match item {
            SwitcherItem::OpenHeading | SwitcherItem::Empty => {}
            SwitcherItem::Safe(i) => {
                let row_action = match model.switcher_mode {
                    SwitcherMode::Present => Target::SwitcherSplitSafe(i),
                    SwitcherMode::Record => Target::SwitcherRecordSafe(i),
                };
                for (target, x, right) in [
                    (Target::SwitcherSelectSafe(i), parts.row_x, parts.hide_x),
                    (Target::SwitcherQuickHide(i), parts.hide_x, parts.pin_x),
                    (Target::SwitcherTogglePin(i), parts.pin_x, parts.action_x),
                    (row_action, parts.action_x, parts.row_right),
                ] {
                    rects.push(LayoutRect {
                        target,
                        rect: in_list(x, y, right - x, h),
                        // In the Record tab the row is not a button: the row's own Record/Stop
                        // button is.
                        focusable: model.switcher_mode != SwitcherMode::Record
                            || !matches!(target, Target::SwitcherSelectSafe(_)),
                    });
                }
            }
            SwitcherItem::LockedHeading => {
                // While searching, the matches are listed whatever the button says.
                if !model.is_searching_switcher() {
                    let toggle_w = 88.0;
                    rects.push(LayoutRect {
                        target: Target::SwitcherToggleBlocked,
                        rect: in_list(logical_w - pad - toggle_w, y + 6.0, toggle_w, 28.0),
                        focusable: true,
                    });
                }
            }
            SwitcherItem::Locked(j) => rects.push(LayoutRect {
                target: Target::SwitcherUnlockBlocked(j),
                rect: in_list(
                    logical_w - pad - BUTTON_MIN_WIDTH,
                    y + (h - BUTTON_HEIGHT) * 0.5,
                    BUTTON_MIN_WIDTH,
                    BUTTON_HEIGHT,
                ),
                focusable: true,
            }),
        }
    }

    rects.extend(header_controls);

    // The bar's own row, stretched to the window's width (the window chooser takes the slack).
    let (bar_end, bar_rects) = pill_row(model, scale, true, 0.0);
    let slack = logical_w - 2.0 - bar_end;
    let bar_rects = if slack > 0.0 {
        pill_row(model, scale, true, slack).1
    } else {
        bar_rects
    };
    let bar_top = (plan.bar_y * scale).round();
    rects.extend(bar_rects.into_iter().map(|mut r| {
        r.rect.y += bar_top;
        r
    }));

    // Footer: the shortcut that opens the switcher, as a button that goes to change it.
    rects.push(LayoutRect {
        target: Target::SwitcherChangeShortcut,
        rect: snap_rect(
            logical_w - pad - SWITCHER_SHORTCUT_W,
            plan.footer_y + 4.0,
            SWITCHER_SHORTCUT_W,
            28.0,
            scale,
        ),
        focusable: true,
    });

    if !matches!(model.dialog, DialogState::None) {
        let dlg_rects = layout_dialog_buttons(logical_w, logical_h, false, scale);
        return (
            (logical_w * scale).round(),
            (logical_h * scale).round(),
            dlg_rects,
        );
    }

    // The confirm card is modal: everything behind it stays where it is (painted dimmed) but
    // only the card's two buttons take focus; the card comes last so it is hit first.
    if model.record_confirm.is_some() {
        for r in &mut rects {
            r.focusable = false;
        }
        let card = record_confirm_card_rect(logical_w, logical_h);
        // The card body first, so a click on its text or background is "inside the card"
        // (no answer, no cancel); the buttons come after it and win the hit test.
        rects.push(LayoutRect {
            target: Target::RecordConfirmCard,
            rect: snap_rect(card.x, card.y, card.width, card.height, scale),
            focusable: false,
        });
        let gap = 8.0;
        let btn_w = (card.width - RECORD_CONFIRM_PAD * 2.0 - gap) * 0.5;
        let btn_y = card.y + card.height - RECORD_CONFIRM_FOOTER_H
            + (RECORD_CONFIRM_FOOTER_H - BUTTON_HEIGHT) * 0.5;
        let yes_x = card.x + RECORD_CONFIRM_PAD;
        for (target, x) in [
            (Target::RecordConfirmYes, yes_x),
            (Target::RecordConfirmNo, yes_x + btn_w + gap),
        ] {
            rects.push(LayoutRect {
                target,
                rect: snap_rect(x, btn_y, btn_w, BUTTON_HEIGHT, scale),
                focusable: true,
            });
        }
    }

    (
        (logical_w * scale).round(),
        (logical_h * scale).round(),
        rects,
    )
}

/// The Record tab's confirm card (logical units), centred in a `logical_w` × `logical_h` switcher.
pub fn record_confirm_card_rect(logical_w: f32, logical_h: f32) -> RectF {
    RectF {
        x: ((logical_w - RECORD_CONFIRM_W) * 0.5).max(0.0),
        y: ((logical_h - RECORD_CONFIRM_H) * 0.5).max(0.0),
        width: RECORD_CONFIRM_W,
        height: RECORD_CONFIRM_H,
    }
}

/// Computes `(width_px, height_px, preview_rect_px)` for the Live PiP Flyout at DPI `scale`.
pub fn compute_pip_layout(scale: f32) -> (f32, f32, RectF) {
    let scale = normalize_scale(scale);
    let w = (256.0 * scale).round();
    let h = (175.0 * scale).round();
    let preview = snap_rect(8.0, 8.0, 240.0, 135.0, scale);
    (w, h, preview)
}

/// Computes `(width_px, height_px, image_rect_px, caption_rect_px)` for the switcher's preview
/// flyout at DPI `scale`, at its full 320×180 image size.
pub fn compute_preview_flyout_layout(scale: f32) -> (f32, f32, RectF, RectF) {
    preview_flyout_layout_with_image(PREVIEW_IMAGE_W, scale)
}

/// [`compute_preview_flyout_layout`] for a 16:9 image `image_w` logical px wide; padding and
/// caption keep their size.
fn preview_flyout_layout_with_image(image_w: f32, scale: f32) -> (f32, f32, RectF, RectF) {
    let scale = normalize_scale(scale);
    let image_h = image_w * 9.0 / 16.0;
    let w_l = PREVIEW_PAD * 2.0 + image_w;
    let h_l = PREVIEW_PAD * 2.0 + image_h + PREVIEW_CAPTION_H;
    let image = snap_rect(PREVIEW_PAD, PREVIEW_PAD, image_w, image_h, scale);
    let caption = snap_rect(
        PREVIEW_PAD,
        PREVIEW_PAD + image_h,
        image_w,
        PREVIEW_CAPTION_H,
        scale,
    );
    ((w_l * scale).round(), (h_l * scale).round(), image, caption)
}

/// Logical width of the smallest preview image (192×108) before the flyout is not shown.
/// 1280 logical px (1920×1080 at 150 %) leaves room for a 236-wide image.
pub const PREVIEW_IMAGE_MIN_W: f32 = 192.0;

/// Where the switcher's preview flyout goes and what is inside it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PreviewFlyoutPlacement {
    /// Window rect in screen px.
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    /// Image and caption boxes in the flyout's client px.
    pub image: RectF,
    pub caption: RectF,
}

/// Places the preview flyout beside the switcher `anchor` (`(left, top, right, bottom)`,
/// screen px) for the row centred at `row_mid_y`, never over the switcher: full size on
/// the right, else the left; when neither side has room, shrunk (16:9, whole logical px) to
/// the larger side; `None` when not even a 192×108 image fits.
pub fn fit_preview_flyout(
    anchor: (i32, i32, i32, i32),
    row_mid_y: i32,
    work: (i32, i32, i32, i32),
    scale: f32,
) -> Option<PreviewFlyoutPlacement> {
    let scale = normalize_scale(scale);
    let gap = (PREVIEW_GAP * scale).round() as i32;
    let room = (work.2 - anchor.2).max(anchor.0 - work.0) - gap;
    let fits = |w: i32| w <= room;
    // The widest whole-px image whose window fits the room (rounding can cost a pixel).
    let mut image_w = (room as f32 / scale - 2.0 * PREVIEW_PAD).floor();
    image_w = image_w.min(PREVIEW_IMAGE_W);
    loop {
        if image_w < PREVIEW_IMAGE_MIN_W {
            return None;
        }
        let (wf, hf, image, caption) = preview_flyout_layout_with_image(image_w, scale);
        let (w, h) = (wf as i32, hf as i32);
        if fits(w) {
            let (x, y) = place_preview_flyout(anchor, row_mid_y, (w, h), work, gap);
            return Some(PreviewFlyoutPlacement {
                x,
                y,
                w,
                h,
                image,
                caption,
            });
        }
        image_w -= 1.0;
    }
}

/// Places the preview flyout of `size` next to the switcher `anchor` (all rects are
/// `(left, top, right, bottom)` in screen px): right of it when it fits in `work`, else left,
/// vertically centred on `row_mid_y`, and always clamped into `work`.
pub fn place_preview_flyout(
    anchor: (i32, i32, i32, i32),
    row_mid_y: i32,
    size: (i32, i32),
    work: (i32, i32, i32, i32),
    gap: i32,
) -> (i32, i32) {
    let (w, h) = size;
    let x = if anchor.2 + gap + w <= work.2 {
        anchor.2 + gap
    } else {
        anchor.0 - gap - w
    };
    let x = x.min(work.2 - w).max(work.0);
    let y = (row_mid_y - h / 2).min(work.3 - h).max(work.1);
    (x, y)
}

/// Returns the interactive `Target` containing `(x, y)` using half-open `[x, x + w) × [y, y + h)` bounds.
pub fn hit_test(rects: &[LayoutRect], x: f32, y: f32) -> Option<Target> {
    if !x.is_finite() || !y.is_finite() {
        return None;
    }
    rects
        .iter()
        .rev()
        .find(|lr| {
            lr.rect.width > 0.0
                && lr.rect.height > 0.0
                && x >= lr.rect.x
                && x < lr.rect.x + lr.rect.width
                && y >= lr.rect.y
                && y < lr.rect.y + lr.rect.height
        })
        .map(|lr| lr.target)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ControlCenterTab, DialogState};
    use core_domain::{LiveLayout, SlotFeed, SlotId, SlotState, StageState, WindowId};

    fn assert_no_overlaps(rects: &[LayoutRect], bounds_w: f32, bounds_h: f32, ctx: &str) {
        assert!(!rects.is_empty(), "{ctx}: expected non-empty layout");
        for (i, a) in rects.iter().enumerate() {
            assert!(
                a.rect.width > 0.0 && a.rect.height > 0.0,
                "{ctx}: non-positive rect at {i}: {:?}",
                a
            );
            assert!(
                a.rect.x >= 0.0
                    && a.rect.y >= 0.0
                    && a.rect.x + a.rect.width <= bounds_w + 0.01
                    && a.rect.y + a.rect.height <= bounds_h + 0.01,
                "{ctx}: rect {:?} overflows ({bounds_w}x{bounds_h})",
                a
            );
            for b in rects.iter().skip(i + 1) {
                let overlap_x =
                    a.rect.x < b.rect.x + b.rect.width && a.rect.x + a.rect.width > b.rect.x;
                let overlap_y =
                    a.rect.y < b.rect.y + b.rect.height && a.rect.y + a.rect.height > b.rect.y;
                assert!(
                    !(overlap_x && overlap_y),
                    "{ctx}: overlapping targets {:?} and {:?}",
                    a,
                    b
                );
            }
        }
    }

    #[test]
    fn control_center_pill_and_switcher_have_no_overlapping_targets_across_dpis() {
        let mut m = UiModel::new_for_test();
        m.teams_enabled = true;

        for scale in [1.0f32, 1.25, 1.5, 2.0] {
            for tab in [
                ControlCenterTab::Present,
                ControlCenterTab::Privacy,
                ControlCenterTab::Hotkeys,
                ControlCenterTab::Display,
                ControlCenterTab::Settings,
            ] {
                let mut mt = m.clone();
                mt.tab = tab;
                let w = 960.0 * scale;
                let h = 640.0 * scale;
                let rects = compute_control_center_layout(&mt, w, h, scale);
                assert_no_overlaps(&rects, w, h, &format!("tab={tab:?} scale={scale}"));

                assert!(!rects.iter().any(|r| r.target == Target::NavToggle));
                let nav_present = rects
                    .iter()
                    .find(|r| r.target == Target::NavItem(ControlCenterTab::Present))
                    .unwrap();
                assert!((nav_present.rect.width - 142.0 * scale).abs() <= 1.0);
            }

            // The real window is exactly as wide as the bar.
            let narrow_w = control_center_logical_width(&m) * scale;
            let narrow_h = 640.0 * scale;
            let narrow_rects = compute_control_center_layout(&m, narrow_w, narrow_h, scale);
            assert_no_overlaps(
                &narrow_rects,
                narrow_w,
                narrow_h,
                &format!("narrow scale={scale}"),
            );
            let narrow_nav = narrow_rects
                .iter()
                .find(|r| r.target == Target::NavItem(ControlCenterTab::Present))
                .unwrap();
            assert!((narrow_nav.rect.width - 142.0 * scale).abs() <= 1.0);

            // Privacy manage subview (with scrolling) & Dialog overlay.
            let mut m_manage = m.clone();
            m_manage.tab = ControlCenterTab::Privacy;
            m_manage.privacy_manage_open = true;
            m_manage.scroll_y = 90.0 * scale;
            let manage_rects =
                compute_control_center_layout(&m_manage, 960.0 * scale, 640.0 * scale, scale);
            assert_no_overlaps(
                &manage_rects,
                960.0 * scale,
                640.0 * scale,
                &format!("privacy-manage scale={scale}"),
            );

            let mut m_dlg = m.clone();
            m_dlg.dialog = DialogState::CloseTeamsConfirm;
            let dlg_rects =
                compute_control_center_layout(&m_dlg, 960.0 * scale, 640.0 * scale, scale);
            assert_no_overlaps(
                &dlg_rects,
                960.0 * scale,
                640.0 * scale,
                &format!("dialog scale={scale}"),
            );

            // Floating Pill (normal and AutoShielded).
            let (pw, ph, pill_rects) = compute_pill_layout(&m, scale);
            assert_no_overlaps(&pill_rects, pw, ph, &format!("pill scale={scale}"));
            assert!(pill_rects.iter().any(|r| r.target == Target::PillPin));
            assert!(pill_rects.iter().any(|r| r.target == Target::PillStatusDot));

            let mut m_shield = m.clone();
            m_shield.stage_state = StageState::AutoShielded {
                previous: LiveLayout::Single(SlotState {
                    hwnd: WindowId(1),
                    process_name: "chrome.exe".into(),
                    title: "Gmail".into(),
                    feed: SlotFeed::Live,
                }),
                slot: SlotId::A,
                rule_id: core_domain::RuleId::TitleRegex(0),
                rule_label: "Gmail".into(),
            };
            let (pw2, ph2, pill_shield) = compute_pill_layout(&m_shield, scale);
            assert_no_overlaps(
                &pill_shield,
                pw2,
                ph2,
                &format!("pill-shield scale={scale}"),
            );

            // Quick Switcher (collapsed & expanded blocked section).
            let (sw, sh, sw_rects) = compute_switcher_layout(&m, scale);
            assert_no_overlaps(&sw_rects, sw, sh, &format!("switcher scale={scale}"));

            let mut m_sw_blk = m.clone();
            m_sw_blk.config.privacy.switcher_show_blocked = true;
            let (sw2, sh2, sw_blk_rects) = compute_switcher_layout(&m_sw_blk, scale);
            assert_no_overlaps(
                &sw_blk_rects,
                sw2,
                sh2,
                &format!("switcher-blk scale={scale}"),
            );

            // PiP flyout.
            let (pip_w, pip_h, pip_preview) = compute_pip_layout(scale);
            assert!(pip_preview.x >= 0.0 && pip_preview.y >= 0.0);
            assert!(pip_preview.x + pip_preview.width <= pip_w);
            assert!(pip_preview.y + pip_preview.height <= pip_h);
        }
    }

    #[test]
    fn compact_bar_has_the_header_buttons_in_less_room() {
        let m = UiModel::new_for_test();
        let scale = 1.25;
        let (bar_w, bar_h, bar) = compute_pill_layout(&m, scale);
        let cc_w = control_center_logical_width(&m) * scale;
        let rects = compute_control_center_layout(&m, cc_w, 640.0 * scale, scale);
        // Same controls, same order, in the compact bar and the expanded header.
        let order = |rs: &[LayoutRect]| {
            let mut v: Vec<_> = rs
                .iter()
                .filter(|r| r.rect.y < TITLEBAR_HEIGHT * scale)
                .map(|r| (r.rect.x, r.target))
                .collect();
            v.sort_by(|a, b| a.0.total_cmp(&b.0));
            v.into_iter().map(|(_, t)| t).collect::<Vec<_>>()
        };
        assert_eq!(order(&bar), order(&rects));
        assert!(bar_w < cc_w * 0.7, "the bar is compact: {bar_w} vs {cc_w}");
        assert!(bar_h < TITLEBAR_HEIGHT * scale);
        for r in &bar {
            assert!(
                r.rect.y >= 0.0 && r.rect.y + r.rect.height <= bar_h,
                "{:?}",
                r.target
            );
        }
        // "—" then "✕" end both forms; no title-bar buttons are left.
        let collapse = rect_of(&bar, Target::PillCollapse);
        let close = rect_of(&bar, Target::Close);
        assert!(close.x > collapse.x + collapse.width - 0.5);
        assert!(close.x + close.width <= bar_w);
        assert!(!rects
            .iter()
            .any(|r| matches!(r.target, Target::Minimize | Target::Maximize)));
        // The grip at the start is empty space in both forms: it drags the window.
        assert_eq!(hit_test(&bar, 8.0 * scale, bar_h / 2.0), None);
        assert_eq!(hit_test(&rects, 8.0 * scale, 22.0 * scale), None);
    }

    #[test]
    fn expanded_window_grows_with_the_bar() {
        let mut m = UiModel::new_for_test();
        let plain = control_center_logical_width(&m);
        m.stage_state = StageState::AutoShielded {
            previous: LiveLayout::Single(SlotState {
                hwnd: WindowId(1),
                process_name: "chrome.exe".into(),
                title: "Gmail".into(),
                feed: SlotFeed::Live,
            }),
            slot: SlotId::A,
            rule_id: core_domain::RuleId::TitleRegex(0),
            rule_label: "Gmail".into(),
        };
        assert!(
            control_center_logical_width(&m) > plain,
            "Resume button widens both"
        );
    }

    fn rect_of(rects: &[LayoutRect], target: Target) -> RectF {
        rects
            .iter()
            .find(|r| r.target == target)
            .unwrap_or_else(|| panic!("missing rect for {target:?}"))
            .rect
    }

    #[test]
    fn every_safe_row_gets_quick_hide_between_row_and_pin() {
        let mut m = UiModel::new_for_test();
        // A session-unlocked row is laid out like any other.
        m.activate_target(Target::SwitcherUnlockBlocked(0));
        let rows = m.filtered_safe_windows().len().min(9);
        assert!(rows >= 2);
        for scale in [1.0_f32, 1.5, 2.0] {
            let (_, _, rects) = compute_switcher_layout(&m, scale);
            let order: Vec<Target> = rects.iter().map(|r| r.target).collect();
            for row in 0..rows {
                let select = rect_of(&rects, Target::SwitcherSelectSafe(row));
                let hide = rect_of(&rects, Target::SwitcherQuickHide(row));
                let pin = rect_of(&rects, Target::SwitcherTogglePin(row));
                assert!(select.x + select.width <= hide.x);
                assert!(hide.x + hide.width <= pin.x);
                let si = order
                    .iter()
                    .position(|t| *t == Target::SwitcherSelectSafe(row))
                    .unwrap();
                assert_eq!(order[si + 1], Target::SwitcherQuickHide(row));
                assert_eq!(order[si + 2], Target::SwitcherTogglePin(row));
            }
        }
    }

    #[test]
    fn switcher_pin_button_sits_left_of_split_without_overlap_at_all_dpis() {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let m = UiModel::new_for_test();
            let (_, _, rects) = compute_switcher_layout(&m, scale);
            let row = rect_of(&rects, Target::SwitcherSelectSafe(0));
            let pin = rect_of(&rects, Target::SwitcherTogglePin(0));
            let split = rect_of(&rects, Target::SwitcherSplitSafe(0));
            assert!(row.x + row.width <= pin.x);
            assert!(pin.x + pin.width <= split.x);
            let order: Vec<Target> = rects
                .iter()
                .filter(|r| r.focusable)
                .map(|r| r.target)
                .collect();
            let si = order
                .iter()
                .position(|t| *t == Target::SwitcherSelectSafe(0))
                .unwrap();
            assert_eq!(order[si + 1], Target::SwitcherQuickHide(0));
            assert_eq!(order[si + 2], Target::SwitcherTogglePin(0));
            assert_eq!(order[si + 3], Target::SwitcherSplitSafe(0));
        }
    }

    fn crowded(n: u64) -> UiModel {
        let mut m = UiModel::new_for_test();
        let mut entry = m.windows[0].clone();
        entry.is_active_primary = false;
        m.windows = (0..n)
            .map(|i| {
                entry.info.id = WindowId(1000 + i);
                entry.info.title = format!("Window {i}");
                entry.info.process_name = format!("app{i}.exe");
                entry.clone()
            })
            .collect();
        m
    }

    #[test]
    fn a_heading_parts_the_pinned_rows_from_the_rest() {
        for scale in [1.0f32, 2.0] {
            let gap = |m: &UiModel| {
                let (_, _, rects) = compute_switcher_layout(m, scale);
                let r0 = rect_of(&rects, Target::SwitcherSelectSafe(0));
                let r1 = rect_of(&rects, Target::SwitcherSelectSafe(1));
                (r1.y - (r0.y + r0.height)) / scale
            };
            let none = UiModel::new_for_test();
            assert!(gap(&none).abs() < 1.0);
            assert_eq!(switcher_plan(&none).heading, SwitcherHeading::Open);

            let mut mixed = UiModel::new_for_test();
            mixed.toggle_pin(WindowId(102));
            assert_eq!(mixed.visible_pinned_count(), 1);
            assert!((gap(&mixed) - SWITCHER_GROUP_H).abs() < 1.0);
            assert_eq!(switcher_plan(&mixed).heading, SwitcherHeading::Pinned);

            let mut all = UiModel::new_for_test();
            all.toggle_pin(WindowId(101));
            all.toggle_pin(WindowId(102));
            assert!(gap(&all).abs() < 1.0);
        }
    }

    #[test]
    fn every_window_is_reached_by_scrolling_and_only_the_list_moves() {
        for scale in [1.0f32, 1.25, 2.0] {
            let mut m = crowded(40);
            let (_, h, top) = compute_switcher_layout(&m, scale);
            let first = rect_of(&top, Target::SwitcherSelectSafe(0));
            assert!((first.height - SWITCHER_ROW_H * scale).abs() <= 1.0);
            assert_eq!(rect_of(&top, Target::SwitcherSelectSafe(39)).height, 0.0);

            m.scroll_switcher(1.0e6);
            let plan = switcher_plan(&m);
            assert_eq!(plan.scroll, plan.max_scroll());
            let (_, h2, end) = compute_switcher_layout(&m, scale);
            let last = rect_of(&end, Target::SwitcherSelectSafe(39));
            assert!((last.height - SWITCHER_ROW_H * scale).abs() <= 1.0);
            assert_eq!(rect_of(&end, Target::SwitcherSelectSafe(0)).height, 0.0);
            assert_eq!(h, h2);
            for t in [
                Target::SwitcherSearchInput,
                Target::SwitcherHdmi,
                Target::SwitcherChangeShortcut,
                Target::PillStatusDot,
                Target::Close,
            ] {
                assert_eq!(rect_of(&top, t), rect_of(&end, t), "{t:?} moved");
            }
            // A row scrolled away is not clicked through what is above the list.
            let search = rect_of(&end, Target::SwitcherSearchInput);
            assert_eq!(
                hit_test(&end, search.x + 40.0, search.y + search.height * 0.5),
                Some(Target::SwitcherSearchInput)
            );
        }
    }

    #[test]
    fn the_heading_above_the_list_follows_the_scroll() {
        let mut m = crowded(20);
        m.toggle_pin(WindowId(1000));
        m.toggle_pin(WindowId(1001));
        let at = |m: &mut UiModel, y: f32| {
            m.switcher_scroll = y;
            switcher_plan(m).heading
        };
        assert_eq!(at(&mut m, 0.0), SwitcherHeading::Pinned);
        assert_eq!(at(&mut m, SWITCHER_ROW_H), SwitcherHeading::Pinned);
        assert_eq!(at(&mut m, 2.0 * SWITCHER_ROW_H), SwitcherHeading::Open);
    }

    #[test]
    fn the_switcher_keeps_its_size_while_searching() {
        let mut m = crowded(12);
        let (_, h, _) = compute_switcher_layout(&m, 1.5);
        m.switcher_search.value = "Window 7".into();
        assert_eq!(m.filtered_safe_windows().len(), 1);
        assert_eq!(compute_switcher_layout(&m, 1.5).1, h);
        m.switcher_search.value = "nothing like this".into();
        assert_eq!(compute_switcher_layout(&m, 1.5).1, h);
    }

    #[test]
    fn a_search_lists_private_matches_even_with_their_section_closed() {
        let mut m = UiModel::new_for_test();
        m.config.privacy.switcher_show_blocked = false;
        let unlock = |m: &UiModel| {
            compute_switcher_layout(m, 1.0)
                .2
                .iter()
                .any(|r| matches!(r.target, Target::SwitcherUnlockBlocked(_)))
        };
        assert!(!unlock(&m));
        m.switcher_search.value = m.filtered_blocked_windows()[0].info.title.clone();
        assert!(unlock(&m));
    }

    #[test]
    fn a_small_screen_shrinks_the_list_and_nothing_else() {
        let mut m = crowded(40);
        let full = switcher_plan(&m);
        m.switcher_max_h = Some(500.0);
        let small = switcher_plan(&m);
        assert!((small.logical_h - 500.0).abs() < 0.01);
        assert_eq!(full.logical_h - full.list_h, small.logical_h - small.list_h);
        for r in compute_switcher_layout(&m, 1.0).2 {
            assert!(r.rect.y + r.rect.height <= 500.0, "{:?}", r.target);
        }
    }

    #[test]
    fn the_bar_row_is_the_bar_stretched_at_the_end_it_opened_from() {
        for scale in [1.0f32, 1.25, 1.5, 2.0] {
            let mut m = UiModel::new_for_test();
            let (bar_w, bar_h, bar) = compute_pill_layout(&m, scale);
            for up in [false, true] {
                m.switcher_bar_bottom = up;
                let (w, h, rects) = compute_switcher_layout(&m, scale);
                let top = if up { h - bar_h } else { 0.0 };
                assert_no_overlaps(&rects, w, h, &format!("bar up={up} x{scale}"));
                for b in &bar {
                    let r = rect_of(&rects, b.target);
                    assert!((r.y - top - b.rect.y).abs() <= 1.0, "{:?} {up}", b.target);
                    if b.target == Target::PillStatusDot {
                        assert_eq!(r.x, b.rect.x);
                    } else {
                        // Against the right edge, exactly as on the bar.
                        let (from_right, on_bar) = (w - r.x, bar_w - b.rect.x);
                        assert!((from_right - on_bar).abs() <= 1.5, "{:?}", b.target);
                    }
                }
                // The grip is empty space.
                assert_eq!(hit_test(&rects, 6.0 * scale, top + bar_h * 0.5), None);
            }
        }
    }

    #[test]
    fn switcher_header_tabs_and_toggles_have_no_overlaps_across_dpis() {
        use crate::model::{RecordUiStatus, SwitcherMode};

        let check_tabs = |rects: &[LayoutRect], scale: f32| {
            let tp = rect_of(rects, Target::SwitcherTabPresent);
            let tr = rect_of(rects, Target::SwitcherTabRecord);
            assert!((tp.x + tp.width - tr.x).abs() <= 1.0, "tabs touch");
            assert_eq!(tp.y, tr.y);
            let search = rect_of(rects, Target::SwitcherSearchInput);
            assert!(search.y >= tp.y + tp.height + SWITCHER_HINT_ROW_H * scale - 1.0);
        };
        // Present tab: each row is a button. Record tab: only the row's Record/Stop is.
        let assert_rows_focusable = |rects: &[LayoutRect], want: bool, ctx: &str| {
            let rows: Vec<&LayoutRect> = rects
                .iter()
                .filter(|r| matches!(r.target, Target::SwitcherSelectSafe(_)))
                .collect();
            assert!(!rows.is_empty(), "{ctx}: no rows");
            for r in rows {
                assert_eq!(r.focusable, want, "{ctx}: {:?}", r.target);
            }
        };

        for scale in [1.0f32, 1.25, 1.5, 2.0] {
            // Present mode: tabs on the left, HDMI/Meet on the right.
            let mut m_present = UiModel::new_for_test();
            m_present.switcher_mode = SwitcherMode::Present;
            let (pw, ph, prects) = compute_switcher_layout(&m_present, scale);
            assert_no_overlaps(&prects, pw, ph, &format!("present-header scale={scale}"));
            check_tabs(&prects, scale);
            assert_rows_focusable(&prects, true, &format!("present scale={scale}"));
            let tr = rect_of(&prects, Target::SwitcherTabRecord);
            let hdmi = rect_of(&prects, Target::SwitcherHdmi);
            let teams = rect_of(&prects, Target::SwitcherTeams);
            assert!(hdmi.x + hdmi.width < teams.x);
            assert!(tr.x + tr.width < hdmi.x);
            assert!(!prects.iter().any(|r| r.target == Target::SwitcherToggleMic));

            // Record mode when Idle.
            let mut m_rec_idle = UiModel::new_for_test();
            m_rec_idle.switcher_mode = SwitcherMode::Record;
            m_rec_idle.record_status = RecordUiStatus::Idle;
            let (sw, sh, rects) = compute_switcher_layout(&m_rec_idle, scale);
            assert_no_overlaps(&rects, sw, sh, &format!("record-idle scale={scale}"));
            check_tabs(&rects, scale);
            assert_rows_focusable(&rects, false, &format!("record-idle scale={scale}"));

            let tr = rect_of(&rects, Target::SwitcherTabRecord);
            let mic = rect_of(&rects, Target::SwitcherToggleMic);
            assert!(tr.x + tr.width < mic.x);
            assert!(!rects
                .iter()
                .any(|r| r.target == Target::SwitcherHeaderStopRecord));
            assert!(!rects
                .iter()
                .any(|r| matches!(r.target, Target::SwitcherSplitSafe(_))));

            let safe_len = m_rec_idle.filtered_safe_windows().len().min(9);
            for i in 0..safe_len {
                let row = rect_of(&rects, Target::SwitcherSelectSafe(i));
                let hide = rect_of(&rects, Target::SwitcherQuickHide(i));
                let pin = rect_of(&rects, Target::SwitcherTogglePin(i));
                let rec = rect_of(&rects, Target::SwitcherRecordSafe(i));
                assert!(row.x + row.width <= hide.x);
                assert!(hide.x + hide.width <= pin.x);
                assert!(pin.x + pin.width <= rec.x);
            }

            // Record mode while actively recording and while auto-paused for privacy.
            for status in [
                RecordUiStatus::Recording {
                    hwnd: WindowId(101),
                    title: "Bao_cao_Q4.xlsx - Excel".to_string(),
                    elapsed_ms: 125_000,
                },
                RecordUiStatus::AutoPausedPrivacy {
                    hwnd: WindowId(101),
                    title: "Zalo".to_string(),
                    elapsed_ms: 3_665_000,
                    rule_label: "zalo.exe".to_string(),
                },
            ] {
                let mut m_rec_active = UiModel::new_for_test();
                m_rec_active.switcher_mode = SwitcherMode::Record;
                m_rec_active.record_status = status;
                let (aw, ah, arects) = compute_switcher_layout(&m_rec_active, scale);
                assert_no_overlaps(&arects, aw, ah, &format!("record-active scale={scale}"));
                check_tabs(&arects, scale);
                assert_rows_focusable(&arects, false, &format!("record-active scale={scale}"));

                let tr_a = rect_of(&arects, Target::SwitcherTabRecord);
                let stop_a = rect_of(&arects, Target::SwitcherHeaderStopRecord);
                let mic_a = rect_of(&arects, Target::SwitcherToggleMic);
                assert!(tr_a.x + tr_a.width < stop_a.x);
                assert!(stop_a.x + stop_a.width < mic_a.x);
                assert!(arects
                    .iter()
                    .any(|r| r.target == Target::SwitcherRecordSafe(0)));
                // The mic stays usable while recording.
                assert!(arects
                    .iter()
                    .any(|r| r.target == Target::SwitcherToggleMic && r.focusable));
            }

            // While the file is saving the mic toggle is shown but inert.
            let mut m_saving = UiModel::new_for_test();
            m_saving.switcher_mode = SwitcherMode::Record;
            m_saving.record_status = RecordUiStatus::Finalizing;
            let (_, _, frects) = compute_switcher_layout(&m_saving, scale);
            assert!(frects
                .iter()
                .any(|r| r.target == Target::SwitcherToggleMic && !r.focusable));
        }
    }

    #[test]
    fn pill_and_header_keep_exact_parity_across_recording_paused_finalizing_and_saved_states() {
        use crate::model::RecordUiStatus;
        use std::path::PathBuf;

        let order = |rs: &[LayoutRect], scale: f32| {
            let mut v: Vec<_> = rs
                .iter()
                .filter(|r| r.rect.y < TITLEBAR_HEIGHT * scale)
                .map(|r| (r.rect.x, r.target))
                .collect();
            v.sort_by(|a, b| a.0.total_cmp(&b.0));
            v.into_iter().map(|(_, t)| t).collect::<Vec<_>>()
        };

        // Pre-recording Idle baseline widths (0 px delta requirement).
        let idle_model = UiModel::new_for_test();
        let (idle_pw, _, _) = compute_pill_layout(&idle_model, 1.0);
        assert_eq!(
            idle_pw, 355.0,
            "Idle pill width must stay 355.0 (0 px delta)"
        );
        assert_eq!(
            control_center_logical_width(&idle_model),
            627.0,
            "Idle Control Center logical width must stay 627.0 (0 px delta)"
        );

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

        for scale in [1.0f32, 1.25, 1.5, 2.0] {
            for shield in [false, true] {
                for status in &statuses {
                    let mut m = UiModel::new_for_test();
                    if shield {
                        m.stage_state = StageState::AutoShielded {
                            previous: LiveLayout::Single(SlotState {
                                hwnd: WindowId(102),
                                process_name: "chrome.exe".to_string(),
                                title: "Gmail".to_string(),
                                feed: SlotFeed::Live,
                            }),
                            slot: SlotId::A,
                            rule_id: core_domain::RuleId::TitleRegex(0),
                            rule_label: "Gmail".to_string(),
                        };
                    }
                    m.record_status = status.clone();

                    let (bar_w, bar_h, bar_rects) = compute_pill_layout(&m, scale);
                    assert_no_overlaps(
                        &bar_rects,
                        bar_w,
                        bar_h,
                        &format!("pill shield={shield} status={status:?} scale={scale}"),
                    );

                    let cc_w = control_center_logical_width(&m) * scale;
                    let cc_h = 640.0 * scale;
                    let cc_rects = compute_control_center_layout(&m, cc_w, cc_h, scale);
                    assert_no_overlaps(
                        &cc_rects,
                        cc_w,
                        cc_h,
                        &format!("cc shield={shield} status={status:?} scale={scale}"),
                    );

                    let bar_order = order(&bar_rects, scale);
                    let cc_order = order(&cc_rects, scale);
                    assert_eq!(
                        bar_order, cc_order,
                        "pill_row order parity failed for shield={shield} status={status:?}"
                    );

                    match status {
                        RecordUiStatus::Idle => {
                            assert!(!bar_order.contains(&Target::PillRecordChip));
                            assert!(!bar_order.contains(&Target::PillRecordPause));
                            assert!(!bar_order.contains(&Target::PillRecordMic));
                            assert!(!bar_order.contains(&Target::PillRecordStop));
                        }
                        RecordUiStatus::Recording { .. }
                        | RecordUiStatus::AutoPausedPrivacy { .. }
                        | RecordUiStatus::Finalizing => {
                            let chip_idx = bar_order
                                .iter()
                                .position(|t| *t == Target::PillRecordChip)
                                .expect("PillRecordChip");
                            let pause_idx = bar_order
                                .iter()
                                .position(|t| *t == Target::PillRecordPause)
                                .expect("PillRecordPause");
                            let mic_idx = bar_order
                                .iter()
                                .position(|t| *t == Target::PillRecordMic)
                                .expect("PillRecordMic");
                            let stop_idx = bar_order
                                .iter()
                                .position(|t| *t == Target::PillRecordStop)
                                .expect("PillRecordStop");
                            let pin_idx = bar_order
                                .iter()
                                .position(|t| *t == Target::PillPin)
                                .expect("PillPin");
                            // [● 03:25] [⏸] [mic] [■], then the window buttons.
                            assert_eq!(pause_idx, chip_idx + 1);
                            assert_eq!(mic_idx, pause_idx + 1);
                            assert_eq!(stop_idx, mic_idx + 1);
                            assert_eq!(pin_idx, stop_idx + 1);
                            // The mic button is a stop-sized square, inert while saving.
                            let finalizing = matches!(status, RecordUiStatus::Finalizing);
                            for rs in [&bar_rects, &cc_rects] {
                                let mic = rs
                                    .iter()
                                    .find(|r| r.target == Target::PillRecordMic)
                                    .expect("PillRecordMic rect");
                                let stop = rect_of(rs, Target::PillRecordStop);
                                let pause = rs
                                    .iter()
                                    .find(|r| r.target == Target::PillRecordPause)
                                    .expect("PillRecordPause rect");
                                assert_eq!(pause.focusable, !finalizing, "{status:?} x{scale}");
                                assert!((pause.rect.width - mic.rect.width).abs() < 0.01);
                                assert_eq!(mic.focusable, !finalizing, "{status:?} x{scale}");
                                assert!((mic.rect.width - stop.width).abs() < 0.01);
                                assert!((mic.rect.height - stop.height).abs() < 0.01);
                            }
                        }
                        RecordUiStatus::Saved { .. } => {
                            // "Saved" lives in the Record tab now: the bar looks like Idle.
                            let mut idle = m.clone();
                            idle.record_status = RecordUiStatus::Idle;
                            let (idle_w, idle_h, idle_rects) = compute_pill_layout(&idle, scale);
                            assert_eq!((bar_w, bar_h), (idle_w, idle_h), "x{scale}");
                            assert_eq!(bar_rects, idle_rects, "x{scale}");
                            assert_eq!(
                                control_center_logical_width(&m),
                                control_center_logical_width(&idle)
                            );
                        }
                    }
                }
            }
        }
    }

    fn recording_status() -> RecordUiStatus {
        RecordUiStatus::Recording {
            hwnd: WindowId(101),
            title: "Bao_cao_Q4.xlsx - Excel".to_string(),
            elapsed_ms: 83_000,
        }
    }

    fn inside(r: RectF, w: f32, h: f32) -> bool {
        r.x >= 0.0 && r.y >= 0.0 && r.x + r.width <= w + 0.01 && r.y + r.height <= h + 0.01
    }

    #[test]
    fn confirm_card_is_centred_modal_and_only_its_buttons_are_focusable() {
        use crate::model::RecordConfirm;
        for confirm in [
            RecordConfirm::Stop,
            RecordConfirm::Replace {
                hwnd: WindowId(102),
                process_name: "chrome.exe".to_string(),
                title: "Google Slides".to_string(),
            },
        ] {
            for scale in [1.0f32, 1.25, 1.5, 2.0] {
                let mut m = UiModel::new_for_test();
                m.switcher_mode = SwitcherMode::Record;
                m.record_status = recording_status();
                m.config.privacy.switcher_show_blocked = true;
                let (_, plain_h, plain) = compute_switcher_layout(&m, scale);
                m.record_confirm = Some(confirm.clone());
                let (w, h, rects) = compute_switcher_layout(&m, scale);
                assert_eq!(h, plain_h, "the card does not resize the switcher");
                let yes = rect_of(&rects, Target::RecordConfirmYes);
                let no = rect_of(&rects, Target::RecordConfirmNo);
                assert!(inside(yes, w, h) && inside(no, w, h), "x{scale}");
                assert!(yes.x + yes.width <= no.x, "yes left of no, x{scale}");
                assert!((yes.y - no.y).abs() < 0.5 && (yes.height - no.height).abs() < 0.5);
                // The pair is centred in the switcher.
                let mid = (yes.x + no.x + no.width) * 0.5;
                assert!(
                    (mid - w * 0.5).abs() <= 1.5,
                    "centred: {mid} vs {w} x{scale}"
                );
                let card = record_confirm_card_rect(w / scale, h / scale);
                let card_px = snap_rect(card.x, card.y, card.width, card.height, scale);
                assert!(inside(card_px, w, h));
                assert!((card_px.x + card_px.width * 0.5 - w * 0.5).abs() <= 1.5);
                assert!((card_px.y + card_px.height * 0.5 - h * 0.5).abs() <= 1.5);
                for b in [yes, no] {
                    assert!(b.x >= card_px.x && b.x + b.width <= card_px.x + card_px.width);
                    assert!(b.y >= card_px.y && b.y + b.height <= card_px.y + card_px.height);
                }
                // Modal: the two buttons are the only focusable rects, and they sit on top.
                for r in &rects {
                    let card_button =
                        matches!(r.target, Target::RecordConfirmYes | Target::RecordConfirmNo);
                    assert_eq!(r.focusable, card_button, "{:?} x{scale}", r.target);
                }
                let cx = yes.x + yes.width * 0.5;
                let cy = yes.y + yes.height * 0.5;
                assert_eq!(hit_test(&rects, cx, cy), Some(Target::RecordConfirmYes));
                // Everything behind keeps its place (painted dimmed under the card).
                // The card body is a non-focusable rect under the buttons.
                assert_eq!(rects.len(), plain.len() + 3);
                let body = rects
                    .iter()
                    .find(|r| r.target == Target::RecordConfirmCard)
                    .expect("card body rect");
                assert!(!body.focusable);
                assert_eq!(body.rect, card_px);
                let (bx, by) = (card_px.x + 20.0 * scale, card_px.y + 20.0 * scale);
                assert_eq!(hit_test(&rects, bx, by), Some(Target::RecordConfirmCard));
            }
        }
        // No card: no card buttons.
        let mut m = UiModel::new_for_test();
        m.switcher_mode = SwitcherMode::Record;
        m.record_status = recording_status();
        let (_, _, rects) = compute_switcher_layout(&m, 1.0);
        assert!(!rects.iter().any(|r| matches!(
            r.target,
            Target::RecordConfirmYes | Target::RecordConfirmNo | Target::RecordConfirmCard
        )));
    }

    #[test]
    fn record_header_has_the_chain_toggle_beside_the_mic() {
        for scale in [1.0f32, 1.25, 1.5, 2.0] {
            for status in [
                RecordUiStatus::Idle,
                recording_status(),
                RecordUiStatus::AutoPausedPrivacy {
                    hwnd: WindowId(101),
                    title: "Zalo".to_string(),
                    elapsed_ms: 3_665_000,
                    rule_label: "zalo.exe".to_string(),
                },
                RecordUiStatus::Finalizing,
                RecordUiStatus::Saved {
                    path: std::path::PathBuf::from(r"C:\v\demo.mp4"),
                },
            ] {
                let mut m = UiModel::new_for_test();
                m.switcher_mode = SwitcherMode::Record;
                m.record_status = status.clone();
                let (w, h, rects) = compute_switcher_layout(&m, scale);
                assert_no_overlaps(&rects, w, h, &format!("chain {status:?} x{scale}"));
                let mic = rect_of(&rects, Target::SwitcherToggleMic);
                let chain = rects
                    .iter()
                    .find(|r| r.target == Target::SwitcherToggleChain)
                    .unwrap_or_else(|| panic!("no chain toggle {status:?} x{scale}"));
                assert!(inside(chain.rect, w, h));
                assert!((chain.rect.y - mic.y).abs() < 0.5);
                assert!((chain.rect.height - mic.height).abs() < 0.5);
                // [■ Stop] [Mic] [Chain], right-aligned; the chain toggle right next to the mic.
                assert!(mic.x + mic.width <= chain.rect.x);
                assert!(chain.rect.x - (mic.x + mic.width) <= 8.0 * scale);
                let tab = rect_of(&rects, Target::SwitcherTabRecord);
                assert!(tab.x + tab.width < mic.x);
                if let Some(stop) = rects
                    .iter()
                    .find(|r| r.target == Target::SwitcherHeaderStopRecord)
                {
                    assert!(tab.x + tab.width < stop.rect.x);
                    assert!(stop.rect.x + stop.rect.width <= mic.x);
                }
                let finalizing = matches!(status, RecordUiStatus::Finalizing);
                assert_eq!(chain.focusable, !finalizing, "{status:?}");
            }
        }
        // Present tab: no chain toggle.
        let m = UiModel::new_for_test();
        let (_, _, rects) = compute_switcher_layout(&m, 1.0);
        assert!(!rects
            .iter()
            .any(|r| r.target == Target::SwitcherToggleChain));
    }

    #[test]
    fn saved_line_has_an_open_folder_button_until_the_next_recording() {
        use std::path::PathBuf;
        let path = PathBuf::from(r"C:\Users\Demo\Videos\ShareStage\excel_2026-12-19.mp4");
        for scale in [1.0f32, 1.25, 1.5, 2.0] {
            for status in [
                RecordUiStatus::Idle,
                RecordUiStatus::Saved { path: path.clone() },
            ] {
                let mut m = UiModel::new_for_test();
                m.switcher_mode = SwitcherMode::Record;
                m.record_status = status;
                m.last_saved_path = Some(path.clone());
                let (w, h, rects) = compute_switcher_layout(&m, scale);
                assert_no_overlaps(&rects, w, h, &format!("saved x{scale}"));
                let open = rects
                    .iter()
                    .find(|r| r.target == Target::SwitcherOpenSavedFolder)
                    .unwrap_or_else(|| panic!("no Open folder x{scale}"));
                assert!(open.focusable);
                assert!(inside(open.rect, w, h));
                // In the status line: below the header row, above the search box ...
                let mic = rect_of(&rects, Target::SwitcherToggleMic);
                let search = rect_of(&rects, Target::SwitcherSearchInput);
                assert!(
                    open.rect.y >= mic.y + mic.height + 4.0 * scale,
                    "clear of the header"
                );
                assert!(open.rect.y + open.rect.height <= search.y);
                // ... at its right end, leaving the left part for "✓ Saved · <file>".
                assert!((open.rect.x + open.rect.width - (search.x + search.width)).abs() <= 1.0);
                assert!(open.rect.x - search.x >= 360.0 * scale, "room for the text");
            }
            // Not before a save, and not while the next recording runs.
            let mut m = UiModel::new_for_test();
            m.switcher_mode = SwitcherMode::Record;
            let (_, _, rects) = compute_switcher_layout(&m, scale);
            assert!(!rects
                .iter()
                .any(|r| r.target == Target::SwitcherOpenSavedFolder));
            m.last_saved_path = Some(path.clone());
            for status in [recording_status(), RecordUiStatus::Finalizing] {
                m.record_status = status;
                let (_, _, rects) = compute_switcher_layout(&m, scale);
                assert!(!rects
                    .iter()
                    .any(|r| r.target == Target::SwitcherOpenSavedFolder));
            }
            // Only in the Record tab.
            m.record_status = RecordUiStatus::Idle;
            m.switcher_mode = SwitcherMode::Present;
            let (_, _, rects) = compute_switcher_layout(&m, scale);
            assert!(!rects
                .iter()
                .any(|r| r.target == Target::SwitcherOpenSavedFolder));
        }
    }

    #[test]
    fn settings_record_folder_card_and_eighth_hotkey_row_fit_without_overlap() {
        for scale in [1.0f32, 1.25, 1.5, 2.0] {
            let mut m = UiModel::new_for_test();
            m.tab = ControlCenterTab::Settings;
            let w = control_center_logical_width(&m) * scale;
            let h = 640.0 * scale;
            let max_scroll = compute_control_center_max_scroll(&m, w, h, scale);
            assert!(
                max_scroll > 0.0,
                "Settings with 7 cards at 640px tall must scroll cleanly (max_scroll={max_scroll})"
            );

            let rects_top = compute_control_center_layout(&m, w, h, scale);
            assert_no_overlaps(&rects_top, w, h, &format!("settings-top scale={scale}"));

            let lang = rect_of(&rects_top, Target::SettingsLanguage);
            let change = rect_of(&rects_top, Target::SettingsChangeRecordDir);
            let open = rect_of(&rects_top, Target::SettingsOpenRecordDir);
            let cfg = rect_of(&rects_top, Target::SettingsOpenConfig);
            assert!(change.y > lang.y + lang.height);
            assert!(change.x + change.width < open.x);
            assert!((change.y - open.y).abs() < 1.5);
            assert!(cfg.y > change.y + change.height);

            m.scroll_y = max_scroll;
            let rects_bot = compute_control_center_layout(&m, w, h, scale);
            assert_no_overlaps(&rects_bot, w, h, &format!("settings-bot scale={scale}"));
            let logs = rect_of(&rects_bot, Target::SettingsOpenLogs);
            assert!(logs.y + logs.height <= h + 0.01);

            // Hotkeys tab with 8 rows (including toggle_record at index 7).
            let mut mh = UiModel::new_for_test();
            mh.tab = ControlCenterTab::Hotkeys;
            mh.hotkey_conflicts = HOTKEY_ACTION_IDS
                .iter()
                .map(|id| (id.to_string(), "conflict".to_string()))
                .collect();
            let max_hk_scroll = compute_control_center_max_scroll(&mh, w, h, scale);
            assert!(max_hk_scroll > 0.0);
            mh.scroll_y = max_hk_scroll;
            let hk_rects = compute_control_center_layout(&mh, w, h, scale);
            assert_no_overlaps(&hk_rects, w, h, &format!("hotkeys-bot scale={scale}"));
            let row8 = rect_of(&hk_rects, Target::HotkeyRow(7));
            assert!(
                row8.y >= TITLEBAR_HEIGHT * scale - 0.5 && row8.y + row8.height <= h + 0.01,
                "8th hotkey row must be reachable and unclipped: {row8:?} vs {h}"
            );
        }
    }

    #[test]
    fn preview_flyout_is_336_by_220_with_a_320_by_180_image_at_1x() {
        let (w, h, image, caption) = compute_preview_flyout_layout(1.0);
        assert_eq!((w, h), (336.0, 220.0));
        assert_eq!(
            (image.x, image.y, image.width, image.height),
            (8.0, 8.0, 320.0, 180.0)
        );
        assert_eq!(
            (caption.x, caption.y, caption.width, caption.height),
            (8.0, 188.0, 320.0, 24.0)
        );
        let (w, h, image, _) = compute_preview_flyout_layout(1.5);
        assert_eq!((w, h), (504.0, 330.0));
        assert_eq!((image.width, image.height), (480.0, 270.0));
    }

    #[test]
    fn preview_flyout_sits_right_of_the_switcher_centred_on_the_row() {
        assert_eq!(
            place_preview_flyout((100, 100, 740, 600), 300, (336, 220), (0, 0, 1920, 1040), 8),
            (748, 190)
        );
    }

    #[test]
    fn preview_flyout_goes_left_when_right_has_no_room_on_a_negative_origin_monitor() {
        let work = (-1920, 0, 0, 1040);
        let anchor = (-700, 100, -60, 600);
        assert_eq!(
            place_preview_flyout(anchor, 120, (336, 220), work, 8),
            (-1044, 10)
        );
        // Row near the top: y clamps to the work area's top.
        assert_eq!(
            place_preview_flyout(anchor, 50, (336, 220), work, 8),
            (-1044, 0)
        );
    }

    #[test]
    fn preview_flyout_fits_full_size_beside_a_switcher_with_room() {
        // 1920-wide work area at 1x: full size, right of the switcher, as place_preview_flyout.
        let anchor = (580, 200, 1340, 700);
        let work = (0, 0, 1920, 1040);
        let p = fit_preview_flyout(anchor, 300, work, 1.0).expect("fits");
        let (w, h, image, caption) = compute_preview_flyout_layout(1.0);
        assert_eq!((p.w, p.h), (w as i32, h as i32));
        assert_eq!((p.image, p.caption), (image, caption));
        assert_eq!(
            (p.x, p.y),
            place_preview_flyout(anchor, 300, (336, 220), work, 8)
        );
        // On a negative-origin monitor with no room right: full size on the left.
        let p =
            fit_preview_flyout((-700, 100, -60, 600), 120, (-1920, 0, 0, 1040), 1.0).expect("fits");
        assert_eq!((p.x, p.y, p.w), (-1044, 10, 336));
    }

    #[test]
    fn preview_flyout_shrinks_to_the_larger_side_instead_of_covering_the_switcher() {
        // A centred 760-wide switcher on 1280 / 1366 / 1440 logical px leaves 260 / 303 / 340
        // a side, less than the 8 + 336 a full-size flyout needs. 1280 logical is 1920×1080
        // at 150 %, the most common laptop setup.
        for (scale, work_w) in [
            (1.0_f32, 1280),
            (1.5, 1920),
            (1.0, 1366),
            (1.0, 1440),
            (1.5, 2100),
        ] {
            let sw_w = (760.0 * scale).round() as i32;
            let left = (work_w - sw_w) / 2;
            let anchor = (left, 100, left + sw_w, 600);
            let work = (0, 0, work_w, 1040);
            let gap = (PREVIEW_GAP * scale).round() as i32;
            let p = fit_preview_flyout(anchor, 300, work, scale).expect("shrunk, not hidden");
            assert!(
                p.x >= anchor.2 + gap || p.x + p.w <= anchor.0 - gap,
                "never over the switcher: {p:?} anchor {anchor:?} at {scale}"
            );
            assert!(p.x >= work.0 && p.x + p.w <= work.2, "inside the work area");
            let (img_w, img_h) = (p.image.width / scale, p.image.height / scale);
            assert!((192.0..320.0).contains(&img_w), "{img_w} at {scale}");
            if work_w as f32 / scale == 1280.0 {
                // 260 − 8 gap − 2 × 8 padding.
                assert_eq!(img_w, 236.0, "1280 logical at {scale}");
            }
            assert!(
                (img_w * 9.0 / 16.0 - img_h).abs() <= 1.0,
                "16:9: {img_w}x{img_h}"
            );
            // Caption and padding keep their size; the window wraps the image.
            assert_eq!(p.caption.width, p.image.width);
            assert_eq!(p.caption.height, (PREVIEW_CAPTION_H * scale).round());
            assert_eq!(p.image.x, (PREVIEW_PAD * scale).round());
            assert_eq!(
                p.w as f32,
                ((img_w + 2.0 * PREVIEW_PAD) * scale).round(),
                "window width"
            );
        }
    }

    #[test]
    fn preview_flyout_is_hidden_when_even_the_smallest_size_does_not_fit() {
        // 1024 px at 1x: 132 px a side, less than 8 + 192 + 16.
        let anchor = (132, 100, 892, 600);
        assert_eq!(
            fit_preview_flyout(anchor, 300, (0, 0, 1024, 768), 1.0),
            None
        );
        // 215 px a side at 1x: one short of 8 + 192 + 16 = 216.
        assert_eq!(
            fit_preview_flyout((215, 100, 975, 600), 300, (0, 0, 1190, 1040), 1.0),
            None
        );
        // 216 a side: the smallest flyout just fits.
        let p = fit_preview_flyout((216, 100, 976, 600), 300, (0, 0, 1192, 1040), 1.0)
            .expect("192-wide image fits");
        assert_eq!(p.image.width, 192.0);
        // A switcher as wide as the work area leaves no room at all.
        assert_eq!(
            fit_preview_flyout((0, 100, 800, 600), 300, (0, 0, 800, 600), 1.0),
            None
        );
    }

    #[test]
    fn record_tab_gets_a_96_by_54_thumbnail_row_only_while_recording() {
        use crate::model::{RecordConfirm, RecordUiStatus, SwitcherMode};
        let find = |rects: &[LayoutRect]| {
            rects
                .iter()
                .find(|r| r.target == Target::SwitcherRecordPreview)
                .copied()
        };
        let recording = || RecordUiStatus::Recording {
            hwnd: WindowId(101),
            title: "Excel".to_string(),
            elapsed_ms: 1_000,
        };
        let search_y = |rects: &[LayoutRect]| rect_of(rects, Target::SwitcherSearchInput).y;

        let mut idle = UiModel::new_for_test();
        idle.switcher_mode = SwitcherMode::Record;
        idle.record_status = RecordUiStatus::Idle;
        let (_, _, r_idle) = compute_switcher_layout(&idle, 1.0);
        assert!(find(&r_idle).is_none());

        let mut rec = UiModel::new_for_test();
        rec.switcher_mode = SwitcherMode::Record;
        rec.record_status = recording();
        let (_, _, r_rec) = compute_switcher_layout(&rec, 1.0);
        let thumb = find(&r_rec).expect("thumbnail rect while recording");
        assert_eq!((thumb.rect.width, thumb.rect.height), (96.0, 54.0));
        assert!(!thumb.focusable);
        assert_eq!(search_y(&r_rec) - search_y(&r_idle), 42.0);
        assert_eq!(thumb.rect.y, PILL_COMPACT_HEIGHT + 12.0 + 40.0 + 4.0);

        let mut paused = UiModel::new_for_test();
        paused.switcher_mode = SwitcherMode::Record;
        paused.record_status = RecordUiStatus::AutoPausedPrivacy {
            hwnd: WindowId(101),
            title: "Zalo".to_string(),
            elapsed_ms: 1_000,
            rule_label: "zalo.exe".to_string(),
        };
        let (_, _, r_paused) = compute_switcher_layout(&paused, 1.0);
        assert!(find(&r_paused).is_some());

        let mut present = UiModel::new_for_test();
        present.switcher_mode = SwitcherMode::Present;
        present.record_status = recording();
        let (_, _, r_present) = compute_switcher_layout(&present, 1.0);
        assert!(find(&r_present).is_none());

        let mut confirm = UiModel::new_for_test();
        confirm.switcher_mode = SwitcherMode::Record;
        confirm.record_status = recording();
        confirm.record_confirm = Some(RecordConfirm::Stop);
        let (_, _, r_confirm) = compute_switcher_layout(&confirm, 1.0);
        assert!(find(&r_confirm).is_some());
        assert_eq!(search_y(&r_confirm), search_y(&r_rec));
    }

    #[test]
    fn bar_record_cluster_has_pause_between_timer_and_mic() {
        for scale in [1.0f32, 1.5] {
            let mut m = UiModel::new_for_test();
            m.record_status = RecordUiStatus::Recording {
                hwnd: WindowId(1),
                title: "Excel".into(),
                elapsed_ms: 1_000,
            };
            let (_, _, rects) = compute_pill_layout(&m, scale);
            let cluster: Vec<Target> = rects
                .iter()
                .map(|r| r.target)
                .filter(|t| {
                    matches!(
                        t,
                        Target::PillRecordChip
                            | Target::PillRecordPause
                            | Target::PillRecordMic
                            | Target::PillRecordStop
                    )
                })
                .collect();
            assert_eq!(
                cluster,
                [
                    Target::PillRecordChip,
                    Target::PillRecordPause,
                    Target::PillRecordMic,
                    Target::PillRecordStop
                ]
            );
            let pause = rect_of(&rects, Target::PillRecordPause);
            let mic = rect_of(&rects, Target::PillRecordMic);
            assert!((pause.width - mic.width).abs() < 0.01);
            assert!(rects
                .iter()
                .any(|r| r.target == Target::PillRecordPause && r.focusable));
            m.record_status = RecordUiStatus::Finalizing;
            let (_, _, rects) = compute_pill_layout(&m, scale);
            assert!(rects
                .iter()
                .any(|r| r.target == Target::PillRecordPause && !r.focusable));
        }
    }

    #[test]
    fn record_tab_header_shows_pause_left_of_mic_only_while_recording() {
        let mut m = UiModel::new_for_test();
        m.switcher_mode = SwitcherMode::Record;
        let (_, _, rects) = compute_switcher_layout(&m, 1.0);
        assert!(!rects
            .iter()
            .any(|r| r.target == Target::SwitcherHeaderPauseRecord));
        m.record_status = RecordUiStatus::Recording {
            hwnd: WindowId(1),
            title: "Excel".into(),
            elapsed_ms: 1_000,
        };
        for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
            let (w, h, rects) = compute_switcher_layout(&m, scale);
            assert_no_overlaps(&rects, w, h, &format!("record header with pause @{scale}"));
            let stop = rect_of(&rects, Target::SwitcherHeaderStopRecord);
            let pause = rect_of(&rects, Target::SwitcherHeaderPauseRecord);
            let mic = rect_of(&rects, Target::SwitcherToggleMic);
            assert!(
                (pause.width - SWITCHER_PAUSE_HEADER_W * scale).abs() <= 1.0,
                "pause width at {scale}: {}",
                pause.width
            );
            assert!(
                stop.x + stop.width <= pause.x,
                "stop left of pause @{scale}"
            );
            assert!(pause.x + pause.width <= mic.x, "pause left of mic @{scale}");
        }
    }
}
