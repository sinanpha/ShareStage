//! Presenter-only frames, excluded from capture so the shared picture stays clean:
//!
//! * the share border: an accent border hugging the real window being shared, click-through,
//!   kept just above that window, so the presenter works in the real window and sees what is
//!   shared, like meeting apps do;
//! * the stage frame around the Meet/Teams stage window itself.
//!
//! The stage window has no title bar of its own: an owned, click-through layered popup draws
//! an accent border around it (like the border meeting apps put around a shared window), a
//! small "ShareStage" chip and small glass minimize/close buttons. The popup is excluded from
//! capture, so the picture Meet or Teams receives stays clean.

use std::cell::RefCell;
use std::ffi::c_void;
use std::sync::OnceLock;

use core_domain::RectF;
use tiny_skia::PixmapMut;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, GetMonitorInfoW, MonitorFromWindow, AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION,
    MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{GetCurrentProcessId, GetCurrentThreadId};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetCursorPos, GetWindow,
    GetWindowLongPtrW, GetWindowLongW, GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindow,
    IsWindowVisible, IsZoomed, KillTimer, LoadCursorW, PostMessageW, RegisterClassExW, SetTimer,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, UpdateLayeredWindow, CHILDID_SELF,
    EVENT_OBJECT_CREATE, EVENT_OBJECT_LOCATIONCHANGE, EVENT_SYSTEM_FOREGROUND, GWLP_USERDATA,
    GWL_EXSTYLE, GW_HWNDPREV, HTCLIENT, HTTRANSPARENT, HWND_TOP, HWND_TOPMOST, IDC_ARROW,
    MA_NOACTIVATE, OBJID_WINDOW, SC_MINIMIZE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
    SW_HIDE, SW_SHOWNOACTIVATE, ULW_ALPHA, WINEVENT_OUTOFCONTEXT, WM_CLOSE, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_NCDESTROY, WM_NCHITTEST, WM_SYSCOMMAND, WM_TIMER,
    WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP,
};

use crate::gfx::{fill_circle, fill_rect, fill_rounded_rect, stroke_rounded_rect, DibSurface};
use crate::text::{draw_glyph_centered, draw_text_centered, text_width, FontFace};
use crate::theme::Rgba;

/// Window class of the frame popup.
pub const STAGE_FRAME_CLASS: &str = "ShareStageStageFrame";

/// Border thickness in DIPs.
const BORDER_DIP: f32 = 3.0;
/// Distance of the chip and the buttons from the window's top and side edges, in DIPs.
const MARGIN_DIP: f32 = 10.0;
/// Size of a round button (and the chip's height), in DIPs.
const BUTTON_DIP: f32 = 26.0;
const BUTTON_GAP_DIP: f32 = 6.0;
/// Height of the soft shade behind the top controls while the pointer is over the window.
const SHADE_DIP: f32 = 60.0;
const GLYPH_MINIMIZE: char = '\u{E921}';
const GLYPH_CLOSE: char = '\u{E8BB}';
const APP_NAME: &str = "ShareStage";
const TIMER_ID: usize = 1;
const TIMER_MS: u32 = 120;

/// A button of the frame's top bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameButton {
    Minimize,
    Close,
}

/// What the frame shows right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FrameVisual {
    /// The pointer is over the stage: the top bar is fully shown on a soft shade.
    pub awake: bool,
    pub hot: Option<FrameButton>,
    pub pressed: Option<FrameButton>,
}

/// Rectangles of the minimize and close buttons for a `width`-pixel wide window.
pub fn frame_buttons(width: f32, scale: f32) -> [(FrameButton, RectF); 2] {
    let size = (BUTTON_DIP * scale).round();
    let top = (MARGIN_DIP * scale).round();
    let close_x = width - (MARGIN_DIP * scale).round() - size;
    let min_x = close_x - (BUTTON_GAP_DIP * scale).round() - size;
    [
        (
            FrameButton::Minimize,
            RectF {
                x: min_x,
                y: top,
                width: size,
                height: size,
            },
        ),
        (
            FrameButton::Close,
            RectF {
                x: close_x,
                y: top,
                width: size,
                height: size,
            },
        ),
    ]
}

/// The button under `(x, y)` (window pixels), if any.
pub fn frame_button_at(width: f32, scale: f32, x: f32, y: f32) -> Option<FrameButton> {
    frame_buttons(width, scale)
        .into_iter()
        .find(|(_, r)| x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height)
        .map(|(b, _)| b)
}

/// Border thickness in pixels at `scale`.
pub fn frame_border_px(scale: f32) -> f32 {
    (BORDER_DIP * scale).round().max(2.0)
}

fn with_alpha(c: Rgba, f: f32) -> Rgba {
    [
        c[0],
        c[1],
        c[2],
        (c[3] as f32 * f).round().clamp(0.0, 255.0) as u8,
    ]
}

/// Paints the frame into a cleared (fully transparent) `width`×`height` pixmap.
pub fn paint_stage_frame(
    pm: &mut PixmapMut<'_>,
    width: f32,
    height: f32,
    scale: f32,
    accent: Rgba,
    visual: FrameVisual,
) {
    if width < 4.0 || height < 4.0 {
        return;
    }
    // Soft shade so the controls read on any picture, only while the pointer is over it.
    if visual.awake {
        let shade_h = (SHADE_DIP * scale).round().min(height / 2.0) as i32;
        for row in 0..shade_h {
            let t = 1.0 - row as f32 / shade_h as f32;
            let a = (0.42 * t * t * 255.0) as u8;
            if a > 0 {
                fill_rect(
                    pm,
                    RectF {
                        x: 0.0,
                        y: row as f32,
                        width,
                        height: 1.0,
                    },
                    [0, 0, 0, a],
                );
            }
        }
    }

    // Controls are quieter while the pointer is elsewhere.
    let f = if visual.awake { 1.0 } else { 0.7 };
    let glass: Rgba = [20, 22, 26, 110];
    let rim: Rgba = [255, 255, 255, 80];
    let ink: Rgba = [255, 255, 255, 235];

    // "● ShareStage" chip at the top left.
    let size = (BUTTON_DIP * scale).round();
    let margin = (MARGIN_DIP * scale).round();
    let font = 12.0 * scale;
    let text_w = text_width(FontFace::SemiBold, font, APP_NAME).ceil();
    let pad = (10.0 * scale).round();
    let dot_r = 3.5 * scale;
    let dot_gap = (7.0 * scale).round();
    let chip_w = pad + dot_r * 2.0 + dot_gap + text_w + pad + scale;
    let buttons = frame_buttons(width, scale);
    if margin + chip_w + margin < buttons[0].1.x {
        let chip = RectF {
            x: margin,
            y: margin,
            width: chip_w,
            height: size,
        };
        fill_rounded_rect(pm, chip, size / 2.0, with_alpha(glass, f));
        stroke_rounded_rect(pm, chip, size / 2.0, with_alpha(rim, f), scale.max(1.0));
        fill_circle(
            pm,
            chip.x + pad + dot_r,
            chip.y + size / 2.0,
            dot_r,
            with_alpha(accent, f),
        );
        draw_text_centered(
            pm,
            FontFace::SemiBold,
            font,
            APP_NAME,
            RectF {
                x: chip.x + pad + dot_r * 2.0 + dot_gap,
                y: chip.y,
                width: text_w,
                height: size,
            },
            with_alpha(ink, f),
        );
    }

    // Round glass buttons at the top right.
    for (button, r) in buttons {
        let hot = visual.hot == Some(button);
        let pressed = visual.pressed == Some(button);
        let fill = match (button, hot || pressed) {
            (FrameButton::Close, true) => [196, 43, 28, if pressed { 255 } else { 230 }],
            (FrameButton::Minimize, true) => [255, 255, 255, if pressed { 90 } else { 60 }],
            _ => with_alpha(glass, f),
        };
        fill_rounded_rect(pm, r, size / 2.0, fill);
        if !(button == FrameButton::Close && (hot || pressed)) {
            stroke_rounded_rect(pm, r, size / 2.0, with_alpha(rim, f), scale.max(1.0));
        }
        let glyph = match button {
            FrameButton::Minimize => GLYPH_MINIMIZE,
            FrameButton::Close => GLYPH_CLOSE,
        };
        draw_glyph_centered(
            pm,
            9.0 * scale,
            glyph,
            r.x + r.width / 2.0,
            r.y + r.height / 2.0,
            with_alpha(ink, if hot || pressed { 1.0 } else { f }),
        );
    }

    paint_share_border(pm, width, height, scale, accent, 0.0);
}

/// Paints only the accent border (`radius` > 0 rounds its corners to hug a rounded window).
pub fn paint_share_border(
    pm: &mut PixmapMut<'_>,
    width: f32,
    height: f32,
    scale: f32,
    accent: Rgba,
    radius: f32,
) {
    let b = frame_border_px(scale);
    let solid = [accent[0], accent[1], accent[2], 255];
    if radius > 0.0 {
        let rect = RectF {
            x: b / 2.0,
            y: b / 2.0,
            width: width - b,
            height: height - b,
        };
        stroke_rounded_rect(pm, rect, radius + b / 2.0, solid, b);
        return;
    }
    let strips = [
        RectF {
            x: 0.0,
            y: 0.0,
            width,
            height: b,
        },
        RectF {
            x: 0.0,
            y: height - b,
            width,
            height: b,
        },
        RectF {
            x: 0.0,
            y: b,
            width: b,
            height: height - 2.0 * b,
        },
        RectF {
            x: width - b,
            y: b,
            width: b,
            height: height - 2.0 * b,
        },
    ];
    for s in strips {
        fill_rect(pm, s, solid);
    }
}

// ------------------------------------------------------------------ the popup window

#[derive(Clone, Copy, PartialEq, Eq)]
enum FrameKind {
    /// Border, chip and buttons over the stage window's client area.
    Stage,
    /// Border only, around a shared window of any app, fully click-through.
    Share,
}

struct FrameState {
    kind: FrameKind,
    owner: HWND,
    accent: Rgba,
    visual: FrameVisual,
    hooks: Vec<HWINEVENTHOOK>,
    /// Corner radius in pixels the last paint used (share border only).
    radius: f32,
    /// Screen rectangle last applied: x, y, width, height.
    placed: Option<(i32, i32, i32, i32)>,
    scale: f32,
    surface: Option<DibSurface>,
    down: Option<FrameButton>,
}

thread_local! {
    /// `(owner, frame)` pairs on this thread, for the location hook.
    static FRAMES: RefCell<Vec<(isize, isize)>> = const { RefCell::new(Vec::new()) };
}

static CLASS_ONCE: OnceLock<bool> = OnceLock::new();

fn register_class() -> windows::core::Result<()> {
    let ok = *CLASS_ONCE.get_or_init(|| unsafe {
        let Ok(hinstance) = GetModuleHandleW(None) else {
            return false;
        };
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(frame_proc),
            hInstance: hinstance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: w!("ShareStageStageFrame"),
            ..Default::default()
        };
        RegisterClassExW(&wc) != 0
    });
    if ok {
        Ok(())
    } else {
        Err(windows::core::Error::from_thread())
    }
}

/// Puts the presenter-only frame around the stage window `owner` (a raw `HWND`) and returns
/// the frame's `HWND`. The frame follows the stage as it moves or resizes and is destroyed
/// with it.
pub fn attach_stage_frame(owner: isize, accent: Rgba) -> windows::core::Result<isize> {
    create_frame(FrameKind::Stage, owner, accent)
}

/// Draws the accent share border around `target` (a raw `HWND` of any app) and returns the
/// border's `HWND`. The border follows the window, stays just above it in the Z-order and lets
/// every click through. Remove it with [`detach_stage_frame`].
pub fn attach_share_border(target: isize, accent: Rgba) -> windows::core::Result<isize> {
    create_frame(FrameKind::Share, target, accent)
}

fn create_frame(kind: FrameKind, owner: isize, accent: Rgba) -> windows::core::Result<isize> {
    register_class()?;
    let owner_hwnd = HWND(owner as *mut c_void);
    if !unsafe { IsWindow(Some(owner_hwnd)) }.as_bool() {
        return Err(windows::core::Error::from_hresult(
            windows::Win32::Foundation::E_INVALIDARG,
        ));
    }
    let hinstance = unsafe { GetModuleHandleW(None)? };
    let mut ex = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
    if kind == FrameKind::Share {
        ex |= WS_EX_TRANSPARENT;
    }
    // The stage frame is owned by the stage (same thread), so it rides along in the Z-order
    // and dies with it; a share border cannot be owned by another app's window.
    let parent = (kind == FrameKind::Stage).then_some(owner_hwnd);
    let hwnd = unsafe {
        CreateWindowExW(
            ex,
            w!("ShareStageStageFrame"),
            PCWSTR(w!("ShareStage frame").as_ptr()),
            WS_POPUP,
            0,
            0,
            1,
            1,
            parent,
            None,
            Some(hinstance.into()),
            None,
        )?
    };
    if let Err(err) = win_platform::set_exclude_from_capture(hwnd.0 as isize, true) {
        tracing::warn!(error = %err, "stage_frame_exclude_from_capture_failed");
    }
    // Follow the window: moves, resizes, shows and hides (and, for a share border, the
    // window coming to the foreground, which lifts it above the border).
    let mut hooks = Vec::with_capacity(2);
    unsafe {
        let (pid, tid) = match kind {
            FrameKind::Stage => (GetCurrentProcessId(), GetCurrentThreadId()),
            FrameKind::Share => {
                let mut pid = 0u32;
                GetWindowThreadProcessId(owner_hwnd, Some(&mut pid));
                (pid, 0)
            }
        };
        hooks.push(SetWinEventHook(
            EVENT_OBJECT_CREATE,
            EVENT_OBJECT_LOCATIONCHANGE,
            None,
            Some(location_hook),
            pid,
            tid,
            WINEVENT_OUTOFCONTEXT,
        ));
        if kind == FrameKind::Share {
            hooks.push(SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                None,
                Some(location_hook),
                pid,
                0,
                WINEVENT_OUTOFCONTEXT,
            ));
        }
    }
    hooks.retain(|h| !h.is_invalid());
    let state = Box::new(FrameState {
        kind,
        owner: owner_hwnd,
        accent,
        visual: FrameVisual::default(),
        hooks,
        radius: -1.0,
        placed: None,
        scale: 1.0,
        surface: None,
        down: None,
    });
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(state) as isize);
        let _ = SetTimer(Some(hwnd), TIMER_ID, TIMER_MS, None);
    }
    FRAMES.with(|f| f.borrow_mut().push((owner, hwnd.0 as isize)));
    sync(hwnd);
    Ok(hwnd.0 as isize)
}

/// Whether the frame window `frame` still exists.
pub fn frame_alive(frame: isize) -> bool {
    unsafe { IsWindow(Some(HWND(frame as *mut c_void))) }.as_bool()
}

/// Removes the frame early (it is also removed with its stage window).
pub fn detach_stage_frame(frame: isize) {
    let hwnd = HWND(frame as *mut c_void);
    unsafe {
        if IsWindow(Some(hwnd)).as_bool() {
            let _ = DestroyWindow(hwnd);
        }
    }
}

unsafe fn state_mut<'a>(hwnd: HWND) -> Option<&'a mut FrameState> {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut FrameState;
    if ptr.is_null() {
        None
    } else {
        Some(&mut *ptr)
    }
}

unsafe extern "system" fn location_hook(
    _hook: HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    id_object: i32,
    id_child: i32,
    _thread: u32,
    _time: u32,
) {
    if id_object != OBJID_WINDOW.0 || id_child != CHILDID_SELF as i32 || hwnd.is_invalid() {
        return;
    }
    let frames: Vec<isize> = FRAMES.with(|f| {
        f.borrow()
            .iter()
            .filter(|(owner, _)| *owner == hwnd.0 as isize)
            .map(|(_, frame)| *frame)
            .collect()
    });
    for frame in frames {
        sync(HWND(frame as *mut c_void));
    }
}

/// The owner's client area on screen: `(x, y, width, height)`.
fn owner_client_on_screen(owner: HWND) -> Option<(i32, i32, i32, i32)> {
    let mut rc = RECT::default();
    unsafe { GetClientRect(owner, &mut rc).ok()? };
    let mut origin = POINT { x: 0, y: 0 };
    if !unsafe { ClientToScreen(owner, &mut origin) }.as_bool() {
        return None;
    }
    Some((origin.x, origin.y, rc.right - rc.left, rc.bottom - rc.top))
}

/// Matches the frame to the stage's place, size and visibility.
fn sync(hwnd: HWND) {
    let Some(state) = (unsafe { state_mut(hwnd) }) else {
        return;
    };
    let owner = state.owner;
    let kind = state.kind;
    let shown = unsafe {
        IsWindow(Some(owner)).as_bool()
            && IsWindowVisible(owner).as_bool()
            && !IsIconic(owner).as_bool()
            && !is_cloaked(owner)
    };
    let scale = (unsafe { GetDpiForWindow(owner) }.max(96) as f32) / 96.0;
    let (placed, radius) = match (shown, kind) {
        (false, _) => (None, 0.0),
        (true, FrameKind::Stage) => (owner_client_on_screen(owner), 0.0),
        (true, FrameKind::Share) => share_border_place(owner, scale),
    };
    let Some(place) = placed.filter(|p| p.2 > 8 && p.3 > 8) else {
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
        return;
    };
    let resized = state.placed.map(|p| (p.2, p.3)) != Some((place.2, place.3))
        || (state.scale - scale).abs() > f32::EPSILON
        || (state.radius - radius).abs() > f32::EPSILON;
    if resized || state.surface.is_none() {
        state.scale = scale;
        state.radius = radius;
        state.placed = Some(place);
        repaint(hwnd, state);
    } else if state.placed != Some(place) {
        state.placed = Some(place);
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                None,
                place.0,
                place.1,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
    }
    // Owned popups do not follow their owner when it is sent to the bottom, so both kinds
    // restack themselves right above their window.
    keep_just_above(hwnd, owner);
}

fn is_cloaked(hwnd: HWND) -> bool {
    let mut cloaked = 0u32;
    unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast::<c_void>(),
            size_of_val(&cloaked) as u32,
        )
        .is_ok()
            && cloaked != 0
    }
}

/// Where the share border goes for `target`: its visible bounds grown by the border width,
/// kept on its monitor (a maximized window gets the border just inside the screen edge),
/// plus the corner radius to follow (Windows 11 rounds normal windows, not maximized ones).
fn share_border_place(target: HWND, scale: f32) -> (Option<(i32, i32, i32, i32)>, f32) {
    let mut rc = RECT::default();
    let ok = unsafe {
        DwmGetWindowAttribute(
            target,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&raw mut rc).cast::<c_void>(),
            size_of_val(&rc) as u32,
        )
    }
    .is_ok()
        || unsafe { GetWindowRect(target, &mut rc) }.is_ok();
    if !ok {
        return (None, 0.0);
    }
    let maximized = unsafe { IsZoomed(target) }.as_bool();
    let b = frame_border_px(scale) as i32;
    let mut place = RECT {
        left: rc.left - b,
        top: rc.top - b,
        right: rc.right + b,
        bottom: rc.bottom + b,
    };
    let mut mi = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let mon = MonitorFromWindow(target, MONITOR_DEFAULTTONEAREST);
        if GetMonitorInfoW(mon, &mut mi).as_bool() {
            let m = mi.rcMonitor;
            place.left = place.left.max(m.left);
            place.top = place.top.max(m.top);
            place.right = place.right.min(m.right);
            place.bottom = place.bottom.min(m.bottom);
        }
    }
    let radius = if maximized {
        0.0
    } else {
        (8.0 * scale).round()
    };
    (
        Some((
            place.left,
            place.top,
            place.right - place.left,
            place.bottom - place.top,
        )),
        radius,
    )
}

/// The first visible window above `hwnd` in the Z-order (hidden helper windows skipped).
fn visible_above(hwnd: HWND) -> Option<HWND> {
    let mut above = unsafe { GetWindow(hwnd, GW_HWNDPREV) }.ok();
    while let Some(h) = above {
        if unsafe { IsWindowVisible(h) }.as_bool() {
            return Some(h);
        }
        above = unsafe { GetWindow(h, GW_HWNDPREV) }.ok();
    }
    None
}

/// Restacks the border right above `target` unless it already is.
fn keep_just_above(frame: HWND, target: HWND) {
    unsafe {
        let above = GetWindow(target, GW_HWNDPREV).ok();
        // Already right above it, give or take hidden helper windows (IME) in between.
        if visible_above(target) == Some(frame) {
            return;
        }
        let topmost = |h: HWND| GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0;
        let insert_after = if topmost(target) {
            HWND_TOPMOST
        } else {
            match above {
                // Inserting after a topmost window would make the border topmost too; the
                // target is then the top normal window, so the top of that band is right.
                Some(h) if !topmost(h) => h,
                _ => HWND_TOP,
            }
        };
        let _ = SetWindowPos(
            frame,
            Some(insert_after),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

fn repaint(hwnd: HWND, state: &mut FrameState) {
    let Some((x, y, w, h)) = state.placed else {
        return;
    };
    let fits = state
        .surface
        .as_ref()
        .is_some_and(|s| s.width() == w && s.height() == h);
    if !fits {
        state.surface = DibSurface::new(w, h);
    }
    let Some(surface) = state.surface.as_mut() else {
        return;
    };
    surface.clear_transparent();
    if let Some(mut pm) = surface.pixmap_mut() {
        match state.kind {
            FrameKind::Stage => paint_stage_frame(
                &mut pm,
                w as f32,
                h as f32,
                state.scale,
                state.accent,
                state.visual,
            ),
            FrameKind::Share => paint_share_border(
                &mut pm,
                w as f32,
                h as f32,
                state.scale,
                state.accent,
                state.radius,
            ),
        }
    }
    surface.finish_bgra();
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    unsafe {
        let _ = UpdateLayeredWindow(
            hwnd,
            None,
            Some(&POINT { x, y }),
            Some(&SIZE { cx: w, cy: h }),
            Some(surface.hdc()),
            Some(&POINT { x: 0, y: 0 }),
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        );
    }
}

fn set_visual(hwnd: HWND, state: &mut FrameState, visual: FrameVisual) {
    if state.visual != visual {
        state.visual = visual;
        repaint(hwnd, state);
    }
}

/// Window-relative position of a screen point.
fn to_frame(hwnd: HWND, x: i32, y: i32) -> (f32, f32, f32) {
    let mut rc = RECT::default();
    unsafe {
        let _ = GetWindowRect(hwnd, &mut rc);
    }
    (
        (x - rc.left) as f32,
        (y - rc.top) as f32,
        (rc.right - rc.left) as f32,
    )
}

fn lparam_point(lparam: LPARAM) -> (i32, i32) {
    let x = (lparam.0 & 0xFFFF) as u16 as i16 as i32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as i32;
    (x, y)
}

unsafe extern "system" fn frame_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_NCHITTEST => {
            let Some(state) = state_mut(hwnd) else {
                return LRESULT(HTTRANSPARENT as isize);
            };
            let (sx, sy) = lparam_point(lparam);
            let (x, y, w) = to_frame(hwnd, sx, sy);
            if state.kind == FrameKind::Stage && frame_button_at(w, state.scale, x, y).is_some() {
                LRESULT(HTCLIENT as isize)
            } else {
                // Border and bar fall through to the stage: drag, resize, double-click.
                LRESULT(HTTRANSPARENT as isize)
            }
        }
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_LBUTTONDOWN => {
            if let Some(state) = state_mut(hwnd) {
                let (cx, cy) = lparam_point(lparam);
                let w = state.placed.map_or(0, |p| p.2) as f32;
                let button = frame_button_at(w, state.scale, cx as f32, cy as f32);
                state.down = button;
                if button.is_some() {
                    let _ = SetCapture(hwnd);
                }
                let visual = FrameVisual {
                    pressed: button,
                    ..state.visual
                };
                set_visual(hwnd, state, visual);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let _ = ReleaseCapture();
            if let Some(state) = state_mut(hwnd) {
                let (cx, cy) = lparam_point(lparam);
                let w = state.placed.map_or(0, |p| p.2) as f32;
                let button = frame_button_at(w, state.scale, cx as f32, cy as f32);
                let down = state.down.take();
                let owner = state.owner;
                let visual = FrameVisual {
                    pressed: None,
                    ..state.visual
                };
                set_visual(hwnd, state, visual);
                if button.is_some() && button == down {
                    match button {
                        // The stage turns minimize into "tuck behind" so capture keeps running.
                        Some(FrameButton::Minimize) => {
                            let _ = PostMessageW(
                                Some(owner),
                                WM_SYSCOMMAND,
                                WPARAM(SC_MINIMIZE as usize),
                                LPARAM(0),
                            );
                        }
                        Some(FrameButton::Close) => {
                            let _ = PostMessageW(Some(owner), WM_CLOSE, WPARAM(0), LPARAM(0));
                        }
                        None => {}
                    }
                }
            }
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == TIMER_ID => {
            if state_mut(hwnd).is_some_and(|s| s.kind == FrameKind::Share) {
                // Safety net for anything the hooks miss (Z-order changes above all).
                sync(hwnd);
                return LRESULT(0);
            }
            if let Some(state) = state_mut(hwnd) {
                if IsWindowVisible(hwnd).as_bool() {
                    keep_just_above(hwnd, state.owner);
                    let mut pt = POINT::default();
                    if GetCursorPos(&mut pt).is_ok() {
                        let mut rc = RECT::default();
                        let _ = GetWindowRect(hwnd, &mut rc);
                        let inside = pt.x >= rc.left
                            && pt.x < rc.right
                            && pt.y >= rc.top
                            && pt.y < rc.bottom;
                        let (x, y, w) = to_frame(hwnd, pt.x, pt.y);
                        let hot = if inside {
                            frame_button_at(w, state.scale, x, y)
                        } else {
                            None
                        };
                        let visual = FrameVisual {
                            awake: inside,
                            hot,
                            pressed: state.visual.pressed,
                        };
                        set_visual(hwnd, state, visual);
                    }
                }
            }
            LRESULT(0)
        }
        WM_NCDESTROY => {
            let _ = KillTimer(Some(hwnd), TIMER_ID);
            let ptr = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) as *mut FrameState;
            if !ptr.is_null() {
                let state = Box::from_raw(ptr);
                for hook in &state.hooks {
                    let _ = UnhookWinEvent(*hook);
                }
            }
            FRAMES.with(|f| {
                f.borrow_mut()
                    .retain(|(_, frame)| *frame != hwnd.0 as isize)
            });
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tiny_skia::Pixmap;

    #[test]
    fn buttons_sit_at_the_top_right_close_last() {
        let [(min, m), (close, c)] = frame_buttons(1280.0, 1.0);
        assert_eq!((min, close), (FrameButton::Minimize, FrameButton::Close));
        assert_eq!(c.x + c.width, 1280.0 - MARGIN_DIP);
        assert_eq!(c.y, MARGIN_DIP);
        assert!(m.x + m.width < c.x);
        assert_eq!(c.width, BUTTON_DIP);
        assert_eq!(
            frame_button_at(1280.0, 1.0, c.x + 5.0, c.y + 5.0),
            Some(FrameButton::Close)
        );
        assert_eq!(
            frame_button_at(1280.0, 1.0, m.x + 5.0, m.y + 5.0),
            Some(FrameButton::Minimize)
        );
        assert_eq!(frame_button_at(1280.0, 1.0, 640.0, 360.0), None);
        // Bigger at 150 %.
        let [(_, m15), _] = frame_buttons(1920.0, 1.5);
        assert_eq!(m15.width, 39.0);
    }

    #[test]
    fn frame_paints_an_accent_border_and_leaves_the_middle_clear() {
        let (w, h) = (400u32, 240u32);
        let mut pixmap = Pixmap::new(w, h).unwrap();
        let accent = [0x4C, 0xC2, 0xFF, 0xFF];
        paint_stage_frame(
            &mut pixmap.as_mut(),
            w as f32,
            h as f32,
            1.0,
            accent,
            FrameVisual::default(),
        );
        let px = |x: u32, y: u32| pixmap.pixel(x, y).unwrap();
        for (x, y) in [(0, 120), (399, 120), (200, 0), (200, 239), (2, 2)] {
            let p = px(x, y);
            assert_eq!(
                (p.red(), p.green(), p.blue(), p.alpha()),
                (0x4C, 0xC2, 0xFF, 255),
                "border at {x},{y}"
            );
        }
        // Clear content area: Meet's picture is not covered.
        assert_eq!(px(200, 120).alpha(), 0);
        assert_eq!(px(3, 120).alpha(), 0);
        // The close button is drawn (semi-transparent glass), not opaque.
        let [_, (_, c)] = frame_buttons(w as f32, 1.0);
        let p = px((c.x + 3.0) as u32, (c.y + c.height / 2.0) as u32);
        assert!(p.alpha() > 0 && p.alpha() < 255);
    }

    #[test]
    fn the_top_shade_shows_only_while_the_pointer_is_over_the_stage() {
        let (w, h) = (400u32, 240u32);
        let accent = [0x4C, 0xC2, 0xFF, 0xFF];
        let alpha_at = |visual: FrameVisual| {
            let mut pixmap = Pixmap::new(w, h).unwrap();
            paint_stage_frame(
                &mut pixmap.as_mut(),
                w as f32,
                h as f32,
                1.0,
                accent,
                visual,
            );
            pixmap.pixel(200, 6).unwrap().alpha()
        };
        assert_eq!(alpha_at(FrameVisual::default()), 0);
        assert!(
            alpha_at(FrameVisual {
                awake: true,
                ..Default::default()
            }) > 0
        );
    }
}

#[cfg(all(test, feature = "win-integration"))]
mod win_tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindow, GetWindowDisplayAffinity, GetWindowLongW, GWL_EXSTYLE, GW_OWNER,
        WDA_EXCLUDEFROMCAPTURE, WS_OVERLAPPEDWINDOW,
    };

    fn pump() {
        use windows::Win32::UI::WindowsAndMessaging::{
            DispatchMessageW, PeekMessageW, TranslateMessage, MSG, PM_REMOVE,
        };
        unsafe {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }

    #[test]
    fn frame_follows_its_stage_and_goes_away_with_it() {
        let stage = unsafe {
            CreateWindowExW(
                Default::default(),
                w!("STATIC"),
                w!("stage"),
                WS_OVERLAPPEDWINDOW,
                100,
                100,
                800,
                500,
                None,
                None,
                None,
                None,
            )
            .expect("stage window")
        };
        unsafe {
            let _ = ShowWindow(stage, SW_SHOWNOACTIVATE);
        }
        let frame = HWND(
            attach_stage_frame(stage.0 as isize, [0x4C, 0xC2, 0xFF, 0xFF]).expect("frame")
                as *mut c_void,
        );
        let client = owner_client_on_screen(stage).unwrap();
        let mut rc = RECT::default();
        unsafe {
            let _ = GetWindowRect(frame, &mut rc);
            assert!(IsWindowVisible(frame).as_bool());
            assert_eq!(GetWindow(frame, GW_OWNER).unwrap_or_default(), stage);
            let ex = GetWindowLongW(frame, GWL_EXSTYLE) as u32;
            assert_ne!(ex & WS_EX_TOOLWINDOW.0, 0);
            let mut affinity = 0u32;
            GetWindowDisplayAffinity(frame, &mut affinity).unwrap();
            assert_eq!(affinity, WDA_EXCLUDEFROMCAPTURE.0);
        }
        assert_eq!(
            (rc.left, rc.top, rc.right - rc.left, rc.bottom - rc.top),
            client
        );

        // Sending the stage to the bottom takes the frame along, right above it.
        unsafe {
            let _ = SetWindowPos(
                stage,
                Some(windows::Win32::UI::WindowsAndMessaging::HWND_BOTTOM),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
        // The frame's own check puts it back right above the stage within a tick.
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(1500);
        while visible_above(stage) != Some(frame) && std::time::Instant::now() < deadline {
            pump();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert_eq!(
            visible_above(stage),
            Some(frame),
            "the frame sinks with the stage"
        );

        // Moving the stage moves the frame.
        unsafe {
            let _ = SetWindowPos(
                stage,
                None,
                300,
                200,
                700,
                420,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        pump();
        let client = owner_client_on_screen(stage).unwrap();
        unsafe {
            let _ = GetWindowRect(frame, &mut rc);
        }
        assert_eq!(
            (rc.left, rc.top, rc.right - rc.left, rc.bottom - rc.top),
            client
        );

        unsafe {
            let _ = DestroyWindow(stage);
            assert!(!IsWindow(Some(frame)).as_bool());
        }
        assert!(FRAMES.with(|f| f.borrow().is_empty()));
    }

    #[test]
    fn share_border_hugs_the_window_lets_clicks_through_and_sits_just_above_it() {
        let target = unsafe {
            CreateWindowExW(
                Default::default(),
                w!("STATIC"),
                w!("shared window"),
                WS_OVERLAPPEDWINDOW,
                200,
                150,
                900,
                600,
                None,
                None,
                None,
                None,
            )
            .expect("target window")
        };
        unsafe {
            let _ = ShowWindow(target, SW_SHOWNOACTIVATE);
        }
        let border = HWND(
            attach_share_border(target.0 as isize, [0x4C, 0xC2, 0xFF, 0xFF]).expect("border")
                as *mut c_void,
        );
        pump();
        let scale = (unsafe { GetDpiForWindow(target) }.max(96) as f32) / 96.0;
        let (place, _) = share_border_place(target, scale);
        let mut rc = RECT::default();
        unsafe {
            let _ = GetWindowRect(border, &mut rc);
            assert!(IsWindowVisible(border).as_bool());
            let ex = GetWindowLongW(border, GWL_EXSTYLE) as u32;
            assert_ne!(ex & WS_EX_TRANSPARENT.0, 0, "clicks go through");
            let mut affinity = 0u32;
            GetWindowDisplayAffinity(border, &mut affinity).unwrap();
            assert_eq!(affinity, WDA_EXCLUDEFROMCAPTURE.0);
            assert_eq!(
                visible_above(target),
                Some(border),
                "right above the shared window"
            );
        }
        assert_eq!(
            Some((rc.left, rc.top, rc.right - rc.left, rc.bottom - rc.top)),
            place
        );

        // Gone with its window: hidden at once, removed by its owner.
        unsafe {
            let _ = DestroyWindow(target);
        }
        pump();
        unsafe {
            assert!(!IsWindowVisible(border).as_bool());
        }
        assert!(frame_alive(border.0 as isize));
        detach_stage_frame(border.0 as isize);
        assert!(!frame_alive(border.0 as isize));
    }
}
