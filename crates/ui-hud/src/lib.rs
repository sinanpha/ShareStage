pub mod gfx;
pub mod hotkeys;
pub mod layout;
pub mod logo;
pub mod menu;
pub mod model;
pub mod paint;
pub mod stage_frame;
pub mod strings;
pub mod text;
pub mod text_input;
pub mod theme;
pub mod tray;
pub mod window;

pub use gfx::{
    blit_premultiplied_rgba, blit_rgba_rounded, fill_circle, fill_rect, fill_rounded_rect,
    rounded_rect, set_dwm_dark_mode, stroke_rounded_rect, stroke_rounded_rect_inset,
    style_acrylic_popup, style_mica_alt_window, swap_rgba_bgra_inplace, DibSurface,
};
pub use hotkeys::{parse_hotkey_chord, HotkeyAction, HotkeyConflict, HotkeyManager};
pub use layout::{
    compute_control_center_layout, compute_control_center_max_scroll, compute_pill_layout,
    compute_pip_layout, compute_switcher_layout, hit_test, nav_logical_width, LayoutRect,
};
pub use menu::{clamp_popup_origin, AcrylicMenu, MenuAction, MenuItem};
pub use model::{
    ControlCenterTab, DialogState, HotkeyRecorderState, PickerWindowEntry, Target, UiCommand,
    UiEvent, UiModel, HOTKEY_ACTION_IDS,
};
pub use paint::{
    paint_control_center, paint_floating_pill, paint_pip_flyout, paint_quick_switcher, PipFrameRef,
};
pub use stage_frame::{attach_share_border, attach_stage_frame, detach_stage_frame};
pub use text::{
    draw_glyph_centered, draw_text, draw_text_baseline, draw_text_centered, fit_text,
    release_text_scratch, shutdown_text_engine, text_width, wrap_text, FontFace,
};
pub use text_input::TextInputState;
pub use theme::{Palette, Rgba, Theme};
pub use tray::{TrayController, WM_APP_TRAY, WM_APP_TRAY_REQUEUED};
pub use window::{HudWindowSet, CONTROL_CENTER_CLASS, PILL_CLASS};
