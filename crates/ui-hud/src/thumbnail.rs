//! One DWM thumbnail registration per destination slot.
//!
//! Windows composes the live image of a source window onto one of our HUD windows;
//! the app never copies pixels. A slot re-registers only when its source (or
//! destination) window changes, and otherwise just moves the image.

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DwmQueryThumbnailSourceSize, DwmRegisterThumbnail,
    DwmUnregisterThumbnail, DwmUpdateThumbnailProperties, DWMWA_CLOAKED, DWM_THUMBNAIL_PROPERTIES,
    DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION, DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE,
};
use windows::Win32::UI::WindowsAndMessaging::{IsIconic, IsWindow};

use crate::preview::{fit_rect, PreviewState};

struct Registration {
    handle: isize,
    dest: HWND,
    source: HWND,
    /// The destination rect last sent to DWM (the image is always visible once sent).
    shown_at: Option<RECT>,
}

/// One destination box that shows at most one live window thumbnail.
#[derive(Default)]
pub(crate) struct ThumbSlot {
    current: Option<Registration>,
}

impl ThumbSlot {
    /// Shows `want = (source, rect)` — `rect` being the image box in `dest` client
    /// pixels — or nothing for `None`, and says what the box shows.
    pub(crate) fn sync(&mut self, dest: HWND, want: Option<(HWND, RECT)>) -> Option<PreviewState> {
        let Some((source, rect)) = want else {
            self.unregister();
            return None;
        };
        if !unsafe { IsWindow(Some(source)) }.as_bool() || is_cloaked_by_shell(source) {
            self.unregister();
            return Some(PreviewState::Unavailable);
        }
        if unsafe { IsIconic(source) }.as_bool() {
            self.unregister();
            return Some(PreviewState::Minimized);
        }
        match self.show(dest, source, rect) {
            Some(()) => Some(PreviewState::Live),
            None => {
                self.unregister();
                Some(PreviewState::Unavailable)
            }
        }
    }

    #[cfg(all(test, feature = "win-integration"))]
    pub(crate) fn is_registered(&self) -> bool {
        self.current.is_some()
    }

    #[cfg(all(test, feature = "win-integration"))]
    fn handle_for_test(&self) -> isize {
        self.current.as_ref().map_or(0, |r| r.handle)
    }

    #[cfg(all(test, feature = "win-integration"))]
    fn shown_at_for_test(&self) -> Option<RECT> {
        self.current.as_ref().and_then(|r| r.shown_at)
    }

    /// Registers when the windows changed, then places the aspect-fit image. `None` on
    /// any DWM failure or a source with no size.
    fn show(&mut self, dest: HWND, source: HWND, rect: RECT) -> Option<()> {
        let same = self
            .current
            .as_ref()
            .is_some_and(|r| r.dest == dest && r.source == source);
        if !same {
            self.unregister();
            let handle = unsafe { DwmRegisterThumbnail(dest, source) }.ok()?;
            self.current = Some(Registration {
                handle,
                dest,
                source,
                shown_at: None,
            });
            // DwmQueryThumbnailSourceSize reports the whole window (frame included) until
            // the thumbnail is client-area-only, which would skew the aspect fit below.
            let client_only = DWM_THUMBNAIL_PROPERTIES {
                dwFlags: DWM_TNP_SOURCECLIENTAREAONLY,
                fSourceClientAreaOnly: true.into(),
                ..Default::default()
            };
            unsafe { DwmUpdateThumbnailProperties(handle, &client_only) }.ok()?;
        }
        let reg = self.current.as_mut()?;
        let size = unsafe { DwmQueryThumbnailSourceSize(reg.handle) }.ok()?;
        if size.cx <= 0 || size.cy <= 0 {
            return None;
        }
        let (left, top, right, bottom) = fit_rect(
            (rect.left, rect.top, rect.right, rect.bottom),
            size.cx as u32,
            size.cy as u32,
        );
        let target = RECT {
            left,
            top,
            right,
            bottom,
        };
        if reg.shown_at == Some(target) {
            return Some(());
        }
        let props = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_RECTDESTINATION
                | DWM_TNP_VISIBLE
                | DWM_TNP_SOURCECLIENTAREAONLY
                | DWM_TNP_OPACITY,
            rcDestination: target,
            opacity: 255,
            fVisible: true.into(),
            fSourceClientAreaOnly: true.into(),
            ..Default::default()
        };
        unsafe { DwmUpdateThumbnailProperties(reg.handle, &props) }.ok()?;
        reg.shown_at = Some(target);
        Some(())
    }

    fn unregister(&mut self) {
        if let Some(reg) = self.current.take() {
            if let Err(e) = unsafe { DwmUnregisterThumbnail(reg.handle) } {
                tracing::debug!("DwmUnregisterThumbnail failed: {e}");
            }
        }
    }
}

impl Drop for ThumbSlot {
    fn drop(&mut self) {
        self.unregister();
    }
}

/// Whether Windows itself hides `hwnd` (another virtual desktop, a suspended app frame).
/// A window cloaked only by its app — a tab tool's background tab (`DWM_CLOAKED_APP`) — still
/// has its content, and DWM draws a thumbnail of it.
fn is_cloaked_by_shell(hwnd: HWND) -> bool {
    const DWM_CLOAKED_APP: u32 = 0x1;
    let mut cloaked: u32 = 0;
    let _ = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast(),
            std::mem::size_of::<u32>() as u32,
        )
    };
    cloaked != 0 && cloaked != DWM_CLOAKED_APP
}

/// Real-window helpers, also used by the HUD window tests.
#[cfg(all(test, feature = "win-integration"))]
pub(crate) mod tests {
    use super::*;
    use crate::menu::{app_hinstance, to_wide_nul};
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{Mutex, MutexGuard};
    use std::time::{Duration, Instant};
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{COLORREF, LPARAM, LRESULT, POINT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        BitBlt, ClientToScreen, CreateCompatibleBitmap, CreateCompatibleDC, CreateSolidBrush,
        DeleteDC, DeleteObject, GetDC, GetPixel, ReleaseDC, SelectObject, CAPTUREBLT, HBRUSH,
        SRCCOPY,
    };
    use windows::Win32::UI::HiDpi::{
        SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, IsWindow, PeekMessageW,
        RegisterClassExW, SetLayeredWindowAttributes, ShowWindow, TranslateMessage,
        UnregisterClassW, LWA_ALPHA, MSG, PM_REMOVE, SW_MINIMIZE, SW_SHOWNOACTIVATE,
        WINDOW_EX_STYLE, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
        WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
    };

    /// Where destination windows go: on the primary monitor of even a 1024×768 runner,
    /// clear of the screen centre where the HUD integration tests put their windows.
    const DEST_X: i32 = 20;
    const DEST_Y: i32 = 420;

    /// These tests put topmost windows at the same place and sample the screen there.
    pub(crate) fn screen_lock() -> MutexGuard<'static, ()> {
        static SCREEN: Mutex<()> = Mutex::new(());
        SCREEN.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) const RED: COLORREF = COLORREF(0x0000_00FF);
    pub(crate) const GRAY: COLORREF = COLORREF(0x0080_8080);
    const IMAGE_BOX: RECT = RECT {
        left: 10,
        top: 10,
        right: 330,
        bottom: 190,
    };

    /// A solid-colour popup with its own class and brush, all released on drop.
    pub(crate) struct SolidWindow {
        pub(crate) hwnd: HWND,
        class: Vec<u16>,
        brush: HBRUSH,
    }

    impl SolidWindow {
        pub(crate) fn destroy(&mut self) {
            if !self.hwnd.is_invalid() {
                unsafe {
                    let _ = DestroyWindow(self.hwnd);
                }
                self.hwnd = HWND::default();
                pump(Duration::from_millis(50));
            }
        }
    }

    impl Drop for SolidWindow {
        fn drop(&mut self) {
            self.destroy();
            unsafe {
                let _ = UnregisterClassW(PCWSTR(self.class.as_ptr()), Some(app_hinstance()));
                let _ = DeleteObject(self.brush.into());
            }
        }
    }

    /// Physical pixels everywhere: windows, sampling and DWM rects agree on this thread.
    pub(crate) fn dpi_aware_thread() {
        unsafe {
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
    }

    pub(crate) fn pump(duration: Duration) {
        let until = Instant::now() + duration;
        while Instant::now() < until {
            let mut msg = MSG::default();
            unsafe {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    unsafe extern "system" fn solid_wndproc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    pub(crate) fn solid_window(
        color: COLORREF,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        ex_style: WINDOW_EX_STYLE,
    ) -> SolidWindow {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let class = to_wide_nul(&format!("ShareStage.ThumbTest.{}.{n}", std::process::id()));
        unsafe {
            let brush = CreateSolidBrush(color);
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(solid_wndproc),
                hInstance: app_hinstance(),
                hbrBackground: brush,
                lpszClassName: PCWSTR(class.as_ptr()),
                ..Default::default()
            };
            assert_ne!(RegisterClassExW(&wc), 0, "RegisterClassExW");
            let hwnd = CreateWindowExW(
                ex_style,
                PCWSTR(class.as_ptr()),
                PCWSTR::null(),
                WS_POPUP,
                x,
                y,
                w,
                h,
                None,
                None,
                Some(app_hinstance()),
                None,
            )
            .expect("CreateWindowExW");
            if ex_style.contains(WS_EX_LAYERED) {
                SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA)
                    .expect("SetLayeredWindowAttributes");
            }
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let window = SolidWindow { hwnd, class, brush };
            pump(Duration::from_millis(200));
            window
        }
    }

    pub(crate) fn screen_pixel(x: i32, y: i32) -> (u8, u8, u8) {
        unsafe {
            let screen = GetDC(None);
            let mem = CreateCompatibleDC(Some(screen));
            let bmp = CreateCompatibleBitmap(screen, 1, 1);
            let old = SelectObject(mem, bmp.into());
            BitBlt(mem, 0, 0, 1, 1, Some(screen), x, y, SRCCOPY | CAPTUREBLT).expect("BitBlt");
            let px = GetPixel(mem, 0, 0).0;
            SelectObject(mem, old);
            let _ = DeleteObject(bmp.into());
            let _ = DeleteDC(mem);
            ReleaseDC(None, screen);
            (px as u8, (px >> 8) as u8, (px >> 16) as u8)
        }
    }

    /// The screen point at the centre of `hwnd`'s client area.
    pub(crate) fn client_centre_on_screen(hwnd: HWND, w: i32, h: i32) -> (i32, i32) {
        let mut pt = POINT { x: w / 2, y: h / 2 };
        unsafe {
            let _ = ClientToScreen(hwnd, &mut pt);
        }
        (pt.x, pt.y)
    }

    /// Samples the point until `ok` holds or a second passes; returns the last sample.
    pub(crate) fn wait_for_pixel(
        x: i32,
        y: i32,
        ok: impl Fn((u8, u8, u8)) -> bool,
    ) -> (u8, u8, u8) {
        let until = Instant::now() + Duration::from_secs(1);
        loop {
            let px = screen_pixel(x, y);
            if ok(px) || Instant::now() >= until {
                return px;
            }
            pump(Duration::from_millis(50));
        }
    }

    fn assert_red_composed_on(dest_ex_style: WINDOW_EX_STYLE) {
        let _screen = screen_lock();
        dpi_aware_thread();
        let source = solid_window(RED, 40, 40, 300, 200, WINDOW_EX_STYLE(0));
        let dest = solid_window(GRAY, DEST_X, DEST_Y, 340, 200, dest_ex_style);
        let (cx, cy) = client_centre_on_screen(dest.hwnd, 340, 200);

        // The gray destination is what the screen shows there before the thumbnail.
        let is_gray = |(r, g, b): (u8, u8, u8)| {
            r.abs_diff(0x80) < 24 && g.abs_diff(0x80) < 24 && b.abs_diff(0x80) < 24
        };
        let (r, g, b) = wait_for_pixel(cx, cy, is_gray);
        assert!(
            is_gray((r, g, b)),
            "destination not visible at the sample point: {r},{g},{b}"
        );

        let mut slot = ThumbSlot::default();
        let state = slot.sync(dest.hwnd, Some((source.hwnd, IMAGE_BOX)));
        assert_eq!(state, Some(PreviewState::Live));

        let (r, g, b) = wait_for_pixel(cx, cy, |(r, g, b)| r > 200 && g < 60 && b < 60);
        assert!(
            r > 200 && g < 60 && b < 60,
            "thumbnail not composed: {r},{g},{b}"
        );
    }

    #[test]
    fn thumbnail_of_a_red_window_shows_on_an_opaque_popup() {
        assert_red_composed_on(WS_EX_TOPMOST);
    }

    #[test]
    fn thumbnail_shows_on_a_layered_mouse_transparent_toolwindow() {
        assert_red_composed_on(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT,
        );
    }

    #[test]
    fn thumb_slot_reports_minimized_and_never_registers_for_an_iconic_source() {
        let _screen = screen_lock();
        dpi_aware_thread();
        let source = solid_window(RED, 40, 40, 300, 200, WINDOW_EX_STYLE(0));
        let dest = solid_window(GRAY, DEST_X, DEST_Y, 340, 200, WS_EX_TOPMOST);
        unsafe {
            let _ = ShowWindow(source.hwnd, SW_MINIMIZE);
        }
        pump(Duration::from_millis(200));

        let mut slot = ThumbSlot::default();
        assert_eq!(
            slot.sync(dest.hwnd, Some((source.hwnd, IMAGE_BOX))),
            Some(PreviewState::Minimized)
        );
        assert!(!slot.is_registered());
    }

    #[test]
    fn thumb_slot_reports_unavailable_after_source_is_destroyed() {
        let _screen = screen_lock();
        dpi_aware_thread();
        let mut source = solid_window(RED, 40, 40, 300, 200, WINDOW_EX_STYLE(0));
        let dest = solid_window(GRAY, DEST_X, DEST_Y, 340, 200, WS_EX_TOPMOST);
        let source_hwnd = source.hwnd;

        let mut slot = ThumbSlot::default();
        assert_eq!(
            slot.sync(dest.hwnd, Some((source_hwnd, IMAGE_BOX))),
            Some(PreviewState::Live)
        );
        assert!(slot.is_registered());

        source.destroy();
        assert!(!unsafe { IsWindow(Some(source_hwnd)) }.as_bool());
        assert_eq!(
            slot.sync(dest.hwnd, Some((source_hwnd, IMAGE_BOX))),
            Some(PreviewState::Unavailable)
        );
        assert!(!slot.is_registered());
    }

    #[test]
    fn thumb_slot_keeps_one_registration_while_the_source_stays_the_same() {
        let _screen = screen_lock();
        dpi_aware_thread();
        let source = solid_window(RED, 40, 40, 300, 200, WINDOW_EX_STYLE(0));
        let dest = solid_window(GRAY, DEST_X, DEST_Y, 340, 200, WS_EX_TOPMOST);

        let mut slot = ThumbSlot::default();
        assert_eq!(
            slot.sync(dest.hwnd, Some((source.hwnd, IMAGE_BOX))),
            Some(PreviewState::Live)
        );
        let first = slot.handle_for_test();

        let moved = RECT {
            left: 20,
            top: 20,
            right: 180,
            bottom: 110,
        };
        assert_eq!(
            slot.sync(dest.hwnd, Some((source.hwnd, moved))),
            Some(PreviewState::Live)
        );
        assert_eq!(slot.handle_for_test(), first);

        assert_eq!(slot.sync(dest.hwnd, None), None);
        assert!(!slot.is_registered());
    }

    #[test]
    fn thumb_slot_fits_the_client_area_of_a_framed_source() {
        use windows::Win32::UI::WindowsAndMessaging::{
            GetClientRect, SetWindowLongW, SetWindowPos, GWL_STYLE, SWP_FRAMECHANGED, SWP_NOMOVE,
            SWP_NOSIZE, SWP_NOZORDER, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
        };
        let _screen = screen_lock();
        dpi_aware_thread();
        let source = solid_window(RED, 40, 40, 600, 400, WINDOW_EX_STYLE(0));
        let mut client = RECT::default();
        unsafe {
            SetWindowLongW(
                source.hwnd,
                GWL_STYLE,
                (WS_OVERLAPPEDWINDOW | WS_VISIBLE).0 as i32,
            );
            SetWindowPos(
                source.hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER,
            )
            .expect("SetWindowPos");
            GetClientRect(source.hwnd, &mut client).expect("GetClientRect");
        }
        pump(Duration::from_millis(200));
        let dest = solid_window(GRAY, DEST_X, DEST_Y, 340, 200, WS_EX_TOPMOST);

        let mut slot = ThumbSlot::default();
        assert_eq!(
            slot.sync(dest.hwnd, Some((source.hwnd, IMAGE_BOX))),
            Some(PreviewState::Live)
        );
        let (left, top, right, bottom) = crate::preview::fit_rect(
            (
                IMAGE_BOX.left,
                IMAGE_BOX.top,
                IMAGE_BOX.right,
                IMAGE_BOX.bottom,
            ),
            client.right as u32,
            client.bottom as u32,
        );
        assert_eq!(
            slot.shown_at_for_test(),
            Some(RECT {
                left,
                top,
                right,
                bottom
            })
        );
    }
}
