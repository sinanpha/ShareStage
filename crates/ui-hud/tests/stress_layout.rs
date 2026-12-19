//! Odd inputs against layout and paint: many windows, strange titles, every common DPI.

use std::path::PathBuf;

use core_domain::{
    LiveLayout, PrivacyDecision, RuleId, SlotFeed, SlotId, SlotState, StageState, WindowId,
    WindowInfo,
};
use tiny_skia::Pixmap;
use ui_hud::{
    compute_control_center_layout, compute_pill_layout, compute_switcher_layout,
    layout::control_center_logical_width, model::RecordConfirm, paint_control_center,
    paint_floating_pill, paint_quick_switcher, strings, ControlCenterTab, LayoutRect,
    PickerWindowEntry, RecordUiStatus, SwitcherMode, Theme, UiModel,
};

const SCALES: [f32; 4] = [1.0, 1.25, 1.75, 3.0];

fn odd_titles() -> Vec<String> {
    vec![
        String::new(),
        "😀🎉 Kế hoạch 2027 🚀🔥".into(),
        "تقرير المبيعات الربعي - Excel".into(),
        "Ti\u{0301}e\u{0302}\u{0301}ng Vie\u{0323}\u{0302}t NFD".into(),
        "a".repeat(600),
        "W".repeat(120),
        "Tab\there\nnewline".into(),
        "Z\u{0336}a\u{0336}l\u{0336}g\u{0336}o\u{0336}".into(),
        "中文标题非常非常非常长的窗口名称用于测试截断效果".into(),
        "\u{200B}\u{200B}".into(),
    ]
}

fn crowded_model(n: usize) -> UiModel {
    let mut m = UiModel::new_for_test();
    let titles = odd_titles();
    let procs = [
        "excel.exe",
        "chrome.exe",
        "zalo.exe",
        "",
        "a_very_long_process_name_for_testing.exe",
    ];
    m.windows = (0..n)
        .map(|i| PickerWindowEntry {
            info: WindowInfo {
                id: WindowId(1000 + i as u64),
                title: titles[i % titles.len()].clone(),
                process_name: procs[i % procs.len()].to_string(),
                class_name: "X".into(),
                width: 800,
                height: 600,
                is_minimized: i % 7 == 0,
            },
            decision: if i % 5 == 2 {
                PrivacyDecision::Blocked {
                    rule_id: RuleId::Process(0),
                    label: "zalo.exe".into(),
                }
            } else {
                PrivacyDecision::Allowed
            },
            blocked_ignoring_grants: i % 5 == 2,
            is_active_primary: i == 1,
            is_active_secondary: false,
        })
        .collect();
    m
}

fn check_rects_into(what: &str, rects: &[LayoutRect], w: f32, h: f32, out: &mut Vec<String>) {
    for r in rects {
        let b = r.rect;
        assert!(
            b.x.is_finite() && b.y.is_finite() && b.width >= 0.0 && b.height >= 0.0,
            "{what}: bad rect {r:?}"
        );
        assert!(
            b.x >= -0.5 && b.x + b.width <= w + 0.5,
            "{what}: {:?} sticks out sideways ({} wide): {b:?}",
            r.target,
            w
        );
        // The settings pane scrolls (rows may run past the bottom); the bar and the
        // switcher size themselves to their content, so everything must be inside.
        if !what.starts_with("cc") {
            assert!(
                b.y >= -0.5 && b.y + b.height <= h + 0.5,
                "{what}: {:?} outside ({h} tall): {b:?}",
                r.target
            );
        }
    }
    for (i, a) in rects.iter().enumerate() {
        for b in &rects[i + 1..] {
            let (p, q) = (a.rect, b.rect);
            let overlap_w = (p.x + p.width).min(q.x + q.width) - p.x.max(q.x);
            let overlap_h = (p.y + p.height).min(q.y + q.height) - p.y.max(q.y);
            if overlap_w > 1.0 && overlap_h > 1.0 {
                out.push(format!("{what}: {:?} overlaps {:?}", a.target, b.target));
            }
        }
    }
}

fn check_rects(what: &str, rects: &[LayoutRect], w: f32, h: f32) {
    check_rects_into(what, rects, w, h, &mut overlaps());
}

fn overlaps() -> std::sync::MutexGuard<'static, Vec<String>> {
    static O: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    O.lock().unwrap_or_else(|e| e.into_inner())
}

#[test]
fn many_odd_windows_at_every_dpi_lay_out_inside_and_paint() {
    let theme = Theme::dark([0x4C, 0xC2, 0xFF, 0xFF]);
    for n in [0usize, 10, 80] {
        let mut m = crowded_model(n);
        for &scale in &SCALES {
            let (sw, sh, srects) = compute_switcher_layout(&m, scale);
            check_rects(&format!("switcher n={n} x{scale}"), &srects, sw, sh);
            let mut pm = Pixmap::new(sw.ceil() as u32, sh.ceil() as u32).expect("switcher pixmap");
            paint_quick_switcher(&mut pm.as_mut(), &m, &srects, &theme, true, scale, None);

            let (pw, ph, prects) = compute_pill_layout(&m, scale);
            check_rects(&format!("pill n={n} x{scale}"), &prects, pw, ph);
            let mut pm = Pixmap::new(pw.ceil() as u32, ph.ceil() as u32).expect("pill pixmap");
            paint_floating_pill(&mut pm.as_mut(), &m, &prects, &theme, true, scale);

            for tab in [
                ControlCenterTab::Present,
                ControlCenterTab::Privacy,
                ControlCenterTab::Hotkeys,
                ControlCenterTab::Display,
                ControlCenterTab::Settings,
            ] {
                m.tab = tab;
                let (w, h) = ((627.0 * scale).round(), (640.0 * scale).round());
                let rects = compute_control_center_layout(&m, w, h, scale);
                check_rects(&format!("cc {tab:?} n={n} x{scale}"), &rects, w, h);
                let mut pm = Pixmap::new(w as u32, h as u32).expect("cc pixmap");
                paint_control_center(&mut pm.as_mut(), &m, &rects, &theme, None, true, scale);
            }
        }
    }
    let mut o = overlaps().clone();
    o.sort();
    o.dedup();
    assert!(o.is_empty(), "controls overlap:\n{}", o.join("\n"));
}

#[test]
fn recording_switcher_and_combined_autoshielded_recording_bar_have_no_overlaps_at_all_dpis_and_languages(
) {
    let theme = Theme::dark([0x4C, 0xC2, 0xFF, 0xFF]);
    let mut local_overlaps = Vec::new();
    let mut truncations = Vec::new();
    ui_hud::text::record_truncations();

    for lang in strings::Lang::ALL {
        strings::set_language(lang);
        for n in [0usize, 10, 80] {
            for &scale in &SCALES {
                // Switcher in Record mode across Idle, Recording, AutoPausedPrivacy, Finalizing.
                for (status_name, status) in [
                    ("idle", RecordUiStatus::Idle),
                    (
                        "recording",
                        RecordUiStatus::Recording {
                            hwnd: WindowId(1001),
                            title: odd_titles()[1].clone(),
                            elapsed_ms: 3_725_000,
                        },
                    ),
                    (
                        "paused",
                        RecordUiStatus::AutoPausedPrivacy {
                            hwnd: WindowId(1001),
                            title: odd_titles()[8].clone(),
                            elapsed_ms: 125_000,
                            rule_label: "zalo.exe".to_string(),
                        },
                    ),
                    ("finalizing", RecordUiStatus::Finalizing),
                ] {
                    let mut m = crowded_model(n);
                    m.switcher_mode = SwitcherMode::Record;
                    m.record_status = status.clone();
                    m.config.recording.capture_mic = n % 2 == 0;
                    // Chain on shows "Join" on the other rows; after a save the status line
                    // ends with "Open folder" (until the next recording).
                    m.config.recording.chain_mode = n != 10;
                    m.last_saved_path = Some(PathBuf::from(format!(
                        r"C:\Videos\ShareStage\{}.mp4",
                        odd_titles()[4]
                    )));

                    let (sw, sh, srects) = compute_switcher_layout(&m, scale);
                    assert!(
                        srects
                            .iter()
                            .any(|r| r.target == ui_hud::Target::SwitcherTabPresent),
                        "Record switcher missing SwitcherTabPresent ({lang:?} n={n} x{scale})"
                    );
                    assert!(
                        srects
                            .iter()
                            .any(|r| r.target == ui_hud::Target::SwitcherToggleMic),
                        "Record switcher missing SwitcherToggleMic ({lang:?} n={n} x{scale})"
                    );
                    check_rects_into(
                        &format!("sw-record {lang:?} {status_name} n={n} x{scale}"),
                        &srects,
                        sw,
                        sh,
                        &mut local_overlaps,
                    );
                    if n == 80 || (n == 0 && (scale == 1.0 || scale == 3.0)) {
                        let mut pm = Pixmap::new(sw.ceil() as u32, sh.ceil() as u32)
                            .expect("sw record pixmap");
                        paint_quick_switcher(
                            &mut pm.as_mut(),
                            &m,
                            &srects,
                            &theme,
                            true,
                            scale,
                            None,
                        );
                    }

                    // The modal confirm card: its buttons inside the switcher, on top of
                    // everything (which then takes no focus).
                    if m.record_status.active_hwnd().is_some() {
                        m.record_confirm = Some(RecordConfirm::Replace {
                            hwnd: WindowId(1002),
                            process_name: "chrome.exe".to_string(),
                            title: odd_titles()[4].clone(),
                        });
                        let (cw, ch, crects) = compute_switcher_layout(&m, scale);
                        let focusable: Vec<_> = crects
                            .iter()
                            .filter(|r| r.focusable)
                            .map(|r| r.target)
                            .collect();
                        assert_eq!(
                            focusable,
                            [
                                ui_hud::Target::RecordConfirmYes,
                                ui_hud::Target::RecordConfirmNo
                            ],
                            "card ({lang:?} n={n} x{scale})"
                        );
                        let card: Vec<LayoutRect> =
                            crects.iter().filter(|r| r.focusable).copied().collect();
                        check_rects_into(
                            &format!("sw-card {lang:?} {status_name} n={n} x{scale}"),
                            &card,
                            cw,
                            ch,
                            &mut local_overlaps,
                        );
                        if n == 0 || n == 80 {
                            let mut pm = Pixmap::new(cw.ceil() as u32, ch.ceil() as u32)
                                .expect("sw card pixmap");
                            paint_quick_switcher(
                                &mut pm.as_mut(),
                                &m,
                                &crects,
                                &theme,
                                true,
                                scale,
                                None,
                            );
                        }
                        m.record_confirm = None;
                    }

                    // Also test Present mode header with active recording badge.
                    m.switcher_mode = SwitcherMode::Present;
                    let (psw, psh, prects) = compute_switcher_layout(&m, scale);
                    assert!(
                        prects
                            .iter()
                            .any(|r| r.target == ui_hud::Target::SwitcherTabRecord),
                        "Present switcher missing SwitcherTabRecord ({lang:?} n={n} x{scale})"
                    );
                    check_rects_into(
                        &format!("sw-present {lang:?} {status_name} n={n} x{scale}"),
                        &prects,
                        psw,
                        psh,
                        &mut local_overlaps,
                    );
                    if n == 80 && (status_name == "recording" || status_name == "paused") {
                        let mut ppm = Pixmap::new(psw.ceil() as u32, psh.ceil() as u32)
                            .expect("sw present pixmap");
                        paint_quick_switcher(
                            &mut ppm.as_mut(),
                            &m,
                            &prects,
                            &theme,
                            true,
                            scale,
                            None,
                        );
                    }
                }

                // Combined StageState::AutoShielded + RecordUiStatus::{Recording, AutoPausedPrivacy, Saved}
                // on both compact Floating Pill and expanded Control Center.
                for (status_name, status) in [
                    (
                        "recording",
                        RecordUiStatus::Recording {
                            hwnd: WindowId(1001),
                            title: odd_titles()[1].clone(),
                            elapsed_ms: 3_725_000,
                        },
                    ),
                    (
                        "paused",
                        RecordUiStatus::AutoPausedPrivacy {
                            hwnd: WindowId(1001),
                            title: odd_titles()[8].clone(),
                            elapsed_ms: 125_000,
                            rule_label: "zalo.exe".to_string(),
                        },
                    ),
                    (
                        "saved",
                        RecordUiStatus::Saved {
                            path: PathBuf::from(r"C:\Users\Demo\Videos\ShareStage\demo.mp4"),
                        },
                    ),
                ] {
                    let mut m = crowded_model(n);
                    m.stage_state = StageState::AutoShielded {
                        previous: LiveLayout::Single(SlotState {
                            hwnd: WindowId(1001),
                            process_name: "chrome.exe".to_string(),
                            title: "Gmail".to_string(),
                            feed: SlotFeed::Live,
                        }),
                        slot: SlotId::A,
                        rule_id: RuleId::TitleRegex(0),
                        rule_label: "Gmail".to_string(),
                    };
                    m.record_status = status;

                    let (pw, ph, prects) = compute_pill_layout(&m, scale);
                    check_rects_into(
                        &format!("pill-shield {lang:?} {status_name} n={n} x{scale}"),
                        &prects,
                        pw,
                        ph,
                        &mut local_overlaps,
                    );
                    if n == 80 {
                        // The recording cluster's mic button in both states.
                        for mic_on in [true, false] {
                            m.config.recording.capture_mic = mic_on;
                            let mut ppm = Pixmap::new(pw.ceil() as u32, ph.ceil() as u32)
                                .expect("pill pixmap");
                            paint_floating_pill(
                                &mut ppm.as_mut(),
                                &m,
                                &prects,
                                &theme,
                                true,
                                scale,
                            );
                        }
                    }

                    for tab in [
                        ControlCenterTab::Present,
                        ControlCenterTab::Privacy,
                        ControlCenterTab::Hotkeys,
                        ControlCenterTab::Display,
                        ControlCenterTab::Settings,
                    ] {
                        m.tab = tab;
                        let w = (control_center_logical_width(&m) * scale).round();
                        let h = (640.0 * scale).round();
                        let rects = compute_control_center_layout(&m, w, h, scale);
                        check_rects_into(
                            &format!("cc-shield {lang:?} {tab:?} {status_name} n={n} x{scale}"),
                            &rects,
                            w,
                            h,
                            &mut local_overlaps,
                        );
                        let paint_this_cc = n == 80
                            && ((status_name == "recording" && (scale == 1.0 || scale == 3.0))
                                || (matches!(
                                    tab,
                                    ControlCenterTab::Present | ControlCenterTab::Settings
                                ) && scale == 1.75));
                        if paint_this_cc {
                            let mut cpm = Pixmap::new(w as u32, h as u32).expect("cc pixmap");
                            paint_control_center(
                                &mut cpm.as_mut(),
                                &m,
                                &rects,
                                &theme,
                                None,
                                true,
                                scale,
                            );
                        }
                    }
                }
            }
        }
    }

    strings::set_language(strings::Lang::Vi);
    truncations.extend(ui_hud::text::take_truncations());
    let _ = truncations;

    local_overlaps.sort();
    local_overlaps.dedup();
    assert!(
        local_overlaps.is_empty(),
        "controls overlap:\n{}",
        local_overlaps.join("\n")
    );
}
