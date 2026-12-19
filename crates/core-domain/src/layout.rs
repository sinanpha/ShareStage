/// Horizontal split proportion between left and right panes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SplitRatio {
    Even50,
    Left60,
    Left40,
}

impl SplitRatio {
    /// Returns the fraction of usable width allocated to the left pane.
    pub fn as_f32(&self) -> f32 {
        match self {
            SplitRatio::Even50 => 0.5,
            SplitRatio::Left60 => 0.6,
            SplitRatio::Left40 => 0.4,
        }
    }
}

/// Axis-aligned rectangle in floating-point pixel coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl RectF {
    const ZERO: Self = Self {
        x: 0.0,
        y: 0.0,
        width: 0.0,
        height: 0.0,
    };
}

/// Calculated rectangles for a side-by-side split view with a central divider.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SplitLayout {
    pub left: RectF,
    pub divider: RectF,
    pub right: RectF,
}

/// Fits a `src_w` x `src_h` source inside `dst` while preserving aspect ratio (letterbox/pillarbox).
pub fn compute_aspect_fit(src_w: u32, src_h: u32, dst: RectF) -> RectF {
    if src_w == 0
        || src_h == 0
        || !dst.x.is_finite()
        || !dst.y.is_finite()
        || !dst.width.is_finite()
        || !dst.height.is_finite()
        || dst.width <= 0.0
        || dst.height <= 0.0
    {
        return RectF::ZERO;
    }

    let sw = src_w as f32;
    let sh = src_h as f32;
    let scale = (dst.width / sw).min(dst.height / sh);
    let width = sw * scale;
    let height = sh * scale;
    let x = dst.x + (dst.width - width) * 0.5;
    let y = dst.y + (dst.height - height) * 0.5;

    RectF {
        x,
        y,
        width,
        height,
    }
}

/// Smallest fit scale at which a source a little larger than its target is shown 1:1 with its
/// edges cropped instead of shrunk. Shrinking by a few percent resamples every pixel and
/// softens text; cropping a thin band off each edge keeps it pixel-sharp.
pub const CROP_FILL_MIN_SCALE: f32 = 0.9;

/// True when a `src_w` x `src_h` source must shrink to fit `dst_w` x `dst_h`, but by less than
/// [`CROP_FILL_MIN_SCALE`], so it is better shown 1:1 with its edges cropped.
pub fn crops_instead_of_shrinking(src_w: u32, src_h: u32, dst_w: f32, dst_h: f32) -> bool {
    if src_w == 0 || src_h == 0 || !dst_w.is_finite() || !dst_h.is_finite() {
        return false;
    }
    let scale = (dst_w / src_w as f32).min(dst_h / src_h as f32);
    (CROP_FILL_MIN_SCALE..1.0).contains(&scale)
}

/// Like [`compute_aspect_fit`], except that a source only slightly larger than `dst` (see
/// [`crops_instead_of_shrinking`]) is placed 1:1 and centered, overflowing `dst` evenly so
/// its edges are cropped. The returned rect is pixel-aligned in that case.
pub fn compute_crop_or_fit(src_w: u32, src_h: u32, dst: RectF) -> RectF {
    if !crops_instead_of_shrinking(src_w, src_h, dst.width, dst.height)
        || !dst.x.is_finite()
        || !dst.y.is_finite()
    {
        return compute_aspect_fit(src_w, src_h, dst);
    }
    let width = src_w as f32;
    let height = src_h as f32;
    RectF {
        x: (dst.x - ((width - dst.width) * 0.5).floor()).round(),
        y: (dst.y - ((height - dst.height) * 0.5).floor()).round(),
        width,
        height,
    }
}

/// Computes left, divider, and right rectangles for a `dst_w` x `dst_h` canvas.
pub fn compute_split_layout(
    dst_w: u32,
    dst_h: u32,
    ratio: SplitRatio,
    divider_px: f32,
) -> SplitLayout {
    if dst_w == 0 || dst_h == 0 {
        return SplitLayout {
            left: RectF::ZERO,
            divider: RectF::ZERO,
            right: RectF::ZERO,
        };
    }

    let total_w = dst_w as f32;
    let total_h = dst_h as f32;
    let div_w = if divider_px.is_finite() {
        divider_px.clamp(0.0, total_w)
    } else {
        0.0
    };
    let usable_w = (total_w - div_w).max(0.0);
    let left_w = usable_w * ratio.as_f32();
    let right_w = usable_w - left_w;

    SplitLayout {
        left: RectF {
            x: 0.0,
            y: 0.0,
            width: left_w,
            height: total_h,
        },
        divider: RectF {
            x: left_w,
            y: 0.0,
            width: div_w,
            height: total_h,
        },
        right: RectF {
            x: left_w + div_w,
            y: 0.0,
            width: right_w,
            height: total_h,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(width: f32, height: f32) -> RectF {
        RectF {
            x: 0.0,
            y: 0.0,
            width,
            height,
        }
    }

    #[test]
    fn crop_or_fit_shows_a_slightly_larger_source_one_to_one_cropped_evenly() {
        // A maximized 2880x1648 window on a stage client a few percent smaller.
        let r = compute_crop_or_fit(2880, 1648, rect(2862.0, 1590.0));
        assert_eq!(
            r,
            RectF {
                x: -9.0,
                y: -29.0,
                width: 2880.0,
                height: 1648.0
            }
        );
        // An odd one-pixel overflow on one axis only.
        let r = compute_crop_or_fit(1919, 1079, rect(1918.0, 1078.0));
        // The odd pixel comes off the right and bottom edges.
        assert_eq!(
            r,
            RectF {
                x: 0.0,
                y: 0.0,
                width: 1919.0,
                height: 1079.0
            }
        );
    }

    #[test]
    fn crop_or_fit_keeps_aspect_fit_for_exact_large_shrinks_and_upscales() {
        let exact = compute_crop_or_fit(1920, 1080, rect(1920.0, 1080.0));
        assert_eq!(exact, compute_aspect_fit(1920, 1080, rect(1920.0, 1080.0)));
        // Shrinking by more than 10% still scales the whole picture down.
        let big = compute_crop_or_fit(2880, 1648, rect(1920.0, 1080.0));
        assert_eq!(big, compute_aspect_fit(2880, 1648, rect(1920.0, 1080.0)));
        assert!(big.width <= 1920.0 && big.height <= 1080.0);
        // A smaller source is not cropped.
        let up = compute_crop_or_fit(1280, 720, rect(1920.0, 1080.0));
        assert_eq!(up, compute_aspect_fit(1280, 720, rect(1920.0, 1080.0)));
    }

    #[test]
    fn crops_instead_of_shrinking_draws_the_line_at_ninety_percent() {
        assert!(crops_instead_of_shrinking(1000, 500, 900.0, 500.0));
        assert!(!crops_instead_of_shrinking(1000, 500, 899.0, 500.0));
        assert!(!crops_instead_of_shrinking(1000, 500, 1000.0, 500.0));
        assert!(!crops_instead_of_shrinking(0, 500, 900.0, 500.0));
        assert!(!crops_instead_of_shrinking(1000, 500, f32::NAN, 500.0));
    }

    #[test]
    fn aspect_fit_16_10_on_16_10_projector_has_zero_bars() {
        let dst = RectF {
            x: 0.0,
            y: 0.0,
            width: 1920.0,
            height: 1200.0,
        };
        let r = compute_aspect_fit(2560, 1600, dst);
        assert!((r.x - 0.0).abs() < 0.01 && (r.y - 0.0).abs() < 0.01);
        assert!((r.width - 1920.0).abs() < 0.01 && (r.height - 1200.0).abs() < 0.01);
    }

    #[test]
    fn aspect_fit_4_3_and_portrait_and_21_9_on_1080p() {
        let dst = RectF {
            x: 0.0,
            y: 0.0,
            width: 1920.0,
            height: 1080.0,
        };
        let r43 = compute_aspect_fit(1600, 1200, dst);
        assert!((r43.width - 1440.0).abs() < 0.5 && (r43.x - 240.0).abs() < 0.5);
        let r219 = compute_aspect_fit(2560, 1080, dst);
        assert!((r219.width - 1920.0).abs() < 0.5 && (r219.height - 810.0).abs() < 0.5);
        let rport = compute_aspect_fit(600, 1200, dst);
        assert!((rport.height - 1080.0).abs() < 0.5 && (rport.width - 540.0).abs() < 0.5);
    }

    #[test]
    fn split_layout_respects_ratios_and_2px_divider() {
        let s60 = compute_split_layout(1920, 1080, SplitRatio::Left60, 2.0);
        assert!((s60.divider.width - 2.0).abs() < 0.01);
        assert!((s60.left.width + s60.divider.width + s60.right.width - 1920.0).abs() < 0.01);
        assert!(s60.left.width > s60.right.width);
    }

    #[test]
    fn zero_dimensions_return_zero_rects_without_nan_or_panic() {
        let dst = RectF {
            x: 10.0,
            y: 20.0,
            width: 1920.0,
            height: 1080.0,
        };
        let fit_zero_src = compute_aspect_fit(0, 0, dst);
        assert_eq!(
            fit_zero_src,
            RectF {
                x: 0.0,
                y: 0.0,
                width: 0.0,
                height: 0.0
            }
        );
        assert!(!fit_zero_src.x.is_nan() && !fit_zero_src.width.is_nan());

        let fit_zero_dst = compute_aspect_fit(
            1920,
            1080,
            RectF {
                x: 0.0,
                y: 0.0,
                width: 0.0,
                height: 0.0,
            },
        );
        assert_eq!(
            fit_zero_dst,
            RectF {
                x: 0.0,
                y: 0.0,
                width: 0.0,
                height: 0.0
            }
        );

        let split_zero = compute_split_layout(0, 0, SplitRatio::Even50, 2.0);
        let zero = RectF {
            x: 0.0,
            y: 0.0,
            width: 0.0,
            height: 0.0,
        };
        assert_eq!(split_zero.left, zero);
        assert_eq!(split_zero.divider, zero);
        assert_eq!(split_zero.right, zero);
    }

    #[test]
    fn split_layout_even_and_left40_and_offset_aspect_fit() {
        let s50 = compute_split_layout(1002, 500, SplitRatio::Even50, 2.0);
        assert!((s50.left.width - 500.0).abs() < 0.01);
        assert!((s50.divider.x - 500.0).abs() < 0.01);
        assert!((s50.right.x - 502.0).abs() < 0.01);
        assert!((s50.right.width - 500.0).abs() < 0.01);

        let s40 = compute_split_layout(1002, 500, SplitRatio::Left40, 2.0);
        assert!((s40.left.width - 400.0).abs() < 0.01);
        assert!((s40.right.width - 600.0).abs() < 0.01);

        let fitted_in_right = compute_aspect_fit(1600, 1200, s40.right);
        assert!((fitted_in_right.width - 600.0).abs() < 0.01);
        assert!((fitted_in_right.height - 450.0).abs() < 0.01);
        assert!((fitted_in_right.x - 402.0).abs() < 0.01);
        assert!((fitted_in_right.y - 25.0).abs() < 0.01);
    }
}
