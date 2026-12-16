//! Native Windows 11 DirectWrite + Direct2D software text rasterizer.
//!
//! Uses `Segoe UI Variable Text`, `Segoe UI Variable Display`, and `Segoe Fluent Icons` via
//! Windows' shared DirectWrite font collection (native hinting, Vietnamese diacritics, and
//! automatic font fallback) and caches tight 1-byte/px alpha masks for premultiplied
//! `SRC_OVER` compositing onto `tiny_skia::PixmapMut`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::strings::Lang;
use core_domain::RectF;
use tiny_skia::PixmapMut;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1DCRenderTarget, ID2D1Factory, ID2D1SolidColorBrush,
    D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_FEATURE_LEVEL_DEFAULT,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1_RENDER_TARGET_USAGE_NONE,
    D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, IDWriteTextLayout,
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_REGULAR, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_LINE_METRICS, DWRITE_TEXT_METRICS, DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GdiFlush, GetDC, ReleaseDC,
    SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ,
};
use windows_numerics::Vector2;

use crate::theme::Rgba;

const MAX_FORMATS: usize = 64;
const MAX_RUN_CACHE: usize = 384;
const MAX_GLYPH_CACHE: usize = 192;

/// Windows 11 Fluent font faces resolved via DirectWrite.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum FontFace {
    Regular,
    SemiBold,
    Display,
    Icons,
}

struct ScratchDib {
    memdc: HDC,
    hbm: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
    w: i32,
    h: i32,
}

impl ScratchDib {
    fn new(w: i32, h: i32) -> Option<Self> {
        let (w, h) = (w.max(16), h.max(16));
        unsafe {
            let screen = GetDC(None);
            let memdc = CreateCompatibleDC(Some(screen));
            ReleaseDC(None, screen);
            if memdc.is_invalid() {
                return None;
            }
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
            let Ok(hbm) = CreateDIBSection(Some(memdc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
            else {
                let _ = DeleteDC(memdc);
                return None;
            };
            if bits.is_null() {
                let _ = DeleteObject(hbm.into());
                let _ = DeleteDC(memdc);
                return None;
            }
            let old = SelectObject(memdc, hbm.into());
            if old.is_invalid() {
                let _ = DeleteObject(hbm.into());
                let _ = DeleteDC(memdc);
                return None;
            }
            Some(Self {
                memdc,
                hbm,
                old,
                bits: bits as *mut u8,
                w,
                h,
            })
        }
    }

    fn ensure(&mut self, w: i32, h: i32) -> bool {
        if self.w >= w && self.h >= h {
            return true;
        }
        let nw = ((w.max(self.w).max(16)) as u32)
            .next_power_of_two()
            .min(4096) as i32;
        let nh = ((h.max(self.h).max(16)) as u32)
            .next_power_of_two()
            .min(512) as i32;
        if let Some(next) = Self::new(nw.max(w), nh.max(h)) {
            *self = next;
            true
        } else {
            false
        }
    }

    #[inline]
    fn bytes(&self) -> &[u8] {
        let n = (self.w * self.h * 4) as usize;
        unsafe { std::slice::from_raw_parts(self.bits, n) }
    }
}

impl Drop for ScratchDib {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.memdc, self.old);
            let _ = DeleteObject(self.hbm.into());
            let _ = DeleteDC(self.memdc);
        }
    }
}

struct CachedRun {
    /// Tight cropped bounding box offset relative to layout origin `(x.round(), y.round())`.
    off_x: i32,
    off_y_top: i32,
    /// Vertical offset relative to `(x.round(), baseline.round())`.
    off_y_baseline: i32,
    w: i32,
    h: i32,
    layout_w: f32,
    layout_h: f32,
    advance: f32,
    alpha: Vec<u8>,
}

struct CachedGlyph {
    w: i32,
    h: i32,
    alpha: Vec<u8>,
}

struct Engine {
    dwrite: IDWriteFactory,
    _d2d: ID2D1Factory,
    rt: ID2D1DCRenderTarget,
    white: ID2D1SolidColorBrush,
    family_text: HSTRING,
    family_display: HSTRING,
    family_icons: Option<HSTRING>,
    scratch: Option<ScratchDib>,
    formats: HashMap<(FontFace, u32, Lang), IDWriteTextFormat>,
    runs: HashMap<(FontFace, u32, Lang, String), Rc<CachedRun>>,
    glyphs: HashMap<(u32, char), Rc<CachedGlyph>>,
}

thread_local! {
    static ENGINE: RefCell<Option<Engine>> = const { RefCell::new(None) };
}

fn family_exists(dwrite: &IDWriteFactory, name: PCWSTR) -> bool {
    unsafe {
        let mut coll = None;
        if dwrite.GetSystemFontCollection(&mut coll, false).is_err() {
            return false;
        }
        let Some(coll) = coll else { return false };
        let mut idx = 0u32;
        let mut exists = windows::core::BOOL(0);
        coll.FindFamilyName(name, &mut idx, &mut exists).is_ok() && exists.as_bool()
    }
}

fn pick_family(dwrite: &IDWriteFactory, candidates: &[PCWSTR], fallback: &str) -> HSTRING {
    for &c in candidates {
        if family_exists(dwrite, c) {
            return HSTRING::from(unsafe {
                c.to_string().unwrap_or_else(|_| fallback.to_string())
            });
        }
    }
    HSTRING::from(fallback)
}

fn create_engine() -> Option<Engine> {
    unsafe {
        let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).ok()?;
        let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).ok()?;
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            usage: D2D1_RENDER_TARGET_USAGE_NONE,
            minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
        };
        let rt = d2d.CreateDCRenderTarget(&props).ok()?;
        rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        let white = rt
            .CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 1.0,
                },
                None,
            )
            .ok()?;

        let family_text = pick_family(
            &dwrite,
            &[w!("Segoe UI Variable Text"), w!("Segoe UI")],
            "Segoe UI",
        );
        let family_display = pick_family(
            &dwrite,
            &[
                w!("Segoe UI Variable Display"),
                w!("Segoe UI Variable Text"),
                w!("Segoe UI"),
            ],
            "Segoe UI",
        );
        let family_icons = if family_exists(&dwrite, w!("Segoe Fluent Icons")) {
            Some(HSTRING::from("Segoe Fluent Icons"))
        } else if family_exists(&dwrite, w!("Segoe MDL2 Assets")) {
            Some(HSTRING::from("Segoe MDL2 Assets"))
        } else {
            None
        };

        Some(Engine {
            dwrite,
            _d2d: d2d,
            rt,
            white,
            family_text,
            family_display,
            family_icons,
            scratch: None,
            formats: HashMap::new(),
            runs: HashMap::new(),
            glyphs: HashMap::new(),
        })
    }
}

fn with_engine<R>(f: impl FnOnce(&mut Engine) -> R) -> Option<R> {
    ENGINE.with(|cell| {
        let mut g = cell.borrow_mut();
        if g.is_none() {
            *g = create_engine();
        }
        g.as_mut().map(f)
    })
}

/// Quantizes font size to 0.25 px so cache keys stay compact without visible precision loss.
#[inline]
fn size_key(size: f32) -> u32 {
    (size.clamp(1.0, 256.0) * 4.0).round() as u32
}

struct LayoutMetrics {
    layout: IDWriteTextLayout,
    width: f32,
    advance: f32,
    height: f32,
    baseline: f32,
}

impl Engine {
    fn format_for(&mut self, face: FontFace, size: f32) -> Option<IDWriteTextFormat> {
        if !size.is_finite() || size <= 0.0 {
            return None;
        }
        let sk = size_key(size);
        // The UI language picks the locale, so Chinese, Japanese and Korean text falls back to
        // each language's own font (Microsoft YaHei, Yu Gothic, Malgun Gothic).
        let lang = crate::strings::language();
        if let Some(fmt) = self.formats.get(&(face, sk, lang)) {
            return Some(fmt.clone());
        }
        let (family, weight): (&HSTRING, DWRITE_FONT_WEIGHT) = match face {
            FontFace::Regular => (&self.family_text, DWRITE_FONT_WEIGHT_REGULAR),
            FontFace::SemiBold => (&self.family_text, DWRITE_FONT_WEIGHT_SEMI_BOLD),
            FontFace::Display => (&self.family_display, DWRITE_FONT_WEIGHT_SEMI_BOLD),
            FontFace::Icons => (self.family_icons.as_ref()?, DWRITE_FONT_WEIGHT_REGULAR),
        };
        let actual_size = sk as f32 / 4.0;
        let fmt = unsafe {
            let f = self
                .dwrite
                .CreateTextFormat(
                    family,
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    actual_size,
                    &HSTRING::from(lang.locale()),
                )
                .ok()?;
            let _ = f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            f
        };
        if self.formats.len() >= MAX_FORMATS {
            self.formats.clear();
        }
        self.formats.insert((face, sk, lang), fmt.clone());
        Some(fmt)
    }

    fn layout_for(&mut self, face: FontFace, size: f32, text: &str) -> Option<LayoutMetrics> {
        let fmt = self.format_for(face, size)?;
        let wide: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let layout = self
                .dwrite
                .CreateTextLayout(&wide, &fmt, 100_000.0, 100_000.0)
                .ok()?;
            let mut m = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut m).ok()?;
            let mut lm = [DWRITE_LINE_METRICS::default(); 1];
            let mut count = 0u32;
            let baseline = if layout.GetLineMetrics(Some(&mut lm), &mut count).is_ok() && count > 0
            {
                lm[0].baseline
            } else {
                size * 0.8
            };
            Some(LayoutMetrics {
                layout,
                width: m.width,
                advance: m.widthIncludingTrailingWhitespace,
                height: m.height,
                baseline,
            })
        }
    }

    fn rasterize_tight(
        &mut self,
        layout: &IDWriteTextLayout,
        w_est: f32,
        h_est: f32,
        pad: i32,
    ) -> Option<(i32, i32, i32, i32, Vec<u8>)> {
        let bw = (w_est.ceil() as i32 + pad * 2).clamp(1, 4096);
        let bh = (h_est.ceil() as i32 + pad * 2).clamp(1, 512);
        if self.scratch.is_none() {
            self.scratch = ScratchDib::new(bw.max(256), bh.max(64));
        }
        let scratch = self.scratch.as_mut()?;
        if !scratch.ensure(bw, bh) {
            return None;
        }
        let rc = RECT {
            left: 0,
            top: 0,
            right: bw,
            bottom: bh,
        };
        unsafe {
            self.rt.BindDC(scratch.memdc, &rc).ok()?;
            self.rt.BeginDraw();
            self.rt.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));
            self.rt.DrawTextLayout(
                Vector2 {
                    X: pad as f32,
                    Y: pad as f32,
                },
                layout,
                &self.white,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
            self.rt.EndDraw(None, None).ok()?;
            let _ = GdiFlush();
        }

        let stride = scratch.w as usize * 4;
        let bytes = scratch.bytes();
        let (mut min_x, mut min_y) = (bw, bh);
        let (mut max_x, mut max_y) = (-1i32, -1i32);
        for y in 0..bh {
            let row = y as usize * stride;
            for x in 0..bw {
                if bytes[row + x as usize * 4 + 3] != 0 {
                    if x < min_x {
                        min_x = x;
                    }
                    if x > max_x {
                        max_x = x;
                    }
                    if y < min_y {
                        min_y = y;
                    }
                    if y > max_y {
                        max_y = y;
                    }
                }
            }
        }
        if max_x < min_x || max_y < min_y {
            return Some((0, 0, 0, 0, Vec::new()));
        }
        let tw = max_x - min_x + 1;
        let th = max_y - min_y + 1;
        let mut alpha = vec![0u8; (tw * th) as usize];
        for y in 0..th {
            let src_row = (min_y + y) as usize * stride + min_x as usize * 4;
            let dst_row = (y * tw) as usize;
            for x in 0..tw as usize {
                alpha[dst_row + x] = bytes[src_row + x * 4 + 3];
            }
        }
        Some((min_x - pad, min_y - pad, tw, th, alpha))
    }

    fn measure(&mut self, face: FontFace, size: f32, text: &str) -> f32 {
        if text.is_empty() || !size.is_finite() || size <= 0.0 {
            return 0.0;
        }
        let sk = size_key(size);
        if let Some(hit) = self
            .runs
            .get(&(face, sk, crate::strings::language(), text.to_string()))
        {
            return hit.advance;
        }
        self.layout_for(face, size, text)
            .map(|m| m.advance)
            .unwrap_or(0.0)
    }

    fn get_or_raster_run(
        &mut self,
        face: FontFace,
        size: f32,
        text: &str,
    ) -> Option<Rc<CachedRun>> {
        if text.is_empty() || !size.is_finite() || size <= 0.0 {
            return None;
        }
        let sk = size_key(size);
        let key = (face, sk, crate::strings::language(), text.to_string());
        if let Some(hit) = self.runs.get(&key) {
            return Some(Rc::clone(hit));
        }
        let metrics = self.layout_for(face, size, text)?;
        let pad = (size * 0.25).ceil().clamp(3.0, 16.0) as i32;
        let (dx, dy, tw, th, alpha) =
            self.rasterize_tight(&metrics.layout, metrics.advance, metrics.height, pad)?;
        let run = Rc::new(CachedRun {
            off_x: dx,
            off_y_top: dy,
            off_y_baseline: dy - metrics.baseline.round() as i32,
            w: tw,
            h: th,
            layout_w: metrics.width,
            layout_h: metrics.height,
            advance: metrics.advance,
            alpha,
        });
        if self.runs.len() >= MAX_RUN_CACHE {
            self.runs.clear();
        }
        self.runs.insert(key, Rc::clone(&run));
        Some(run)
    }

    fn get_or_raster_glyph(&mut self, size: f32, ch: char) -> Option<Rc<CachedGlyph>> {
        if !size.is_finite() || size <= 0.0 {
            return None;
        }
        let sk = size_key(size);
        if let Some(hit) = self.glyphs.get(&(sk, ch)) {
            return Some(Rc::clone(hit));
        }
        let mut buf = [0u8; 4];
        let s = ch.encode_utf8(&mut buf);
        let metrics = self.layout_for(FontFace::Icons, size, s)?;
        let pad = (size * 0.35).ceil().clamp(4.0, 16.0) as i32;
        let (_, _, tw, th, alpha) = self.rasterize_tight(
            &metrics.layout,
            metrics.advance.max(size),
            metrics.height.max(size),
            pad,
        )?;
        let g = Rc::new(CachedGlyph {
            w: tw,
            h: th,
            alpha,
        });
        if self.glyphs.len() >= MAX_GLYPH_CACHE {
            self.glyphs.clear();
        }
        self.glyphs.insert((sk, ch), Rc::clone(&g));
        Some(g)
    }
}

#[inline]
fn is_combining_mark(ch: char) -> bool {
    matches!(
        ch,
        '\u{0300}'..='\u{036F}'
            | '\u{1AB0}'..='\u{1AFF}'
            | '\u{1DC0}'..='\u{1DFF}'
            | '\u{20D0}'..='\u{20FF}'
            | '\u{FE20}'..='\u{FE2F}'
    )
}

#[inline]
fn blend_alpha_mask(
    pm: &mut PixmapMut<'_>,
    dst_x: i32,
    dst_y: i32,
    w: i32,
    h: i32,
    alpha: &[u8],
    color: Rgba,
) {
    if w <= 0 || h <= 0 || color[3] == 0 {
        return;
    }
    let (pw, ph) = (pm.width() as i32, pm.height() as i32);
    let data = pm.data_mut();
    let x0 = dst_x.max(0);
    let y0 = dst_y.max(0);
    let x1 = (dst_x + w).min(pw);
    let y1 = (dst_y + h).min(ph);
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let ca = color[3] as f32 / 255.0;
    let cr = color[0] as f32;
    let cg = color[1] as f32;
    let cb = color[2] as f32;
    for py in y0..y1 {
        let sy = (py - dst_y) * w;
        let dst_row = py * pw;
        for px in x0..x1 {
            let cov = alpha[(sy + (px - dst_x)) as usize];
            if cov == 0 {
                continue;
            }
            let a = ca * (cov as f32 / 255.0);
            let inv = 1.0 - a;
            let idx = ((dst_row + px) * 4) as usize;
            data[idx] = (cr * a + data[idx] as f32 * inv + 0.5).min(255.0) as u8;
            data[idx + 1] = (cg * a + data[idx + 1] as f32 * inv + 0.5).min(255.0) as u8;
            data[idx + 2] = (cb * a + data[idx + 2] as f32 * inv + 0.5).min(255.0) as u8;
            data[idx + 3] = (255.0 * a + data[idx + 3] as f32 * inv + 0.5).min(255.0) as u8;
        }
    }
}

/// Measures the advance width of `text` in pixels at `size`.
pub fn text_width(face: FontFace, size: f32, text: &str) -> f32 {
    with_engine(|e| e.measure(face, size, text)).unwrap_or(0.0)
}

/// Truncates `text` with `"…"` via binary search so it fits within `max_w` pixels.
static TRUNCATION_LOG: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static TRUNCATED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// Test aid: starts recording every text that [`fit_text`] had to cut with "…".
#[doc(hidden)]
pub fn record_truncations() {
    TRUNCATION_LOG.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// Test aid: the texts cut since the last call, each once.
#[doc(hidden)]
pub fn take_truncations() -> Vec<String> {
    let mut v = TRUNCATED
        .lock()
        .map(|mut l| std::mem::take(&mut *l))
        .unwrap_or_default();
    v.sort();
    v.dedup();
    v
}

pub fn fit_text(face: FontFace, size: f32, text: &str, max_w: f32) -> String {
    if !max_w.is_finite() || max_w <= 0.0 || text.is_empty() {
        return String::new();
    }
    if text_width(face, size, text) <= max_w {
        return text.to_string();
    }
    if TRUNCATION_LOG.load(std::sync::atomic::Ordering::Relaxed) {
        if let Ok(mut log) = TRUNCATED.lock() {
            log.push(text.to_string());
        }
    }

    // Collect valid cluster end byte indices so combining marks (NFD Vietnamese) are never split.
    let mut cuts = Vec::new();
    let mut iter = text.char_indices().peekable();
    while let Some((idx, ch)) = iter.next() {
        let end = idx + ch.len_utf8();
        let next_is_combining = iter
            .peek()
            .is_some_and(|&(_, next)| is_combining_mark(next));
        if !next_is_combining {
            cuts.push(end);
        }
    }

    let mut best = if text_width(face, size, "…") <= max_w {
        "…".to_string()
    } else {
        String::new()
    };
    let (mut lo, mut hi) = (0usize, cuts.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let prefix = text[..cuts[mid - 1]].trim_end();
        let cand = format!("{prefix}…");
        if text_width(face, size, &cand) <= max_w {
            best = cand;
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    best
}

/// Word-wraps `text` into at most `max_lines` lines fitting `max_w`, ellipsizing overflow.
pub fn wrap_text(
    face: FontFace,
    size: f32,
    text: &str,
    max_w: f32,
    max_lines: usize,
) -> Vec<String> {
    if max_lines == 0 || !max_w.is_finite() || max_w <= 0.0 || text.is_empty() {
        return Vec::new();
    }
    let mut lines: Vec<String> = Vec::new();
    for para in text.split('\n') {
        let mut cur = String::new();
        for word in para.split_whitespace() {
            let cand = if cur.is_empty() {
                word.to_string()
            } else {
                format!("{cur} {word}")
            };
            if cur.is_empty() || text_width(face, size, &cand) <= max_w {
                cur = cand;
            } else {
                lines.push(std::mem::take(&mut cur));
                cur = word.to_string();
            }
        }
        if !cur.is_empty() {
            lines.push(cur);
        }
    }
    if lines.len() > max_lines {
        let rest = lines[max_lines - 1..].join(" ");
        lines.truncate(max_lines - 1);
        lines.push(rest);
    }
    lines
        .into_iter()
        .map(|line| fit_text(face, size, &line, max_w))
        .collect()
}

/// Draws `text` with layout top-left `(x, y)` onto `pm` using premultiplied alpha blending.
pub fn draw_text(
    pm: &mut PixmapMut<'_>,
    face: FontFace,
    size: f32,
    text: &str,
    x: f32,
    y: f32,
    color: Rgba,
) {
    let Some(run) = with_engine(|e| e.get_or_raster_run(face, size, text)).flatten() else {
        return;
    };
    let dx = x.round() as i32 + run.off_x;
    let dy = y.round() as i32 + run.off_y_top;
    blend_alpha_mask(pm, dx, dy, run.w, run.h, &run.alpha, color);
}

/// Draws `text` with baseline at `baseline` and returns the ending `x` coordinate.
pub fn draw_text_baseline(
    pm: &mut PixmapMut<'_>,
    face: FontFace,
    size: f32,
    text: &str,
    x: f32,
    baseline: f32,
    color: Rgba,
) -> f32 {
    let Some(run) = with_engine(|e| e.get_or_raster_run(face, size, text)).flatten() else {
        return x;
    };
    let dx = x.round() as i32 + run.off_x;
    let dy = baseline.round() as i32 + run.off_y_baseline;
    blend_alpha_mask(pm, dx, dy, run.w, run.h, &run.alpha, color);
    x + run.advance
}

/// Draws `text` centered inside `rect` (preserving shared baseline alignment for text faces,
/// and centering tight glyph bounds for `FontFace::Icons`).
pub fn draw_text_centered(
    pm: &mut PixmapMut<'_>,
    face: FontFace,
    size: f32,
    text: &str,
    rect: RectF,
    color: Rgba,
) {
    let Some(run) = with_engine(|e| e.get_or_raster_run(face, size, text)).flatten() else {
        return;
    };
    let (dx, dy) = if face == FontFace::Icons {
        (
            (rect.x + (rect.width - run.w as f32) * 0.5).round() as i32,
            (rect.y + (rect.height - run.h as f32) * 0.5).round() as i32,
        )
    } else {
        let x = rect.x + (rect.width - run.layout_w) * 0.5;
        let y = rect.y + (rect.height - run.layout_h) * 0.5;
        (
            x.round() as i32 + run.off_x,
            y.round() as i32 + run.off_y_top,
        )
    };
    blend_alpha_mask(pm, dx, dy, run.w, run.h, &run.alpha, color);
}

/// Draws a single `Segoe Fluent Icons` glyph centered at `(cx, cy)`.
pub fn draw_glyph_centered(
    pm: &mut PixmapMut<'_>,
    size: f32,
    ch: char,
    cx: f32,
    cy: f32,
    color: Rgba,
) {
    let Some(g) = with_engine(|e| e.get_or_raster_glyph(size, ch)).flatten() else {
        return;
    };
    let dx = (cx - g.w as f32 / 2.0).round() as i32;
    let dy = (cy - g.h as f32 / 2.0).round() as i32;
    blend_alpha_mask(pm, dx, dy, g.w, g.h, &g.alpha, color);
}

/// Releases the thread-local Direct2D/DirectWrite scratch DIB.
pub fn release_text_scratch() {
    ENGINE.with(|cell| {
        if let Ok(mut g) = cell.try_borrow_mut() {
            if let Some(e) = g.as_mut() {
                e.scratch = None;
            }
        }
    });
}

/// Releases DirectWrite / Direct2D COM objects before process exit to avoid teardown races.
pub fn shutdown_text_engine() {
    ENGINE.with(|cell| {
        if let Ok(mut g) = cell.try_borrow_mut() {
            g.take();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use tiny_skia::Pixmap;

    #[test]
    fn directwrite_measures_and_truncates_vietnamese_diacritics() {
        let w = text_width(FontFace::Regular, 14.0, "Đóng băng màn chiếu");
        assert!(w > 40.0);
        let fitted = fit_text(FontFace::Regular, 14.0, "Mở khóa tạm cửa sổ Zalo", w * 0.5);
        assert!(fitted.ends_with('…'));
        assert!(text_width(FontFace::Regular, 14.0, &fitted) <= w * 0.5);
    }

    #[test]
    fn directwrite_wraps_and_rasterizes_vietnamese_text() {
        let text = "Cửa sổ Zalo sẽ hiển thị lên máy chiếu và Teams cho tới khi bạn đổi cửa sổ";
        let max_w = text_width(FontFace::Regular, 14.0, "Cửa sổ Zalo sẽ hiển thị") + 1.0;
        let lines = wrap_text(FontFace::Regular, 14.0, text, max_w, 2);
        assert_eq!(lines.len(), 2);
        assert!(lines[1].ends_with('…'));
        assert!(lines
            .iter()
            .all(|l| text_width(FontFace::Regular, 14.0, l) <= max_w));

        let mut pm = Pixmap::new(240, 48).unwrap();
        draw_text(
            &mut pm.as_mut(),
            FontFace::SemiBold,
            14.0,
            "Đóng băng màn chiếu",
            8.0,
            8.0,
            [255, 255, 255, 255],
        );
        let lit = pm
            .data()
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[3] > 0)
            .count();
        assert!(lit > 40, "expected rasterized Vietnamese pixels, got {lit}");

        let mut centered = Pixmap::new(120, 32).unwrap();
        draw_text_centered(
            &mut centered.as_mut(),
            FontFace::Regular,
            14.0,
            "Mở khóa",
            RectF {
                x: 0.0,
                y: 0.0,
                width: 120.0,
                height: 32.0,
            },
            [255, 255, 255, 255],
        );
        let centered_lit = centered
            .data()
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[3] > 0)
            .count();
        assert!(centered_lit > 20);
    }

    #[test]
    fn fit_text_and_wrap_text_handle_empty_and_zero_bounds() {
        assert_eq!(fit_text(FontFace::Regular, 14.0, "ShareStage", 0.0), "");
        assert_eq!(fit_text(FontFace::Regular, 14.0, "", 100.0), "");
        assert_eq!(
            fit_text(FontFace::Regular, 14.0, "ShareStage", 500.0),
            "ShareStage"
        );
        assert!(wrap_text(FontFace::Regular, 14.0, "Một hai", 100.0, 0).is_empty());
        assert!(wrap_text(FontFace::Regular, 14.0, "", 100.0, 3).is_empty());
    }
}
