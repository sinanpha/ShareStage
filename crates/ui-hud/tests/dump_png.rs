use std::path::Path;

use core_domain::{
    LiveLayout, RuleId, SlotFeed, SlotId, SlotState, StageState, UnlockedApp, WindowId,
};
use tiny_skia::{Color, Pixmap, PixmapPaint, Transform};
use ui_hud::{
    compute_control_center_layout, compute_pill_layout, compute_pip_layout,
    compute_switcher_layout, model::RecordConfirm, paint_control_center, paint_floating_pill,
    paint_pip_flyout, paint_quick_switcher, ControlCenterTab, DialogState, PipFrameRef,
    RecordUiStatus, SwitcherMode, Theme, UiModel,
};

const DARK_ACCENT: [u8; 4] = [0x4C, 0xC2, 0xFF, 0xFF];
const LIGHT_ACCENT: [u8; 4] = [0x00, 0x67, 0xC0, 0xFF];

/// Sample text for the screenshots: Vietnamese for the Vietnamese UI (the default),
/// English for every other language.
fn sample(vi: &str, en: &str) -> String {
    match std::env::var("SHARESTAGE_UI_LANG") {
        Ok(l) if l != "vi" => en.to_string(),
        _ => vi.to_string(),
    }
}

fn synthetic_pip_rgba() -> Vec<u8> {
    let mut out = Vec::with_capacity(240 * 135 * 4);
    for y in 0..135u32 {
        for x in 0..240u32 {
            // Crisp synthetic presentation slide preview: dark header + two content bars + gradient.
            let (r, g, b) = if y < 22 {
                (28u8, 52u8, 96u8)
            } else if (20..108).contains(&x) && (36..115).contains(&y) {
                (238u8, 244u8, 252u8)
            } else if (122..220).contains(&x) && (36..115).contains(&y) {
                let gx = ((x - 122) * 180 / 98) as u8;
                let gy = ((y - 36) * 140 / 79) as u8;
                (
                    40u8.saturating_add(gx / 2),
                    120u8.saturating_add(gy / 2),
                    210u8,
                )
            } else {
                let r = (24 + (x * 40 / 239)) as u8;
                let g = (32 + (y * 45 / 134)) as u8;
                let b = (56 + (x * 60 / 239)) as u8;
                (r, g, b)
            };
            out.extend_from_slice(&[r, g, b, 255]);
        }
    }
    out
}

fn composite_over_fallback(fg: &Pixmap, bg_rgba: [u8; 4]) -> Pixmap {
    let mut out = Pixmap::new(fg.width(), fg.height()).expect("Pixmap::new");
    out.fill(Color::from_rgba8(bg_rgba[0], bg_rgba[1], bg_rgba[2], 255));
    out.draw_pixmap(
        0,
        0,
        fg.as_ref(),
        &PixmapPaint::default(),
        Transform::identity(),
        None,
    );
    out
}

fn save_png_rgba(path: &Path, pm: &Pixmap) {
    let file = std::fs::File::create(path).expect("create PNG file");
    let w = std::io::BufWriter::new(file);
    let mut encoder = png::Encoder::new(w, pm.width(), pm.height());
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("write PNG header");
    // Un-premultiply if any translucent pixels remain (over opaque fallback all alpha == 255).
    let mut straight = Vec::with_capacity(pm.data().len());
    for px in pm.pixels() {
        let c = px.demultiply();
        straight.extend_from_slice(&[c.red(), c.green(), c.blue(), c.alpha()]);
    }
    writer.write_image_data(&straight).expect("write PNG data");
}

fn populated_model() -> UiModel {
    let mut m = UiModel::new_for_test();
    for w in &mut m.windows {
        w.info.title = match w.info.title.as_str() {
            "Bao_cao_Q4.xlsx - Excel" => {
                sample("Bao_cao_Q4.xlsx - Excel", "Q4_Report.xlsx - Excel")
            }
            "Google Slides: Kế hoạch Q1" => {
                sample("Google Slides: Kế hoạch Q1", "Google Slides: Q1 Roadmap")
            }
            "Nhóm Dự án - Zalo" => sample("Nhóm Dự án - Zalo", "Project Team - Zalo"),
            t => t.to_string(),
        };
    }
    m.hdmi_enabled = true;
    m.teams_enabled = true;
    m.stage_state = StageState::Live(LiveLayout::Single(SlotState {
        hwnd: WindowId(101),
        process_name: "excel.exe".to_string(),
        title: sample("Bao_cao_Q4.xlsx - Excel", "Q4_Report.xlsx - Excel"),
        feed: SlotFeed::Live,
    }));
    m
}

/// Dumps every ShareStage HUD screen in Light and Dark themes at 1x and 2x DPI over `fallback_bg`
/// without altering the user's Windows system theme.
///
/// Run with:
/// `$env:SHARESTAGE_UI_DUMP="<dir>"; cargo test -p ui-hud --test dump_png -- --ignored`
/// (add `$env:SHARESTAGE_UI_LANG="en"` for the English UI)
#[test]
#[ignore]
fn dump_png() {
    let Ok(dir) = std::env::var("SHARESTAGE_UI_DUMP") else {
        return;
    };
    let out_dir = Path::new(&dir);
    std::fs::create_dir_all(out_dir).expect("create SHARESTAGE_UI_DUMP dir");
    // `SHARESTAGE_UI_LANG=en` (or zh, ja, ko) renders the UI in that language.
    if let Some(lang) = std::env::var("SHARESTAGE_UI_LANG")
        .ok()
        .and_then(|code| ui_hud::strings::Lang::from_code(&code))
    {
        ui_hud::strings::set_language(lang);
    }
    ui_hud::text::record_truncations();

    let pip_rgba = synthetic_pip_rgba();
    let pip = PipFrameRef {
        width: 240,
        height: 135,
        rgba: &pip_rgba,
    };

    let themes = [
        ("dark", Theme::dark(DARK_ACCENT)),
        ("light", Theme::light(LIGHT_ACCENT)),
    ];
    let scales = [("1x", 1.0f32), ("2x", 2.0f32)];

    for (theme_name, theme) in themes {
        for (scale_name, scale) in scales {
            // The expanded window is exactly as wide as the bar.
            let cc_w = (ui_hud::layout::control_center_logical_width(&populated_model()) * scale)
                .round() as u32;
            let cc_h = (640.0 * scale).round() as u32;

            // Control Center tabs.
            for (tab_name, tab) in [
                ("present", ControlCenterTab::Present),
                ("privacy", ControlCenterTab::Privacy),
                ("hotkeys", ControlCenterTab::Hotkeys),
                ("display", ControlCenterTab::Display),
                ("settings", ControlCenterTab::Settings),
            ] {
                let mut m = populated_model();
                m.tab = tab;
                if tab == ControlCenterTab::Hotkeys {
                    m.hotkey_conflicts = vec![(
                        "toggle_freeze".to_string(),
                        sample(
                            "Đã đăng ký bởi ứng dụng khác",
                            "Already used by another app",
                        ),
                    )];
                }
                let rects = compute_control_center_layout(&m, cc_w as f32, cc_h as f32, scale);
                let mut fg = Pixmap::new(cc_w, cc_h).unwrap();
                paint_control_center(&mut fg.as_mut(), &m, &rects, &theme, Some(pip), true, scale);
                let out = composite_over_fallback(&fg, theme.palette.fallback_bg);
                save_png_rgba(
                    &out_dir.join(format!("{tab_name}-{theme_name}-{scale_name}.png")),
                    &out,
                );
            }

            // ContentDialog (UnlockConfirm) over Control Center.
            {
                let mut m = populated_model();
                m.dialog = DialogState::UnlockConfirm {
                    hwnd: WindowId(103),
                    rule_id: RuleId::Process(0),
                    app_name: "Zalo".to_string(),
                    rule_label: "zalo.exe".to_string(),
                    resume_shield: false,
                    for_recording: false,
                };
                let rects = compute_control_center_layout(&m, cc_w as f32, cc_h as f32, scale);
                let mut fg = Pixmap::new(cc_w, cc_h).unwrap();
                paint_control_center(&mut fg.as_mut(), &m, &rects, &theme, Some(pip), true, scale);
                let out = composite_over_fallback(&fg, theme.palette.fallback_bg);
                save_png_rgba(
                    &out_dir.join(format!("dialog_unlock-{theme_name}-{scale_name}.png")),
                    &out,
                );
            }

            // Floating Pill (AutoShielded, Live pinned, Standby unpinned).
            {
                let mut m = populated_model();
                m.stage_state = StageState::AutoShielded {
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
                let (pw, ph, rects) = compute_pill_layout(&m, scale);
                let mut fg = Pixmap::new(pw as u32, ph as u32).unwrap();
                paint_floating_pill(&mut fg.as_mut(), &m, &rects, &theme, true, scale);
                let out = composite_over_fallback(&fg, theme.palette.fallback_bg);
                save_png_rgba(
                    &out_dir.join(format!("pill-{theme_name}-{scale_name}.png")),
                    &out,
                );
            }
            {
                let mut m = populated_model();
                m.hdmi_enabled = false;
                m.teams_enabled = true;
                m.config.general.pill_pinned = true;
                let (pw, ph, rects) = compute_pill_layout(&m, scale);
                let mut fg = Pixmap::new(pw as u32, ph as u32).unwrap();
                paint_floating_pill(&mut fg.as_mut(), &m, &rects, &theme, true, scale);
                let out = composite_over_fallback(&fg, theme.palette.fallback_bg);
                save_png_rgba(
                    &out_dir.join(format!("pill_live-{theme_name}-{scale_name}.png")),
                    &out,
                );
            }
            {
                let mut m = UiModel::new_for_test();
                m.config.general.pill_pinned = false;
                let (pw, ph, rects) = compute_pill_layout(&m, scale);
                let mut fg = Pixmap::new(pw as u32, ph as u32).unwrap();
                paint_floating_pill(&mut fg.as_mut(), &m, &rects, &theme, true, scale);
                let out = composite_over_fallback(&fg, theme.palette.fallback_bg);
                save_png_rgba(
                    &out_dir.join(format!(
                        "pill_standby_unpinned-{theme_name}-{scale_name}.png"
                    )),
                    &out,
                );
            }
            // While recording, with the bar's mic button on and off.
            for (mic_on, name) in [
                (true, "pill_recording_mic_on_lit"),
                (false, "pill_recording_mic_off"),
            ] {
                let mut m = populated_model();
                m.config.recording.capture_mic = mic_on;
                m.record_status = RecordUiStatus::Recording {
                    hwnd: WindowId(101),
                    title: sample("Bao_cao_Q4.xlsx - Excel", "Q4_Report.xlsx - Excel"),
                    elapsed_ms: 205_000,
                };
                let (pw, ph, rects) = compute_pill_layout(&m, scale);
                let mut fg = Pixmap::new(pw as u32, ph as u32).unwrap();
                paint_floating_pill(&mut fg.as_mut(), &m, &rects, &theme, true, scale);
                let out = composite_over_fallback(&fg, theme.palette.fallback_bg);
                save_png_rgba(
                    &out_dir.join(format!("{name}-{theme_name}-{scale_name}.png")),
                    &out,
                );
            }
            {
                let mut m = populated_model();
                m.record_status = RecordUiStatus::AutoPausedPrivacy {
                    hwnd: WindowId(101),
                    title: sample("Bao_cao_Q4.xlsx - Excel", "Q4_Report.xlsx - Excel"),
                    elapsed_ms: 205_000,
                    rule_label: "zalo.exe".to_string(),
                };
                let (pw, ph, rects) = compute_pill_layout(&m, scale);
                let mut fg = Pixmap::new(pw as u32, ph as u32).unwrap();
                paint_floating_pill(&mut fg.as_mut(), &m, &rects, &theme, true, scale);
                let out = composite_over_fallback(&fg, theme.palette.fallback_bg);
                save_png_rgba(
                    &out_dir.join(format!("pill_record_paused-{theme_name}-{scale_name}.png")),
                    &out,
                );
            }
            {
                let mut m = populated_model();
                m.record_status = RecordUiStatus::Saved {
                    path: std::path::PathBuf::from(r"C:\Users\Demo\Videos\ShareStage\demo.mp4"),
                };
                let (pw, ph, rects) = compute_pill_layout(&m, scale);
                let mut fg = Pixmap::new(pw as u32, ph as u32).unwrap();
                paint_floating_pill(&mut fg.as_mut(), &m, &rects, &theme, true, scale);
                let out = composite_over_fallback(&fg, theme.palette.fallback_bg);
                save_png_rgba(
                    &out_dir.join(format!("pill_record_saved-{theme_name}-{scale_name}.png")),
                    &out,
                );

                // Also dump the Control Center header for Saved (no chip: it looks like Idle).
                let cc_rec_w =
                    (ui_hud::layout::control_center_logical_width(&m) * scale).round() as u32;
                let cc_rects =
                    compute_control_center_layout(&m, cc_rec_w as f32, cc_h as f32, scale);
                let mut cc_fg = Pixmap::new(cc_rec_w, cc_h).unwrap();
                paint_control_center(
                    &mut cc_fg.as_mut(),
                    &m,
                    &cc_rects,
                    &theme,
                    Some(pip),
                    true,
                    scale,
                );
                let cc_out = composite_over_fallback(&cc_fg, theme.palette.fallback_bg);
                save_png_rgba(
                    &out_dir.join(format!("cc_record_saved-{theme_name}-{scale_name}.png")),
                    &cc_out,
                );
            }

            // Live PiP Flyout.
            {
                let (pw, ph, _) = compute_pip_layout(scale);
                let mut fg = Pixmap::new(pw as u32, ph as u32).unwrap();
                paint_pip_flyout(
                    &mut fg.as_mut(),
                    ui_hud::strings::PIP_OUTPUT_BOTH.get(),
                    Some(pip),
                    &theme,
                    true,
                    scale,
                    None,
                );
                let out = composite_over_fallback(&fg, theme.palette.fallback_bg);
                save_png_rgba(
                    &out_dir.join(format!("pip-{theme_name}-{scale_name}.png")),
                    &out,
                );
            }

            // The unfolded bar with a long list: at the top, scrolled with a row hovered, and
            // opened upwards.
            for (name, scroll, hover, up) in [
                ("switcher_long", 0.0, None, false),
                ("switcher_long_scrolled", 250.0, Some(9), false),
                ("switcher_long_locked", 1.0e6, None, true),
            ] {
                let mut m = populated_model();
                m.switcher_open = true;
                m.switcher_bar_bottom = up;
                m.config.privacy.switcher_show_blocked = true;
                let first = m.windows.clone();
                m.windows[0].is_active_primary = true;
                for k in 1..6u64 {
                    m.windows.extend(first.iter().cloned().map(|mut e| {
                        e.info.id = WindowId(e.info.id.0 + 1000 * k);
                        e.is_active_primary = false;
                        e.is_active_secondary = false;
                        e
                    }));
                }
                m.toggle_pin(WindowId(1101));
                m.toggle_pin(WindowId(2102));
                m.switcher_scroll = scroll;
                m.hover = hover.map(ui_hud::Target::SwitcherTogglePin);
                let (sw, sh, rects) = compute_switcher_layout(&m, scale);
                let mut fg = Pixmap::new(sw as u32, sh as u32).unwrap();
                paint_quick_switcher(&mut fg.as_mut(), &m, &rects, &theme, true, scale, None);
                let out = composite_over_fallback(&fg, theme.palette.fallback_bg);
                save_png_rgba(
                    &out_dir.join(format!("{name}-{theme_name}-{scale_name}.png")),
                    &out,
                );
            }

            // Quick Switcher.
            {
                let mut m = populated_model();
                m.config.privacy.switcher_show_blocked = true;
                m.switcher_search.focused = true;
                m.switcher_search.set_ime_composition("baos".to_string());
                let (sw, sh, rects) = compute_switcher_layout(&m, scale);
                let mut fg = Pixmap::new(sw as u32, sh as u32).unwrap();
                paint_quick_switcher(&mut fg.as_mut(), &m, &rects, &theme, true, scale, None);
                let out = composite_over_fallback(&fg, theme.palette.fallback_bg);
                save_png_rgba(
                    &out_dir.join(format!("switcher-{theme_name}-{scale_name}.png")),
                    &out,
                );
            }
            {
                let mut m = populated_model();
                m.toggle_pin(WindowId(101));
                let (sw, sh, rects) = compute_switcher_layout(&m, scale);
                let mut fg = Pixmap::new(sw as u32, sh as u32).unwrap();
                paint_quick_switcher(&mut fg.as_mut(), &m, &rects, &theme, true, scale, None);
                let out = composite_over_fallback(&fg, theme.palette.fallback_bg);
                save_png_rgba(
                    &out_dir.join(format!("switcher_pinned-{theme_name}-{scale_name}.png")),
                    &out,
                );
            }
            {
                // Zalo unlocked into the safe list for the session; the first safe window
                // hidden with "Ẩn nhanh" sits under "Đã khóa riêng tư".
                let mut m = populated_model();
                m.config.privacy.switcher_unlocked_apps.push(UnlockedApp {
                    process: "zalo.exe".to_string(),
                    rule: "zalo.exe".to_string(),
                });
                let first = m.filtered_safe_windows()[0].info.process_name.clone();
                m.config.privacy.switcher_hidden_apps.push(first);
                let (sw, sh, rects) = compute_switcher_layout(&m, scale);
                let mut fg = Pixmap::new(sw as u32, sh as u32).unwrap();
                paint_quick_switcher(&mut fg.as_mut(), &m, &rects, &theme, true, scale, None);
                let out = composite_over_fallback(&fg, theme.palette.fallback_bg);
                save_png_rgba(
                    &out_dir.join(format!("switcher_unlocked-{theme_name}-{scale_name}.png")),
                    &out,
                );
            }
            {
                // Present tab with only HDMI on: one on and one off output toggle, HDMI's hint.
                let mut m = populated_model();
                m.teams_enabled = false;
                let (sw, sh, rects) = compute_switcher_layout(&m, scale);
                let mut fg = Pixmap::new(sw as u32, sh as u32).unwrap();
                paint_quick_switcher(&mut fg.as_mut(), &m, &rects, &theme, true, scale, None);
                let out = composite_over_fallback(&fg, theme.palette.fallback_bg);
                save_png_rgba(
                    &out_dir.join(format!("switcher_hdmi_on-{theme_name}-{scale_name}.png")),
                    &out,
                );
            }
            {
                // Present tab while recording: the Record tab half still shows `● MM:SS`.
                let mut m = populated_model();
                m.record_status = RecordUiStatus::Recording {
                    hwnd: WindowId(101),
                    title: sample("Bao_cao_Q4.xlsx - Excel", "Q4_Report.xlsx - Excel"),
                    elapsed_ms: 83_000,
                };
                let (sw, sh, rects) = compute_switcher_layout(&m, scale);
                let mut fg = Pixmap::new(sw as u32, sh as u32).unwrap();
                paint_quick_switcher(&mut fg.as_mut(), &m, &rects, &theme, true, scale, None);
                let out = composite_over_fallback(&fg, theme.palette.fallback_bg);
                save_png_rgba(
                    &out_dir.join(format!("switcher_recording-{theme_name}-{scale_name}.png")),
                    &out,
                );
            }
            {
                let mut m = populated_model();
                m.switcher_mode = SwitcherMode::Record;
                m.config.privacy.switcher_show_blocked = true;
                let (sw, sh, rects) = compute_switcher_layout(&m, scale);
                let mut fg = Pixmap::new(sw as u32, sh as u32).unwrap();
                paint_quick_switcher(&mut fg.as_mut(), &m, &rects, &theme, true, scale, None);
                let out = composite_over_fallback(&fg, theme.palette.fallback_bg);
                save_png_rgba(
                    &out_dir.join(format!("switcher_record-{theme_name}-{scale_name}.png")),
                    &out,
                );
            }
            {
                let mut m = populated_model();
                m.switcher_mode = SwitcherMode::Record;
                m.config.recording.capture_mic = true;
                m.record_status = RecordUiStatus::Recording {
                    hwnd: WindowId(101),
                    title: sample("Bao_cao_Q4.xlsx - Excel", "Q4_Report.xlsx - Excel"),
                    elapsed_ms: 83_000,
                };
                let (sw, sh, rects) = compute_switcher_layout(&m, scale);
                let mut fg = Pixmap::new(sw as u32, sh as u32).unwrap();
                paint_quick_switcher(&mut fg.as_mut(), &m, &rects, &theme, true, scale, None);
                let out = composite_over_fallback(&fg, theme.palette.fallback_bg);
                save_png_rgba(
                    &out_dir.join(format!(
                        "switcher_record_active-{theme_name}-{scale_name}.png"
                    )),
                    &out,
                );
            }
            // Record tab, round 3: chain on while recording ("Dừng" on the recorded row,
            // "Nối" on the others, mic and chain lit), the stop and replace confirm cards, and
            // the saved line with a long file name.
            let recording_model = || {
                let mut m = populated_model();
                m.switcher_mode = SwitcherMode::Record;
                m.config.recording.capture_mic = true;
                m.config.recording.chain_mode = true;
                m.record_status = RecordUiStatus::Recording {
                    hwnd: WindowId(101),
                    title: sample("Bao_cao_Q4.xlsx - Excel", "Q4_Report.xlsx - Excel"),
                    elapsed_ms: 83_000,
                };
                m
            };
            let replace_title = sample("Google Slides: Kế hoạch Q1", "Google Slides: Q1 Roadmap");
            for (name, confirm) in [
                ("switcher_record_chain_on_recording", None),
                ("switcher_record_confirm_stop", Some(RecordConfirm::Stop)),
                (
                    "switcher_record_confirm_replace",
                    Some(RecordConfirm::Replace {
                        hwnd: WindowId(102),
                        process_name: "chrome.exe".to_string(),
                        title: replace_title.clone(),
                    }),
                ),
            ] {
                let mut m = recording_model();
                if confirm.is_some() {
                    m.config.recording.chain_mode = false;
                    m.keyboard_focus = Some(ui_hud::Target::RecordConfirmYes);
                }
                m.record_confirm = confirm;
                let (sw, sh, rects) = compute_switcher_layout(&m, scale);
                let mut fg = Pixmap::new(sw as u32, sh as u32).unwrap();
                paint_quick_switcher(&mut fg.as_mut(), &m, &rects, &theme, true, scale, None);
                let out = composite_over_fallback(&fg, theme.palette.fallback_bg);
                save_png_rgba(
                    &out_dir.join(format!("{name}-{theme_name}-{scale_name}.png")),
                    &out,
                );
            }
            {
                let mut m = populated_model();
                m.switcher_mode = SwitcherMode::Record;
                m.record_status = RecordUiStatus::Saved {
                    path: std::path::PathBuf::from(r"C:\Users\Demo\Videos\ShareStage\x.mp4"),
                };
                m.last_saved_path = Some(std::path::PathBuf::from(
                    r"C:\Users\Demo\Videos\ShareStage\Bao_cao_Q4_tong_hop_doanh_thu_toan_cong_ty_2026-12-19_14-05-33.mp4",
                ));
                let (sw, sh, rects) = compute_switcher_layout(&m, scale);
                let mut fg = Pixmap::new(sw as u32, sh as u32).unwrap();
                paint_quick_switcher(&mut fg.as_mut(), &m, &rects, &theme, true, scale, None);
                let out = composite_over_fallback(&fg, theme.palette.fallback_bg);
                save_png_rgba(
                    &out_dir.join(format!(
                        "switcher_record_saved_line-{theme_name}-{scale_name}.png"
                    )),
                    &out,
                );
            }
        }
    }
    // Every text cut with "…" in the rendered surfaces, for checking each language.
    for cut in ui_hud::text::take_truncations() {
        println!("CUT: {cut}");
    }
}
