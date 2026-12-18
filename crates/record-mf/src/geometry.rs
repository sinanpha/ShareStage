use core_domain::{compute_aspect_fit, RectF};

const MAX_CANVAS_WIDTH: u32 = 3840;
const MAX_CANVAS_HEIGHT: u32 = 2160;
const MIN_CANVAS_DIM: u32 = 64;

/// Computes an even recording canvas size within 3840x2160 (minimum 64x64) preserving aspect ratio.
pub fn compute_record_canvas(src_w: u32, src_h: u32) -> (u32, u32) {
    if src_w == 0 || src_h == 0 {
        return (MIN_CANVAS_DIM, MIN_CANVAS_DIM);
    }

    let (scaled_w, scaled_h) = if src_w <= MAX_CANVAS_WIDTH && src_h <= MAX_CANVAS_HEIGHT {
        (src_w, src_h)
    } else {
        let sw = src_w as u64;
        let sh = src_h as u64;
        let mw = MAX_CANVAS_WIDTH as u64;
        let mh = MAX_CANVAS_HEIGHT as u64;
        if sw * mh >= sh * mw {
            (MAX_CANVAS_WIDTH, ((sh * mw) / sw) as u32)
        } else {
            (((sw * mh) / sh) as u32, MAX_CANVAS_HEIGHT)
        }
    };

    let even_w = (scaled_w & !1).clamp(MIN_CANVAS_DIM, MAX_CANVAS_WIDTH);
    let even_h = (scaled_h & !1).clamp(MIN_CANVAS_DIM, MAX_CANVAS_HEIGHT);
    (even_w, even_h)
}

/// Selects target H.264 video bitrate in bps based on canvas pixel count.
pub fn select_video_bitrate(width: u32, height: u32) -> u32 {
    let pixels = (width as u64) * (height as u64);
    if pixels <= 1280 * 720 {
        12_000_000
    } else if pixels <= 1920 * 1080 {
        20_000_000
    } else if pixels <= 2560 * 1440 {
        32_000_000
    } else {
        45_000_000
    }
}

/// Computes `(x, y, w, h)` aspect-fit placement strictly inside `dst_w x dst_h`.
pub fn fit_frame_in_canvas(src_w: u32, src_h: u32, dst_w: u32, dst_h: u32) -> (u32, u32, u32, u32) {
    if src_w == 0 || src_h == 0 || dst_w == 0 || dst_h == 0 {
        return (0, 0, 0, 0);
    }
    if src_w == dst_w && src_h == dst_h {
        return (0, 0, dst_w, dst_h);
    }

    let rect = compute_aspect_fit(
        src_w,
        src_h,
        RectF {
            x: 0.0,
            y: 0.0,
            width: dst_w as f32,
            height: dst_h as f32,
        },
    );

    let x = (rect.x.round().max(0.0) as u32).min(dst_w);
    let y = (rect.y.round().max(0.0) as u32).min(dst_h);
    let w = (rect.width.round().max(0.0) as u32).min(dst_w.saturating_sub(x));
    let h = (rect.height.round().max(0.0) as u32).min(dst_h.saturating_sub(y));
    (x, y, w, h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canvas_rounds_odd_dimensions_down_to_even() {
        assert_eq!(compute_record_canvas(1919, 1079), (1918, 1078));
    }

    #[test]
    fn canvas_lifts_tiny_and_zero_inputs_to_minimum_64() {
        assert_eq!(compute_record_canvas(10, 10), (64, 64));
        assert_eq!(compute_record_canvas(0, 0), (64, 64));
        assert_eq!(compute_record_canvas(0, 1080), (64, 64));
        assert_eq!(compute_record_canvas(1920, 0), (64, 64));
    }

    #[test]
    fn canvas_scales_down_5k_ultrawide_and_portrait_to_fit_4k_even() {
        assert_eq!(compute_record_canvas(5120, 2880), (3840, 2160));
        assert_eq!(compute_record_canvas(5120, 1440), (3840, 1080));
        assert_eq!(compute_record_canvas(1440, 2560), (1214, 2160));
    }

    #[test]
    fn canvas_does_not_upscale_standard_sizes() {
        assert_eq!(compute_record_canvas(1280, 720), (1280, 720));
        assert_eq!(compute_record_canvas(1920, 1080), (1920, 1080));
        assert_eq!(compute_record_canvas(3840, 2160), (3840, 2160));
    }

    #[test]
    fn bitrate_tiers_match_resolution_thresholds() {
        assert_eq!(select_video_bitrate(1280, 720), 12_000_000);
        assert_eq!(select_video_bitrate(640, 480), 12_000_000);
        assert_eq!(select_video_bitrate(1920, 1080), 20_000_000);
        assert_eq!(select_video_bitrate(1280, 722), 20_000_000);
        assert_eq!(select_video_bitrate(2560, 1440), 32_000_000);
        assert_eq!(select_video_bitrate(3840, 2160), 45_000_000);
    }

    #[test]
    fn fit_frame_in_canvas_handles_exact_letterbox_pillarbox_and_zero() {
        assert_eq!(
            fit_frame_in_canvas(1920, 1080, 1920, 1080),
            (0, 0, 1920, 1080)
        );
        assert_eq!(fit_frame_in_canvas(0, 1080, 1920, 1080), (0, 0, 0, 0));
        assert_eq!(fit_frame_in_canvas(1920, 1080, 0, 1080), (0, 0, 0, 0));

        // 4:3 inside 16:9 -> pillarbox
        let (x, y, w, h) = fit_frame_in_canvas(800, 600, 1920, 1080);
        assert_eq!((x, y, w, h), (240, 0, 1440, 1080));
        assert!(x + w <= 1920 && y + h <= 1080);

        // 21:9 inside 16:9 -> letterbox
        let (x, y, w, h) = fit_frame_in_canvas(2520, 1080, 1920, 1080);
        assert!(w == 1920 && h < 1080 && y > 0);
        assert!(x + w <= 1920 && y + h <= 1080);
    }
}
