//! `tiny-skia` drawing helpers, zero-copy 32-bit GDI `DibSurface`, and Windows 11 DWM Mica Alt / Acrylic helpers.

use core_domain::RectF;
use tiny_skia::{
    ColorU8, FillRule, FilterQuality, Mask, Paint, Path, PathBuilder, Pixmap, PixmapMut,
    PixmapPaint, PixmapRef, Rect, Stroke, Transform,
};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMSBT_MAINWINDOW, DWMSBT_TABBEDWINDOW,
    DWMSBT_TRANSIENTWINDOW, DWMWA_BORDER_COLOR, DWMWA_SYSTEMBACKDROP_TYPE,
    DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
    DWMWINDOWATTRIBUTE, DWM_SYSTEMBACKDROP_TYPE,
};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GdiFlush, GetDC,
    ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP, HDC,
    HGDIOBJ, SRCCOPY,
};
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::WindowsAndMessaging::{
    SetWindowPos, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
};

use crate::theme::{Palette, Rgba};

/// Swaps R and B channels in-place between `tiny-skia` RGBA and Win32 GDI BGRA.
#[inline]
pub fn swap_rgba_bgra_inplace(bytes: &mut [u8]) {
    let (chunks, _) = bytes.as_chunks_mut::<4>();
    for px in chunks {
        px.swap(0, 2);
    }
}

/// 32-bit top-down GDI DIB surface that `tiny-skia` draws into directly before `BitBlt`.
pub struct DibSurface {
    memdc: HDC,
    hbm: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
    w: i32,
    h: i32,
}

impl DibSurface {
    /// Allocates a new `w x h` 32-bit top-down DIB section backed by a compatible memory DC.
    pub fn new(w: i32, h: i32) -> Option<Self> {
        if w <= 0 || h <= 0 {
            return None;
        }
        let byte_len = (w as usize).checked_mul(h as usize)?.checked_mul(4)?;
        if byte_len > isize::MAX as usize {
            return None;
        }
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

    pub fn width(&self) -> i32 {
        self.w
    }

    pub fn height(&self) -> i32 {
        self.h
    }

    #[inline]
    pub fn bytes(&self) -> &[u8] {
        let n = (self.w as usize) * (self.h as usize) * 4;
        unsafe { std::slice::from_raw_parts(self.bits, n) }
    }

    #[inline]
    pub fn bytes_mut(&mut self) -> &mut [u8] {
        let n = (self.w as usize) * (self.h as usize) * 4;
        unsafe { std::slice::from_raw_parts_mut(self.bits, n) }
    }

    /// Clears all pixel bytes (including alpha) to 0 so DWM Mica/Acrylic shows through.
    pub fn clear_transparent(&mut self) {
        self.bytes_mut().fill(0);
    }

    /// Borrows the DIB memory as a `tiny-skia` `PixmapMut`.
    pub fn pixmap_mut(&mut self) -> Option<PixmapMut<'_>> {
        let (w, h) = (self.w as u32, self.h as u32);
        PixmapMut::from_bytes(self.bytes_mut(), w, h)
    }

    /// The memory DC the DIB is selected into.
    pub fn hdc(&self) -> HDC {
        self.memdc
    }

    /// Swaps R and B channels in-place (RGBA -> BGRA) and flushes GDI, ready for
    /// `UpdateLayeredWindow` (premultiplied BGRA).
    pub fn finish_bgra(&mut self) {
        swap_rgba_bgra_inplace(self.bytes_mut());
        unsafe {
            let _ = GdiFlush();
        }
    }

    /// Swaps R and B channels in-place (RGBA -> BGRA) and `BitBlt`s onto `hdc`.
    pub fn blit_to_hdc(&mut self, hdc: HDC) {
        swap_rgba_bgra_inplace(self.bytes_mut());
        unsafe {
            let _ = GdiFlush();
            let _ = BitBlt(hdc, 0, 0, self.w, self.h, Some(self.memdc), 0, 0, SRCCOPY);
        }
    }
}

impl Drop for DibSurface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.memdc, self.old);
            let _ = DeleteObject(self.hbm.into());
            let _ = DeleteDC(self.memdc);
        }
    }
}

// ---------------------------------------------------------------- tiny-skia helpers

#[inline]
fn solid_paint(color: Rgba, anti_alias: bool) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8(color[0], color[1], color[2], color[3]);
    p.anti_alias = anti_alias;
    p
}

#[inline]
fn is_valid_rect(r: RectF) -> bool {
    r.x.is_finite()
        && r.y.is_finite()
        && r.width.is_finite()
        && r.height.is_finite()
        && r.width > 0.0
        && r.height > 0.0
}

/// Builds a rounded rectangle path with uniform corner radius `radius`.
pub fn rounded_rect(rect: RectF, radius: f32) -> Option<Path> {
    if !is_valid_rect(rect) {
        return None;
    }
    let max_r = (rect.width * 0.5).min(rect.height * 0.5);
    let r = if radius.is_finite() {
        radius.clamp(0.0, max_r)
    } else {
        0.0
    };
    if r == 0.0 {
        return Some(PathBuilder::from_rect(Rect::from_xywh(
            rect.x,
            rect.y,
            rect.width,
            rect.height,
        )?));
    }
    let x = rect.x;
    let y = rect.y;
    let w = rect.width;
    let h = rect.height;
    let k = 0.5523 * r;
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}

/// Fills an axis-aligned rectangle without anti-aliasing.
pub fn fill_rect(pm: &mut PixmapMut<'_>, rect: RectF, color: Rgba) {
    if color[3] == 0 || !is_valid_rect(rect) {
        return;
    }
    if let Some(r) = Rect::from_xywh(rect.x, rect.y, rect.width, rect.height) {
        pm.fill_rect(r, &solid_paint(color, false), Transform::identity(), None);
    }
}

/// Fills a rounded rectangle with corner radius `radius`.
pub fn fill_rounded_rect(pm: &mut PixmapMut<'_>, rect: RectF, radius: f32, color: Rgba) {
    if color[3] == 0 {
        return;
    }
    if let Some(path) = rounded_rect(rect, radius) {
        pm.fill_path(
            &path,
            &solid_paint(color, true),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

/// Strokes a rounded rectangle at the given stroke width.
pub fn stroke_rounded_rect(
    pm: &mut PixmapMut<'_>,
    rect: RectF,
    radius: f32,
    color: Rgba,
    stroke_width: f32,
) {
    if color[3] == 0 || !stroke_width.is_finite() || stroke_width <= 0.0 {
        return;
    }
    if let Some(path) = rounded_rect(rect, radius) {
        let stroke = Stroke {
            width: stroke_width,
            ..Default::default()
        };
        pm.stroke_path(
            &path,
            &solid_paint(color, true),
            &stroke,
            Transform::identity(),
            None,
        );
    }
}

/// Draws a razor-sharp 1 px rounded border inset by `+0.5 px` (`width - 1.0`, `height - 1.0`).
pub fn stroke_rounded_rect_inset(pm: &mut PixmapMut<'_>, rect: RectF, radius: f32, color: Rgba) {
    if color[3] == 0 || !is_valid_rect(rect) || rect.width <= 1.0 || rect.height <= 1.0 {
        return;
    }
    let inset = RectF {
        x: rect.x + 0.5,
        y: rect.y + 0.5,
        width: rect.width - 1.0,
        height: rect.height - 1.0,
    };
    stroke_rounded_rect(pm, inset, (radius - 0.5).max(0.0), color, 1.0);
}

/// Fills a circle centered at `(cx, cy)` with radius `radius`.
pub fn fill_circle(pm: &mut PixmapMut<'_>, cx: f32, cy: f32, radius: f32, color: Rgba) {
    if color[3] == 0 || !cx.is_finite() || !cy.is_finite() || !radius.is_finite() || radius <= 0.0 {
        return;
    }
    if let Some(path) = PathBuilder::from_circle(cx, cy, radius) {
        pm.fill_path(
            &path,
            &solid_paint(color, true),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

fn blit_pixmap_into(pm: &mut PixmapMut<'_>, src: PixmapRef<'_>, dst: RectF, mask: Option<&Mask>) {
    let sw = src.width() as f32;
    let sh = src.height() as f32;
    let sx = dst.width / sw;
    let sy = dst.height / sh;
    let exact_1to1 = (dst.width - sw).abs() <= 0.25
        && (dst.height - sh).abs() <= 0.25
        && (dst.x - dst.x.round()).abs() < 0.01
        && (dst.y - dst.y.round()).abs() < 0.01;
    let quality = if exact_1to1 {
        FilterQuality::Nearest
    } else if sx >= 0.5 && sy >= 0.5 {
        FilterQuality::Bilinear
    } else {
        FilterQuality::Bicubic
    };
    let paint = PixmapPaint {
        quality,
        ..Default::default()
    };
    let transform = if exact_1to1 {
        Transform::from_translate(dst.x.round(), dst.y.round())
    } else {
        Transform::from_row(sx, 0.0, 0.0, sy, dst.x, dst.y)
    };
    pm.draw_pixmap(0, 0, src, &paint, transform, mask);
}

/// Blits straight RGBA pixels (such as `240x135` PiP frames) clipped to a rounded rectangle.
pub fn blit_rgba_rounded(
    pm: &mut PixmapMut<'_>,
    src_rgba: &[u8],
    src_w: u32,
    src_h: u32,
    dst: RectF,
    radius: f32,
) {
    if src_w == 0 || src_h == 0 || !is_valid_rect(dst) {
        return;
    }
    let Some(expected_len) = (src_w as usize)
        .checked_mul(src_h as usize)
        .and_then(|px| px.checked_mul(4))
    else {
        return;
    };
    if src_rgba.len() != expected_len {
        return;
    }
    let Some(mut src_pm) = Pixmap::new(src_w, src_h) else {
        return;
    };
    let (chunks, _) = src_rgba.as_chunks::<4>();
    for (dst_px, chunk) in src_pm.pixels_mut().iter_mut().zip(chunks) {
        *dst_px = ColorU8::from_rgba(chunk[0], chunk[1], chunk[2], chunk[3]).premultiply();
    }

    let Some(clip_path) = rounded_rect(dst, radius) else {
        return;
    };
    let mut mask = Mask::new(pm.width(), pm.height());
    if let Some(m) = mask.as_mut() {
        m.fill_path(&clip_path, FillRule::Winding, true, Transform::identity());
    }
    blit_pixmap_into(pm, src_pm.as_ref(), dst, mask.as_ref());
}

/// Blits already-premultiplied RGBA pixels (such as `win_platform::extract_window_icon_rgba`)
/// directly without double-premultiplication.
pub fn blit_premultiplied_rgba(
    pm: &mut PixmapMut<'_>,
    src_rgba: &[u8],
    src_w: u32,
    src_h: u32,
    dst: RectF,
) {
    if src_w == 0 || src_h == 0 || !is_valid_rect(dst) {
        return;
    }
    let Some(expected_len) = (src_w as usize)
        .checked_mul(src_h as usize)
        .and_then(|px| px.checked_mul(4))
    else {
        return;
    };
    if src_rgba.len() != expected_len {
        return;
    }
    let Some(src_ref) = PixmapRef::from_bytes(src_rgba, src_w, src_h) else {
        return;
    };
    blit_pixmap_into(pm, src_ref, dst, None);
}

// ---------------------------------------------------------------- DWM window styling

fn set_dwm_attr<T>(hwnd: HWND, attr: DWMWINDOWATTRIBUTE, value: &T) -> bool {
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            attr,
            (value as *const T).cast(),
            std::mem::size_of::<T>() as u32,
        )
        .is_ok()
    }
}

fn extend_glass_client_area(hwnd: HWND) -> bool {
    let margins = MARGINS {
        cxLeftWidth: -1,
        cxRightWidth: -1,
        cyTopHeight: -1,
        cyBottomHeight: -1,
    };
    unsafe { DwmExtendFrameIntoClientArea(hwnd, &margins) }.is_ok()
}

fn enable_backdrop(hwnd: HWND, kind: DWM_SYSTEMBACKDROP_TYPE) -> bool {
    set_dwm_attr(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, &kind)
}

fn commit_frame_change(hwnd: HWND) {
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
}

/// Updates `DWMWA_USE_IMMERSIVE_DARK_MODE` on `hwnd` (used on live `WM_SETTINGCHANGE`).
pub fn set_dwm_dark_mode(hwnd: HWND, is_dark: bool) -> bool {
    let v: i32 = i32::from(is_dark);
    set_dwm_attr(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &v)
}

/// Styles a top-level Control Center window with DWM dark mode, rounded corners,
/// full-frame glass, Mica Alt (`DWMSBT_TABBEDWINDOW`, fallback Mica `DWMSBT_MAINWINDOW`),
/// and `SWP_FRAMECHANGED`.
pub fn style_mica_alt_window(hwnd: HWND, is_dark: bool) -> bool {
    set_dwm_dark_mode(hwnd, is_dark);
    set_dwm_attr(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &DWMWCP_ROUND);
    let ok = extend_glass_client_area(hwnd)
        && (enable_backdrop(hwnd, DWMSBT_TABBEDWINDOW) || enable_backdrop(hwnd, DWMSBT_MAINWINDOW));
    commit_frame_change(hwnd);
    ok
}

/// Styles a transient popup window with DWM dark mode, rounded corners, full-frame glass,
/// Acrylic (`DWMSBT_TRANSIENTWINDOW`), border color, and `SWP_FRAMECHANGED`.
pub fn style_acrylic_popup(hwnd: HWND, is_dark: bool) -> bool {
    set_dwm_dark_mode(hwnd, is_dark);
    set_dwm_attr(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &DWMWCP_ROUND);
    let glass_ok = extend_glass_client_area(hwnd);
    let border = if is_dark {
        Palette::dark().popup_border
    } else {
        Palette::light().popup_border
    };
    let border_colorref: u32 =
        border[0] as u32 | ((border[1] as u32) << 8) | ((border[2] as u32) << 16);
    set_dwm_attr(hwnd, DWMWA_BORDER_COLOR, &border_colorref);
    let ok = glass_ok && enable_backdrop(hwnd, DWMSBT_TRANSIENTWINDOW);
    commit_frame_change(hwnd);
    ok
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounded_rect_and_rgba_blit_render_expected_pixels() {
        let mut pm = Pixmap::new(64, 48).unwrap();
        let card = RectF {
            x: 4.0,
            y: 4.0,
            width: 56.0,
            height: 40.0,
        };
        fill_rounded_rect(&mut pm.as_mut(), card, 8.0, [40, 80, 120, 255]);
        stroke_rounded_rect_inset(&mut pm.as_mut(), card, 8.0, [255, 255, 255, 255]);

        // Outer corner outside rounded card must remain transparent.
        assert_eq!(pm.pixel(4, 4).unwrap().alpha(), 0);
        // Interior pixel must carry the card fill.
        let inner = pm.pixel(20, 20).unwrap();
        assert_eq!(
            (inner.red(), inner.green(), inner.blue(), inner.alpha()),
            (40, 80, 120, 255)
        );
        // Inset 1px top stroke pixel must show crisp border highlight.
        assert_eq!(pm.pixel(32, 4).unwrap().alpha(), 255);
        assert!(pm.pixel(32, 4).unwrap().red() > 150);

        // Straight RGBA 240x135 PiP preview blit clipped to radius 6.0.
        let mut pip_pm = Pixmap::new(240, 135).unwrap();
        let mut straight = Vec::with_capacity(240 * 135 * 4);
        for _ in 0..(240 * 135) {
            straight.extend_from_slice(&[20, 160, 240, 255]);
        }
        let dst = RectF {
            x: 0.0,
            y: 0.0,
            width: 240.0,
            height: 135.0,
        };
        blit_rgba_rounded(&mut pip_pm.as_mut(), &straight, 240, 135, dst, 6.0);
        // Rounded corner (0, 0) clipped to transparent; center has full pixel color.
        assert_eq!(pip_pm.pixel(0, 0).unwrap().alpha(), 0);
        let center = pip_pm.pixel(120, 67).unwrap();
        assert_eq!(
            (center.red(), center.green(), center.blue(), center.alpha()),
            (20, 160, 240, 255)
        );
    }

    #[test]
    fn blit_premultiplied_rgba_does_not_double_premultiply() {
        let mut pm = Pixmap::new(16, 16).unwrap();
        // Premultiplied 50% red: [128, 0, 0, 128] (if double-premultiplied it would drop to ~64).
        let src = [128u8, 0, 0, 128].repeat(16 * 16);
        blit_premultiplied_rgba(
            &mut pm.as_mut(),
            &src,
            16,
            16,
            RectF {
                x: 0.0,
                y: 0.0,
                width: 16.0,
                height: 16.0,
            },
        );
        let px = pm.pixel(8, 8).unwrap();
        assert_eq!(
            (px.red(), px.green(), px.blue(), px.alpha()),
            (128, 0, 0, 128)
        );
    }

    #[test]
    fn dib_surface_clears_alpha_to_zero_and_swaps_rgba_to_bgra() {
        assert!(DibSurface::new(0, 10).is_none());
        assert!(DibSurface::new(10, -1).is_none());

        let mut surf = DibSurface::new(8, 8).expect("DibSurface::new should succeed");
        assert_eq!((surf.width(), surf.height()), (8, 8));

        surf.bytes_mut().fill(255);
        surf.clear_transparent();
        assert!(surf.bytes().iter().all(|&b| b == 0));

        {
            let mut pm = surf.pixmap_mut().expect("pixmap_mut");
            fill_rect(
                &mut pm,
                RectF {
                    x: 0.0,
                    y: 0.0,
                    width: 8.0,
                    height: 8.0,
                },
                [10, 20, 30, 255],
            );
        }
        assert_eq!(&surf.bytes()[0..4], &[10, 20, 30, 255]);

        swap_rgba_bgra_inplace(surf.bytes_mut());
        assert_eq!(&surf.bytes()[0..4], &[30, 20, 10, 255]);
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn dwm_styles_and_dib_blit_work_on_synthetic_win32_window() {
        use core::ffi::c_void;
        use windows::core::PCWSTR;
        use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
        use windows::Win32::Graphics::Dwm::{
            DwmGetWindowAttribute, DWMSBT_MAINWINDOW, DWMSBT_TABBEDWINDOW, DWMSBT_TRANSIENTWINDOW,
            DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_WINDOW_CORNER_PREFERENCE,
            DWM_WINDOW_CORNER_PREFERENCE,
        };
        use windows::Win32::Graphics::Gdi::GetPixel;
        use windows::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassExW, UnregisterClassW,
            CW_USEDEFAULT, WNDCLASSEXW, WS_CAPTION, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_OVERLAPPED,
            WS_POPUP, WS_THICKFRAME,
        };

        unsafe extern "system" fn wnd_proc(
            hwnd: HWND,
            msg: u32,
            wparam: WPARAM,
            lparam: LPARAM,
        ) -> LRESULT {
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }

        let class_name: Vec<u16> = format!("ShareStageGfxTest_{}\0", std::process::id())
            .encode_utf16()
            .collect();
        let title: Vec<u16> = "ShareStageGfxTest\0".encode_utf16().collect();
        let hinstance = unsafe { GetModuleHandleW(None).unwrap() };
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        assert_ne!(unsafe { RegisterClassExW(&wc) }, 0);
        struct ClassGuard(Vec<u16>, windows::Win32::Foundation::HINSTANCE);
        impl Drop for ClassGuard {
            fn drop(&mut self) {
                unsafe {
                    let _ = UnregisterClassW(PCWSTR(self.0.as_ptr()), Some(self.1));
                }
            }
        }
        let _cg = ClassGuard(class_name.clone(), hinstance.into());

        struct WindowGuard(HWND);
        impl Drop for WindowGuard {
            fn drop(&mut self) {
                unsafe {
                    let _ = DestroyWindow(self.0);
                }
            }
        }

        let hwnd_main = unsafe {
            CreateWindowExW(
                Default::default(),
                PCWSTR(class_name.as_ptr()),
                PCWSTR(title.as_ptr()),
                WS_OVERLAPPED | WS_CAPTION | WS_MINIMIZEBOX | WS_THICKFRAME | WS_MAXIMIZEBOX,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                320,
                200,
                None,
                None,
                Some(hinstance.into()),
                None::<*const c_void>,
            )
            .expect("CreateWindowExW main failed")
        };
        let _main_guard = WindowGuard(hwnd_main);
        let mica_ok = style_mica_alt_window(hwnd_main, true);
        let mut corner = DWM_WINDOW_CORNER_PREFERENCE::default();
        let _ = unsafe {
            DwmGetWindowAttribute(
                hwnd_main,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&raw mut corner).cast(),
                std::mem::size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32,
            )
        };
        if mica_ok {
            let mut sb = DWM_SYSTEMBACKDROP_TYPE::default();
            unsafe {
                DwmGetWindowAttribute(
                    hwnd_main,
                    DWMWA_SYSTEMBACKDROP_TYPE,
                    (&raw mut sb).cast(),
                    std::mem::size_of::<DWM_SYSTEMBACKDROP_TYPE>() as u32,
                )
                .expect("read backdrop");
            }
            assert!(sb == DWMSBT_TABBEDWINDOW || sb == DWMSBT_MAINWINDOW);
            assert_eq!(corner, DWMWCP_ROUND);
        }

        let hwnd_popup = unsafe {
            CreateWindowExW(
                Default::default(),
                PCWSTR(class_name.as_ptr()),
                PCWSTR(title.as_ptr()),
                WS_POPUP,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                200,
                80,
                None,
                None,
                Some(hinstance.into()),
                None::<*const c_void>,
            )
            .expect("CreateWindowExW popup failed")
        };
        let _popup_guard = WindowGuard(hwnd_popup);
        let acrylic_ok = style_acrylic_popup(hwnd_popup, false);
        if acrylic_ok {
            let mut sb = DWM_SYSTEMBACKDROP_TYPE::default();
            unsafe {
                DwmGetWindowAttribute(
                    hwnd_popup,
                    DWMWA_SYSTEMBACKDROP_TYPE,
                    (&raw mut sb).cast(),
                    std::mem::size_of::<DWM_SYSTEMBACKDROP_TYPE>() as u32,
                )
                .expect("read acrylic backdrop");
            }
            assert_eq!(sb, DWMSBT_TRANSIENTWINDOW);
        }

        // Verify DibSurface::blit_to_hdc transfers RGBA->BGRA accurately onto another DC.
        let mut src = DibSurface::new(8, 8).unwrap();
        let dst = DibSurface::new(8, 8).unwrap();
        src.clear_transparent();
        {
            let mut pm = src.pixmap_mut().unwrap();
            fill_rect(
                &mut pm,
                RectF {
                    x: 0.0,
                    y: 0.0,
                    width: 8.0,
                    height: 8.0,
                },
                [210, 90, 40, 255],
            );
        }
        src.blit_to_hdc(dst.memdc);
        let colorref = unsafe { GetPixel(dst.memdc, 4, 4) };
        let r = (colorref.0 & 0xFF) as u8;
        let g = ((colorref.0 >> 8) & 0xFF) as u8;
        let b = ((colorref.0 >> 16) & 0xFF) as u8;
        assert_eq!((r, g, b), (210, 90, 40));
    }
}
