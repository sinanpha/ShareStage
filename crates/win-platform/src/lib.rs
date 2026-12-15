pub mod icon;
pub mod monitors;
pub mod single_instance;
pub mod theme_reg;
pub mod windows_enum;

pub use icon::extract_window_icon_rgba;
pub use monitors::{enumerate_monitors, pick_hdmi_monitor};
pub use single_instance::{apply_exclude_from_capture, SingleInstanceGuard};
pub use theme_reg::{parse_accent_palette, read_windows_theme, WindowsThemeInfo};
pub use windows_enum::{
    enumerate_shareable_windows, get_window_title, is_window_minimized, restore_window,
};
