pub mod cursor_fence;
pub mod cursor_guard;
pub mod folder_dialog;
pub mod hooks;
pub mod icon;
pub mod monitors;
pub mod single_instance;
pub mod theme_reg;
pub mod watchdog;
pub mod window_move;
pub mod window_park;
pub mod windows_enum;

pub use cursor_fence::CursorFence;
pub use cursor_guard::{evaluate_cursor_visibility, window_under_cursor_root, SmartCursorGuard};
pub use folder_dialog::pick_folder_dialog;
pub use hooks::{TrackedHwndFilter, WinEventHooks, WinHookEvent};
pub use icon::extract_window_icon_rgba;
pub use monitors::{
    connected_display_count, enumerate_monitors, extend_displays, pick_hdmi_monitor,
};
pub use single_instance::{
    apply_exclude_from_capture, set_exclude_from_capture, wake_message, SingleInstanceGuard,
};
pub use theme_reg::{parse_accent_palette, read_windows_theme, WindowsThemeInfo};
pub use watchdog::{TitleWatchdog, WatchdogTrigger, WatchedWindow};
pub use window_move::{is_app_window, move_window_between_monitors};
pub use window_park::{
    park_minimized_window, release_left_parked_windows, window_spot, ParkedWindow, WindowSpot,
};
pub use windows_enum::{
    enumerate_shareable_windows, get_window_pid, get_window_title, is_window_alive,
    is_window_hidden, is_window_minimized, raise_window_no_activate, restore_window,
    restore_window_no_activate,
};
