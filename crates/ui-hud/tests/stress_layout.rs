//! Odd inputs against layout and paint: many windows, strange titles, every common DPI.

use core_domain::{PrivacyDecision, RuleId, WindowId, WindowInfo};
use tiny_skia::Pixmap;
use ui_hud::{
    compute_control_center_layout, compute_pill_layout, compute_switcher_layout,
    paint_control_center, paint_floating_pill, paint_quick_switcher, ControlCenterTab, LayoutRect,
    PickerWindowEntry, Theme, UiModel,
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
            is_active_primary: i == 1,
            is_active_secondary: false,
        })
        .collect();
    m
}

fn check_rects(what: &str, rects: &[LayoutRect], w: f32, h: f32) {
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
                overlaps().push(format!("{what}: {:?} overlaps {:?}", a.target, b.target));
            }
        }
    }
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
            paint_quick_switcher(&mut pm.as_mut(), &m, &srects, &theme, true, scale);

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
