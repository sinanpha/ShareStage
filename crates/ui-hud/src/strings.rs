//! Centralized UI copy for all ShareStage Windows 11 surfaces, in Vietnamese and English.
//!
//! Every string has both languages; [`Text::get`] returns the one for the current
//! [`language`], so the UI switches language as soon as it repaints. The default follows the
//! Windows display language (see [`system_language`]).
//!
//! Follows Windows-native copy guidelines (`SKILL-ui-windows-11.md` §12):
//! concise verb-first labels, actionable status copy, zero exclamation marks (`!`).

use std::fmt;
use std::sync::atomic::{AtomicU8, Ordering};

/// A UI language.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Vi,
    En,
}

static LANG: AtomicU8 = AtomicU8::new(0);

/// Sets the language every [`Text`] resolves to from now on.
pub fn set_language(lang: Lang) {
    LANG.store(lang as u8, Ordering::Relaxed);
}

/// The current UI language (Vietnamese until [`set_language`] is called).
pub fn language() -> Lang {
    if LANG.load(Ordering::Relaxed) == Lang::En as u8 {
        Lang::En
    } else {
        Lang::Vi
    }
}

/// Maps a Windows LANGID to a UI language: Vietnamese for Vietnamese, English otherwise.
pub fn lang_for_langid(langid: u16) -> Lang {
    const LANG_VIETNAMESE: u16 = 0x2A;
    if langid & 0x3FF == LANG_VIETNAMESE {
        Lang::Vi
    } else {
        Lang::En
    }
}

/// The Windows display language as a UI language.
pub fn system_language() -> Lang {
    // SAFETY: GetUserDefaultUILanguage has no preconditions.
    lang_for_langid(unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() })
}

/// The UI language for a config `language` value: `"vi"`, `"en"`, or anything else (normally
/// `"auto"`) for the Windows display language.
pub fn resolve_language(setting: &str) -> Lang {
    match setting {
        "vi" => Lang::Vi,
        "en" => Lang::En,
        _ => system_language(),
    }
}

/// One UI string in both languages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Text {
    pub vi: &'static str,
    pub en: &'static str,
}

impl Text {
    /// The string in the current [`language`].
    pub fn get(&self) -> &'static str {
        self.in_lang(language())
    }

    /// The string in `lang`.
    pub fn in_lang(&self, lang: Lang) -> &'static str {
        match lang {
            Lang::Vi => self.vi,
            Lang::En => self.en,
        }
    }
}

impl std::ops::Deref for Text {
    type Target = str;
    fn deref(&self) -> &str {
        self.get()
    }
}

impl fmt::Display for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.get())
    }
}

macro_rules! define_strings {
    ($( $(#[$meta:meta])* $name:ident = $vi:literal | $en:literal; )*) => {
        $(
            $(#[$meta])*
            pub static $name: Text = Text { vi: $vi, en: $en };
        )*
        static ALL_TEXTS: &[&Text] = &[
            $(&$name),*
        ];
    };
}

define_strings! {
    // Application & Chrome
    APP_NAME = "ShareStage" | "ShareStage";
    TEAMS_STAGE_WINDOW_TITLE = "ShareStage — Chọn cửa sổ này để share" | "ShareStage — Pick this window to share";
    NAV_PRESENT = "Trình chiếu" | "Present";
    NAV_PRIVACY = "Riêng tư" | "Privacy";
    NAV_HOTKEYS = "Phím tắt" | "Shortcuts";
    NAV_DISPLAY = "Hiển thị" | "Display";
    NAV_SETTINGS = "Cài đặt" | "Settings";
    NAV_EXIT = "Thoát" | "Exit";
    NAV_TOGGLE_TOOLTIP = "Thu gọn hoặc mở rộng thanh điều hướng" | "Collapse or expand navigation";

    // Common Controls
    ON = "Bật" | "On";
    OFF = "Tắt" | "Off";
    WORKING = "Đang áp dụng…" | "Applying…";
    CLOSE = "Đóng" | "Close";
    CANCEL = "Huỷ" | "Cancel";
    DONE = "Xong" | "Done";
    ADD = "Thêm" | "Add";
    REMOVE = "Xóa" | "Remove";
    CHANGE = "Đổi" | "Change";
    RESTORE_DEFAULTS = "Khôi phục mặc định" | "Restore defaults";
    VERSION_TEMPLATE = "Phiên bản {v}" | "Version {v}";

    // Control Center Tab 1: Trình chiếu (Present)
    PRESENT_TITLE = "Trình chiếu" | "Present";
    PRESENT_PREVIEW_HEADING = "Xem trước trực tiếp" | "Live preview";
    PRESENT_NO_SOURCE = "Chưa chọn cửa sổ nào" | "No window selected";
    PRESENT_STATUS_STANDBY = "Sẵn sàng trình chiếu" | "Ready to present";
    PRESENT_STATUS_LIVE_SINGLE = "Đang chiếu 1 cửa sổ" | "Presenting 1 window";
    PRESENT_STATUS_LIVE_SPLIT = "Đang chiếu chia đôi 2 cửa sổ" | "Presenting 2 windows side by side";
    PRESENT_STATUS_FROZEN = "Đang đóng băng màn chiếu" | "Presentation frozen";
    PRESENT_STATUS_SOFT_MINIMIZED = "Cửa sổ đang thu nhỏ — đang giữ khung hình cuối" | "Window minimized — holding the last frame";
    PRESENT_STATUS_CURTAIN = "Đang bật màn che" | "Privacy curtain on";
    PRESENT_STATUS_AUTO_SHIELDED = "Đã tự che vì phát hiện tab nhạy cảm" | "Covered automatically: a sensitive window was detected";
    ACTION_SWITCH_WINDOW = "Đổi cửa sổ" | "Switch window";
    ACTION_FREEZE = "Đóng băng" | "Freeze";
    ACTION_UNFREEZE = "Tiếp tục chiếu" | "Resume presenting";
    ACTION_CURTAIN_ON = "Che màn" | "Cover screen";
    ACTION_CURTAIN_OFF = "Mở màn che" | "Remove cover";
    ACTION_RESUME_SHIELD = "Tiếp tục" | "Resume";
    ACTION_RESTORE_WINDOW = "Mở lại" | "Reopen";
    LAYOUT_SINGLE = "1 cửa sổ" | "1 window";
    LAYOUT_SPLIT = "Chia đôi" | "Split";
    LAYOUT_SPLIT_50_50 = "50 / 50" | "50 / 50";
    LAYOUT_SPLIT_60_40 = "60 / 40" | "60 / 40";
    LAYOUT_SPLIT_40_60 = "40 / 60" | "40 / 60";
    HDMI_CARD_TITLE = "Máy chiếu HDMI" | "HDMI projector";
    HDMI_CARD_DESC_CONNECTED = "Đang phát lên màn hình mở rộng" | "Presenting on the extended display";
    HDMI_CARD_DESC_DISCONNECTED = "Chưa phát hiện màn hình phụ" | "No second display detected";
    TEAMS_CARD_TITLE = "Cửa sổ Meet" | "Meet window";
    TEAMS_CARD_DESC_ON = "Đang mở cửa sổ chia sẻ cho Google Meet (dùng được cả với Teams)" | "Sharing window open for Google Meet (works with Teams too)";
    TEAMS_CARD_DESC_OFF = "Bật để tạo cửa sổ chia sẻ riêng cho họp trực tuyến" | "Turn on to create a dedicated window to share in online meetings";
    TEAMS_TUCK_BUTTON = "Ẩn xuống nền" | "Send to back";

    // Control Center Tab 2: Riêng tư (Privacy)
    PRIVACY_TITLE = "Riêng tư" | "Privacy";
    PRIVACY_SMART_CURSOR_TITLE = "Ẩn con trỏ trên cửa sổ riêng tư" | "Hide the pointer over private windows";
    PRIVACY_SMART_CURSOR_DESC = "Khán giả không thấy chuột khi bạn thao tác ứng dụng đè lên" | "Your audience does not see the mouse while you use an app on top";
    PRIVACY_SHOW_CURSOR_TITLE = "Hiện con trỏ khi trình chiếu" | "Show the pointer while presenting";
    PRIVACY_SHOW_CURSOR_DESC = "Hiển thị mũi tên chuột trên cửa sổ đang chia sẻ" | "Show the mouse arrow on the shared window";
    PRIVACY_HIDE_HUD_TITLE = "Ẩn giao diện điều khiển khỏi chụp và chia sẻ" | "Hide the controls from captures and sharing";
    PRIVACY_HIDE_HUD_DESC = "Tắt tạm mục này khi bạn muốn chụp ảnh giao diện ShareStage" | "Turn this off for a moment to take screenshots of ShareStage";
    PRIVACY_BLOCKLIST_TITLE = "Ứng dụng bị khóa mặc định" | "Apps blocked by default";
    PRIVACY_BLOCKLIST_DESC_TEMPLATE = "{apps} ứng dụng đang được chặn" | "{apps} apps are blocked";
    PRIVACY_MANAGE_BUTTON = "Quản lý" | "Manage";
    PRIVACY_BACK_BUTTON = "Quay lại" | "Back";
    PRIVACY_PROCESS_INPUT_HINT = "Nhập tên tiến trình, ví dụ zalo.exe" | "Type a process name, e.g. zalo.exe";
    PRIVACY_PROCESSES_SECTION = "Tiến trình luôn bị chặn" | "Processes always blocked";
    PRIVACY_REGEX_NOTE = "Các quy tắc regex nâng cao được quản lý trong config.toml" | "Advanced regex rules are managed in config.toml";

    // Control Center Tab 3: Phím tắt (Hotkeys)
    HOTKEYS_TITLE = "Phím tắt" | "Shortcuts";
    HOTKEYS_CHANGE_BUTTON = "Đổi phím" | "Change";
    HOTKEYS_RECORDING_PROMPT = "Nhấn tổ hợp phím mới, hoặc Esc để huỷ" | "Press a new key combination, or Esc to cancel";
    HOTKEYS_CONFLICT_PREFIX = "Trùng phím với ứng dụng khác" | "Already used by another app";
    HK_QUICK_SWITCHER = "Mở bảng đổi cửa sổ" | "Open the window switcher";
    HK_TOGGLE_FREEZE = "Đóng băng hoặc tiếp tục khung hình" | "Freeze or resume the picture";
    HK_TOGGLE_CURTAIN = "Bật hoặc tắt màn che riêng tư" | "Turn the privacy curtain on or off";
    HK_TOGGLE_HDMI = "Bật hoặc tắt máy chiếu HDMI" | "Turn the HDMI projector on or off";
    HK_TOGGLE_TEAMS = "Mở hoặc ẩn cửa sổ Meet" | "Open or hide the Meet window";
    HK_TOGGLE_SPLIT = "Đổi bố cục 1 cửa sổ và chia đôi" | "Switch between 1 window and split";
    HK_RESUME_SHIELD = "Tiếp tục chiếu sau khi tự che" | "Resume after an automatic cover";

    // Control Center Tab 4: Hiển thị (Display)
    DISPLAY_TITLE = "Hiển thị" | "Display";
    DISPLAY_HDMI_TARGET_TITLE = "Màn hình HDMI đích" | "HDMI target display";
    DISPLAY_HDMI_TARGET_AUTO = "Tự chọn màn hình phụ đầu tiên" | "Use the first secondary display";
    DISPLAY_TEAMS_RES_TITLE = "Độ phân giải cửa sổ Meet" | "Meet window resolution";
    DISPLAY_TEAMS_RES_NATIVE = "Khớp cửa sổ gốc (Nét nhất)" | "Match the source window (sharpest)";
    DISPLAY_TEAMS_RES_1080P = "1920 × 1080 (Full HD)" | "1920 × 1080 (Full HD)";
    DISPLAY_TEAMS_RES_720P = "1280 × 720 (Tiết kiệm băng thông)" | "1280 × 720 (Saves bandwidth)";
    DISPLAY_HDMI_TOPMOST_TITLE = "Luôn nổi trên thanh tác vụ màn phụ" | "Stay above the taskbar on the second display";
    DISPLAY_HDMI_TOPMOST_DESC = "Giữ màn chiếu HDMI không bị thanh tác vụ che khuất" | "Keep the HDMI presentation from being covered by the taskbar";
    DISPLAY_CURTAIN_STYLE_TITLE = "Kiểu màn che riêng tư" | "Privacy curtain style";
    DISPLAY_CURTAIN_SLATE = "Màn chờ tối dịu" | "Soft dark screen";
    DISPLAY_CURTAIN_BLACK = "Đen thuần" | "Pure black";
    DISPLAY_CURTAIN_MSG_TITLE = "Thông điệp trên màn che" | "Curtain message";
    DISPLAY_CURTAIN_MSG_HINT = "Nhập thông điệp hiển thị khi bật màn che" | "Type the message shown while the curtain is on";
    DISPLAY_CURTAIN_DEFAULT_MSG = "Đang chuẩn bị nội dung trình chiếu" | "Preparing the presentation";

    // Control Center Tab 5: Cài đặt (Settings)
    SETTINGS_TITLE = "Cài đặt" | "Settings";
    SETTINGS_AUTOSTART_TITLE = "Khởi động cùng Windows" | "Start with Windows";
    SETTINGS_AUTOSTART_DESC = "Tự mở ShareStage ở khay hệ thống khi đăng nhập" | "Open ShareStage in the system tray when you sign in";
    SETTINGS_AUTO_HDMI_TITLE = "Tự gắn máy chiếu khi cắm cáp HDMI" | "Attach the projector when an HDMI cable is plugged in";
    SETTINGS_AUTO_HDMI_DESC = "Tự động mở màn chiếu khi phát hiện màn hình mở rộng mới" | "Open the presentation automatically when a new extended display appears";
    SETTINGS_OPEN_CONFIG = "Mở file config.toml" | "Open config.toml";
    SETTINGS_OPEN_CONFIG_DESC = "Chỉnh sửa cấu hình và quy tắc regex nâng cao" | "Edit settings and advanced regex rules";
    SETTINGS_OPEN_LOGS = "Mở thư mục log" | "Open log folder";
    SETTINGS_OPEN_LOGS_DESC = "Xem nhật ký chẩn đoán đã lọc thông tin riêng tư" | "View diagnostic logs with private details removed";
    SETTINGS_ABOUT_TITLE = "Thông tin ứng dụng" | "About";
    SETTINGS_PRIVACY_PLEDGE = "Không kết nối mạng, không thu thập dữ liệu, không lưu ảnh màn hình" | "No network, no data collection, no screenshots stored";

    // Floating Control Pill & Live PiP Flyout
    PILL_STANDBY = "Sẵn sàng chiếu" | "Ready to present";
    PILL_PICK_WINDOW = "Chọn cửa sổ…" | "Pick a window…";
    PILL_LIVE_PREFIX = "Đang chiếu" | "Presenting";
    PILL_FROZEN = "Đang đóng băng" | "Frozen";
    PILL_SOFT_MINIMIZED = "Đang thu nhỏ — giữ khung hình" | "Minimized — holding the frame";
    PILL_CURTAIN = "Đang che màn" | "Screen covered";
    PILL_AUTO_SHIELDED = "Đã tự che tab nhạy cảm" | "Sensitive window covered";
    PILL_SHIELD_HINT = "Đã tự che vì phát hiện tab nhạy cảm — chuyển tab khác rồi chọn Tiếp tục" | "Covered automatically: a sensitive window was detected — switch away, then choose Resume";
    PILL_BTN_SWITCH = "Đổi" | "Switch";
    PILL_BTN_FREEZE = "Đóng băng" | "Freeze";
    PILL_BTN_RESUME = "Tiếp tục" | "Resume";
    PILL_BTN_CURTAIN = "Che" | "Cover";
    PILL_BTN_HDMI = "HDMI" | "HDMI";
    PILL_BTN_TEAMS = "Meet" | "Meet";
    PILL_BTN_SETTINGS = "Cài đặt" | "Settings";
    PIP_OUTPUT_BOTH = "Đang phát tới HDMI và Meet" | "Presenting to HDMI and Meet";
    PIP_OUTPUT_HDMI = "Đang phát tới HDMI" | "Presenting to HDMI";
    PIP_OUTPUT_TEAMS = "Đang phát tới Meet" | "Presenting to Meet";
    PIP_OUTPUT_NONE = "Chưa bật đầu ra trình chiếu" | "No presentation output on";
    PIP_UNAVAILABLE = "Xem trước tạm tắt khi ở màn chờ" | "Preview paused while on standby";

    // Spotlight Quick Switcher
    SWITCHER_SEARCH_PLACEHOLDER = "Tìm cửa sổ cần chiếu…" | "Search for a window to present…";
    SWITCHER_MODE_SINGLE = "1 cửa sổ" | "1 window";
    SWITCHER_MODE_SPLIT = "Chia đôi" | "Split";
    SWITCHER_BADGE_LIVE = "Đang chiếu" | "Live";
    SWITCHER_ADD_SECOND = "+2" | "+2";
    SWITCHER_LOCKED_SECTION_TEMPLATE = "Đã khóa riêng tư ({n} cửa sổ ẩn khỏi phím số 1–9)" | "Private ({n} kept off keys 1–9)";
    SWITCHER_SHOW_LOCKED = "Xem" | "Show";
    SWITCHER_HIDE_LOCKED = "Ẩn" | "Hide";
    SWITCHER_TEMP_UNLOCK = "Mở khóa tạm" | "Unlock";
    SWITCHER_QUICK_HIDE = "Ẩn" | "Hide";
    SWITCHER_EMPTY = "Không tìm thấy cửa sổ phù hợp" | "No matching windows";
    SWITCHER_SHORTCUT_TEMPLATE = "Phím mở: {chord}" | "Shortcut: {chord}";
    SWITCHER_FOOTER_HINT = "Enter: Chiếu ngay   |   Shift+Enter: Chia đôi   |   Esc: Đóng" | "Enter: Present   |   Shift+Enter: Split   |   Esc: Close";

    // ContentDialog: Temporary Privacy Unlock & Close Teams Stage Confirm
    DIALOG_UNLOCK_TITLE_TEMPLATE = "Cho phép chiếu {app} trong phiên này" | "Allow presenting {app} this session";
    DIALOG_UNLOCK_BODY_TEMPLATE = "Cửa sổ {app} sẽ hiển thị lên máy chiếu và Meet cho tới khi bạn đổi cửa sổ hoặc thoát ứng dụng." | "The {app} window will be shown on the projector and in Meet until you switch windows or exit the app.";
    DIALOG_UNLOCK_TO_LIST_TITLE_TEMPLATE = "Cho phép chiếu {app}" | "Allow presenting {app}";
    DIALOG_UNLOCK_TO_LIST_BODY_TEMPLATE = "Cửa sổ {app} sẽ vào danh sách chiếu được (chưa chiếu ngay). ShareStage nhớ lựa chọn này cho tới khi bạn bấm Ẩn." | "The {app} window moves to the windows you can present (not presented yet). ShareStage remembers this until you choose Hide.";
    DIALOG_UNLOCK_PRIMARY = "Mở khóa" | "Unlock";
    DIALOG_CANCEL = "Huỷ" | "Cancel";
    DIALOG_CLOSE_TEAMS_TITLE = "Đóng cửa sổ chia sẻ Meet?" | "Close the Meet sharing window?";
    DIALOG_CLOSE_TEAMS_BODY = "Nếu đang chia sẻ cửa sổ này trong Google Meet hoặc Teams, cuộc họp sẽ mất hình cho tới khi bạn bật lại." | "If this window is being shared in Google Meet or Teams, the meeting loses the picture until you turn it back on.";
    DIALOG_CLOSE_TEAMS_PRIMARY = "Đóng cửa sổ" | "Close window";

    // System Tray & Acrylic Context Menu
    TRAY_TOOLTIP = "ShareStage — Trình chiếu riêng tư" | "ShareStage — Private presenting";
    MENU_SHOW_PILL = "Hiện thanh nổi" | "Show the floating bar";
    MENU_HIDE_PILL = "Ẩn thanh nổi" | "Hide the floating bar";
    MENU_PIN_PILL = "Ghim thanh nổi trên cùng" | "Keep the floating bar on top";
    MENU_UNPIN_PILL = "Bỏ ghim thanh nổi" | "Unpin the floating bar";
    MENU_OPEN_CONTROL_CENTER = "Mở bảng điều khiển" | "Open Control Center";
    MENU_OPEN_SWITCHER = "Đổi cửa sổ nhanh" | "Quick switch window";
    MENU_FREEZE = "Đóng băng màn chiếu" | "Freeze the presentation";
    MENU_UNFREEZE = "Tiếp tục trình chiếu" | "Resume presenting";
    MENU_CURTAIN = "Bật màn che riêng tư" | "Turn on the privacy curtain";
    MENU_CURTAIN_OFF = "Tắt màn che riêng tư" | "Turn off the privacy curtain";
    MENU_TOGGLE_HDMI = "Bật hoặc tắt HDMI" | "Turn HDMI on or off";
    MENU_TOGGLE_TEAMS = "Mở hoặc ẩn cửa sổ Meet" | "Open or hide the Meet window";
    MENU_EXIT = "Thoát" | "Exit";

    // Notices & Error States
    ERR_ELEVATED_WINDOW = "Cửa sổ này đang chạy quyền Quản trị. Mở lại ShareStage với quyền Quản trị để chiếu" | "This window runs as administrator. Reopen ShareStage as administrator to present it";
    ERR_GPU_RECOVERY_FAILED = "Không thể khôi phục bộ kết xuất đồ họa. Hãy thử đóng và mở lại ứng dụng" | "The graphics renderer could not recover. Try closing and reopening the app";

    // Settings: language & notices
    SETTINGS_LANGUAGE_TITLE = "Ngôn ngữ" | "Language";
    SETTINGS_LANGUAGE_DESC = "Mặc định theo ngôn ngữ hiển thị của Windows" | "Follows your Windows display language by default";
    LANGUAGE_AUTO = "Tự động" | "Automatic";
    LANGUAGE_VI = "Tiếng Việt" | "Tiếng Việt";
    LANGUAGE_EN = "English" | "English";
    SETTINGS_OPEN_BUTTON = "Mở" | "Open";
    NOTICE_CONFIG_INVALID = "config.toml lỗi cú pháp — đang dùng mặc định" | "config.toml has a syntax error — using defaults";
    NOTICE_REGEX_SKIPPED = "Một số regex riêng tư bị bỏ qua do lỗi cú pháp" | "Some privacy regexes were skipped because of syntax errors";
    NOTICE_HOTKEY_INVALID = "Phím tắt không hợp lệ" | "Invalid shortcut";
}

/// Returns every UI string in both languages, for automated copy checks.
pub fn all_static_strings() -> Vec<&'static str> {
    ALL_TEXTS.iter().flat_map(|t| [t.vi, t.en]).collect()
}

/// The curtain message to show for a stored `message`: the untouched default (stored in
/// Vietnamese) follows the UI language; anything the user typed is shown as is.
pub fn curtain_message(message: &str) -> &str {
    if message == DISPLAY_CURTAIN_DEFAULT_MSG.vi {
        DISPLAY_CURTAIN_DEFAULT_MSG.get()
    } else {
        message
    }
}

/// The curtain message to store for what the user typed: a default message in either
/// language is stored as the (Vietnamese) default, so it keeps following the UI language.
pub fn curtain_message_to_store(typed: &str) -> String {
    let typed = typed.trim();
    if typed.is_empty()
        || typed == DISPLAY_CURTAIN_DEFAULT_MSG.vi
        || typed == DISPLAY_CURTAIN_DEFAULT_MSG.en
    {
        DISPLAY_CURTAIN_DEFAULT_MSG.vi.to_string()
    } else {
        typed.to_string()
    }
}

/// The switcher footer button showing (and changing) the shortcut that opens the switcher.
pub fn switcher_shortcut(chord: &str) -> String {
    SWITCHER_SHORTCUT_TEMPLATE.get().replace("{chord}", chord)
}

/// Formats the application version string.
pub fn version(v: &str) -> String {
    VERSION_TEMPLATE.replace("{v}", v)
}

/// Formats the Privacy card summary line (`"{apps} ứng dụng đang được chặn"`).
pub fn privacy_blocklist_desc(apps: usize) -> String {
    PRIVACY_BLOCKLIST_DESC_TEMPLATE.replace("{apps}", &apps.to_string())
}

/// Formats the Floating Pill live source label (`"Đang chiếu: {title}"`).
pub fn pill_now_presenting(title: &str) -> String {
    format!("{}: {title}", PILL_LIVE_PREFIX.get())
}

/// Formats the Quick Switcher locked privacy section header.
pub fn switcher_locked_section(count: usize) -> String {
    SWITCHER_LOCKED_SECTION_TEMPLATE.replace("{n}", &count.to_string())
}

/// Formats the temporary-unlock `ContentDialog` title for `app`.
pub fn unlock_confirm_title(app: &str) -> String {
    DIALOG_UNLOCK_TITLE_TEMPLATE.replace("{app}", app)
}

/// Formats the temporary-unlock `ContentDialog` body for `app`.
pub fn unlock_confirm_body(app: &str) -> String {
    DIALOG_UNLOCK_BODY_TEMPLATE.replace("{app}", app)
}

/// Formats the unlock `ContentDialog` title for `app` when it is unlocked into the safe
/// list (remembered, not projected yet).
pub fn unlock_to_list_title(app: &str) -> String {
    DIALOG_UNLOCK_TO_LIST_TITLE_TEMPLATE.replace("{app}", app)
}

/// Formats the unlock `ContentDialog` body for `app` when it is unlocked into the safe list
/// (remembered, not projected yet).
pub fn unlock_to_list_body(app: &str) -> String {
    DIALOG_UNLOCK_TO_LIST_BODY_TEMPLATE.replace("{app}", app)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_strings_contain_no_exclamation_marks() {
        let all = all_static_strings();
        assert!(!all.is_empty());
        for s in all {
            assert!(
                !s.contains('!'),
                "UI string must not use exclamation mark: {s}"
            );
        }
    }

    #[test]
    fn windows_language_ids_map_to_vietnamese_or_english() {
        assert_eq!(lang_for_langid(0x042A), Lang::Vi); // vi-VN
        assert_eq!(lang_for_langid(0x0409), Lang::En); // en-US
        assert_eq!(lang_for_langid(0x0809), Lang::En); // en-GB
        assert_eq!(lang_for_langid(0x0411), Lang::En); // ja-JP falls back to English
        assert_eq!(resolve_language("vi"), Lang::Vi);
        assert_eq!(resolve_language("en"), Lang::En);
    }

    #[test]
    fn every_string_has_an_english_text_without_vietnamese_letters() {
        const VIETNAMESE: &str =
            "àáảãạăằắẳẵặâầấẩẫậèéẻẽẹêềếểễệìíỉĩịòóỏõọôồốổỗộơờớởỡợùúủũụưừứửữựỳýỷỹỵđ";
        for text in ALL_TEXTS {
            assert!(!text.en.is_empty(), "missing English for {:?}", text.vi);
            if std::ptr::eq(*text, &LANGUAGE_VI) {
                continue; // the language's own name stays in Vietnamese
            }
            assert!(
                !text
                    .en
                    .to_lowercase()
                    .chars()
                    .any(|c| VIETNAMESE.contains(c)),
                "English text looks Vietnamese: {:?}",
                text.en
            );
        }
        assert_eq!(PILL_BTN_TEAMS.in_lang(Lang::En), "Meet");
        assert_eq!(NAV_SETTINGS.in_lang(Lang::Vi), "Cài đặt");
        assert_eq!(NAV_SETTINGS.in_lang(Lang::En), "Settings");
    }

    #[test]
    fn a_default_curtain_message_in_either_language_is_stored_as_the_default() {
        for typed in [
            "",
            "  ",
            DISPLAY_CURTAIN_DEFAULT_MSG.vi,
            DISPLAY_CURTAIN_DEFAULT_MSG.en,
        ] {
            assert_eq!(
                curtain_message_to_store(typed),
                DISPLAY_CURTAIN_DEFAULT_MSG.vi
            );
        }
        assert_eq!(curtain_message_to_store(" Tạm nghỉ "), "Tạm nghỉ");
    }

    #[test]
    fn untouched_default_curtain_message_follows_the_language() {
        assert_eq!(curtain_message("Tạm nghỉ"), "Tạm nghỉ");
        assert_eq!(
            curtain_message(DISPLAY_CURTAIN_DEFAULT_MSG.vi),
            DISPLAY_CURTAIN_DEFAULT_MSG.get()
        );
    }

    #[test]
    fn dynamic_string_helpers_format_cleanly_without_exclamation_marks() {
        let samples = [
            version("0.1.0"),
            privacy_blocklist_desc(12),
            pill_now_presenting("Bao_cao_Q4.xlsx"),
            switcher_locked_section(2),
            unlock_confirm_title("Zalo"),
            unlock_confirm_body("Zalo"),
        ];
        for s in samples {
            assert!(!s.is_empty());
            assert!(!s.contains('!'), "formatted string contains '!': {s}");
            assert!(
                !s.contains('{') && !s.contains('}'),
                "unreplaced placeholder in: {s}"
            );
        }
    }
}
