//! The ShareStage logo: a blue-to-violet rounded square with a faint window behind a solid
//! white window ("the window you pick is the one that is shown").
//!
//! Depends on `tiny_skia` only, so `crates/app/build.rs` can include this file to bake the
//! same artwork into the executable's icon.

use tiny_skia::{
    Color, FillRule, GradientStop, LinearGradient, Paint, PathBuilder, Pixmap, Point, Rect,
    SpreadMode, Transform,
};

const KAPPA: f32 = 0.552_284_8;

/// Top-left gradient colour of the badge (RGB).
pub const LOGO_TOP: [u8; 3] = [0x2B, 0x7F, 0xFF];
/// Bottom-right gradient colour of the badge (RGB).
pub const LOGO_BOTTOM: [u8; 3] = [0x6A, 0x5C, 0xFF];

fn rounded_rect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<tiny_skia::Path> {
    let r = r.min(w * 0.5).min(h * 0.5).max(0.0);
    let mut pb = PathBuilder::new();
    if r <= 0.01 {
        pb.push_rect(Rect::from_xywh(x, y, w, h)?);
    } else {
        let k = r * KAPPA;
        let (x2, y2) = (x + w, y + h);
        pb.move_to(x + r, y);
        pb.line_to(x2 - r, y);
        pb.cubic_to(x2 - r + k, y, x2, y + r - k, x2, y + r);
        pb.line_to(x2, y2 - r);
        pb.cubic_to(x2, y2 - r + k, x2 - r + k, y2, x2 - r, y2);
        pb.line_to(x + r, y2);
        pb.cubic_to(x + r - k, y2, x, y2 - r + k, x, y2 - r);
        pb.line_to(x, y + r);
        pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
        pb.close();
    }
    pb.finish()
}

fn fill(pm: &mut Pixmap, path: &tiny_skia::Path, paint: &Paint<'_>) {
    pm.fill_path(path, paint, FillRule::Winding, Transform::identity(), None);
}

fn solid(r: u8, g: u8, b: u8, a: u8) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color(Color::from_rgba8(r, g, b, a));
    paint.anti_alias = true;
    paint
}

/// Renders the logo as a `size`×`size` premultiplied RGBA pixmap (`size` clamped to 16..=1024).
pub fn render_logo(size: u32) -> Option<Pixmap> {
    let size = size.clamp(16, 1024);
    let s = size as f32;
    let mut pm = Pixmap::new(size, size)?;
    // Snap edges to whole pixels so small sizes (16–32 px) stay crisp.
    let at = |f: f32| (f * s).round();

    let badge = rounded_rect_path(0.0, 0.0, s, s, s * 0.23)?;
    let [tr, tg, tb] = LOGO_TOP;
    let [br, bg, bb] = LOGO_BOTTOM;
    let shader = LinearGradient::new(
        Point::from_xy(0.0, 0.0),
        Point::from_xy(s, s),
        vec![
            GradientStop::new(0.0, Color::from_rgba8(tr, tg, tb, 255)),
            GradientStop::new(1.0, Color::from_rgba8(br, bg, bb, 255)),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    )?;
    let paint = Paint {
        shader,
        anti_alias: true,
        ..Paint::default()
    };
    fill(&mut pm, &badge, &paint);

    let r = (s * 0.07).max(1.5);
    // The window behind: faint.
    let (bx, by) = (at(0.18), at(0.20));
    let back = rounded_rect_path(bx, by, at(0.70) - bx, at(0.62) - by, r)?;
    fill(&mut pm, &back, &solid(255, 255, 255, 120));

    // The picked window in front: solid white with a title-bar rule.
    let (fx, fy) = (at(0.32), at(0.36));
    let (fw, fh) = (at(0.84) - fx, at(0.80) - fy);
    let front = rounded_rect_path(fx, fy, fw, fh, r)?;
    fill(&mut pm, &front, &solid(255, 255, 255, 255));
    if size >= 24 {
        let rule_y = at(0.46);
        let rule_h = (s * 0.03).round().max(1.0);
        if let Some(rule) = Rect::from_xywh(fx, rule_y, fw, rule_h) {
            pm.fill_rect(
                rule,
                &solid(190, 200, 255, 255),
                Transform::identity(),
                None,
            );
        }
    }
    Some(pm)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn px(pm: &Pixmap, x: u32, y: u32) -> [u8; 4] {
        let c = pm.pixel(x, y).unwrap().demultiply();
        [c.red(), c.green(), c.blue(), c.alpha()]
    }

    #[test]
    fn logo_has_transparent_corners_a_gradient_badge_and_a_white_front_window() {
        for size in [16, 20, 24, 32, 48, 64, 256] {
            let pm = render_logo(size).expect("render");
            assert_eq!((pm.width(), pm.height()), (size, size));
            assert_eq!(px(&pm, 0, 0)[3], 0, "{size}: rounded corner is transparent");
            let s = size as f32;
            let front = px(&pm, (s * 0.66) as u32, (s * 0.70) as u32);
            assert_eq!(front, [255, 255, 255, 255], "{size}: front window is white");
            // Badge edge below the windows: opaque and blue-violet.
            let edge = px(&pm, (s * 0.5) as u32, (s * 0.92) as u32);
            assert_eq!(edge[3], 255, "{size}");
            assert!(
                edge[2] > 200 && edge[0] < 140,
                "{size}: badge colour {edge:?}"
            );
        }
    }
}
