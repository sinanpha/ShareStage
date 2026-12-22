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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Lang {
    Vi,
    En,
    Zh,
    Ja,
    Ko,
}

impl Lang {
    /// Every UI language, in the order the language list shows them.
    pub const ALL: [Lang; 5] = [Lang::Vi, Lang::En, Lang::Zh, Lang::Ja, Lang::Ko];

    /// The config value for this language (`general.language`).
    pub fn code(self) -> &'static str {
        match self {
            Lang::Vi => "vi",
            Lang::En => "en",
            Lang::Zh => "zh",
            Lang::Ja => "ja",
            Lang::Ko => "ko",
        }
    }

    /// The language's name in itself, as language lists show it.
    pub fn native_name(self) -> &'static str {
        match self {
            Lang::Vi => "Tiếng Việt",
            Lang::En => "English",
            Lang::Zh => "中文",
            Lang::Ja => "日本語",
            Lang::Ko => "한국어",
        }
    }

    /// The locale text is shaped for, so shared Han characters take each language's form.
    pub fn locale(self) -> &'static str {
        match self {
            Lang::Vi => "vi-VN",
            Lang::En => "en-US",
            Lang::Zh => "zh-CN",
            Lang::Ja => "ja-JP",
            Lang::Ko => "ko-KR",
        }
    }

    /// The language for a config code, if it is one.
    pub fn from_code(code: &str) -> Option<Lang> {
        Lang::ALL.into_iter().find(|l| l.code() == code)
    }
}

static LANG: AtomicU8 = AtomicU8::new(0);

/// Sets the language every [`Text`] resolves to from now on.
pub fn set_language(lang: Lang) {
    LANG.store(lang as u8, Ordering::Relaxed);
}

/// The current UI language (Vietnamese until [`set_language`] is called).
pub fn language() -> Lang {
    let v = LANG.load(Ordering::Relaxed);
    Lang::ALL
        .into_iter()
        .find(|l| *l as u8 == v)
        .unwrap_or(Lang::Vi)
}

/// Maps a Windows LANGID to a UI language (English for languages the UI does not have).
pub fn lang_for_langid(langid: u16) -> Lang {
    match langid & 0x3FF {
        0x2A => Lang::Vi,
        0x04 => Lang::Zh,
        0x11 => Lang::Ja,
        0x12 => Lang::Ko,
        _ => Lang::En,
    }
}

/// The Windows display language as a UI language.
pub fn system_language() -> Lang {
    // SAFETY: GetUserDefaultUILanguage has no preconditions.
    lang_for_langid(unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() })
}

/// The UI language for a config `language` value: a language code, or anything else
/// (normally `"auto"`) for the Windows display language.
pub fn resolve_language(setting: &str) -> Lang {
    Lang::from_code(setting).unwrap_or_else(system_language)
}

/// The label for a config `language` value: "Automatic" or the language's own name.
pub fn language_setting_label(setting: &str) -> &'static str {
    match Lang::from_code(setting) {
        Some(lang) => lang.native_name(),
        None => LANGUAGE_AUTO.get(),
    }
}

/// One UI string in every UI language.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Text {
    pub vi: &'static str,
    pub en: &'static str,
    pub zh: &'static str,
    pub ja: &'static str,
    pub ko: &'static str,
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
            Lang::Zh => self.zh,
            Lang::Ja => self.ja,
            Lang::Ko => self.ko,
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
    ($( $(#[$meta:meta])* $name:ident = $vi:literal | $en:literal | $zh:literal | $ja:literal | $ko:literal; )*) => {
        $(
            $(#[$meta])*
            pub static $name: Text = Text { vi: $vi, en: $en, zh: $zh, ja: $ja, ko: $ko };
        )*
        static ALL_TEXTS: &[&Text] = &[
            $(&$name),*
        ];
    };
}

define_strings! {
    // Application & Chrome
    APP_NAME = "ShareStage" | "ShareStage" | "ShareStage" | "ShareStage" | "ShareStage";
    TEAMS_STAGE_WINDOW_TITLE = "ShareStage · Trình chiếu" | "ShareStage · Presenting" | "ShareStage · 演示" | "ShareStage · プレゼン" | "ShareStage · 발표";
    NAV_PRESENT = "Trình chiếu" | "Present" | "演示" | "プレゼン" | "발표";
    NAV_PRIVACY = "Riêng tư" | "Privacy" | "隐私" | "プライバシー" | "개인정보";
    NAV_HOTKEYS = "Phím tắt" | "Shortcuts" | "快捷键" | "ショートカット" | "단축키";
    NAV_DISPLAY = "Hiển thị" | "Display" | "显示" | "表示" | "디스플레이";
    NAV_SETTINGS = "Cài đặt" | "Settings" | "设置" | "設定" | "설정";
    NAV_EXIT = "Thoát" | "Exit" | "退出" | "終了" | "종료";
    NAV_TOGGLE_TOOLTIP = "Thu gọn hoặc mở rộng thanh điều hướng" | "Collapse or expand navigation" | "折叠或展开导航" | "ナビゲーションの折りたたみ・展開" | "탐색 접기 또는 펼치기";

    // Common Controls
    ON = "Bật" | "On" | "开" | "オン" | "켬";
    OFF = "Tắt" | "Off" | "关" | "オフ" | "끔";
    WORKING = "Đang áp dụng…" | "Applying…" | "正在应用…" | "適用中…" | "적용 중…";
    CLOSE = "Đóng" | "Close" | "关闭" | "閉じる" | "닫기";
    CANCEL = "Huỷ" | "Cancel" | "取消" | "キャンセル" | "취소";
    DONE = "Xong" | "Done" | "完成" | "完了" | "완료";
    ADD = "Thêm" | "Add" | "添加" | "追加" | "추가";
    REMOVE = "Xóa" | "Remove" | "删除" | "削除" | "삭제";
    DISPLAY_MONITOR_TEMPLATE = "Màn hình {n}" | "Display {n}" | "显示器 {n}" | "ディスプレイ {n}" | "디스플레이 {n}";
    DISPLAY_MONITOR_MISSING_TEMPLATE = "{name} (chưa cắm)" | "{name} (not connected)" | "{name}（未连接）" | "{name} (未接続)" | "{name}(연결 안 됨)";
    DISPLAY_HDMI_TARGET_DESC = "Màn hình nhận hình khi bật HDMI" | "Where the HDMI picture goes" | "开启 HDMI 时显示画面的屏幕" | "HDMI の映像を映す画面" | "HDMI 화면을 보낼 디스플레이";
    DISPLAY_TEAMS_RES_DESC = "Cỡ hình gửi vào Meet" | "Picture size sent to Meet" | "发送到 Meet 的画面尺寸" | "Meet に送る画面サイズ" | "Meet로 보내는 화면 크기";
    DISPLAY_CURTAIN_STYLE_DESC = "Hiện ra khi bấm Che" | "Shown when you press Curtain" | "按下“遮挡”时显示" | "「隠す」を押したときに表示" | "가리기를 누르면 표시";
    RESTORE_DEFAULTS = "Khôi phục mặc định" | "Restore defaults" | "恢复默认" | "既定に戻す" | "기본값 복원";
    VERSION_TEMPLATE = "Phiên bản {v}" | "Version {v}" | "版本 {v}" | "バージョン {v}" | "버전 {v}";

    // Control Center Tab 1: Trình chiếu (Present)
    PRESENT_TITLE = "Trình chiếu" | "Present" | "演示" | "プレゼン" | "발표";
    PRESENT_PREVIEW_HEADING = "Xem trước trực tiếp" | "Live preview" | "实时预览" | "ライブプレビュー" | "실시간 미리 보기";
    PRESENT_NO_SOURCE = "Chưa chọn cửa sổ nào" | "No window selected" | "未选择窗口" | "ウィンドウが選択されていません" | "선택한 창 없음";
    PRESENT_STATUS_STANDBY = "Sẵn sàng trình chiếu" | "Ready to present" | "准备演示" | "発表の準備完了" | "발표 준비됨";
    PRESENT_STATUS_LIVE_SINGLE = "Đang chiếu 1 cửa sổ" | "Presenting 1 window" | "正在演示 1 个窗口" | "1 つのウィンドウを表示中" | "창 1개 발표 중";
    PRESENT_STATUS_LIVE_SPLIT = "Đang chiếu chia đôi 2 cửa sổ" | "Presenting 2 windows side by side" | "正在并排演示 2 个窗口" | "2 つのウィンドウを並べて表示中" | "창 2개를 나란히 발표 중";
    PRESENT_STATUS_FROZEN = "Đang đóng băng màn chiếu" | "Presentation frozen" | "演示已冻结" | "表示を一時停止中" | "화면 고정됨";
    PRESENT_STATUS_SOFT_MINIMIZED = "Cửa sổ đang thu nhỏ — đang giữ khung hình cuối" | "Window minimized — holding the last frame" | "窗口已最小化 — 保留最后一帧" | "ウィンドウ最小化中 — 最後のフレームを保持" | "창 최소화됨 — 마지막 화면 유지";
    PRESENT_STATUS_CURTAIN = "Đang bật màn che" | "Privacy curtain on" | "隐私幕布已开启" | "プライバシーカーテン表示中" | "가림 화면 켜짐";
    PRESENT_STATUS_AUTO_SHIELDED = "Đã tự che vì phát hiện tab nhạy cảm" | "Covered automatically: a sensitive window was detected" | "检测到敏感窗口，已自动遮挡" | "機密ウィンドウを検出したため自動で隠しました" | "민감한 창이 감지되어 자동으로 가렸습니다";
    ACTION_SWITCH_WINDOW = "Đổi cửa sổ" | "Switch window" | "切换窗口" | "ウィンドウ切替" | "창 전환";
    ACTION_FREEZE = "Đóng băng" | "Freeze" | "冻结" | "一時停止" | "고정";
    ACTION_UNFREEZE = "Tiếp tục chiếu" | "Resume presenting" | "继续演示" | "表示を再開" | "발표 재개";
    ACTION_CURTAIN_ON = "Che màn" | "Cover screen" | "遮挡屏幕" | "画面を隠す" | "화면 가리기";
    ACTION_CURTAIN_OFF = "Mở màn che" | "Remove cover" | "取消遮挡" | "隠すのをやめる" | "가림 해제";
    ACTION_RESUME_SHIELD = "Tiếp tục" | "Resume" | "继续" | "再開" | "재개";
    ACTION_RESTORE_WINDOW = "Mở lại" | "Reopen" | "重新打开" | "再表示" | "다시 열기";
    LAYOUT_SINGLE = "1 cửa sổ" | "Single" | "1 个窗口" | "1 画面" | "창 1개";
    LAYOUT_SPLIT = "Chia đôi" | "Split" | "分屏" | "分割" | "분할";
    LAYOUT_SPLIT_50_50 = "50 / 50" | "50 / 50" | "50 / 50" | "50 / 50" | "50 / 50";
    LAYOUT_SPLIT_60_40 = "60 / 40" | "60 / 40" | "60 / 40" | "60 / 40" | "60 / 40";
    LAYOUT_SPLIT_40_60 = "40 / 60" | "40 / 60" | "40 / 60" | "40 / 60" | "40 / 60";
    HDMI_CARD_TITLE = "Máy chiếu HDMI" | "HDMI projector" | "HDMI 投影" | "HDMI プロジェクター" | "HDMI 프로젝터";
    HDMI_CARD_DESC_CONNECTED = "Đang phát lên màn hình mở rộng" | "Presenting on the extended display" | "正在扩展屏幕上演示" | "拡張ディスプレイに表示中" | "확장 디스플레이에 발표 중";
    HDMI_CARD_DESC_DISCONNECTED = "Chưa có màn hình phụ, vẫn bật trước được" | "No second display yet, but you can turn this on" | "尚未连接第二块屏幕，可以先开启" | "サブディスプレイは未接続ですが、先にオンにできます" | "보조 디스플레이가 없어도 먼저 켤 수 있습니다";
    HDMI_CARD_DESC_WAITING = "Đang chờ: cắm dây HDMI là chiếu ngay" | "Waiting: plug in HDMI and it starts" | "等待中：接上 HDMI 即开始投屏" | "待機中：HDMI を接続すると表示を開始" | "대기 중: HDMI를 연결하면 바로 표시됩니다";
    TEAMS_CARD_TITLE = "Cửa sổ Meet" | "Meet window" | "Meet 窗口" | "Meet ウィンドウ" | "Meet 창";
    TEAMS_CARD_DESC_ON = "Sẵn sàng share trong Meet" | "Ready to share in Meet" | "可在 Meet 中共享" | "Meet で共有できます" | "Meet에서 공유 가능";
    TEAMS_CARD_DESC_OFF = "Bật để tạo cửa sổ chia sẻ riêng cho họp trực tuyến" | "Turn on to create a dedicated window to share in online meetings" | "开启后为在线会议创建专用共享窗口" | "オンにするとオンライン会議用の共有ウィンドウを作成します" | "켜면 온라인 회의용 공유 창을 만듭니다";
    TEAMS_TUCK_BUTTON = "Ẩn xuống nền" | "Send to back" | "移到后面" | "背面へ" | "뒤로 보내기";

    // Control Center Tab 2: Riêng tư (Privacy)
    PRIVACY_TITLE = "Riêng tư" | "Privacy" | "隐私" | "プライバシー" | "개인정보";
    PRIVACY_SMART_CURSOR_TITLE = "Ẩn con trỏ trên cửa sổ riêng tư" | "Hide the pointer over private windows" | "在私密窗口上隐藏指针" | "非公開ウィンドウ上でポインターを隠す" | "비공개 창 위에서 포인터 숨기기";
    PRIVACY_SMART_CURSOR_DESC = "Khán giả không thấy chuột trên ứng dụng riêng tư" | "Viewers don't see the mouse over private apps" | "在私密应用上方时观众看不到鼠标" | "非公開アプリ上のマウスは視聴者に見えません" | "비공개 앱 위의 마우스는 시청자에게 보이지 않음";
    PRIVACY_SHOW_CURSOR_TITLE = "Hiện con trỏ khi trình chiếu" | "Show the pointer while presenting" | "演示时显示指针" | "発表中にポインターを表示" | "발표 중 포인터 표시";
    PRIVACY_SHOW_CURSOR_DESC = "Hiển thị mũi tên chuột trên cửa sổ đang chia sẻ" | "Show the mouse arrow on the shared window" | "在共享窗口上显示鼠标箭头" | "共有中のウィンドウにマウス矢印を表示" | "공유 중인 창에 마우스 화살표 표시";
    PRIVACY_HIDE_HUD_TITLE = "Ẩn giao diện điều khiển khỏi chụp và chia sẻ" | "Hide the controls from captures and sharing" | "在截图和共享中隐藏控制界面" | "操作画面をキャプチャと共有から隠す" | "캡처와 공유에서 컨트롤 숨기기";
    PRIVACY_HIDE_HUD_DESC = "Tắt tạm khi cần chụp ảnh ShareStage" | "Turn off briefly to screenshot ShareStage" | "需要截图 ShareStage 时可暂时关闭" | "ShareStage を撮影したいときは一時的にオフ" | "ShareStage를 캡처할 때 잠시 끄기";
    PRIVACY_BLOCKLIST_TITLE = "Ứng dụng bị khóa mặc định" | "Apps blocked by default" | "默认屏蔽的应用" | "既定でブロックするアプリ" | "기본으로 차단된 앱";
    PRIVACY_BLOCKLIST_DESC_TEMPLATE = "{apps} ứng dụng đang được chặn" | "{apps} apps are blocked" | "已屏蔽 {apps} 个应用" | "{apps} 個のアプリをブロック中" | "앱 {apps}개 차단 중";
    PRIVACY_MANAGE_BUTTON = "Quản lý" | "Manage" | "管理" | "管理" | "관리";
    PRIVACY_BACK_BUTTON = "Quay lại" | "Back" | "返回" | "戻る" | "뒤로";
    PRIVACY_PROCESS_INPUT_HINT = "Nhập tên tiến trình, ví dụ zalo.exe" | "Type a process name, e.g. zalo.exe" | "输入进程名，例如 zalo.exe" | "プロセス名を入力 (例: zalo.exe)" | "프로세스 이름 입력, 예: zalo.exe";
    PRIVACY_PROCESSES_SECTION = "Tiến trình luôn bị chặn" | "Processes always blocked" | "始终屏蔽的进程" | "常にブロックするプロセス" | "항상 차단할 프로세스";
    PRIVACY_REGEX_NOTE = "Các quy tắc regex nâng cao được quản lý trong config.toml" | "Advanced regex rules are managed in config.toml" | "高级正则规则在 config.toml 中管理" | "高度な正規表現ルールは config.toml で管理します" | "고급 정규식 규칙은 config.toml에서 관리합니다";

    // Control Center Tab 3: Phím tắt (Hotkeys)
    HOTKEYS_TITLE = "Phím tắt" | "Shortcuts" | "快捷键" | "ショートカット" | "단축키";
    HOTKEYS_CHANGE_BUTTON = "Đổi phím" | "Change" | "更改" | "変更" | "변경";
    HOTKEYS_RECORDING_PROMPT = "Nhấn tổ hợp phím mới, hoặc Esc để huỷ" | "Press a new key combination, or Esc to cancel" | "按下新的组合键，或按 Esc 取消" | "新しいキーの組み合わせを押すか、Esc でキャンセル" | "새 키 조합을 누르거나 Esc로 취소";
    HOTKEYS_CONFLICT_PREFIX = "Trùng phím với ứng dụng khác" | "Already used by another app" | "已被其他应用占用" | "他のアプリで使用中" | "다른 앱에서 사용 중";
    HK_QUICK_SWITCHER = "Mở bảng đổi cửa sổ" | "Open the window switcher" | "打开窗口切换器" | "ウィンドウ切替を開く" | "창 전환기 열기";
    HK_TOGGLE_FREEZE = "Đóng băng hoặc tiếp tục khung hình" | "Freeze or resume the picture" | "冻结或恢复画面" | "画面の一時停止・再開" | "화면 고정 또는 재개";
    HK_TOGGLE_CURTAIN = "Bật hoặc tắt màn che riêng tư" | "Turn the privacy curtain on or off" | "开启或关闭隐私幕布" | "プライバシーカーテンのオン・オフ" | "가림 화면 켜기/끄기";
    HK_TOGGLE_HDMI = "Bật hoặc tắt máy chiếu HDMI" | "Turn the HDMI projector on or off" | "开启或关闭 HDMI 投影" | "HDMI プロジェクターのオン・オフ" | "HDMI 프로젝터 켜기/끄기";
    HK_TOGGLE_TEAMS = "Mở hoặc ẩn cửa sổ Meet" | "Open or hide the Meet window" | "打开或隐藏 Meet 窗口" | "Meet ウィンドウの表示・非表示" | "Meet 창 열기/숨기기";
    HK_TOGGLE_SPLIT = "Đổi bố cục 1 cửa sổ và chia đôi" | "Switch between 1 window and split" | "在单窗口与分屏间切换" | "1 画面と分割を切り替え" | "창 1개와 분할 전환";
    HK_RESUME_SHIELD = "Tiếp tục chiếu sau khi tự che" | "Resume after an automatic cover" | "自动遮挡后继续演示" | "自動で隠した後に再開" | "자동 가림 후 재개";
    HK_TOGGLE_RECORD = "Bật hoặc dừng quay video" | "Start or stop recording" | "开始或停止录制" | "録画の開始・停止" | "녹화 시작 또는 중지";

    // Control Center Tab 4: Hiển thị (Display)
    DISPLAY_TITLE = "Hiển thị" | "Display" | "显示" | "表示" | "디스플레이";
    DISPLAY_HDMI_TARGET_TITLE = "Màn hình HDMI đích" | "HDMI target display" | "HDMI 目标屏幕" | "HDMI 出力先ディスプレイ" | "HDMI 대상 디스플레이";
    DISPLAY_HDMI_TARGET_AUTO = "Tự động" | "Automatic" | "自动" | "自動" | "자동";
    DISPLAY_TEAMS_RES_TITLE = "Độ phân giải cửa sổ Meet" | "Meet window resolution" | "Meet 窗口分辨率" | "Meet ウィンドウの解像度" | "Meet 창 해상도";
    DISPLAY_TEAMS_RES_NATIVE = "Gốc (nét nhất)" | "Original (sharpest)" | "原始（最清晰）" | "元のサイズ (最も鮮明)" | "원본(가장 선명)";
    DISPLAY_TEAMS_RES_1080P = "1920 × 1080" | "1920 × 1080" | "1920 × 1080" | "1920 × 1080" | "1920 × 1080";
    DISPLAY_TEAMS_RES_720P = "1280 × 720 (nhẹ mạng)" | "1280 × 720 (light)" | "1280 × 720（省流量）" | "1280 × 720 (軽量)" | "1280 × 720 (가벼움)";
    DISPLAY_HDMI_TOPMOST_TITLE = "Luôn nổi trên thanh tác vụ màn phụ" | "Stay above the taskbar on the second display" | "在副屏任务栏上方显示" | "サブディスプレイのタスクバーより前面に表示" | "보조 디스플레이 작업 표시줄 위에 표시";
    DISPLAY_HDMI_TOPMOST_DESC = "Giữ màn chiếu HDMI không bị thanh tác vụ che khuất" | "The taskbar never covers the projector" | "任务栏不会遮挡投影画面" | "HDMI の表示がタスクバーに隠れないようにします" | "작업 표시줄이 발표 화면을 가리지 않음";
    DISPLAY_CURTAIN_STYLE_TITLE = "Kiểu màn che riêng tư" | "Privacy curtain style" | "隐私幕布样式" | "プライバシーカーテンのスタイル" | "가림 화면 스타일";
    DISPLAY_PILL_OPACITY_TITLE = "Độ đậm của thanh nổi" | "Floating bar opacity" | "浮动栏不透明度" | "フローティングバーの不透明度" | "플로팅 바 불투명도";
    DISPLAY_PILL_OPACITY_DESC = "Kéo để chỉnh độ trong" | "Drag to adjust" | "拖动调整透明度" | "ドラッグで透明度を調整" | "끌어서 투명도 조절";
    DISPLAY_CURTAIN_MIDNIGHT = "Xanh đêm" | "Midnight blue" | "午夜蓝" | "ミッドナイトブルー" | "미드나이트 블루";
    DISPLAY_CURTAIN_SLATE = "Màn chờ tối dịu" | "Soft dark screen" | "柔和深色" | "落ち着いたダーク" | "부드러운 어두운 화면";
    DISPLAY_CURTAIN_BLACK = "Đen thuần" | "Pure black" | "纯黑" | "真っ黒" | "완전한 검정";
    DISPLAY_CURTAIN_MSG_TITLE = "Thông điệp trên màn che" | "Curtain message" | "幕布提示文字" | "カーテンのメッセージ" | "가림 화면 메시지";
    DISPLAY_CURTAIN_MSG_HINT = "Nhập thông điệp hiển thị khi bật màn che" | "Type the message shown while the curtain is on" | "输入幕布开启时显示的文字" | "カーテン表示中に出すメッセージを入力" | "가림 화면에 표시할 메시지 입력";
    DISPLAY_CURTAIN_DEFAULT_MSG = "Đang chuẩn bị nội dung trình chiếu" | "Preparing the presentation" | "正在准备演示内容" | "発表の準備中です" | "발표를 준비하고 있습니다";

    // Control Center Tab 5: Cài đặt (Settings)
    SETTINGS_TITLE = "Cài đặt" | "Settings" | "设置" | "設定" | "설정";
    SETTINGS_AUTOSTART_TITLE = "Khởi động cùng Windows" | "Start with Windows" | "随 Windows 启动" | "Windows と同時に起動" | "Windows 시작 시 실행";
    SETTINGS_AUTOSTART_DESC = "Tự mở ShareStage ở khay hệ thống khi đăng nhập" | "Open ShareStage in the system tray when you sign in" | "登录时在系统托盘中打开 ShareStage" | "サインイン時に ShareStage をシステムトレイで起動" | "로그인할 때 시스템 트레이에서 ShareStage 열기";
    SETTINGS_AUTO_HDMI_TITLE = "Tự gắn máy chiếu khi cắm cáp HDMI" | "Auto-start HDMI on plug-in" | "插入 HDMI 时自动投影" | "HDMI ケーブル接続時にプロジェクターへ自動出力" | "HDMI 연결 시 자동 출력";
    SETTINGS_AUTO_HDMI_DESC = "Tự mở màn chiếu khi có màn hình mở rộng mới" | "Starts when a new extended display appears" | "检测到新扩展屏时自动开始" | "新しい拡張ディスプレイで自動表示" | "새 확장 디스플레이가 연결되면 자동 시작";
    SETTINGS_OPEN_CONFIG = "Mở file config.toml" | "Open config.toml" | "打开 config.toml" | "config.toml を開く" | "config.toml 열기";
    SETTINGS_OPEN_CONFIG_DESC = "Chỉnh sửa cấu hình và quy tắc regex nâng cao" | "Edit settings and advanced regex rules" | "编辑设置和高级正则规则" | "設定と高度な正規表現ルールを編集" | "설정과 고급 정규식 규칙 편집";
    SETTINGS_OPEN_LOGS = "Mở thư mục log" | "Open log folder" | "打开日志文件夹" | "ログフォルダーを開く" | "로그 폴더 열기";
    SETTINGS_OPEN_LOGS_DESC = "Xem nhật ký chẩn đoán đã lọc thông tin riêng tư" | "View diagnostic logs with private details removed" | "查看已去除隐私信息的诊断日志" | "個人情報を除いた診断ログを表示" | "개인정보를 제거한 진단 로그 보기";
    SETTINGS_RECORD_DIR_TITLE = "Thư mục lưu video" | "Recording folder" | "录像保存文件夹" | "録画の保存先" | "녹화 저장 폴더";
    SETTINGS_RECORD_DIR_DEFAULT = "Mặc định: Màn hình nền (Desktop)" | "Default: Desktop" | "默认：桌面" | "既定: デスクトップ" | "기본값: 바탕 화면";
    SETTINGS_CHANGE_BUTTON = "Đổi" | "Change" | "更改" | "変更" | "변경";
    SETTINGS_ABOUT_TITLE = "Thông tin ứng dụng" | "About" | "关于" | "バージョン情報" | "정보";
    SETTINGS_PRIVACY_PLEDGE = "Không kết nối mạng, không thu thập dữ liệu, không lưu ảnh màn hình" | "No network, no data collection, no screenshots stored" | "不联网、不收集数据、不保存截图" | "ネット接続なし、データ収集なし、スクリーンショット保存なし" | "네트워크 없음, 데이터 수집 없음, 스크린샷 저장 없음";

    // Floating Control Pill & Live PiP Flyout
    PILL_STANDBY = "Sẵn sàng chiếu" | "Ready to present" | "准备演示" | "準備完了" | "발표 준비됨";
    PILL_PICK_WINDOW = "Chọn cửa sổ…" | "Pick a window…" | "选择窗口…" | "ウィンドウを選択…" | "창 선택…";
    PILL_LIVE_PREFIX = "Đang chiếu" | "Presenting" | "正在演示" | "表示中" | "발표 중";
    PILL_RECORDING_TEMPLATE = "Đang quay: {title}" | "Recording: {title}" | "正在录制：{title}" | "録画中: {title}" | "녹화 중: {title}";
    PREVIEW_MINIMIZED = "Cửa sổ đang thu nhỏ" | "Window is minimized" | "窗口已最小化" | "ウィンドウは最小化されています" | "창이 최소화됨";
    PREVIEW_UNAVAILABLE = "Không xem trước được" | "Preview unavailable" | "无法预览" | "プレビューできません" | "미리 볼 수 없음";
    PREVIEW_PRIVACY_PAUSED = "Đã tạm dừng vì riêng tư" | "Paused for privacy" | "因隐私已暂停" | "プライバシーのため一時停止" | "개인정보 보호로 일시 중지됨";
    PILL_FROZEN = "Đang đóng băng" | "Frozen" | "已冻结" | "一時停止中" | "고정됨";
    PILL_SOFT_MINIMIZED = "Đang thu nhỏ — giữ khung hình" | "Minimized — holding the frame" | "已最小化 — 保留画面" | "最小化中 — 画面を保持" | "최소화됨 — 화면 유지";
    PILL_CURTAIN = "Đang che màn" | "Screen covered" | "屏幕已遮挡" | "画面を隠しています" | "화면 가림";
    PILL_SHORT_SOFT_MINIMIZED = "Đang giữ hình" | "Holding frame" | "保留画面" | "画面を保持" | "화면 유지";
    PILL_SHORT_AUTO_SHIELDED = "Đã tự che" | "Auto-covered" | "已自动遮挡" | "自動で非表示" | "자동 가림";
    PILL_AUTO_SHIELDED = "Đã tự che tab nhạy cảm" | "Sensitive window covered" | "已遮挡敏感窗口" | "機密ウィンドウを隠しました" | "민감한 창 가림";
    PILL_SHIELD_HINT = "Đã tự che vì phát hiện tab nhạy cảm — chuyển tab khác rồi chọn Tiếp tục" | "Covered automatically: a sensitive window was detected — switch away, then choose Resume" | "检测到敏感窗口，已自动遮挡 — 切换到其他窗口后选择“继续”" | "機密ウィンドウを検出したため自動で隠しました — 別のウィンドウに切り替えてから「再開」を選択" | "민감한 창이 감지되어 자동으로 가렸습니다 — 다른 창으로 전환한 뒤 재개를 선택하세요";
    PILL_BTN_SWITCH = "Đổi" | "Switch" | "切换" | "切替" | "전환";
    PILL_BTN_FREEZE = "Đóng băng" | "Freeze" | "冻结" | "一時停止" | "고정";
    PILL_BTN_RESUME = "Tiếp tục" | "Resume" | "继续" | "再開" | "재개";
    PILL_BTN_CURTAIN = "Che" | "Cover" | "遮挡" | "隠す" | "가림";
    PILL_BTN_HDMI = "HDMI" | "HDMI" | "HDMI" | "HDMI" | "HDMI";
    PILL_BTN_TEAMS = "Meet" | "Meet" | "Meet" | "Meet" | "Meet";
    TIP_FREEZE = "Đóng băng khung hình" | "Freeze the picture" | "冻结画面" | "画面を一時停止" | "화면 고정";
    TIP_RESUME = "Tiếp tục chiếu trực tiếp" | "Resume live" | "继续实时演示" | "ライブ表示を再開" | "실시간 표시 재개";
    TIP_COVER = "Che màn hình đang chiếu" | "Cover the presented screen" | "遮挡演示画面" | "表示中の画面を隠す" | "발표 화면 가리기";
    TIP_UNCOVER = "Mở màn che" | "Remove the cover" | "取消遮挡" | "カーテンを開ける" | "가림 해제";
    TIP_MINIMIZE = "Thu nhỏ" | "Minimize" | "最小化" | "最小化" | "최소화";
    TIP_PIN_WINDOW = "Ghim lên đầu danh sách" | "Pin to the top of the list" | "置顶到列表顶部" | "リストの先頭にピン留め" | "목록 맨 위에 고정";
    TIP_UNPIN_WINDOW = "Bỏ ghim" | "Unpin" | "取消置顶" | "ピン留めを外す" | "고정 해제";
    TIP_HIDE_APP = "Ẩn ứng dụng này xuống mục riêng tư" | "Move this app to the private list" | "将此应用移到私密列表" | "このアプリを非公開リストへ移動" | "이 앱을 비공개 목록으로 이동";
    TIP_HIDE_TO_TRAY = "Ẩn xuống khay hệ thống" | "Hide to the system tray" | "隐藏到系统托盘" | "システムトレイに隠す" | "시스템 트레이로 숨기기";
    PILL_BTN_SETTINGS = "Cài đặt" | "Settings" | "设置" | "設定" | "설정";
    PILL_RECORD_PAUSED = "Tạm dừng" | "Paused" | "已暂停" | "一時停止" | "일시 중지";
    PILL_RECORD_FINALIZING = "Đang lưu" | "Saving" | "保存中" | "保存中" | "저장 중";
    PILL_RECORD_SAVED_OPEN = "Mở thư mục" | "Open folder" | "打开文件夹" | "フォルダーを開く" | "폴더 열기";
    TIP_RECORD_ACTIVE = "Đang quay cửa sổ — bấm để mở bảng quay" | "Recording window — click to open recording controls" | "正在录制窗口 — 点击打开录制面板" | "ウィンドウを録画中 — クリックで録画パネルを開く" | "창 녹화 중 — 클릭하여 녹화 패널 열기";
    TIP_RECORD_PAUSED = "Đang tạm dừng vì phát hiện nội dung riêng tư" | "Paused automatically for a private window title" | "检测到私密窗口标题，已自动暂停录制" | "非公開のウィンドウタイトルを検出したため自動一時停止中" | "비공개 창 제목이 감지되어 자동으로 일시 중지됨";
    TIP_RECORD_USER_PAUSED = "Đang tạm dừng — bấm để mở bảng quay" | "Recording paused — click to open recording controls" | "录制已暂停 — 点击打开录制面板" | "録画を一時停止中 — クリックで録画パネルを開く" | "녹화 일시 중지됨 — 클릭하여 녹화 패널 열기";
    TIP_RECORD_FINALIZING = "Đang hoàn tất và lưu file MP4" | "Finalizing and saving the MP4 file" | "正在完成并保存 MP4 文件" | "MP4 ファイルを仕上げて保存中" | "MP4 파일을 마무리하고 저장하는 중";
    RECORD_PAUSE = "Tạm dừng" | "Pause" | "暂停" | "一時停止" | "일시 중지";
    RECORD_RESUME = "Tiếp tục" | "Resume" | "继续" | "再開" | "계속";
    PILL_RECORD_PAUSED_TEMPLATE = "Tạm dừng: {title}" | "Paused: {title}" | "已暂停：{title}" | "一時停止中: {title}" | "일시 중지됨: {title}";
    SWITCHER_RECORD_USER_PAUSED_TEMPLATE = "Tạm dừng · {elapsed} · {title}" | "Paused · {elapsed} · {title}" | "已暂停 · {elapsed} · {title}" | "一時停止中 · {elapsed} · {title}" | "일시 중지됨 · {elapsed} · {title}";
    TIP_RECORD_PAUSE = "Tạm dừng quay" | "Pause recording" | "暂停录制" | "録画を一時停止" | "녹화 일시 중지";
    TIP_RECORD_RESUME = "Quay tiếp" | "Resume recording" | "继续录制" | "録画を再開" | "녹화 계속";
    TIP_RECORD_STOP = "Dừng quay" | "Stop recording" | "停止录制" | "録画を停止" | "녹화 중지";
    TIP_MIC_TURN_OFF = "Mic đang bật · bấm để tắt" | "Mic is on · click to turn off" | "麦克风已开启 · 点击关闭" | "マイクはオンです · クリックでオフ" | "마이크 켜짐 · 눌러서 끄기";
    TIP_MIC_TURN_ON = "Mic đang tắt · bấm để bật" | "Mic is off · click to turn on" | "麦克风已关闭 · 点击开启" | "マイクはオフです · クリックでオン" | "마이크 꺼짐 · 눌러서 켜기";
    PIP_OUTPUT_BOTH = "Đang phát tới HDMI và Meet" | "Presenting to HDMI and Meet" | "正在输出到 HDMI 和 Meet" | "HDMI と Meet に出力中" | "HDMI와 Meet로 출력 중";
    PIP_OUTPUT_HDMI = "Đang phát tới HDMI" | "Presenting to HDMI" | "正在输出到 HDMI" | "HDMI に出力中" | "HDMI로 출력 중";
    PIP_OUTPUT_TEAMS = "Đang phát tới Meet" | "Presenting to Meet" | "正在输出到 Meet" | "Meet に出力中" | "Meet로 출력 중";
    PIP_OUTPUT_NONE = "Chưa bật đầu ra trình chiếu" | "No presentation output on" | "未开启演示输出" | "出力先がオフです" | "켜진 발표 출력 없음";
    SWITCHER_MEET_NEXT_TEMPLATE = "Bước tiếp: vào Meet/Teams bấm Chia sẻ màn hình → chọn “{window}”" | "Next: in Meet or Teams, click Share screen → pick the “{window}” window" | "下一步：在 Meet 或 Teams 中点击共享屏幕 → 选择“{window}”窗口" | "次へ：Meet や Teams で画面を共有 → 「{window}」ウィンドウを選択" | "다음: Meet·Teams에서 화면 공유 → '{window}' 창 선택";
    PIP_UNAVAILABLE = "Xem trước tạm tắt khi ở màn chờ" | "Preview paused while on standby" | "待机时暂停预览" | "待機中はプレビューを停止" | "대기 중에는 미리 보기 일시 중지";

    // Spotlight Quick Switcher
    SWITCHER_SEARCH_PLACEHOLDER = "Tìm cửa sổ cần chiếu…" | "Search for a window to present…" | "搜索要演示的窗口…" | "表示するウィンドウを検索…" | "발표할 창 검색…";
    SWITCHER_MODE_SINGLE = "1 cửa sổ" | "1 window" | "1 个窗口" | "1 画面" | "창 1개";
    SWITCHER_MODE_SPLIT = "Chia đôi" | "Split" | "分屏" | "分割" | "분할";
    SWITCHER_BADGE_LIVE = "Đang chiếu" | "Live" | "演示中" | "表示中" | "발표 중";
    SWITCHER_GROUP_PINNED = "Đã ghim" | "Pinned" | "已置顶" | "ピン留め" | "고정됨";
    SWITCHER_GROUP_OPEN = "Đang mở" | "Open windows" | "已打开的窗口" | "開いているウィンドウ" | "열린 창";
    SWITCHER_LOCKED_SECTION_TEMPLATE = "Đã khóa riêng tư ({n} cửa sổ ẩn khỏi phím số 1–9)" | "Private ({n} kept off keys 1–9)" | "私密（{n} 个窗口不分配 1–9 号键）" | "非公開 ({n} 件は 1–9 キーの対象外)" | "비공개(창 {n}개는 1–9 키에서 제외)";
    SWITCHER_SHOW_LOCKED = "Xem" | "Show" | "显示" | "表示" | "보기";
    SWITCHER_HIDE_LOCKED = "Ẩn" | "Hide" | "隐藏" | "隠す" | "숨김";
    SWITCHER_TEMP_UNLOCK = "Mở khóa tạm" | "Unlock" | "临时解锁" | "一時的に解除" | "임시 잠금 해제";
    SWITCHER_QUICK_HIDE = "Ẩn" | "Hide" | "隐藏" | "隠す" | "숨김";
    SWITCHER_EMPTY = "Không tìm thấy cửa sổ phù hợp" | "No matching windows" | "没有匹配的窗口" | "一致するウィンドウはありません" | "일치하는 창 없음";
    SWITCHER_SHORTCUT_TEMPLATE = "Phím mở: {chord}" | "Shortcut: {chord}" | "快捷键：{chord}" | "ショートカット: {chord}" | "단축키: {chord}";
    SWITCHER_FOOTER_HINT = "Enter: Chiếu ngay   |   Shift+Enter: Chia đôi   |   Esc: Đóng" | "Enter: Present   |   Shift+Enter: Split   |   Esc: Close" | "Enter：演示   |   Shift+Enter：分屏   |   Esc：关闭" | "Enter: 表示   |   Shift+Enter: 分割   |   Esc: 閉じる" | "Enter: 발표   |   Shift+Enter: 분할   |   Esc: 닫기";
    SWITCHER_TAB_PRESENT = "Trình chiếu" | "Present" | "演示" | "プレゼン" | "발표";
    SWITCHER_TAB_RECORD = "Quay video" | "Record" | "录制" | "録画" | "녹화";
    SWITCHER_OUTPUTS_LABEL = "Chiếu ra:" | "Show on:" | "投放到：" | "出力先:" | "출력:";
    SWITCHER_HINT_IDLE = "Bật HDMI hoặc Meet để người xem thấy cửa sổ bạn chọn" | "Turn on HDMI or Meet so viewers see the window you pick" | "打开 HDMI 或 Meet，观众才能看到你选的窗口" | "HDMI か Meet をオンにすると、選んだウィンドウが相手に表示されます" | "HDMI나 Meet를 켜면 선택한 창이 시청자에게 보입니다";
    SWITCHER_HINT_HDMI_ON = "Đang chiếu ra màn phụ · bật Meet nếu cần chia sẻ online" | "Showing on the second display · turn on Meet to share online too" | "正在投到副屏 · 需要线上共享时打开 Meet" | "サブディスプレイに表示中 · オンライン共有には Meet をオン" | "보조 디스플레이에 표시 중 · 온라인 공유는 Meet 켜기";
    SWITCHER_HINT_HDMI = "HDMI: chiếu toàn màn hình ra màn phụ hoặc máy chiếu" | "HDMI: full screen on a second display or projector" | "HDMI：全屏投到副屏或投影仪" | "HDMI: サブディスプレイやプロジェクターに全画面表示" | "HDMI: 보조 디스플레이·프로젝터에 전체 화면 표시";
    SWITCHER_HINT_MEET = "Meet: mở cửa sổ để chia sẻ một lần qua Meet, Teams, Zoom" | "Meet: opens a window you share once in Meet, Teams or Zoom" | "Meet：打开一个窗口，在 Meet、Teams、Zoom 中共享一次即可" | "Meet: Meet・Teams・Zoom で一度共有するだけのウィンドウを開きます" | "Meet: Meet·Teams·Zoom에서 한 번만 공유하면 되는 창을 엽니다";

    // Spotlight Quick Switcher: Record Tab
    BTN_RECORD = "Quay" | "Record" | "录制" | "録画" | "녹화";
    BTN_STOP = "Dừng" | "Stop" | "停止" | "停止" | "중지";
    SWITCHER_RECORD_DESC = "Quay độc lập chất lượng gốc · chỉ thu tiếng cửa sổ được chọn" | "Independent native quality · records only this window's audio" | "独立原画质录制 · 仅收录所选窗口声音" | "独立した元画質録画 · 選択したウィンドウの音声のみ収録" | "독립 원본 화질 녹화 · 선택한 창 소리만 녹음";
    SWITCHER_RECORD_STATUS_TEMPLATE = "Đang quay · {elapsed} · {title}" | "Recording · {elapsed} · {title}" | "正在录制 · {elapsed} · {title}" | "録画中 · {elapsed} · {title}" | "녹화 중 · {elapsed} · {title}";
    SWITCHER_RECORD_PAUSED_STATUS_TEMPLATE = "Tạm dừng riêng tư · {elapsed} · {title}" | "Privacy paused · {elapsed} · {title}" | "隐私暂停 · {elapsed} · {title}" | "プライバシー一時停止 · {elapsed} · {title}" | "개인정보 보호 일시 중지 · {elapsed} · {title}";
    SWITCHER_RECORD_FINALIZING = "Đang lưu video…" | "Saving video…" | "正在保存视频…" | "動画を保存中…" | "동영상 저장 중…";
    SWITCHER_RECORD_SEARCH_PLACEHOLDER = "Tìm cửa sổ cần quay…" | "Search for a window to record…" | "搜索要录制的窗口…" | "録画するウィンドウを検索…" | "녹화할 창 검색…";
    SWITCHER_MIC_OFF = "Mic: Đang tắt" | "Mic: Off" | "麦克风：已关闭" | "マイク: オフ" | "마이크: 꺼짐";
    SWITCHER_MIC_ON = "Mic: Đang bật" | "Mic: On" | "麦克风：已开启" | "マイク: オン" | "마이크: 켜짐";
    SWITCHER_BADGE_RECORDING = "Đang quay" | "Recording" | "录制中" | "録画中" | "녹화 중";
    SWITCHER_BADGE_RECORD_PAUSED = "Tạm dừng" | "Paused" | "已暂停" | "一時停止" | "일시 중지";
    SWITCHER_RECORD_FOOTER_HINT = "Enter: Quay ngay   |   Esc: Đóng" | "Enter: Record   |   Esc: Close" | "Enter：录制   |   Esc：关闭" | "Enter: 録画   |   Esc: 閉じる" | "Enter: 녹화   |   Esc: 닫기";
    SWITCHER_RECORD_SHORTCUT_TEMPLATE = "Phím quay: {chord}" | "Record key: {chord}" | "录制快捷键：{chord}" | "録画キー: {chord}" | "녹화 단축키: {chord}";
    RECORD_CONFIRM_STOP_TITLE = "Dừng quay và lưu video?" | "Stop recording and save the video?" | "停止录制并保存视频？" | "録画を停止して動画を保存しますか?" | "녹화를 중지하고 동영상을 저장할까요?";
    RECORD_CONFIRM_STOP_YES = "Dừng và lưu" | "Stop and save" | "停止并保存" | "停止して保存" | "중지하고 저장";
    RECORD_CONFIRM_REPLACE_TITLE = "Lưu bản đang quay và quay cửa sổ này?" | "Save the current recording and record this window?" | "保存当前录制并录制此窗口？" | "現在の録画を保存して、このウィンドウを録画しますか?" | "현재 녹화를 저장하고 이 창을 녹화할까요?";
    RECORD_CONFIRM_REPLACE_YES = "Lưu và quay mới" | "Save and start new" | "保存并重新录制" | "保存して新規録画" | "저장하고 새로 녹화";
    RECORD_CONFIRM_CANCEL = "Tiếp tục quay" | "Keep recording" | "继续录制" | "録画を続ける" | "계속 녹화";
    SWITCHER_RECORD_JOIN = "Nối" | "Join" | "接续" | "続けて録画" | "이어서";
    SWITCHER_CHAIN_TOGGLE = "Quay nối" | "Chain" | "接续录制" | "連続録画" | "이어 녹화";
    TIP_CHAIN_TOGGLE = "Bật: bấm Nối ở cửa sổ khác để quay tiếp vào cùng file" | "On: press Join on another window to keep recording into the same file" | "开启：在其他窗口点“接续”可继续录到同一文件" | "オン: 別のウィンドウで「続けて録画」を押すと同じファイルに録画を続けます" | "켜짐: 다른 창에서 이어서를 누르면 같은 파일에 계속 녹화합니다";
    SWITCHER_SAVED_LINE = "Đã lưu · {name}" | "Saved · {name}" | "已保存 · {name}" | "保存しました · {name}" | "저장됨 · {name}";

    // ContentDialog: Temporary Privacy Unlock & Close Teams Stage Confirm
    DIALOG_UNLOCK_TITLE_TEMPLATE = "Cho phép chiếu {app} trong phiên này" | "Allow presenting {app} this session" | "允许本次会话演示 {app}" | "このセッション中 {app} の表示を許可" | "이번 세션에서 {app} 발표 허용";
    DIALOG_UNLOCK_BODY_TEMPLATE = "Cửa sổ {app} sẽ hiển thị lên máy chiếu và Meet cho tới khi bạn đổi cửa sổ hoặc thoát ứng dụng." | "The {app} window will be shown on the projector and in Meet until you switch windows or exit the app." | "{app} 窗口将显示在投影和 Meet 中，直到你切换窗口或退出应用。" | "{app} のウィンドウは、ウィンドウを切り替えるかアプリを終了するまで、プロジェクターと Meet に表示されます。" | "창을 전환하거나 앱을 종료할 때까지 {app} 창이 프로젝터와 Meet에 표시됩니다.";
    DIALOG_UNLOCK_TO_LIST_TITLE_TEMPLATE = "Cho phép chiếu {app}" | "Allow presenting {app}" | "允许演示 {app}" | "{app} の表示を許可" | "{app} 발표 허용";
    DIALOG_UNLOCK_TO_LIST_BODY_TEMPLATE = "Cửa sổ {app} sẽ vào danh sách chiếu được (chưa chiếu ngay). ShareStage nhớ lựa chọn này cho tới khi bạn bấm Ẩn." | "The {app} window moves to the windows you can present (not presented yet). ShareStage remembers this until you choose Hide." | "{app} 窗口将移入可演示列表（暂不演示）。ShareStage 会记住此选择，直到你点“隐藏”。" | "{app} のウィンドウは表示できる一覧に移ります (すぐには表示しません)。「隠す」を押すまで ShareStage はこの選択を記憶します。" | "{app} 창이 발표 가능한 목록으로 이동합니다(바로 발표하지는 않음). 숨기기를 누를 때까지 ShareStage가 이 선택을 기억합니다.";
    DIALOG_RECORD_UNLOCK_TITLE_TEMPLATE = "Cho phép quay {app} trong phiên này" | "Allow recording {app} this session" | "允许本次会话录制 {app}" | "このセッション中 {app} の録画を許可" | "이번 세션에서 {app} 녹화 허용";
    DIALOG_RECORD_UNLOCK_BODY_TEMPLATE = "Cửa sổ {app} sẽ được ghi vào file video trong phiên quay này. Bộ quay vẫn tự tạm ngưng nếu phát hiện tiêu đề nhạy cảm." | "The {app} window will be recorded to the video file for this session. Recording still pauses automatically if a sensitive title appears." | "本次会话将录制 {app} 窗口。若检测到敏感标题，录制仍会自动暂停。" | "このセッションでは {app} のウィンドウを録画します。機密タイトルを検出した場合は引き続き自動で一時停止します。" | "이번 세션에서 {app} 창이 녹화됩니다. 민감한 제목이 감지되면 녹화는 계속 자동으로 일시 중지됩니다.";
    DIALOG_UNLOCK_PRIMARY = "Mở khóa" | "Unlock" | "解锁" | "ロック解除" | "잠금 해제";
    DIALOG_CANCEL = "Huỷ" | "Cancel" | "取消" | "キャンセル" | "취소";
    DIALOG_CLOSE_TEAMS_TITLE = "Đóng cửa sổ chia sẻ Meet?" | "Close the Meet sharing window?" | "关闭 Meet 共享窗口？" | "Meet の共有ウィンドウを閉じますか?" | "Meet 공유 창을 닫을까요?";
    DIALOG_CLOSE_TEAMS_BODY = "Nếu đang chia sẻ cửa sổ này trong Google Meet hoặc Teams, cuộc họp sẽ mất hình cho tới khi bạn bật lại." | "If this window is being shared in Google Meet or Teams, the meeting loses the picture until you turn it back on." | "如果正在 Google Meet 或 Teams 中共享此窗口，会议将失去画面，直到你重新开启。" | "このウィンドウを Google Meet や Teams で共有中の場合、再びオンにするまで会議の映像が途切れます。" | "이 창을 Google Meet나 Teams에서 공유 중이라면 다시 켤 때까지 회의 화면이 끊깁니다.";
    DIALOG_CLOSE_TEAMS_PRIMARY = "Đóng cửa sổ" | "Close window" | "关闭窗口" | "ウィンドウを閉じる" | "창 닫기";

    // System Tray & Acrylic Context Menu
    TRAY_TOOLTIP = "ShareStage — Trình chiếu riêng tư" | "ShareStage — Private presenting" | "ShareStage — 私密演示" | "ShareStage — プライベートな画面共有" | "ShareStage — 비공개 발표";
    MENU_SHOW_PILL = "Hiện thanh nổi" | "Show the floating bar" | "显示浮动栏" | "フローティングバーを表示" | "플로팅 바 표시";
    MENU_HIDE_PILL = "Ẩn thanh nổi" | "Hide the floating bar" | "隐藏浮动栏" | "フローティングバーを隠す" | "플로팅 바 숨기기";
    MENU_PIN_PILL = "Ghim thanh nổi trên cùng" | "Keep the floating bar on top" | "浮动栏置顶" | "フローティングバーを最前面に固定" | "플로팅 바 항상 위";
    MENU_UNPIN_PILL = "Bỏ ghim thanh nổi" | "Unpin the floating bar" | "取消浮动栏置顶" | "フローティングバーの固定を解除" | "플로팅 바 고정 해제";
    MENU_OPEN_CONTROL_CENTER = "Mở bảng điều khiển" | "Open Control Center" | "打开控制中心" | "コントロールセンターを開く" | "제어 센터 열기";
    MENU_OPEN_SWITCHER = "Đổi cửa sổ nhanh" | "Quick switch window" | "快速切换窗口" | "ウィンドウをすばやく切り替え" | "빠른 창 전환";
    MENU_RECORD_WINDOW = "Quay video cửa sổ…" | "Record a window…" | "录制窗口…" | "ウィンドウを録画…" | "창 녹화…";
    MENU_STOP_RECORD_TEMPLATE = "Dừng quay video ({elapsed})" | "Stop recording ({elapsed})" | "停止录制 ({elapsed})" | "録画を停止 ({elapsed})" | "녹화 중지 ({elapsed})";
    MENU_FREEZE = "Đóng băng màn chiếu" | "Freeze the presentation" | "冻结演示" | "表示を一時停止" | "발표 화면 고정";
    MENU_UNFREEZE = "Tiếp tục trình chiếu" | "Resume presenting" | "继续演示" | "表示を再開" | "발표 재개";
    MENU_CURTAIN = "Bật màn che riêng tư" | "Turn on the privacy curtain" | "开启隐私幕布" | "プライバシーカーテンをオン" | "가림 화면 켜기";
    MENU_CURTAIN_OFF = "Tắt màn che riêng tư" | "Turn off the privacy curtain" | "关闭隐私幕布" | "プライバシーカーテンをオフ" | "가림 화면 끄기";
    MENU_TOGGLE_HDMI = "Bật hoặc tắt HDMI" | "Turn HDMI on or off" | "开启或关闭 HDMI" | "HDMI のオン・オフ" | "HDMI 켜기/끄기";
    MENU_TOGGLE_TEAMS = "Mở hoặc ẩn cửa sổ Meet" | "Open or hide the Meet window" | "打开或隐藏 Meet 窗口" | "Meet ウィンドウの表示・非表示" | "Meet 창 열기/숨기기";
    MENU_EXIT = "Thoát" | "Exit" | "退出" | "終了" | "종료";

    // Notices & Error States
    ERR_ELEVATED_WINDOW = "Cửa sổ này đang chạy quyền Quản trị. Mở lại ShareStage với quyền Quản trị để chiếu" | "This window runs as administrator. Reopen ShareStage as administrator to present it" | "此窗口以管理员身份运行。请以管理员身份重新打开 ShareStage 进行演示" | "このウィンドウは管理者権限で実行中です。表示するには ShareStage を管理者として再起動してください" | "이 창은 관리자 권한으로 실행 중입니다. 발표하려면 ShareStage를 관리자 권한으로 다시 여세요";
    ERR_RECORD_ELEVATED_WINDOW = "Cửa sổ này chạy bằng quyền quản trị. Hãy chạy lại ShareStage với quyền quản trị để quay" | "This window runs as administrator. Restart ShareStage as administrator to record it" | "此窗口以管理员身份运行。请以管理员身份重启 ShareStage 进行录制" | "このウィンドウは管理者権限で実行中です。録画するには ShareStage を管理者として再起動してください" | "이 창은 관리자 권한으로 실행 중입니다. 녹화하려면 ShareStage를 관리자 권한으로 다시 시작하세요";
    ERR_GPU_RECOVERY_FAILED = "Không thể khôi phục bộ kết xuất đồ họa. Hãy thử đóng và mở lại ứng dụng" | "The graphics renderer could not recover. Try closing and reopening the app" | "图形渲染器无法恢复。请尝试关闭后重新打开应用" | "グラフィックスの描画を復旧できませんでした。アプリを閉じて開き直してください" | "그래픽 렌더러를 복구하지 못했습니다. 앱을 닫았다가 다시 열어 보세요";

    // Settings: language & notices
    SETTINGS_LANGUAGE_TITLE = "Ngôn ngữ" | "Language" | "语言" | "言語" | "언어";
    SETTINGS_LANGUAGE_DESC = "Mặc định theo Windows" | "Follows Windows by default" | "默认跟随 Windows" | "既定は Windows に合わせる" | "기본값: Windows 설정";
    LANGUAGE_AUTO = "Tự động" | "Automatic" | "自动" | "自動" | "자동";
    SETTINGS_OPEN_BUTTON = "Mở" | "Open" | "打开" | "開く" | "열기";
    NOTICE_CONFIG_INVALID = "config.toml bị lỗi, đang dùng mặc định. Bản cũ được giữ cạnh file (config.unreadable-…)" | "config.toml has an error, using defaults. The old file is kept beside it (config.unreadable-…)" | "config.toml 有错误，正在使用默认设置。旧文件已保留在旁边 (config.unreadable-…)" | "config.toml にエラーがあるため既定値を使用中。元のファイルは隣に保存済み (config.unreadable-…)" | "config.toml 오류로 기본값 사용 중. 이전 파일은 옆에 보관됨 (config.unreadable-…)";
    NOTICE_REGEX_SKIPPED = "Một số regex riêng tư bị bỏ qua do lỗi cú pháp" | "Some privacy regexes were skipped because of syntax errors" | "部分隐私正则因语法错误被跳过" | "一部のプライバシー正規表現は構文エラーのため無視されました" | "일부 개인정보 정규식이 구문 오류로 건너뛰어졌습니다";
    NOTICE_HDMI_WAITING = "Đang chờ màn hình: cắm dây HDMI là chiếu ngay. Bấm lại để hủy" | "Waiting for a display: plug in HDMI and it starts. Press again to cancel" | "正在等待屏幕：接上 HDMI 即开始投屏。再按一次取消" | "ディスプレイを待っています：HDMI を接続すると表示を開始します。もう一度押すとキャンセル" | "디스플레이 대기 중: HDMI를 연결하면 바로 표시됩니다. 다시 누르면 취소";
    NOTICE_SOURCE_MOVED = "Đã chuyển cửa sổ về máy tính để bạn thao tác" | "Moved the window to this computer's screen so you can work in it" | "已将窗口移到电脑屏幕，方便你操作" | "操作できるよう、ウィンドウをパソコンの画面に移動しました" | "조작할 수 있도록 창을 컴퓨터 화면으로 옮겼습니다";
    NOTICE_HOTKEY_INVALID = "Phím tắt không hợp lệ" | "Invalid shortcut" | "快捷键无效" | "無効なショートカット" | "잘못된 단축키";
    NOTICE_RECORD_AUDIO_UNAVAILABLE = "Không thu được âm thanh ứng dụng trên phiên bản Windows này — đang quay chỉ có hình" | "App audio capture is unavailable on this Windows version — recording video only" | "此 Windows 版本不支持录制应用声音 — 当前仅录制画面" | "この Windows バージョンではアプリ音声を収録できません — 映像のみ録画します" | "이 Windows 버전에서는 앱 오디오를 녹음할 수 없어 영상만 녹화합니다";
    NOTICE_RECORD_MIC_UNAVAILABLE = "Không thể thu âm từ micro — tiếp tục quay không có tiếng micro" | "Microphone unavailable — continuing without microphone audio" | "无法采集麦克风声音 — 将在不包含麦克风音频的情况下继续录制" | "マイクを収録できません — マイク音声なしで録画を続けます" | "마이크를 녹음할 수 없어 마이크 오디오 없이 녹화를 계속합니다";
    NOTICE_RECORD_FAILED = "Không thể quay cửa sổ này. Hãy thử lại hoặc kiểm tra quyền ghi file" | "Could not record this window. Try again or check folder write permissions" | "无法录制此窗口。请重试或检查文件夹写入权限" | "このウィンドウを録画できませんでした。やり直すかフォルダーの書き込み権限を確認してください" | "이 창을 녹화할 수 없습니다. 다시 시도하거나 폴더 쓰기 권한을 확인하세요";
    NOTICE_RECORD_SWITCH_FAILED = "Không chuyển được sang cửa sổ này" | "Could not switch to this window" | "无法切换到此窗口" | "このウィンドウに切り替えられません" | "이 창으로 전환할 수 없습니다";
}

/// Returns every UI string in both languages, for automated copy checks.
pub fn all_static_strings() -> Vec<&'static str> {
    ALL_TEXTS
        .iter()
        .flat_map(|t| Lang::ALL.map(|l| t.in_lang(l)))
        .collect()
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

/// The curtain message to store for what the user typed: a default message in any
/// language is stored as the (Vietnamese) default, so it keeps following the UI language.
pub fn curtain_message_to_store(typed: &str) -> String {
    let typed = typed.trim();
    if typed.is_empty()
        || Lang::ALL
            .into_iter()
            .any(|l| typed == DISPLAY_CURTAIN_DEFAULT_MSG.in_lang(l))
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

/// Formats `ms` as `MM:SS` under 1 hour or `H:MM:SS` at 1 hour and above.
pub fn format_elapsed_hms(ms: u64) -> String {
    let total_secs = ms / 1000;
    let hours = total_secs / 3600;
    let mins = (total_secs % 3600) / 60;
    let secs = total_secs % 60;
    if hours > 0 {
        format!("{hours}:{mins:02}:{secs:02}")
    } else {
        format!("{mins:02}:{secs:02}")
    }
}

/// Formats the tray menu item shown while recording (`"Dừng quay video ({elapsed})"`).
pub fn menu_stop_record(elapsed: &str) -> String {
    MENU_STOP_RECORD_TEMPLATE
        .get()
        .replace("{elapsed}", elapsed)
}

/// Formats the Record-tab footer shortcut button (`"Phím quay: {chord}"`).
pub fn switcher_record_shortcut(chord: &str) -> String {
    SWITCHER_RECORD_SHORTCUT_TEMPLATE
        .get()
        .replace("{chord}", chord)
}

fn format_title_elapsed(template: &str, title: &str, elapsed: &str) -> String {
    if let Some((before, after)) = template.split_once("{title}") {
        format!(
            "{}{}{}",
            before.replace("{elapsed}", elapsed),
            title,
            after.replace("{elapsed}", elapsed)
        )
    } else {
        template.replace("{elapsed}", elapsed)
    }
}

/// Formats the Record-tab active recording status line (`"Đang quay · {elapsed} · {title}"`).
pub fn switcher_recording_status(title: &str, elapsed: &str) -> String {
    format_title_elapsed(SWITCHER_RECORD_STATUS_TEMPLATE.get(), title, elapsed)
}

/// Formats the bar's recording label (`"Đang quay: {title}"`).
pub fn pill_recording_label(title: &str) -> String {
    PILL_RECORDING_TEMPLATE.replace("{title}", title)
}

/// Formats the bar's label while the user has paused (`"Tạm dừng: {title}"`).
pub fn pill_record_paused_label(title: &str) -> String {
    PILL_RECORD_PAUSED_TEMPLATE.replace("{title}", title)
}

/// Formats the Record-tab status line while the user has paused.
pub fn switcher_record_user_paused_status(title: &str, elapsed: &str) -> String {
    format_title_elapsed(SWITCHER_RECORD_USER_PAUSED_TEMPLATE.get(), title, elapsed)
}

/// Formats the Record-tab privacy-paused status line.
pub fn switcher_record_paused_status(title: &str, elapsed: &str) -> String {
    format_title_elapsed(SWITCHER_RECORD_PAUSED_STATUS_TEMPLATE.get(), title, elapsed)
}

/// Formats the temporary-unlock `ContentDialog` title when starting window recording.
pub fn record_unlock_confirm_title(app: &str) -> String {
    DIALOG_RECORD_UNLOCK_TITLE_TEMPLATE.replace("{app}", app)
}

/// Formats the temporary-unlock `ContentDialog` body when starting window recording.
pub fn record_unlock_confirm_body(app: &str) -> String {
    DIALOG_RECORD_UNLOCK_BODY_TEMPLATE.replace("{app}", app)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_strings_exist_in_every_language() {
        for lang in Lang::ALL {
            for t in [
                &PILL_RECORDING_TEMPLATE,
                &PREVIEW_MINIMIZED,
                &PREVIEW_UNAVAILABLE,
                &PREVIEW_PRIVACY_PAUSED,
            ] {
                assert!(!t.in_lang(lang).is_empty());
            }
            assert!(PILL_RECORDING_TEMPLATE.in_lang(lang).contains("{title}"));
        }
        assert_eq!(
            PILL_RECORDING_TEMPLATE
                .in_lang(Lang::Vi)
                .replace("{title}", "Deck"),
            "Đang quay: Deck"
        );
        // The language is process-wide, so only check what holds in every language.
        let label = pill_recording_label("Deck");
        assert!(label.contains("Deck") && !label.contains("{title}"));
    }

    #[test]
    fn ui_strings_contain_no_exclamation_marks() {
        let all = all_static_strings();
        assert!(!all.is_empty());
        for s in all {
            assert!(
                !s.contains('!') && !s.contains('！'),
                "UI string must not use exclamation mark: {s}"
            );
        }
    }

    #[test]
    fn windows_language_ids_map_to_ui_languages() {
        assert_eq!(lang_for_langid(0x042A), Lang::Vi); // vi-VN
        assert_eq!(lang_for_langid(0x0409), Lang::En); // en-US
        assert_eq!(lang_for_langid(0x0809), Lang::En); // en-GB
        assert_eq!(lang_for_langid(0x0804), Lang::Zh); // zh-CN
        assert_eq!(lang_for_langid(0x0404), Lang::Zh); // zh-TW
        assert_eq!(lang_for_langid(0x0411), Lang::Ja); // ja-JP
        assert_eq!(lang_for_langid(0x0412), Lang::Ko); // ko-KR
        assert_eq!(lang_for_langid(0x040C), Lang::En); // fr-FR falls back to English
        for lang in Lang::ALL {
            assert_eq!(resolve_language(lang.code()), lang);
            assert_eq!(Lang::from_code(lang.code()), Some(lang));
        }
        assert_eq!(language_setting_label("ja"), "日本語");
    }

    #[test]
    fn every_language_has_every_string_with_the_same_placeholders() {
        let placeholders = |s: &str| {
            let mut v: Vec<String> = s
                .split('{')
                .skip(1)
                .filter_map(|r| r.split_once('}').map(|(p, _)| p.to_string()))
                .collect();
            v.sort();
            v
        };
        for text in ALL_TEXTS {
            let want = placeholders(text.en);
            for lang in Lang::ALL {
                let s = text.in_lang(lang);
                assert!(!s.is_empty(), "missing {lang:?} for {:?}", text.en);
                assert_eq!(placeholders(s), want, "{lang:?}: {s:?}");
            }
        }
        assert_eq!(NAV_SETTINGS.in_lang(Lang::Zh), "设置");
        assert_eq!(NAV_SETTINGS.in_lang(Lang::Ja), "設定");
        assert_eq!(NAV_SETTINGS.in_lang(Lang::Ko), "설정");
    }

    #[test]
    fn every_string_has_an_english_text_without_vietnamese_letters() {
        const VIETNAMESE: &str =
            "àáảãạăằắẳẵặâầấẩẫậèéẻẽẹêềếểễệìíỉĩịòóỏõọôồốổỗộơờớởỡợùúủũụưừứửữựỳýỷỹỵđ";
        for text in ALL_TEXTS {
            assert!(!text.en.is_empty(), "missing English for {:?}", text.vi);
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
    fn record_pause_strings_exist_in_every_language() {
        for lang in Lang::ALL {
            for s in [
                RECORD_PAUSE.in_lang(lang),
                RECORD_RESUME.in_lang(lang),
                PILL_RECORD_PAUSED_TEMPLATE.in_lang(lang),
                SWITCHER_RECORD_USER_PAUSED_TEMPLATE.in_lang(lang),
                TIP_RECORD_PAUSE.in_lang(lang),
                TIP_RECORD_RESUME.in_lang(lang),
            ] {
                assert!(!s.is_empty(), "{lang:?}");
            }
            assert!(PILL_RECORD_PAUSED_TEMPLATE
                .in_lang(lang)
                .contains("{title}"));
        }
        assert_eq!(RECORD_PAUSE.in_lang(Lang::Vi), "Tạm dừng");
        assert_eq!(RECORD_RESUME.in_lang(Lang::Vi), "Tiếp tục");
        assert_eq!(TIP_RECORD_PAUSE.in_lang(Lang::Vi), "Tạm dừng quay");
        assert_eq!(TIP_RECORD_RESUME.in_lang(Lang::Vi), "Quay tiếp");
        assert_eq!(
            format_title_elapsed(
                SWITCHER_RECORD_USER_PAUSED_TEMPLATE.in_lang(Lang::Vi),
                "Excel",
                "03:25"
            ),
            "Tạm dừng · 03:25 · Excel"
        );
        assert_eq!(
            PILL_RECORD_PAUSED_TEMPLATE
                .in_lang(Lang::Vi)
                .replace("{title}", "Excel"),
            "Tạm dừng: Excel"
        );
    }

    #[test]
    fn dynamic_string_helpers_format_cleanly_without_exclamation_marks() {
        assert_eq!(format_elapsed_hms(0), "00:00");
        assert_eq!(format_elapsed_hms(205_000), "03:25");
        assert_eq!(format_elapsed_hms(3_665_000), "1:01:05");

        let rec_status = switcher_recording_status("Bao_cao_Q4.xlsx", "03:25");
        let paused_status = switcher_record_paused_status("Bao_cao_Q4.xlsx", "03:25");
        for lang in Lang::ALL {
            for tmpl in [
                SWITCHER_RECORD_STATUS_TEMPLATE.in_lang(lang),
                SWITCHER_RECORD_PAUSED_STATUS_TEMPLATE.in_lang(lang),
            ] {
                let formatted = format_title_elapsed(tmpl, "Bao_cao_Q4.xlsx", "03:25");
                let elapsed_pos = formatted.find("03:25").expect("elapsed in status");
                let title_pos = formatted.find("Bao_cao_Q4.xlsx").expect("title in status");
                assert!(
                    elapsed_pos < title_pos,
                    "{lang:?}: expected elapsed before title in {formatted:?}"
                );
            }
        }

        let samples = [
            version("0.1.0"),
            privacy_blocklist_desc(12),
            pill_now_presenting("Bao_cao_Q4.xlsx"),
            switcher_locked_section(2),
            unlock_confirm_title("Zalo"),
            unlock_confirm_body("Zalo"),
            record_unlock_confirm_title("Zalo"),
            record_unlock_confirm_body("Zalo"),
            menu_stop_record("03:25"),
            switcher_record_shortcut("Ctrl+Alt+V"),
            rec_status,
            paused_status,
            ERR_RECORD_ELEVATED_WINDOW.get().to_string(),
            NOTICE_RECORD_MIC_UNAVAILABLE.get().to_string(),
        ];
        for s in samples {
            assert!(!s.is_empty());
            assert!(
                !s.contains('!') && !s.contains('！'),
                "formatted string contains '!': {s}"
            );
            assert!(
                !s.contains('{') && !s.contains('}'),
                "unreplaced placeholder in: {s}"
            );
        }
    }
}
