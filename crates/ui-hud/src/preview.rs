//! What a live window preview shows.

use core_domain::WindowId;

use crate::strings::{self, Lang};

/// What a preview box shows for its window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewState {
    /// Windows composes the live image of the window into the box.
    Live,
    /// The window is minimized: there is no image to show.
    Minimized,
    /// The window is gone, cloaked, or Windows refused the thumbnail.
    Unavailable,
    /// The recording is paused for privacy: no live image of it may be shown.
    PrivacyPaused,
}

/// Fits a `src_w`×`src_h` image into the box `dst` (left, top, right, bottom) keeping
/// its aspect, centred, rounded to whole pixels. Returns `dst` when the source has no size.
pub fn fit_rect(dst: (i32, i32, i32, i32), src_w: u32, src_h: u32) -> (i32, i32, i32, i32) {
    let (left, top, right, bottom) = dst;
    let (box_w, box_h) = (f64::from(right - left), f64::from(bottom - top));
    if src_w == 0 || src_h == 0 || box_w <= 0.0 || box_h <= 0.0 {
        return dst;
    }
    let scale = (box_w / f64::from(src_w)).min(box_h / f64::from(src_h));
    let (w, h) = (f64::from(src_w) * scale, f64::from(src_h) * scale);
    let (cx, cy) = (f64::from(left) + box_w / 2.0, f64::from(top) + box_h / 2.0);
    (
        (cx - w / 2.0).round() as i32,
        (cy - h / 2.0).round() as i32,
        (cx + w / 2.0).round() as i32,
        (cy + h / 2.0).round() as i32,
    )
}

/// What the recording's own preview (bar flyout, Record tab) shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordingPreview {
    /// The recorded window is being captured: show it live.
    Live { hwnd: WindowId, title: String },
    /// The recording is auto-paused for privacy: no live image of it may be shown.
    PrivacyPaused { title: String },
}

/// The text a preview box shows instead of a live image; `None` while it is live.
// Task 5 (the flyout and Record tab surfaces) is the first non-test caller.
#[cfg_attr(not(test), allow(dead_code))]
pub fn placeholder_text(state: PreviewState) -> Option<&'static str> {
    placeholder_text_in(state, strings::language())
}

/// [`placeholder_text`] in a given language.
pub fn placeholder_text_in(state: PreviewState, lang: Lang) -> Option<&'static str> {
    match state {
        PreviewState::Live => None,
        PreviewState::Minimized => Some(strings::PREVIEW_MINIMIZED.in_lang(lang)),
        PreviewState::Unavailable => Some(strings::PREVIEW_UNAVAILABLE.in_lang(lang)),
        PreviewState::PrivacyPaused => Some(strings::PREVIEW_PRIVACY_PAUSED.in_lang(lang)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_rect_keeps_the_source_aspect_and_centres_it() {
        // 300x200 into 320x180: height-bound, 270x180, centred horizontally.
        assert_eq!(fit_rect((10, 10, 330, 190), 300, 200), (35, 10, 305, 190));
        // 1920x1080 into 320x180 fills it exactly.
        assert_eq!(fit_rect((0, 0, 320, 180), 1920, 1080), (0, 0, 320, 180));
        // A tall source is height-bound and centred left/right.
        assert_eq!(fit_rect((0, 0, 320, 180), 100, 200), (115, 0, 205, 180));
        // A wide source is width-bound and centred top/bottom.
        assert_eq!(fit_rect((0, 0, 320, 180), 400, 100), (0, 50, 320, 130));
    }

    #[test]
    fn fit_rect_returns_the_box_when_the_source_has_no_size() {
        assert_eq!(fit_rect((5, 6, 100, 80), 0, 50), (5, 6, 100, 80));
        assert_eq!(fit_rect((5, 6, 100, 80), 50, 0), (5, 6, 100, 80));
    }

    #[test]
    fn placeholder_text_is_none_only_for_a_live_preview() {
        let vi = |s| placeholder_text_in(s, Lang::Vi);
        assert_eq!(vi(PreviewState::Live), None);
        assert_eq!(vi(PreviewState::Minimized), Some("Cửa sổ đang thu nhỏ"));
        assert_eq!(vi(PreviewState::Unavailable), Some("Không xem trước được"));
        assert_eq!(
            vi(PreviewState::PrivacyPaused),
            Some("Đã tạm dừng vì riêng tư")
        );
        // The current language is process-wide: one call, which must be one of the five.
        assert_eq!(placeholder_text(PreviewState::Live), None);
        let shown = placeholder_text(PreviewState::Minimized).unwrap();
        assert!(Lang::ALL
            .iter()
            .any(|l| shown == strings::PREVIEW_MINIMIZED.in_lang(*l)));
    }

    #[test]
    fn fit_rect_letterboxes_wide_and_pillarboxes_tall_sources() {
        assert_eq!(fit_rect((0, 0, 320, 180), 1920, 1080), (0, 0, 320, 180));
        assert_eq!(fit_rect((0, 0, 320, 180), 1000, 1000), (70, 0, 250, 180));
        assert_eq!(fit_rect((0, 0, 320, 180), 2000, 500), (0, 50, 320, 130));
        assert_eq!(fit_rect((10, 10, 330, 190), 0, 500), (10, 10, 330, 190));
    }
}
