//! Centralized Vietnamese UI copy for all ShareStage Windows 11 surfaces.
//!
//! Follows Windows-native copy guidelines (`SKILL-ui-windows-11.md` §12):
//! concise verb-first labels, actionable status copy, zero exclamation marks (`!`).

macro_rules! define_strings {
    ($( $(#[$meta:meta])* $name:ident = $val:expr; )*) => {
        $(
            $(#[$meta])*
            pub const $name: &str = $val;
        )*
        const ALL_STATIC_STRINGS: &[&str] = &[
            $($name),*
        ];
    };
}

define_strings! {
    // Application & Chrome
    APP_NAME = "ShareStage";
    TEAMS_STAGE_WINDOW_TITLE = "ShareStage — Chọn cửa sổ này để share";
    NAV_PRESENT = "Trình chiếu";
    NAV_PRIVACY = "Riêng tư";
    NAV_HOTKEYS = "Phím tắt";
    NAV_DISPLAY = "Hiển thị";
    NAV_SETTINGS = "Cài đặt";
    NAV_EXIT = "Thoát";
    NAV_TOGGLE_TOOLTIP = "Thu gọn hoặc mở rộng thanh điều hướng";

    // Common Controls
    ON = "Bật";
    OFF = "Tắt";
    WORKING = "Đang áp dụng…";
    CLOSE = "Đóng";
    CANCEL = "Huỷ";
    DONE = "Xong";
    ADD = "Thêm";
    REMOVE = "Xóa";
    CHANGE = "Đổi";
    RESTORE_DEFAULTS = "Khôi phục mặc định";
    VERSION_TEMPLATE = "Phiên bản {v}";

    // Control Center Tab 1: Trình chiếu (Present)
    PRESENT_TITLE = "Trình chiếu";
    PRESENT_PREVIEW_HEADING = "Xem trước trực tiếp";
    PRESENT_NO_SOURCE = "Chưa chọn cửa sổ nào";
    PRESENT_STATUS_STANDBY = "Sẵn sàng trình chiếu";
    PRESENT_STATUS_LIVE_SINGLE = "Đang chiếu 1 cửa sổ";
    PRESENT_STATUS_LIVE_SPLIT = "Đang chiếu chia đôi 2 cửa sổ";
    PRESENT_STATUS_FROZEN = "Đang đóng băng màn chiếu";
    PRESENT_STATUS_SOFT_MINIMIZED = "Cửa sổ đang thu nhỏ — đang giữ khung hình cuối";
    PRESENT_STATUS_CURTAIN = "Đang bật màn che";
    PRESENT_STATUS_AUTO_SHIELDED = "Đã tự che vì phát hiện tab nhạy cảm";
    ACTION_SWITCH_WINDOW = "Đổi cửa sổ";
    ACTION_FREEZE = "Đóng băng";
    ACTION_UNFREEZE = "Tiếp tục chiếu";
    ACTION_CURTAIN_ON = "Che màn";
    ACTION_CURTAIN_OFF = "Mở màn che";
    ACTION_RESUME_SHIELD = "Tiếp tục";
    ACTION_RESTORE_WINDOW = "Mở lại";
    LAYOUT_SINGLE = "1 cửa sổ";
    LAYOUT_SPLIT = "Chia đôi";
    LAYOUT_SPLIT_50_50 = "50 / 50";
    LAYOUT_SPLIT_60_40 = "60 / 40";
    LAYOUT_SPLIT_40_60 = "40 / 60";
    HDMI_CARD_TITLE = "Máy chiếu HDMI";
    HDMI_CARD_DESC_CONNECTED = "Đang phát lên màn hình mở rộng";
    HDMI_CARD_DESC_DISCONNECTED = "Chưa phát hiện màn hình phụ";
    TEAMS_CARD_TITLE = "Cửa sổ Teams / Meet";
    TEAMS_CARD_DESC_ON = "Đang mở cửa sổ chia sẻ cho Teams và Google Meet";
    TEAMS_CARD_DESC_OFF = "Bật để tạo cửa sổ chia sẻ riêng cho họp trực tuyến";
    TEAMS_TUCK_BUTTON = "Ẩn xuống nền";

    // Control Center Tab 2: Riêng tư (Privacy)
    PRIVACY_TITLE = "Riêng tư";
    PRIVACY_AUTO_SHIELD_TITLE = "Tự che khi mở tab nhạy cảm";
    PRIVACY_AUTO_SHIELD_DESC = "Tự chuyển sang màn che khi phát hiện Gmail, Zalo, ngân hàng hoặc OTP";
    PRIVACY_AUTO_RESUME_TITLE = "Tự mở lại sau khi rời tab nhạy cảm";
    PRIVACY_AUTO_RESUME_DESC = "Mặc định giữ màn che tới khi bạn bấm Tiếp tục";
    PRIVACY_SMART_CURSOR_TITLE = "Ẩn con trỏ trên cửa sổ riêng tư";
    PRIVACY_SMART_CURSOR_DESC = "Khán giả không thấy chuột khi bạn thao tác ứng dụng đè lên";
    PRIVACY_SHOW_CURSOR_TITLE = "Hiện con trỏ khi trình chiếu";
    PRIVACY_SHOW_CURSOR_DESC = "Hiển thị mũi tên chuột trên cửa sổ đang chia sẻ";
    PRIVACY_HIDE_HUD_TITLE = "Ẩn giao diện điều khiển khỏi chụp và chia sẻ";
    PRIVACY_HIDE_HUD_DESC = "Tắt tạm mục này khi bạn muốn chụp ảnh giao diện ShareStage";
    PRIVACY_BLOCKLIST_TITLE = "Ứng dụng và từ khóa bị khóa mặc định";
    PRIVACY_BLOCKLIST_DESC_TEMPLATE = "{apps} ứng dụng và {keywords} từ khóa tiêu đề đang được chặn";
    PRIVACY_MANAGE_BUTTON = "Quản lý";
    PRIVACY_BACK_BUTTON = "Quay lại";
    PRIVACY_PROCESS_INPUT_HINT = "Nhập tên tiến trình, ví dụ zalo.exe";
    PRIVACY_KEYWORD_INPUT_HINT = "Nhập từ khóa tiêu đề, ví dụ Lương";
    PRIVACY_PROCESSES_SECTION = "Tiến trình luôn bị chặn";
    PRIVACY_KEYWORDS_SECTION = "Từ khóa tiêu đề bị chặn";
    PRIVACY_REGEX_NOTE = "Các quy tắc regex nâng cao được quản lý trong config.toml";

    // Control Center Tab 3: Phím tắt (Hotkeys)
    HOTKEYS_TITLE = "Phím tắt";
    HOTKEYS_CHANGE_BUTTON = "Đổi phím";
    HOTKEYS_RECORDING_PROMPT = "Nhấn tổ hợp phím mới, hoặc Esc để huỷ";
    HOTKEYS_CONFLICT_PREFIX = "Trùng phím với ứng dụng khác";
    HK_QUICK_SWITCHER = "Mở hoặc đóng Quick Switcher";
    HK_TOGGLE_FREEZE = "Đóng băng hoặc tiếp tục khung hình";
    HK_TOGGLE_CURTAIN = "Bật hoặc tắt màn che riêng tư";
    HK_TOGGLE_HDMI = "Bật hoặc tắt máy chiếu HDMI";
    HK_TOGGLE_TEAMS = "Mở hoặc ẩn cửa sổ Teams / Meet";
    HK_TOGGLE_SPLIT = "Đổi bố cục 1 cửa sổ và chia đôi";
    HK_RESUME_SHIELD = "Tiếp tục chiếu sau khi tự che";

    // Control Center Tab 4: Hiển thị (Display)
    DISPLAY_TITLE = "Hiển thị";
    DISPLAY_HDMI_TARGET_TITLE = "Màn hình HDMI đích";
    DISPLAY_HDMI_TARGET_AUTO = "Tự chọn màn hình phụ đầu tiên";
    DISPLAY_TEAMS_RES_TITLE = "Độ phân giải cửa sổ Teams / Meet";
    DISPLAY_TEAMS_RES_NATIVE = "Khớp cửa sổ gốc (Nét nhất)";
    DISPLAY_TEAMS_RES_1080P = "1920 × 1080 (Full HD)";
    DISPLAY_TEAMS_RES_720P = "1280 × 720 (Tiết kiệm băng thông)";
    DISPLAY_HDMI_TOPMOST_TITLE = "Luôn nổi trên thanh tác vụ màn phụ";
    DISPLAY_HDMI_TOPMOST_DESC = "Giữ màn chiếu HDMI không bị thanh tác vụ che khuất";
    DISPLAY_CURTAIN_STYLE_TITLE = "Kiểu màn che riêng tư";
    DISPLAY_CURTAIN_SLATE = "Màn chờ tối dịu";
    DISPLAY_CURTAIN_BLACK = "Đen thuần";
    DISPLAY_CURTAIN_MSG_TITLE = "Thông điệp trên màn che";
    DISPLAY_CURTAIN_MSG_HINT = "Nhập thông điệp hiển thị khi bật màn che";
    DISPLAY_CURTAIN_DEFAULT_MSG = "Đang chuẩn bị nội dung trình chiếu";

    // Control Center Tab 5: Cài đặt (Settings)
    SETTINGS_TITLE = "Cài đặt";
    SETTINGS_AUTOSTART_TITLE = "Khởi động cùng Windows";
    SETTINGS_AUTOSTART_DESC = "Tự mở ShareStage ở khay hệ thống khi đăng nhập";
    SETTINGS_AUTO_HDMI_TITLE = "Tự gắn máy chiếu khi cắm cáp HDMI";
    SETTINGS_AUTO_HDMI_DESC = "Tự động mở màn chiếu khi phát hiện màn hình mở rộng mới";
    SETTINGS_OPEN_CONFIG = "Mở file config.toml";
    SETTINGS_OPEN_CONFIG_DESC = "Chỉnh sửa cấu hình và quy tắc regex nâng cao";
    SETTINGS_OPEN_LOGS = "Mở thư mục log";
    SETTINGS_OPEN_LOGS_DESC = "Xem nhật ký chẩn đoán đã lọc thông tin riêng tư";
    SETTINGS_ABOUT_TITLE = "Thông tin ứng dụng";
    SETTINGS_PRIVACY_PLEDGE = "Không kết nối mạng, không thu thập dữ liệu, không lưu ảnh màn hình";

    // Floating Control Pill & Live PiP Flyout
    PILL_STANDBY = "Sẵn sàng chiếu";
    PILL_PICK_WINDOW = "Chọn cửa sổ…";
    PILL_LIVE_PREFIX = "Đang chiếu";
    PILL_FROZEN = "Đang đóng băng";
    PILL_SOFT_MINIMIZED = "Đang thu nhỏ — giữ khung hình";
    PILL_CURTAIN = "Đang che màn";
    PILL_AUTO_SHIELDED = "Đã tự che tab nhạy cảm";
    PILL_SHIELD_HINT = "Đã tự che vì phát hiện tab nhạy cảm — chuyển tab khác rồi chọn Tiếp tục";
    PILL_BTN_SWITCH = "Đổi";
    PILL_BTN_FREEZE = "Đóng băng";
    PILL_BTN_RESUME = "Tiếp tục";
    PILL_BTN_CURTAIN = "Che";
    PILL_BTN_HDMI = "HDMI";
    PILL_BTN_TEAMS = "Teams";
    PILL_BTN_SETTINGS = "Cài đặt";
    PIP_OUTPUT_BOTH = "Đang phát tới HDMI và Teams";
    PIP_OUTPUT_HDMI = "Đang phát tới HDMI";
    PIP_OUTPUT_TEAMS = "Đang phát tới Teams";
    PIP_OUTPUT_NONE = "Chưa bật đầu ra trình chiếu";
    PIP_UNAVAILABLE = "Xem trước tạm tắt khi ở màn chờ";

    // Spotlight Quick Switcher
    SWITCHER_SEARCH_PLACEHOLDER = "Tìm cửa sổ cần chiếu…";
    SWITCHER_MODE_SINGLE = "1 cửa sổ";
    SWITCHER_MODE_SPLIT = "Chia đôi";
    SWITCHER_BADGE_LIVE = "Đang chiếu";
    SWITCHER_ADD_SECOND = "+2";
    SWITCHER_LOCKED_SECTION_TEMPLATE = "Đã khóa riêng tư ({n} cửa sổ ẩn khỏi phím số 1–9)";
    SWITCHER_SHOW_LOCKED = "Xem";
    SWITCHER_HIDE_LOCKED = "Ẩn";
    SWITCHER_TEMP_UNLOCK = "Mở khóa tạm";
    SWITCHER_QUICK_HIDE = "Ẩn";
    SWITCHER_EMPTY = "Không tìm thấy cửa sổ phù hợp";
    SWITCHER_FOOTER_HINT = "Enter: Chiếu ngay   |   Shift+Enter: Chia đôi   |   Esc: Đóng";

    // ContentDialog: Temporary Privacy Unlock & Close Teams Stage Confirm
    DIALOG_UNLOCK_TITLE_TEMPLATE = "Cho phép chiếu {app} trong phiên này";
    DIALOG_UNLOCK_BODY_TEMPLATE = "Cửa sổ {app} sẽ hiển thị lên máy chiếu và Teams cho tới khi bạn đổi cửa sổ hoặc thoát ứng dụng.";
    DIALOG_UNLOCK_TO_LIST_TITLE_TEMPLATE = "Cho phép chiếu {app}";
    DIALOG_UNLOCK_TO_LIST_BODY_TEMPLATE = "Cửa sổ {app} sẽ vào danh sách chiếu được (chưa chiếu ngay). ShareStage nhớ lựa chọn này cho tới khi bạn bấm Ẩn.";
    DIALOG_UNLOCK_PRIMARY = "Mở khóa";
    DIALOG_CANCEL = "Huỷ";
    DIALOG_CLOSE_TEAMS_TITLE = "Đóng cửa sổ chia sẻ Teams?";
    DIALOG_CLOSE_TEAMS_BODY = "Nếu đang chia sẻ cửa sổ này trong Teams hoặc Google Meet, cuộc họp sẽ mất hình cho tới khi bạn bật lại.";
    DIALOG_CLOSE_TEAMS_PRIMARY = "Đóng cửa sổ";

    // System Tray & Acrylic Context Menu
    TRAY_TOOLTIP = "ShareStage — Trình chiếu riêng tư";
    MENU_SHOW_PILL = "Hiện thanh nổi";
    MENU_HIDE_PILL = "Ẩn thanh nổi";
    MENU_PIN_PILL = "Ghim thanh nổi trên cùng";
    MENU_UNPIN_PILL = "Bỏ ghim thanh nổi";
    MENU_OPEN_CONTROL_CENTER = "Mở bảng điều khiển";
    MENU_OPEN_SWITCHER = "Đổi cửa sổ nhanh";
    MENU_FREEZE = "Đóng băng màn chiếu";
    MENU_UNFREEZE = "Tiếp tục trình chiếu";
    MENU_CURTAIN = "Bật màn che riêng tư";
    MENU_CURTAIN_OFF = "Tắt màn che riêng tư";
    MENU_TOGGLE_HDMI = "Bật hoặc tắt HDMI";
    MENU_TOGGLE_TEAMS = "Mở hoặc ẩn Teams Stage";
    MENU_EXIT = "Thoát";

    // Notices & Error States
    ERR_ELEVATED_WINDOW = "Cửa sổ này đang chạy quyền Quản trị. Mở lại ShareStage với quyền Quản trị để chiếu";
    ERR_GPU_RECOVERY_FAILED = "Không thể khôi phục bộ kết xuất đồ họa. Hãy thử đóng và mở lại ứng dụng";
}

/// Returns every static Vietnamese UI string constant for automated zero-`!` verification.
pub fn all_static_strings() -> &'static [&'static str] {
    ALL_STATIC_STRINGS
}

/// Formats the application version string.
pub fn version(v: &str) -> String {
    VERSION_TEMPLATE.replace("{v}", v)
}

/// Formats the Privacy card summary line (`"{apps} ứng dụng và {keywords} từ khóa..."`).
pub fn privacy_blocklist_desc(apps: usize, keywords: usize) -> String {
    PRIVACY_BLOCKLIST_DESC_TEMPLATE
        .replace("{apps}", &apps.to_string())
        .replace("{keywords}", &keywords.to_string())
}

/// Formats the Floating Pill live source label (`"Đang chiếu: {title}"`).
pub fn pill_now_presenting(title: &str) -> String {
    format!("{PILL_LIVE_PREFIX}: {title}")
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
    fn dynamic_string_helpers_format_cleanly_without_exclamation_marks() {
        let samples = [
            version("0.1.0"),
            privacy_blocklist_desc(12, 15),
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
