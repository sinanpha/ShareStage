# ShareStage v1.0 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Xây dựng ứng dụng desktop 100% Rust trên Windows (`sharestage.exe`) quản lý và chia sẻ riêng tư 1–2 cửa sổ lên máy chiếu HDMI mở rộng và Microsoft Teams / Google Meet qua Live Mirror Stage (WGC + Direct3D 11 zero-copy) kèm giao diện Windows 11 gốc (`tiny-skia` + `DirectWrite` + `DWM Mica Alt / Acrylic`).

**Architecture:** Modular monolith gồm 6 crate phụ thuộc 1 chiều (`core-domain` -> `win-platform` -> `capture-wgc` / `render-d3d11` / `ui-hud` -> `app`). Pipeline video 60fps dùng chung một `ID3D11Device` kết xuất trực tiếp theo độ phân giải gốc ra 2 đầu ra độc lập (`HdmiSink` và `TeamsStageSink`) kèm cầu nối `240x135` on-demand cho PiP; lớp UI tuân thủ tuyệt đối kiến trúc thuần `model -> layout -> paint` theo chuẩn `SKILL-ui-windows-11.md`.

**Tech Stack:** Rust (Edition 2021), `windows` `0.62`, `windows-numerics` `0.3`, `tiny-skia` `0.11`, Direct3D 11 + WinRT WGC, DirectWrite + Direct2D Software, DWM (Mica Alt / Acrylic), `global-hotkey` `0.6`, `serde` `1`, `toml` `0.8`, `directories` `6`, `regex` `1`, `unicode-normalization` `0.1`, `crossbeam-channel` `0.5`, `parking_lot` `0.12`, `tracing` `0.1`, `tracing-subscriber` `0.3`, `tracing-appender` `0.2`, `sha2` `0.10`, `thiserror` `2`, `winresource` `0.1`, `png` `0.17` (dev-dep cho `ui-hud`).

**Spec:** `docs/superpowers/specs/2026-12-15-sharescreen-design.md` (kèm chuẩn UI bắt buộc `D:\Obsidian\Nam\SKILL-ui-windows-11.md`; mã tham chiếu Win11 UI đã kiểm chứng trên máy này tại `D:\Code\offtab\crates\offtab-setup\src\ui\` và `D:\Code\windock\src\`).

## Global Constraints

- **Target OS:** Windows 10 (1903+, Build 18362+) & Windows 11 `x86_64`, tối ưu cho Windows 11 22H2+.
- **Binary & Profile:** 100% Rust, `#![windows_subsystem = "windows"]`, single portable `sharestage.exe` `< 8 MB`, `[profile.release]` dùng `opt-level = 3`, `lto = "thin"`, `codegen-units = 1`, `panic = "unwind"`, `debug = "line-tables-only"`, `split-debuginfo = "packed"`.
- **Windows Manifest:** `dpiAwareness = PerMonitorV2`, `Common-Controls` `6.0.0.0`, `requestedExecutionLevel = asInvoker`, `activeCodePage = UTF-8`.
- **Performance Budgets:** Cold start `< 150 ms`; Standby RAM `< 20 MB`; Active 1080p60 RAM `< 60 MB`; iGPU `< 3%` (`0%` khi tĩnh); Switch latency `< 50 ms`; Auto-Shield `< 16 ms` sau sự kiện đổi tiêu đề; PiP `240x135` ở `15–20 fps` (`< 2.5 MB/s`, `0` khi đóng).
- **Privacy & Logging:** `0` kết nối mạng, `0` telemetry, `0` ảnh chụp màn hình lưu ra đĩa, `WDA_EXCLUDEFROMCAPTURE` trên toàn bộ cửa sổ `ui-hud`, Fail-Closed mặc định `Standby`; `PiiSafeWindowLog` tuyệt đối KHÔNG chứa `window_title` dạng rõ (chỉ `hwnd`, `process_category`, `title_hash` 8 ký tự hex SHA-256, `matched_rule_id`); log xoay vòng `5 × 2 MB` tại `%LOCALAPPDATA%\ShareStage\logs\sharestage.log`.
- **Windows 11 Native UI (`SKILL-ui-windows-11.md`):** Win32 tự vẽ `tiny-skia` + `DirectWrite` + `DWM` (`DWMSBT_TABBEDWINDOW` Mica Alt cho Control Center, `DWMSBT_TRANSIENTWINDOW` Acrylic cho Pill / Switcher / PiP / Tray Menu); token màu WinUI 3 chính xác cho cả Sáng và Tối; đồng bộ trực tiếp `AppsUseLightTheme` và `AccentPalette` (Tối = `Light2` [1] fallback `#4CC2FF`, Sáng = `Dark1` [4] fallback `#0067C0`) qua `WM_SETTINGCHANGE("ImmersiveColorSet")` và `WM_DWMCOLORIZATIONCOLORCHANGED`; BỎ `WS_SYSMENU` trên cửa sổ tiêu đề tự vẽ; `bytes.fill(0)` + đổi `R<->B` + `WM_ERASEBKGND = 1`; tương phản `text >= 150` và `text2 >= 100` cả hai bộ; KHÔNG BAO GIỜ đổi theme Windows người dùng để test (luôn xuất PNG bằng `dump_png`); chuỗi tiếng Việt gom trong `strings.rs`, không chấm than; không hiện cửa sổ console đen (`CREATE_NO_WINDOW` nếu có tiến trình phụ); Single-Instance Mutex `Local\ShareStage.UI`.
- **Build Environment Note (máy này):** `RUSTUP_HOME=D:\Dev\Rust\rustup` và `CARGO_HOME=D:\Dev\Rust\cargo` nằm ngoài workspace sandbox -> mọi lệnh `cargo` / `rustc` chạy với `BypassSandbox: true`; shell là Windows PowerShell 5.1 (không dùng `&&`, dùng `;` và kiểm `$LASTEXITCODE`).

## Review Focus

1. **Tiêu đề tiếng Việt tổ hợp (NFD) vs dựng sẵn (NFC) và regex lỗi từ người dùng trong `config.toml`:** Tiêu đề trình duyệt dạng NFD (`"Mâ\u{0323}t khâ\u{0309}u"`) vẫn phải khớp từ khóa `"Mật khẩu"`, và regex lỗi cú pháp (`"[unclosed"`) chỉ bỏ qua đúng luật đó kèm cảnh báo mà không bao giờ panic -> ghim bằng test ở **Task 2**.
2. **Thu nhỏ 1 cửa sổ trong `LiveSplit` khi đổi slot kia hoặc có `TemporaryGrant`:** Thu nhỏ Slot A chỉ chuyển đúng Slot A sang `SoftFrozen` (`freeze_tex_a`) trong khi Slot B vẫn `Live`; đổi cửa sổ ở Slot B phải giữ nguyên cả `SoftFrozen` lẫn `TemporaryGrant(hwnd_a, rule_id)` của Slot A -> ghim bằng test ở **Task 3**.
3. **Bấm nhầm Thu nhỏ (`─`) hoặc Đóng (`✕`) trên `TeamsStageSink` khi đang họp:** `SC_MINIMIZE` phải chuyển hướng sang `tuck_behind()` (`HWND_BOTTOM`, giữ `IsIconic == false` để Teams/Meet không đứng hình); `WM_CLOSE` khi đang `Live` phải phát sự kiện mở hộp xác nhận `CloseTeamsConfirm` thay vì tắt ngay -> ghim bằng test ở **Task 7** và **Task 13**.
4. **File `config.toml` hỏng/cắt dở hoặc khóa Registry `AccentPalette` thiếu/ngắn (< 32 byte):** Phải rơi êm về cấu hình mặc định (12 process + 15 từ khóa, màu nhấn `#4CC2FF` tối / `#0067C0` sáng, không panic, không ghi đè mất file cũ mà chưa báo) -> ghim bằng test ở **Task 2** và **Task 9**.
5. **Giữ phím lặp `Space`/`Enter` (`lParam` bit 30), nhả chuột ngoài vùng nút (drag-out) và chồng lấn bố cục đa DPI `1.0 / 1.25 / 1.5 / 2.0`:** Phím lặp không được gạt công tắc liên tục, nhả chuột ngoài nút phải hủy thao tác, và mọi `Rect` tương tác không chồng lấn ở mọi scale DPI -> ghim bằng test ở **Task 10**.

---

## File Structure Map

```text
ShareScreen/
├── .gitignore
├── Cargo.toml
├── docs/
│   ├── superpowers/specs/2026-12-15-sharescreen-design.md
│   ├── superpowers/plans/2026-12-15-sharestage-v1.md
│   └── kiem-thu/2026-12-15-v1-verification.md
└── crates/
    ├── core-domain/
    │   ├── Cargo.toml
    │   └── src/
    │       ├── lib.rs             # Re-exports public domain API
    │       ├── types.rs           # WindowId, WindowInfo, MonitorInfo, SplitRatio, compute_title_hash
    │       ├── layout.rs          # RectF, SplitLayout, compute_aspect_fit, compute_split_layout
    │       ├── privacy.rs         # RuleId, NamedRegexRule, PrivacyRuleEngine, TemporaryGrant
    │       ├── config.rs          # AppConfig TOML schema v1, load_config_or_default, save_config_atomic
    │       ├── state.rs           # StageState (6 states), SlotFeed, StageEvent, StageEffect, StageMachine
    │       └── telemetry.rs       # PiiSafeWindowLog (không chứa plaintext window_title)
    ├── win-platform/
    │   ├── Cargo.toml
    │   └── src/
    │       ├── lib.rs             # Re-exports platform adapters
    │       ├── windows_enum.rs    # EnumWindows (lọc CLOAKED/TOOLWINDOW/0x0/self), QueryFullProcessImageNameW
    │       ├── monitors.rs        # EnumDisplayMonitors, pick_hdmi_monitor
    │       ├── theme_reg.rs       # read_windows_theme, parse_accent_palette
    │       ├── single_instance.rs # SingleInstanceGuard (Local\ShareStage.UI), apply_exclude_from_capture
    │       ├── icon.rs            # extract_window_icon_rgba
    │       ├── hooks.rs           # SetWinEventHook (NAMECHANGE, MINIMIZESTART/END, DESTROY, FOREGROUND)
    │       ├── watchdog.rs        # TitleWatchdog (WinEvent + 250ms fallback poll -> immediate gate block)
    │       └── cursor_guard.rs    # SmartCursorGuard (30Hz WindowFromPoint -> GA_ROOT check)
    ├── capture-wgc/
    │   ├── Cargo.toml
    │   └── src/
    │       ├── lib.rs             # Re-exports WGC API
    │       ├── gate.rs            # FrameGate (AtomicU8 SeqCst Accepting/Blocked)
    │       ├── slot.rs            # LatestFrameSlot (drop-oldest lock-free ID3D11Texture2D holder)
    │       └── manager.rs         # WgcCaptureManager (Slot A & B, CreateFreeThreaded, border/cursor/recreate)
    ├── render-d3d11/
    │   ├── Cargo.toml
    │   └── src/
    │       ├── lib.rs             # Re-exports D3D11 compositor & sinks
    │       ├── device.rs          # D3d11Context (shared ID3D11Device, multithread, device-removed recovery)
    │       ├── shaders.rs         # HLSL Single/Split/Curtain shaders + compilation
    │       ├── compositor.rs      # StageCompositor (per-sink native pass, freeze_tex_a/b)
    │       ├── pip.rs             # PipDownsampler (on-demand 240x135 @ 15-20fps non-blocking staging)
    │       ├── sinks.rs           # Shared SwapChain helper & clamp_stage_client_size
    │       ├── hdmi_sink.rs       # HdmiSink (WS_POPUP borderless on rcMonitor, optional topmost)
    │       └── teams_sink.rs      # TeamsStageSink (WS_OVERLAPPEDWINDOW 1280x720, tuck_behind, SC_MINIMIZE/WM_CLOSE)
    ├── ui-hud/
    │   ├── Cargo.toml
    │   ├── tests/dump_png.rs      # Headless Light+Dark PNG snapshot test ở 1.0 & 2.0 DPI
    │   └── src/
    │       ├── lib.rs
    │       ├── theme.rs           # WinUI 3 Light & Dark Palette + contrast test
    │       ├── strings.rs         # Toàn bộ chuỗi tiếng Việt chuẩn Windows (không chấm than)
    │       ├── text.rs            # DirectWrite + D2D software grayscale mask cache (offtab-setup pattern)
    │       ├── gfx.rs             # tiny-skia helpers, DibSurface (fill 0 + R<->B + BitBlt), DWM Mica Alt/Acrylic
    │       ├── text_input.rs      # TextInputState (Unicode + Vietnamese IME composition + caret + paste)
    │       ├── model.rs           # UiModel (5 tabs, DialogState, HotkeyRecorder, busy lock, anti-flicker)
    │       ├── layout.rs          # Pure multi-DPI geometry & hit_test (Control Center, Pill, Switcher, PiP)
    │       ├── paint.rs           # Pure tiny-skia painting cho mọi bề mặt Win11
    │       ├── menu.rs            # AcrylicMenu kiểu WinDock (32px rows, phím mũi tên/Esc, clamp màn hình)
    │       ├── hotkeys.rs         # HotkeyManager (global-hotkey + báo xung đột từng phím)
    │       ├── tray.rs            # TrayController (Shell_NotifyIconW)
    │       └── window.rs          # HudWindowSet (Win32 thin shell, custom titlebar không WS_SYSMENU, IME, DPI)
    └── app/
        ├── Cargo.toml
        ├── build.rs               # winresource nhúng icon + app.manifest
        ├── app.manifest           # PerMonitorV2, Common-Controls 6, asInvoker, UTF-8
        └── src/
            ├── main.rs            # #![windows_subsystem = "windows"], SingleInstanceGuard, startup
            ├── logging.rs         # Rotating 5x2MB tracing subscriber + PII guard
            ├── panic_hook.rs      # Custom unwind panic hook (xóa đen Sink trước khi thoát)
            ├── worker.rs          # Background Worker Thread (config atomic write, HKCU Run, icons)
            └── runtime.rs         # Event loop wiring, HDMI hot-plug, Device-Lost recovery, Teams WM_CLOSE guard
```

---

## Milestone 1: Workspace, Core Domain, Win32 Platform, WGC Capture & D3D11 Per-Sink Pipeline

### Task 1: Workspace Scaffold, Git Init & `core-domain` Core Types + Layout Math

**Files:**
- Create: `.gitignore`, `Cargo.toml`, `crates/core-domain/Cargo.toml`, `crates/core-domain/src/lib.rs`, `crates/core-domain/src/types.rs`, `crates/core-domain/src/layout.rs`
- Test: inline `#[cfg(test)]` modules in `crates/core-domain/src/types.rs` and `crates/core-domain/src/layout.rs`

**Interfaces:**
- Consumes: *(none)*
- Produces:
  - `pub struct WindowId(pub u64);`
  - `pub struct WindowInfo { pub id: WindowId, pub title: String, pub process_name: String, pub class_name: String, pub width: u32, pub height: u32, pub is_minimized: bool }`
  - `pub struct MonitorInfo { pub device_name: String, pub left: i32, pub top: i32, pub width: u32, pub height: u32, pub is_primary: bool, pub dpi: u32 }`
  - `pub enum SinkTarget { Hdmi, TeamsStage, PipPreview }`
  - `pub enum SplitRatio { Even50, Left60, Left40 }` (`as_f32(&self) -> f32` trả `0.5 / 0.6 / 0.4`)
  - `pub struct RectF { pub x: f32, pub y: f32, pub width: f32, pub height: f32 }`
  - `pub struct SplitLayout { pub left: RectF, pub divider: RectF, pub right: RectF }`
  - `pub fn compute_aspect_fit(src_w: u32, src_h: u32, dst: RectF) -> RectF`
  - `pub fn compute_split_layout(dst_w: u32, dst_h: u32, ratio: SplitRatio, divider_px: f32) -> SplitLayout`
  - `pub fn compute_title_hash(title: &str) -> String` (8 ký tự hex đầu của SHA-256)

- [ ] **Step 1: Initialize git repo and workspace scaffold**
  - Chạy `git init` tại `d:\Code\ShareScreen`; tạo `.gitignore` (`target/`, `*.pdb`, `docs/kiem-thu/png-dump/`).
  - Tạo root `Cargo.toml` với `resolver = "2"`, `members = ["crates/core-domain"]` (mở rộng dần theo từng task) và `[profile.release]` chính xác theo Global Constraints (`opt-level = 3`, `lto = "thin"`, `codegen-units = 1`, `panic = "unwind"`, `debug = "line-tables-only"`, `split-debuginfo = "packed"`).
  - Tạo `crates/core-domain/Cargo.toml` (edition `2021`, dependencies: `serde`, `toml`, `regex`, `unicode-normalization`, `sha2`, `thiserror`, `tracing`).

- [ ] **Step 2: Write failing unit tests in `crates/core-domain/src/types.rs` and `layout.rs`**
```rust
// types.rs tests
#[test]
fn title_hash_is_8_hex_chars_and_hides_plaintext() {
    let h = compute_title_hash("Inbox - Gmail - Secret OTP 123456");
    assert_eq!(h.len(), 8);
    assert!(h.chars().all(|c| c.is_ascii_hexdigit()));
    assert!(!h.to_lowercase().contains("gmail"));
    assert_eq!(h, compute_title_hash("Inbox - Gmail - Secret OTP 123456"));
}

// layout.rs tests
#[test]
fn aspect_fit_16_10_on_16_10_projector_has_zero_bars() {
    let dst = RectF { x: 0.0, y: 0.0, width: 1920.0, height: 1200.0 };
    let r = compute_aspect_fit(2560, 1600, dst);
    assert!((r.x - 0.0).abs() < 0.01 && (r.y - 0.0).abs() < 0.01);
    assert!((r.width - 1920.0).abs() < 0.01 && (r.height - 1200.0).abs() < 0.01);
}

#[test]
fn aspect_fit_4_3_and_portrait_and_21_9_on_1080p() {
    let dst = RectF { x: 0.0, y: 0.0, width: 1920.0, height: 1080.0 };
    let r43 = compute_aspect_fit(1600, 1200, dst);
    assert!((r43.width - 1440.0).abs() < 0.5 && (r43.x - 240.0).abs() < 0.5);
    let r219 = compute_aspect_fit(2560, 1080, dst);
    assert!((r219.width - 1920.0).abs() < 0.5 && (r219.height - 810.0).abs() < 0.5);
    let rport = compute_aspect_fit(600, 1200, dst);
    assert!((rport.height - 1080.0).abs() < 0.5 && (rport.width - 540.0).abs() < 0.5);
}

#[test]
fn split_layout_respects_ratios_and_2px_divider() {
    let s60 = compute_split_layout(1920, 1080, SplitRatio::Left60, 2.0);
    assert!((s60.divider.width - 2.0).abs() < 0.01);
    assert!((s60.left.width + s60.divider.width + s60.right.width - 1920.0).abs() < 0.01);
    assert!(s60.left.width > s60.right.width);
}
```

- [ ] **Step 3: Run tests to verify failure**
  - Run: `cargo test -p core-domain` (với `BypassSandbox: true`).
  - Expected: FAIL vì các hàm/struct chưa định nghĩa.

- [ ] **Step 4: Implement `types.rs`, `layout.rs`, `lib.rs`**
  - Định nghĩa đầy đủ các kiểu và hàm trong `Produces:`; xử lý an toàn `src_w == 0 || src_h == 0` trả về `RectF` rỗng không chia cho `0`.

- [ ] **Step 5: Run tests and verify pass**
  - Run: `cargo test -p core-domain`
  - Expected: PASS (4/4 tests xanh).

- [ ] **Step 6: Commit**
  - `git add .gitignore Cargo.toml crates/core-domain docs/superpowers; git commit -m "feat(core-domain): scaffold workspace, core types, and aspect-fit layout math"`

---

### Task 2: `core-domain` Privacy Rule Engine & `config.toml` Schema

**Files:**
- Create: `crates/core-domain/src/privacy.rs`, `crates/core-domain/src/config.rs`
- Modify: `crates/core-domain/src/lib.rs`
- Test: inline `#[cfg(test)]` in `privacy.rs` and `config.rs`

**Interfaces:**
- Consumes: `WindowId` từ Task 1.
- Produces:
  - `pub enum RuleId { Process(usize), TitleKeyword(usize), TitleRegex(usize) }`
  - `pub struct NamedRegexRule { pub label: String, pub pattern: String }`
  - `pub struct TemporaryGrant { pub hwnd: WindowId, pub rule_id: RuleId }`
  - `pub enum PrivacyDecision { Allowed, Blocked { rule_id: RuleId, label: String } }`
  - `pub struct RuleCompileWarning { pub index: usize, pub label: String, pub error: String }`
  - `pub struct PrivacyRuleEngine` (`from_config(&PrivacyConfig) -> (Self, Vec<RuleCompileWarning>)`, `evaluate(&self, process_name: &str, title: &str, grants: &[TemporaryGrant], hwnd: WindowId) -> PrivacyDecision`)
  - `pub struct AppConfig { pub schema_version: u32, pub general: GeneralConfig, pub stage: StageConfig, pub privacy: PrivacyConfig, pub hotkeys: HotkeysConfig }` (đúng 100% TOML schema §8.1: 12 `blocked_processes`, 15 `blocked_title_keywords`, `blocked_title_regexes: Vec<NamedRegexRule>`)
  - `pub struct GeneralConfig`, `pub struct StageConfig`, `pub struct PrivacyConfig`, `pub struct HotkeysConfig`
  - `pub fn load_config_or_default(path: &Path) -> (AppConfig, Option<String>)`
  - `pub fn save_config_atomic(path: &Path, cfg: &AppConfig) -> Result<(), ConfigError>`

- [ ] **Step 1: Write failing tests (including Review Focus #1 & #4)**
```rust
#[test]
fn nfd_vietnamese_title_matches_nfc_keyword() {
    let cfg = PrivacyConfig::default();
    let (engine, warnings) = PrivacyRuleEngine::from_config(&cfg);
    assert!(warnings.is_empty());
    // "Mật khẩu" dạng NFD tổ hợp
    let nfd = "Trang qua\u{0309}n ly\u{0301} Mâ\u{0323}t khâ\u{0309}u - Edge";
    assert!(matches!(
        engine.evaluate("msedge.exe", nfd, &[], WindowId(1)),
        PrivacyDecision::Blocked { label, .. } if label == "Mật khẩu"
    ));
}

#[test]
fn invalid_user_regex_skips_only_broken_rule_without_panic() {
    let mut cfg = PrivacyConfig::default();
    cfg.blocked_title_regexes.push(NamedRegexRule { label: "Broken".into(), pattern: "[unclosed".into() });
    cfg.blocked_title_regexes.push(NamedRegexRule { label: "Secret".into(), pattern: "(?i)du an mat".into() });
    let (engine, warnings) = PrivacyRuleEngine::from_config(&cfg);
    assert_eq!(warnings.len(), 1);
    assert!(matches!(
        engine.evaluate("chrome.exe", "Du An Mat Q4", &[], WindowId(1)),
        PrivacyDecision::Blocked { label, .. } if label == "Secret"
    ));
}

#[test]
fn temporary_grant_suppresses_only_exact_hwnd_and_rule_id() {
    let (engine, _) = PrivacyRuleEngine::from_config(&PrivacyConfig::default());
    let blocked = engine.evaluate("chrome.exe", "Inbox - Gmail", &[], WindowId(42));
    let rule_id = match blocked {
        PrivacyDecision::Blocked { rule_id, .. } => rule_id,
        _ => panic!("expected Gmail blocked"),
    };
    let grants = vec![TemporaryGrant { hwnd: WindowId(42), rule_id }];
    assert!(matches!(engine.evaluate("chrome.exe", "Inbox - Gmail", &grants, WindowId(42)), PrivacyDecision::Allowed));
    // Cùng cửa sổ Chrome đổi sang tab OTP vẫn phải bị chặn
    assert!(matches!(engine.evaluate("chrome.exe", "Ma OTP xac thuc", &grants, WindowId(42)), PrivacyDecision::Blocked { .. }));
    // Cửa sổ Chrome khác mở Gmail vẫn phải bị chặn
    assert!(matches!(engine.evaluate("chrome.exe", "Inbox - Gmail", &grants, WindowId(99)), PrivacyDecision::Blocked { .. }));
}

#[test]
fn corrupt_toml_falls_back_to_defaults_and_atomic_save_roundtrips() {
    let dir = std::env::temp_dir().join("sharestage_cfg_test");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("config.toml");
    std::fs::write(&path, "not valid = [ toml").unwrap();
    let (cfg, warn) = load_config_or_default(&path);
    assert!(warn.is_some());
    assert_eq!(cfg.privacy.blocked_processes.len(), 12);
    assert_eq!(cfg.privacy.blocked_title_keywords.len(), 15);
    assert_eq!(cfg.general.teams_stage_resolution, "1280x720");
    save_config_atomic(&path, &cfg).unwrap();
    let (reloaded, warn2) = load_config_or_default(&path);
    assert!(warn2.is_none());
    assert_eq!(reloaded, cfg);
}
```

- [ ] **Step 2: Run tests to verify failure**
  - Run: `cargo test -p core-domain` -> Expected: FAIL.

- [ ] **Step 3: Implement `privacy.rs` and `config.rs`**
  - `privacy.rs`: Chuẩn hóa `unicode_normalization::UnicodeNormalization::nfc` trên cả từ khóa lẫn tiêu đề; chuyển `process_name` về lowercase; ghép ranh giới từ `(?i)(?:^|\P{L})<escaped>(?:$|\P{L})` cho từng `blocked_title_keywords` (xử lý chính xác từ tiếng Việt có dấu vì `\b` chuẩn Unicode trong `regex` hoạt động tốt với `\p{L}`).
  - `config.rs`: `save_config_atomic` ghi `config.toml.tmp`, `sync_all()`, rồi `std::fs::rename` (trên Windows nếu đích tồn tại dùng ghi đè an toàn hoặc `MoveFileExW` / remove-or-replace chuẩn). Mặc định `teams_stage_resolution = "1280x720"`, `curtain_message = "Đang chuẩn bị nội dung trình chiếu"`.

- [ ] **Step 4: Run tests and verify pass**
  - Run: `cargo test -p core-domain` -> Expected: PASS.

- [ ] **Step 5: Commit**
  - `git add crates/core-domain; git commit -m "feat(core-domain): add fail-closed privacy rule engine and atomic TOML config"`

---

### Task 3: `core-domain` Stage State Machine

**Files:**
- Create: `crates/core-domain/src/state.rs`
- Modify: `crates/core-domain/src/lib.rs`
- Test: inline `#[cfg(test)]` in `state.rs`

**Interfaces:**
- Consumes: `WindowId`, `SplitRatio`, `RuleId`, `TemporaryGrant`, `PrivacyDecision`, `PrivacyRuleEngine` từ Tasks 1–2.
- Produces:
  - `pub enum SlotId { A, B }`
  - `pub enum SlotFeed { Live, SoftFrozen }`
  - `pub struct SlotState { pub hwnd: WindowId, pub process_name: String, pub title: String, pub feed: SlotFeed }`
  - `pub enum LiveLayout { Single(SlotState), Split { a: SlotState, b: SlotState, ratio: SplitRatio } }`
  - `pub enum StageState { Standby, Live(LiveLayout), Frozen { previous: LiveLayout, soft_minimize: bool }, Curtain { previous: Option<LiveLayout> }, AutoShielded { previous: LiveLayout, slot: SlotId, rule_id: RuleId, rule_label: String } }`
  - `pub enum StageEvent { SelectPrimary { hwnd: WindowId, process_name: String, title: String }, SelectSecondary { hwnd: WindowId, process_name: String, title: String }, RemoveSecondary, SetSplitRatio(SplitRatio), ToggleFreeze, ToggleCurtain, WindowMinimized(WindowId), WindowRestored(WindowId), WindowClosed(WindowId), TitleChanged { hwnd: WindowId, new_title: String }, RequestResume { allow_temporary_grant: bool }, GrantTemporaryUnlock { hwnd: WindowId, rule_id: RuleId } }`
  - `pub enum StageEffect { StartCapture { slot: SlotId, hwnd: WindowId }, StopCapture { slot: SlotId }, SetGate { slot: SlotId, accepting: bool }, SnapshotFreeze { slot: SlotId }, ClearFreezeTextures, RenderNow, PromptUnlockConfirm { hwnd: WindowId, rule_id: RuleId, label: String } }`
  - `pub struct StageMachine` (`new() -> Self`, `state(&self) -> &StageState`, `grants(&self) -> &[TemporaryGrant]`, `handle(&mut self, event: StageEvent, engine: &PrivacyRuleEngine) -> Vec<StageEffect>`)

- [ ] **Step 1: Write failing tests (including Review Focus #2)**
```rust
#[test]
fn starts_in_standby_default_deny() {
    let sm = StageMachine::new();
    assert!(matches!(sm.state(), StageState::Standby));
}

#[test]
fn minimize_one_slot_in_split_soft_freezes_only_that_slot_and_swap_other_preserves_grant() {
    let (engine, _) = PrivacyRuleEngine::from_config(&PrivacyConfig::default());
    let mut sm = StageMachine::new();
    // Mở khóa tạm Gmail cho Slot A (WindowId(10))
    let gmail_rule = match engine.evaluate("chrome.exe", "Inbox - Gmail", &[], WindowId(10)) {
        PrivacyDecision::Blocked { rule_id, .. } => rule_id,
        _ => panic!("expected block"),
    };
    sm.handle(StageEvent::GrantTemporaryUnlock { hwnd: WindowId(10), rule_id: gmail_rule }, &engine);
    sm.handle(StageEvent::SelectPrimary { hwnd: WindowId(10), process_name: "chrome.exe".into(), title: "Inbox - Gmail".into() }, &engine);
    sm.handle(StageEvent::SelectSecondary { hwnd: WindowId(20), process_name: "excel.exe".into(), title: "Q4.xlsx".into() }, &engine);

    // Thu nhỏ Slot A -> chỉ Slot A SoftFrozen, Slot B vẫn Live
    let fx = sm.handle(StageEvent::WindowMinimized(WindowId(10)), &engine);
    assert!(fx.contains(&StageEffect::SnapshotFreeze { slot: SlotId::A }));
    assert!(fx.contains(&StageEffect::SetGate { slot: SlotId::A, accepting: false }));
    match sm.state() {
        StageState::Live(LiveLayout::Split { a, b, .. }) => {
            assert_eq!(a.feed, SlotFeed::SoftFrozen);
            assert_eq!(b.feed, SlotFeed::Live);
        }
        other => panic!("unexpected state: {other:?}"),
    }

    // Đổi Slot B sang WindowId(30) -> Slot A giữ nguyên SoftFrozen và TemporaryGrant
    sm.handle(StageEvent::SelectSecondary { hwnd: WindowId(30), process_name: "code.exe".into(), title: "main.rs".into() }, &engine);
    assert!(sm.grants().contains(&TemporaryGrant { hwnd: WindowId(10), rule_id: gmail_rule }));
    match sm.state() {
        StageState::Live(LiveLayout::Split { a, b, .. }) => {
            assert_eq!(a.feed, SlotFeed::SoftFrozen);
            assert_eq!(b.hwnd, WindowId(30));
        }
        other => panic!("unexpected state: {other:?}"),
    }
}

#[test]
fn title_change_triggers_auto_shield_and_blocks_resume_while_sensitive() {
    let (engine, _) = PrivacyRuleEngine::from_config(&PrivacyConfig::default());
    let mut sm = StageMachine::new();
    sm.handle(StageEvent::SelectPrimary { hwnd: WindowId(1), process_name: "chrome.exe".into(), title: "Slides".into() }, &engine);
    let fx = sm.handle(StageEvent::TitleChanged { hwnd: WindowId(1), new_title: "Inbox - Gmail".into() }, &engine);
    assert!(fx.contains(&StageEffect::SetGate { slot: SlotId::A, accepting: false }));
    assert!(matches!(sm.state(), StageState::AutoShielded { rule_label, .. } if rule_label == "Gmail"));
    // Resume không cấp grant khi vẫn đang ở Gmail -> yêu cầu xác nhận
    let fx2 = sm.handle(StageEvent::RequestResume { allow_temporary_grant: false }, &engine);
    assert!(fx2.iter().any(|e| matches!(e, StageEffect::PromptUnlockConfirm { .. })));
    assert!(matches!(sm.state(), StageState::AutoShielded { .. }));
}

#[test]
fn closing_one_split_window_degrades_to_single_and_closing_last_enters_curtain() {
    let (engine, _) = PrivacyRuleEngine::from_config(&PrivacyConfig::default());
    let mut sm = StageMachine::new();
    sm.handle(StageEvent::SelectPrimary { hwnd: WindowId(1), process_name: "a.exe".into(), title: "A".into() }, &engine);
    sm.handle(StageEvent::SelectSecondary { hwnd: WindowId(2), process_name: "b.exe".into(), title: "B".into() }, &engine);
    sm.handle(StageEvent::WindowClosed(WindowId(1)), &engine);
    assert!(matches!(sm.state(), StageState::Live(LiveLayout::Single(s)) if s.hwnd == WindowId(2)));
    let fx = sm.handle(StageEvent::WindowClosed(WindowId(2)), &engine);
    assert!(fx.contains(&StageEffect::ClearFreezeTextures));
    assert!(matches!(sm.state(), StageState::Curtain { previous: None }));
}
```

- [ ] **Step 2: Run tests to verify failure**
  - Run: `cargo test -p core-domain` -> Expected: FAIL.

- [ ] **Step 3: Implement `crates/core-domain/src/state.rs`**
  - Hiện thực đủ toàn bộ bảng chuyển trạng thái §6.1; tự động thu hồi mọi `TemporaryGrant` của `hwnd` cũ khi slot chuyển sang `hwnd` mới hoặc khi cửa sổ đóng; `Curtain` luôn phát `ClearFreezeTextures`.

- [ ] **Step 4: Run tests and verify pass**
  - Run: `cargo test -p core-domain` -> Expected: PASS.

- [ ] **Step 5: Commit**
  - `git add crates/core-domain; git commit -m "feat(core-domain): implement 6-state stage machine with per-slot soft-freeze"`

---

### Task 4: `win-platform` Window/Monitor Enum, Registry Theme, Single-Instance Mutex & `WDA`

**Files:**
- Modify: `Cargo.toml` (thêm `"crates/win-platform"`)
- Create: `crates/win-platform/Cargo.toml`, `crates/win-platform/src/{lib.rs, windows_enum.rs, monitors.rs, theme_reg.rs, single_instance.rs, icon.rs}`
- Test: unit tests in `monitors.rs` & `theme_reg.rs`, plus `#[cfg(feature = "win-integration")]` tests in `single_instance.rs`

**Interfaces:**
- Consumes: `WindowId`, `WindowInfo`, `MonitorInfo` từ Task 1.
- Produces:
  - `pub struct WindowsThemeInfo { pub is_dark: bool, pub accent: [u8; 4] }`
  - `pub fn parse_accent_palette(bytes: &[u8], is_dark: bool) -> [u8; 4]` (Dark=`Light2`[1] fallback `[0x4C, 0xC2, 0xFF, 0xFF]`, Light=`Dark1`[4] fallback `[0x00, 0x67, 0xC0, 0xFF]`)
  - `pub fn read_windows_theme() -> WindowsThemeInfo`
  - `pub fn enumerate_shareable_windows(excluded: &[WindowId]) -> Vec<WindowInfo>`
  - `pub fn get_window_title(id: WindowId) -> Option<String>`
  - `pub fn is_window_minimized(id: WindowId) -> bool`
  - `pub fn restore_window(id: WindowId)`
  - `pub fn enumerate_monitors() -> Vec<MonitorInfo>`
  - `pub fn pick_hdmi_monitor<'a>(monitors: &'a [MonitorInfo], preferred_device: &str) -> Option<&'a MonitorInfo>`
  - `pub fn apply_exclude_from_capture(hwnd: isize) -> windows::core::Result<()>`
  - `pub struct SingleInstanceGuard` (`acquire(mutex_name: &str, existing_class_name: &str) -> Option<Self>`)
  - `pub fn extract_window_icon_rgba(id: WindowId, size: u32) -> Option<Vec<u8>>`

- [ ] **Step 1: Create `crates/win-platform/Cargo.toml` & write failing tests (including Review Focus #4)**
  - `windows = { version = "0.62", features = ["Win32_Foundation", "Win32_Graphics_Dwm", "Win32_Graphics_Gdi", "Win32_System_Registry", "Win32_System_Threading", "Win32_UI_HiDpi", "Win32_UI_Shell", "Win32_UI_WindowsAndMessaging", "Win32_UI_Accessibility"] }`, `core-domain = { path = "../core-domain" }`, `thiserror = "2"`, `tracing = "0.1"`.
```rust
// theme_reg.rs tests
#[test]
fn accent_palette_handles_valid_and_truncated_bytes() {
    let mut raw = [0u8; 32];
    raw[4..8].copy_from_slice(&[10, 20, 30, 0]);   // index 1 = Light2
    raw[16..20].copy_from_slice(&[40, 50, 60, 0]); // index 4 = Dark1
    assert_eq!(parse_accent_palette(&raw, true), [10, 20, 30, 255]);
    assert_eq!(parse_accent_palette(&raw, false), [40, 50, 60, 255]);
    // Thiếu hoặc ngắn hơn 32 byte -> rơi về mặc định chuẩn WinUI 3
    assert_eq!(parse_accent_palette(&[1, 2, 3], true), [0x4C, 0xC2, 0xFF, 0xFF]);
    assert_eq!(parse_accent_palette(&[], false), [0x00, 0x67, 0xC0, 0xFF]);
}

// monitors.rs tests
#[test]
fn pick_hdmi_monitor_prefers_saved_device_else_first_non_primary() {
    let mons = vec![
        MonitorInfo { device_name: "DISPLAY1".into(), left: 0, top: 0, width: 1920, height: 1080, is_primary: true, dpi: 144 },
        MonitorInfo { device_name: "DISPLAY2".into(), left: 1920, top: 0, width: 1920, height: 1080, is_primary: false, dpi: 96 },
        MonitorInfo { device_name: "DISPLAY3".into(), left: 3840, top: 0, width: 1280, height: 720, is_primary: false, dpi: 96 },
    ];
    assert_eq!(pick_hdmi_monitor(&mons, "").unwrap().device_name, "DISPLAY2");
    assert_eq!(pick_hdmi_monitor(&mons, "DISPLAY3").unwrap().device_name, "DISPLAY3");
    assert_eq!(pick_hdmi_monitor(&mons[..1], ""), None);
}
```

- [ ] **Step 2: Run tests to verify failure**
  - Run: `cargo test -p win-platform` -> Expected: FAIL.

- [ ] **Step 3: Implement `windows_enum.rs`, `monitors.rs`, `theme_reg.rs`, `single_instance.rs`, `icon.rs`, `lib.rs`**
  - `windows_enum.rs`: lọc `IsWindowVisible`, bỏ `WS_EX_TOOLWINDOW`, bỏ `DWMWA_CLOAKED != 0`, bỏ cửa sổ `width == 0 || height == 0`, bỏ `excluded`, đọc process via `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION)` + `QueryFullProcessImageNameW`.
  - `single_instance.rs`: `CreateMutexW` với `Local\ShareStage.UI`; nếu `ERROR_ALREADY_EXISTS`, gọi `FindWindowW(existing_class_name)` -> `ShowWindow(SW_RESTORE)` + `SetForegroundWindow` rồi trả `None`.
  - `apply_exclude_from_capture`: gọi `SetWindowDisplayAffinity(HWND(hwnd), WDA_EXCLUDEFROMCAPTURE)`.

- [ ] **Step 4: Run tests and verify pass**
  - Run: `cargo test -p win-platform` -> Expected: PASS.

- [ ] **Step 5: Commit**
  - `git add Cargo.toml crates/win-platform; git commit -m "feat(win-platform): add window/monitor enum, registry theme, mutex, and WDA"`

---

### Task 5: `capture-wgc` Dual-Slot Windows Graphics Capture Manager

**Files:**
- Modify: `Cargo.toml` (thêm `"crates/capture-wgc"`)
- Create: `crates/capture-wgc/Cargo.toml`, `crates/capture-wgc/src/{lib.rs, gate.rs, slot.rs, manager.rs}`
- Test: unit tests in `gate.rs` & `slot.rs`, plus `#[cfg(feature = "win-integration")]` test in `manager.rs`

**Interfaces:**
- Consumes: `WindowId`, `SlotId` từ Task 1 & 3.
- Produces:
  - `pub struct FrameGate` (`new_blocked() -> Self`, `set_accepting(&self, accepting: bool)`, `is_accepting(&self) -> bool`) — dùng `AtomicU8` với `Ordering::SeqCst`
  - `pub struct CapturedFrame { pub texture: ID3D11Texture2D, pub width: u32, pub height: u32 }`
  - `pub struct LatestFrameSlot<T = CapturedFrame>` (`new() -> Self`, `publish(&self, item: T)`, `take_latest(&self) -> Option<T>`, `clear(&self)`)
  - `pub enum WgcError { UnsupportedOs, AccessDeniedElevated, ItemCreationFailed(String), SessionFailed(String) }`
  - `pub struct WgcCaptureManager` (`new(device: ID3D11Device, notify_hwnd: isize, frame_msg: u32, closed_msg: u32) -> Result<Self, WgcError>`, `start_slot(&mut self, slot: SlotId, target: WindowId, cursor_enabled: bool) -> Result<(), WgcError>`, `stop_slot(&mut self, slot: SlotId)`, `set_cursor_enabled(&self, slot: SlotId, enabled: bool)`, `gate(&self, slot: SlotId) -> Arc<FrameGate>`, `frame_slot(&self, slot: SlotId) -> Arc<LatestFrameSlot>`)

- [ ] **Step 1: Create `crates/capture-wgc/Cargo.toml` & write failing tests**
  - `windows = { version = "0.62", features = ["Foundation", "Foundation_Metadata", "Graphics_Capture", "Graphics_DirectX", "Graphics_DirectX_Direct3D11", "Win32_Foundation", "Win32_Graphics_Direct3D11", "Win32_Graphics_Dxgi", "Win32_System_WinRT_Direct3D11", "Win32_System_WinRT_Graphics_Capture", "Win32_UI_WindowsAndMessaging"] }`, `core-domain`, `parking_lot`, `thiserror`, `tracing`.
```rust
#[test]
fn frame_gate_defaults_blocked_and_toggles_atomically() {
    let g = FrameGate::new_blocked();
    assert!(!g.is_accepting());
    g.set_accepting(true);
    assert!(g.is_accepting());
    g.set_accepting(false);
    assert!(!g.is_accepting());
}

#[test]
fn latest_frame_slot_drops_stale_entries() {
    let slot = LatestFrameSlot::<u32>::new();
    slot.publish(1);
    slot.publish(2);
    assert_eq!(slot.take_latest(), Some(2));
    assert_eq!(slot.take_latest(), None);
}
```

- [ ] **Step 2: Run tests to verify failure**
  - Run: `cargo test -p capture-wgc` -> Expected: FAIL.

- [ ] **Step 3: Implement `gate.rs`, `slot.rs`, `manager.rs`, `lib.rs`**
  - `manager.rs`: tạo `IDirect3DDevice` từ `ID3D11Device` qua `CreateDirect3D11DeviceFromDXGIDevice`; dùng `IGraphicsCaptureItemInterop::CreateForWindow` (bắt `E_ACCESSDENIED` -> `WgcError::AccessDeniedElevated`); dùng `Direct3D11CaptureFramePool::CreateFreeThreaded` (2 buffers, `B8G8R8A8UIntNormalized`); kiểm tra `ApiInformation::IsPropertyPresent` trước khi gọi `SetIsBorderRequired(false)` và `SetIsCursorCaptureEnabled`; trong `FrameArrived` kiểm `gate.is_accepting()` trước rồi trích `ID3D11Texture2D` qua `IDirect3DDxgiInterfaceAccess::GetInterface` (tuyệt đối KHÔNG gọi `ID3D11DeviceContext`), gọi `frame_pool.Recreate(...)` khi `ContentSize` thay đổi, đẩy vào `LatestFrameSlot` và `PostMessageW(notify_hwnd, frame_msg, slot_idx, 0)`; đăng ký `item.Closed` gửi `PostMessageW(notify_hwnd, closed_msg, slot_idx, 0)`.

- [ ] **Step 4: Run tests and verify pass**
  - Run: `cargo test -p capture-wgc` -> Expected: PASS.

- [ ] **Step 5: Commit**
  - `git add Cargo.toml crates/capture-wgc; git commit -m "feat(capture-wgc): add dual-slot WGC capture manager with atomic gate"`

---

### Task 6: `render-d3d11` Shared Device, HLSL Per-Sink Compositor, Freeze Textures & PiP Bridge

**Files:**
- Modify: `Cargo.toml` (thêm `"crates/render-d3d11"`)
- Create: `crates/render-d3d11/Cargo.toml`, `crates/render-d3d11/src/{lib.rs, device.rs, shaders.rs, compositor.rs, pip.rs}`
- Test: unit tests in `shaders.rs` & `pip.rs`, plus `#[cfg(feature = "win-integration")]` D3D11 Debug Layer test in `compositor.rs`

**Interfaces:**
- Consumes: `SlotId`, `SplitRatio`, `RectF`, `compute_aspect_fit`, `compute_split_layout` từ Task 1 & 3; `CapturedFrame` từ Task 5.
- Produces:
  - `pub struct D3d11Context` (`new(enable_debug: bool) -> Result<Self, RenderError>`, `device(&self) -> &ID3D11Device`, `context(&self) -> &ID3D11DeviceContext`, `is_device_removed(&self) -> bool`)
  - `pub enum CurtainStyle { SlateText, PureBlack }`
  - `pub struct RenderPlan<'a> { pub mode: RenderMode<'a>, pub curtain_style: CurtainStyle }` với `RenderMode::Standby | Curtain | Single { tex: &'a ID3D11Texture2D, size: (u32, u32) } | Split { left: (&'a ID3D11Texture2D, (u32, u32)), right: (&'a ID3D11Texture2D, (u32, u32)), ratio: SplitRatio }`
  - `pub struct StageCompositor` (`new(ctx: &D3d11Context) -> Result<Self, RenderError>`, `snapshot_slot_freeze(&mut self, ctx: &D3d11Context, slot: SlotId, src: &ID3D11Texture2D, size: (u32, u32)) -> Result<(), RenderError>`, `freeze_texture(&self, slot: SlotId) -> Option<(&ID3D11Texture2D, (u32, u32))>`, `clear_freeze(&mut self)`, `render_to_target(&self, ctx: &D3d11Context, rtv: &ID3D11RenderTargetView, dst_w: u32, dst_h: u32, plan: &RenderPlan) -> Result<(), RenderError>`)
  - `pub struct PipRateLimiter` (`new(min_interval: Duration) -> Self`, `should_sample(&mut self, pip_visible: bool, now: Instant) -> bool`)
  - `pub struct PipDownsampler` (`new(ctx: &D3d11Context) -> Result<Self, RenderError>`, `render_and_try_read_rgba(&mut self, ctx: &D3d11Context, comp: &StageCompositor, plan: &RenderPlan, pip_visible: bool, now: Instant) -> Option<Vec<u8>>`) — kích thước cố định `240x135` (`240 * 135 * 4 = 129_600` byte), throttle `50 ms` (`20 fps`), trả `None` ngay khi `pip_visible == false` hoặc `DXGI_ERROR_WAS_STILL_DRAWING`.

- [ ] **Step 1: Create `crates/render-d3d11/Cargo.toml` & write failing tests**
  - `windows = { version = "0.62", features = ["Win32_Foundation", "Win32_Graphics_Direct3D", "Win32_Graphics_Direct3D_Fxc", "Win32_Graphics_Direct3D11", "Win32_Graphics_Dxgi", "Win32_Graphics_Dxgi_Common", "Win32_Graphics_Gdi", "Win32_UI_WindowsAndMessaging"] }`, `core-domain`, `capture-wgc`, `thiserror`, `tracing`.
```rust
#[test]
fn hlsl_shaders_compile_cleanly() {
    let compiled = compile_embedded_shaders().expect("HLSL compile failed");
    assert!(!compiled.vs_bytecode.is_empty());
    assert!(!compiled.ps_textured_bytecode.is_empty());
    assert!(!compiled.ps_solid_bytecode.is_empty());
}

#[test]
fn pip_rate_limiter_skips_when_hidden_and_throttles_to_20fps() {
    let mut lim = PipRateLimiter::new(std::time::Duration::from_millis(50));
    let t0 = std::time::Instant::now();
    assert!(!lim.should_sample(false, t0));
    assert!(lim.should_sample(true, t0));
    assert!(!lim.should_sample(true, t0 + std::time::Duration::from_millis(20)));
    assert!(lim.should_sample(true, t0 + std::time::Duration::from_millis(55)));
}
```

- [ ] **Step 2: Run tests to verify failure**
  - Run: `cargo test -p render-d3d11` -> Expected: FAIL.

- [ ] **Step 3: Implement `device.rs`, `shaders.rs`, `compositor.rs`, `pip.rs`, `lib.rs`**
  - `device.rs`: `D3D11CreateDevice` với `D3D11_CREATE_DEVICE_BGRA_SUPPORT`, gọi `ID3D11Multithread::SetMultithreadProtected(true)`.
  - `shaders.rs`: nhúng HLSL quad vertex shader + bilinear textured pixel shader + solid color pixel shader (biên dịch bằng `D3DCompile`).
  - `compositor.rs`: `render_to_target` xóa nền `#0F172A` (`SlateText`) hoặc `#000000` (`PureBlack`), dùng `compute_aspect_fit` / `compute_split_layout` để đặt viewport/rect vẽ thẳng texture nguồn lên RTV ở đúng độ phân giải gốc của từng Sink (không dùng `stage_rt` trung gian). `snapshot_slot_freeze` tạo/tái sử dụng `ID3D11Texture2D` cùng kích thước nguồn và gọi `CopyResource`.
  - `pip.rs`: 1 `pip_rt` (`240x135` `B8G8R8A8_UNORM`) + 2 `D3D11_USAGE_STAGING` textures luân phiên (`ping/pong`), map với `D3D11_MAP_READ` + `D3D11_MAP_FLAG_DO_NOT_WAIT` và đổi `BGRA -> RGBA`.

- [ ] **Step 4: Run tests and verify pass**
  - Run: `cargo test -p render-d3d11` -> Expected: PASS.

- [ ] **Step 5: Commit**
  - `git add Cargo.toml crates/render-d3d11; git commit -m "feat(render-d3d11): add D3D11 per-sink HLSL compositor, freeze textures, and PiP bridge"`

---

### Task 7: `render-d3d11` Output Sinks — `HdmiSink` & `TeamsStageSink`

**Files:**
- Create: `crates/render-d3d11/src/{sinks.rs, hdmi_sink.rs, teams_sink.rs}`
- Modify: `crates/render-d3d11/src/lib.rs`
- Test: unit tests in `sinks.rs`, plus `#[cfg(feature = "win-integration")]` test in `teams_sink.rs`

**Interfaces:**
- Consumes: `MonitorInfo` từ Task 1; `D3d11Context`, `StageCompositor`, `RenderPlan` từ Task 6.
- Produces:
  - `pub fn clamp_stage_client_size(req_w: u32, req_h: u32, work_w: u32, work_h: u32, chrome_w: u32, chrome_h: u32) -> (u32, u32)` (giữ tỷ lệ 16:9 nằm gọn trong work area)
  - `pub struct HdmiSink` (`create(ctx: &D3d11Context, monitor: &MonitorInfo, topmost: bool) -> Result<Self, RenderError>`, `hwnd(&self) -> isize`, `present(&self, ctx: &D3d11Context, comp: &StageCompositor, plan: &RenderPlan) -> Result<(), RenderError>`)
  - `pub struct TeamsStageSink` (`create(ctx: &D3d11Context, req_w: u32, req_h: u32, notify_hwnd: isize, close_request_msg: u32) -> Result<Self, RenderError>`, `hwnd(&self) -> isize`, `tuck_behind(&self)`, `resize_if_needed(&mut self, ctx: &D3d11Context) -> Result<(), RenderError>`, `present(&self, ctx: &D3d11Context, comp: &StageCompositor, plan: &RenderPlan) -> Result<(), RenderError>`)

- [ ] **Step 1: Write failing tests (including Review Focus #3)**
```rust
// sinks.rs unit test
#[test]
fn clamp_stage_client_size_fits_1080p_laptop_work_area_preserving_16_9() {
    // Laptop 1920x1080 với taskbar 48px -> work_h = 1032, chrome = 16x39
    let (w, h) = clamp_stage_client_size(1920, 1080, 1920, 1032, 16, 39);
    assert!(w + 16 <= 1920 && h + 39 <= 1032);
    assert!(((w as f32 / h as f32) - (16.0 / 9.0)).abs() < 0.02);
    // 1280x720 mặc định không cần thu nhỏ
    assert_eq!(clamp_stage_client_size(1280, 720, 1920, 1032, 16, 39), (1280, 720));
}

// teams_sink.rs win-integration test (chạy trên Windows 11 thật ở Task 14)
#[cfg(feature = "win-integration")]
#[test]
fn teams_sink_has_no_toolwindow_and_minimize_tucks_instead_of_iconic() {
    // Tạo TeamsStageSink, kiểm (GetWindowLongW(GWL_EXSTYLE) & WS_EX_TOOLWINDOW) == 0,
    // gửi WM_SYSCOMMAND(SC_MINIMIZE) -> xác nhận IsIconic(hwnd) == false.
}
```

- [ ] **Step 2: Run tests to verify failure**
  - Run: `cargo test -p render-d3d11` -> Expected: FAIL.

- [ ] **Step 3: Implement `sinks.rs`, `hdmi_sink.rs`, `teams_sink.rs`**
  - Dùng `IDXGIFactory2::CreateSwapChainForHwnd` với `DXGI_SWAP_EFFECT_FLIP_DISCARD`, `BufferCount = 2`, `DXGI_FORMAT_B8G8R8A8_UNORM`, `Present(1, 0)` (hoặc `Present(0, 0)` khi cần cắt Curtain tức thì `< 16 ms`).
  - `HdmiSink`: `WS_POPUP | WS_VISIBLE`, phủ đúng `monitor.left/top/width/height`, tùy chọn `HWND_TOPMOST`.
  - `TeamsStageSink`: `WS_OVERLAPPEDWINDOW | WS_VISIBLE`, tiêu đề cố định `"ShareStage — Chọn cửa sổ này để share"`, KHÔNG `WS_EX_TOOLWINDOW`; trong `WndProc`: `WM_SYSCOMMAND` có `(wparam & 0xFFF0) == SC_MINIMIZE` -> gọi `tuck_behind()` (`SetWindowPos(hwnd, HWND_BOTTOM, ..., SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE)`) và trả `0`; `WM_CLOSE` -> gọi `PostMessageW(notify_hwnd, close_request_msg, 0, 0)` và trả `0` (không tự hủy cửa sổ để `app` kiểm tra xem đang `Live` hay không); `WM_GETMINMAXINFO` giới hạn kích thước trong work area.

- [ ] **Step 4: Run tests and verify pass**
  - Run: `cargo test -p render-d3d11` -> Expected: PASS.

- [ ] **Step 5: Commit**
  - `git add crates/render-d3d11; git commit -m "feat(render-d3d11): add independent HdmiSink and TeamsStageSink with tuck-on-minimize"`

---

## Milestone 2: Runtime Privacy Watchdog, Smart Cursor Privacy & PII-Safe Observability

### Task 8: Runtime Title Watchdog, Smart Cursor Guard & PII-Redacted Telemetry

**Files:**
- Create: `crates/core-domain/src/telemetry.rs`, `crates/win-platform/src/{hooks.rs, watchdog.rs, cursor_guard.rs}`
- Modify: `crates/core-domain/src/lib.rs`, `crates/win-platform/src/lib.rs`
- Test: inline `#[cfg(test)]` in `telemetry.rs`, `cursor_guard.rs`, plus `#[cfg(feature = "win-integration")]` benchmark in `watchdog.rs`

**Interfaces:**
- Consumes: `WindowId`, `compute_title_hash`, `RuleId`, `PrivacyRuleEngine`, `TemporaryGrant` từ Tasks 1–2; `get_window_title` từ Task 4; `FrameGate` từ Task 5 (hoặc callback `Fn()` đóng gate).
- Produces:
  - `pub struct PiiSafeWindowLog { pub hwnd: u64, pub process_category: &'static str, pub title_hash: String, pub matched_rule_id: Option<String> }` (`from_window(id, process_name, title, matched_rule) -> Self`)
  - `pub enum WinHookEvent { NameChanged(WindowId), MinimizeStart(WindowId), MinimizeEnd(WindowId), Destroyed(WindowId), ForegroundChanged(WindowId) }`
  - `pub struct WinEventHooks` (`install(tx: crossbeam_channel::Sender<WinHookEvent>, notify_hwnd: isize, hook_msg: u32) -> windows::core::Result<Self>`)
  - `pub fn evaluate_cursor_visibility(user_pref: bool, smart_guard_enabled: bool, cursor_root_hwnd: Option<WindowId>, active_live_hwnds: &[WindowId]) -> bool`
  - `pub fn window_under_cursor_root() -> Option<WindowId>` (`GetCursorPos` -> `WindowFromPoint` -> `GetAncestor(GA_ROOT)`)
  - `pub struct SmartCursorGuard` (throttle `33 ms` / `30 Hz`)
  - `pub struct TitleWatchdog` (theo dõi `hwnd` đang live qua `WinHookEvent::NameChanged` + chu kỳ dự phòng `250 ms`, kích hoạt callback đóng `FrameGate` đồng bộ trước lần `Present` kế tiếp).

- [ ] **Step 1: Write failing tests**
```rust
// telemetry.rs
#[test]
fn pii_safe_window_log_never_emits_sensitive_title() {
    let entry = PiiSafeWindowLog::from_window(
        WindowId(7),
        "zalo.exe",
        "Chat rieng voi Sep - OTP 999888",
        Some(RuleId::TitleKeyword(6)),
    );
    let rendered = format!("{entry:?}");
    assert!(!rendered.contains("OTP"));
    assert!(!rendered.contains("Sep"));
    assert!(!rendered.contains("zalo.exe")); // process bị chặn được ẩn thành "blocked_app"
    assert_eq!(entry.title_hash.len(), 8);
}

// cursor_guard.rs
#[test]
fn smart_cursor_hides_when_hovering_private_overlay_and_restores_on_shared() {
    let live = [WindowId(100)];
    assert!(evaluate_cursor_visibility(true, true, Some(WindowId(100)), &live));
    // Đang di chuột trên Zalo (WindowId(200)) đè lên Chrome (WindowId(100))
    assert!(!evaluate_cursor_visibility(true, true, Some(WindowId(200)), &live));
    // Người dùng tắt Smart Guard -> giữ theo user_pref
    assert!(evaluate_cursor_visibility(true, false, Some(WindowId(200)), &live));
    // Người dùng tắt hiển thị con trỏ -> luôn false
    assert!(!evaluate_cursor_visibility(false, true, Some(WindowId(100)), &live));
}
```

- [ ] **Step 2: Run tests to verify failure**
  - Run: `cargo test -p core-domain -p win-platform` -> Expected: FAIL.

- [ ] **Step 3: Implement `telemetry.rs`, `hooks.rs`, `watchdog.rs`, `cursor_guard.rs`**
  - `hooks.rs`: gọi `SetWinEventHook` với `WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS` cho 5 sự kiện, đẩy vào `crossbeam_channel` bounded và gọi `PostMessageW(notify_hwnd, hook_msg, 0, 0)`. Tự `UnhookWinEvent` trong `Drop`.
  - `watchdog.rs`: viết thêm `#[cfg(feature = "win-integration")]` benchmark đo thời gian từ `SetWindowTextW(hwnd, "Inbox - Gmail")` tới lúc gate bị đóng `< 16 ms`.

- [ ] **Step 4: Run tests and verify pass**
  - Run: `cargo test -p core-domain -p win-platform` -> Expected: PASS.

- [ ] **Step 5: Commit**
  - `git add crates/core-domain crates/win-platform; git commit -m "feat(privacy): add PII-safe telemetry, WinEvent watchdog, and smart cursor guard"`

---

## Milestone 3: Windows 11 Native UI (`crates/ui-hud`, tuân thủ `SKILL-ui-windows-11.md`)

### Task 9: `ui-hud` Theme Tokens, Vietnamese Strings, DirectWrite Text & `tiny-skia`/DWM Primitives

**Files:**
- Modify: `Cargo.toml` (thêm `"crates/ui-hud"`)
- Create: `crates/ui-hud/Cargo.toml`, `crates/ui-hud/src/{lib.rs, theme.rs, strings.rs, text.rs, gfx.rs}`
- Reference (chỉ đọc tham khảo pattern trên máy): `D:\Code\offtab\crates\offtab-setup\src\ui\{theme.rs, text.rs, gfx.rs}`
- Test: inline `#[cfg(test)]` in `theme.rs`, `strings.rs`, `text.rs`

**Interfaces:**
- Consumes: `WindowsThemeInfo`, `read_windows_theme`, `parse_accent_palette` từ Task 4.
- Produces:
  - `pub type Rgba = [u8; 4];`
  - `pub struct Palette` (đầy đủ 22 token WinUI 3 chính xác theo §6.4C: `text`, `text2`, `text3`, `text_disabled`, `card`, `card_stroke`, `control`, `control_stroke`, `hover`, `pressed`, `fallback_bg`, `text_on_accent`, `accent_disabled`, `text_on_accent_disabled`, `switch_off`, `focus`, `dialog`, `dialog_footer`, `dialog_stroke`, `smoke`, `critical`, `divider`, `popup_tint`, `popup_solid`, `popup_border`)
  - `pub struct Theme { pub is_dark: bool, pub palette: Palette, pub accent: Rgba }` (`dark(accent)`, `light(accent)`, `from_system()`)
  - `pub enum FontFace { Regular, SemiBold, Display, Icons }` (`Segoe UI Variable Text`, `Segoe UI Variable Display`, `Segoe Fluent Icons` với fallback `Segoe UI` & `Segoe MDL2 Assets`)
  - `pub fn text_width(face: FontFace, size: f32, text: &str) -> f32`
  - `pub fn fit_text(face: FontFace, size: f32, text: &str, max_w: f32) -> String`
  - `pub fn wrap_text(face: FontFace, size: f32, text: &str, max_w: f32, max_lines: usize) -> Vec<String>`
  - `pub fn draw_text(pm: &mut PixmapMut, face: FontFace, size: f32, text: &str, x: f32, y: f32, color: Rgba)`
  - `pub struct DibSurface` (`new(w: i32, h: i32)`, `clear_transparent(&mut self)` gọi `bytes.fill(0)`, `pixmap_mut(&mut self) -> PixmapMut`, `blit_to_hdc(&mut self, hdc: HDC)` đổi `R<->B` tại chỗ rồi `BitBlt`)
  - `pub fn style_mica_alt_window(hwnd: HWND, is_dark: bool) -> bool` (theo đúng thứ tự 5 bước §6.4A)
  - `pub fn style_acrylic_popup(hwnd: HWND, is_dark: bool) -> bool`
  - `pub mod strings` (toàn bộ chuỗi UI tiếng Việt chuẩn Windows, 0 dấu chấm than)

- [ ] **Step 1: Create `crates/ui-hud/Cargo.toml` & write failing tests (including Review Focus #4)**
  - Dependencies: `core-domain`, `win-platform`, `tiny-skia = "0.11"`, `windows-numerics = "0.3"`, `windows = { version = "0.62", features = ["Win32_Foundation", "Win32_Graphics_Direct2D", "Win32_Graphics_Direct2D_Common", "Win32_Graphics_DirectWrite", "Win32_Graphics_Dwm", "Win32_Graphics_Dxgi_Common", "Win32_Graphics_Gdi", "Win32_System_Com", "Win32_System_DataExchange", "Win32_System_Memory", "Win32_UI_Controls", "Win32_UI_HiDpi", "Win32_UI_Input_Ime", "Win32_UI_Input_KeyboardAndMouse", "Win32_UI_Shell", "Win32_UI_WindowsAndMessaging"] }`, `global-hotkey = "0.6"`, `tracing = "0.1"`; `[dev-dependencies]` `png = "0.17"`.
```rust
// theme.rs
#[test]
fn both_palettes_meet_win11_contrast_budgets() {
    for (p, name) in [(Palette::dark(), "dark"), (Palette::light(), "light")] {
        let card_over_bg = blend(p.card, p.fallback_bg);
        let text_luma = luma(blend(p.text, card_over_bg));
        let text2_luma = luma(blend(p.text2, card_over_bg));
        let bg_luma = luma(card_over_bg);
        assert!((text_luma - bg_luma).abs() >= 150.0, "{name} text contrast too low");
        assert!((text2_luma - bg_luma).abs() >= 100.0, "{name} text2 contrast too low");
    }
    assert_eq!(Palette::dark().text_on_accent, [0, 0, 0, 255]);
    assert_eq!(Palette::light().text_on_accent, [255, 255, 255, 255]);
}

// strings.rs
#[test]
fn ui_strings_contain_no_exclamation_marks() {
    for s in strings::all_static_strings() {
        assert!(!s.contains('!'), "UI string must not use exclamation mark: {s}");
    }
}

// text.rs
#[test]
fn directwrite_measures_and_truncates_vietnamese_diacritics() {
    let w = text_width(FontFace::Regular, 14.0, "Đóng băng màn chiếu");
    assert!(w > 40.0);
    let fitted = fit_text(FontFace::Regular, 14.0, "Mở khóa tạm cửa sổ Zalo", w * 0.5);
    assert!(fitted.ends_with('…'));
}
```

- [ ] **Step 2: Run tests to verify failure**
  - Run: `cargo test -p ui-hud` -> Expected: FAIL.

- [ ] **Step 3: Implement `theme.rs`, `strings.rs`, `text.rs`, `gfx.rs`, `lib.rs`**
  - `text.rs`: dùng DirectWrite + Direct2D Software `ID2D1DCRenderTarget` tạo mặt nạ alpha 1 byte/px có cache rồi trộn `SRC_OVER` lên `PixmapMut` (cùng kỹ thuật đã kiểm chứng ở `offtab-setup/src/ui/text.rs`).
  - `gfx.rs`: helper vẽ bo góc, viền `1 px` dịch `+0.5 px` (`r - 1.0`), vẽ hình ảnh RGBA bo góc cho Live PiP `240x135`.

- [ ] **Step 4: Run tests and verify pass**
  - Run: `cargo test -p ui-hud` -> Expected: PASS.

- [ ] **Step 5: Commit**
  - `git add Cargo.toml crates/ui-hud; git commit -m "feat(ui-hud): add WinUI 3 theme tokens, DirectWrite text, and tiny-skia/DWM gfx"`

---

### Task 10: `ui-hud` Pure UI Model, Vietnamese IME `TextInputState` & Multi-DPI Layout Engine

**Files:**
- Create: `crates/ui-hud/src/{text_input.rs, model.rs, layout.rs}`
- Modify: `crates/ui-hud/src/lib.rs`
- Test: inline `#[cfg(test)]` in `text_input.rs`, `model.rs`, `layout.rs`

**Interfaces:**
- Consumes: `WindowId`, `WindowInfo`, `MonitorInfo`, `SplitRatio`, `StageState`, `AppConfig`, `RuleId` từ `core-domain`.
- Produces:
  - `pub struct TextInputState { pub value: String, pub cursor: usize, pub selection: Option<(usize, usize)>, pub ime_composition: Option<String>, pub focused: bool }` (`insert_char`, `set_ime_composition`, `commit_ime_result`, `backspace`, `delete`, `paste`, `select_all`, `display_text_with_ime`)
  - `pub enum ControlCenterTab { Present, Privacy, Hotkeys, Display, Settings }`
  - `pub enum DialogState { None, UnlockConfirm { hwnd: WindowId, rule_id: RuleId, app_name: String, rule_label: String }, CloseTeamsConfirm }`
  - `pub struct HotkeyRecorderState { pub action_id: Option<String> }`
  - `pub struct UiModel` (toàn bộ trạng thái Control Center 5 tab, Floating Pill, PiP hover, Spotlight Quick Switcher, `busy_keys: HashSet<String>` chống công tắc nháy, `keyboard_focus: Option<Target>`, `pressed: Option<Target>`, `hover: Option<Target>`, phương thức `handle(&mut self, event: UiEvent, rects: &[LayoutRect]) -> Vec<UiCommand>`, `is_busy(&self) -> bool`)
  - `pub enum UiEvent { MouseMove(f32, f32), MouseLeave, MouseDown(f32, f32), MouseUp(f32, f32), CaptureChanged, KeyDown { vk: u16, shift: bool, ctrl: bool, is_repeat: bool }, Char(char), ImeComposition(String), ImeCommit(String), WindowCloseRequested, TeamsStageCloseRequested { is_live: bool }, WindowActivated, WorkerCompleted { key: String, ok: bool, message: Option<String> } }`
  - `pub enum UiCommand { CloseWindow, MinimizeWindow, MaximizeOrRestore, OpenSwitcher, OpenControlCenter, OpenConfigFile, OpenLogsDir, ExitApp, Stage(StageEvent), ToggleHdmi, ToggleTeams, SaveConfig(AppConfig), SetAutostart(bool), RebindHotkey { action: String, chord: String }, ReloadRealState }`
  - `pub enum Target` (tất cả nút tiêu đề `Minimize / Maximize / Close`, `NavToggle`, `NavItem(ControlCenterTab)`, `NavExit`, thẻ/nút/công tắc từng tab, `DialogPrimary`, `DialogCancel`, nút trên Pill & Switcher)
  - `pub struct LayoutRect { pub target: Target, pub rect: RectF, pub focusable: bool }`
  - `pub fn compute_control_center_layout(model: &UiModel, w: f32, h: f32, scale: f32) -> Vec<LayoutRect>`
  - `pub fn compute_pill_layout(model: &UiModel, scale: f32) -> (f32, f32, Vec<LayoutRect>)`
  - `pub fn compute_switcher_layout(model: &UiModel, scale: f32) -> (f32, f32, Vec<LayoutRect>)`
  - `pub fn compute_pip_layout(scale: f32) -> (f32, f32, RectF)`
  - `pub fn hit_test(rects: &[LayoutRect], x: f32, y: f32) -> Option<Target>`

- [ ] **Step 1: Write failing tests (including Review Focus #5)**
```rust
// text_input.rs
#[test]
fn ime_composition_and_commit_handles_vietnamese_telex() {
    let mut ti = TextInputState::default();
    ti.focused = true;
    ti.set_ime_composition("baos".into());
    assert_eq!(ti.ime_composition.as_deref(), Some("baos"));
    ti.commit_ime_result("báo".into());
    assert_eq!(ti.value, "báo");
    assert!(ti.ime_composition.is_none());
    ti.backspace();
    assert_eq!(ti.value, "bá");
}

// model.rs
#[test]
fn key_repeat_space_does_not_toggle_and_busy_blocks_close() {
    let mut m = UiModel::new_for_test();
    m.tab = ControlCenterTab::Privacy;
    m.keyboard_focus = Some(Target::ToggleAutoShield);
    // Phím lặp (is_repeat = true) phải bị bỏ qua hoàn toàn
    let cmds = m.handle(UiEvent::KeyDown { vk: 0x20, shift: false, ctrl: false, is_repeat: true }, &[]);
    assert!(cmds.is_empty());
    // Nhấn thật -> vào trạng thái busy, không bật công tắc giả trước khi worker xong
    let cmds2 = m.handle(UiEvent::KeyDown { vk: 0x20, shift: false, ctrl: false, is_repeat: false }, &[]);
    assert!(!cmds2.is_empty());
    assert!(m.is_busy());
    // Khi đang busy, WM_CLOSE bị chặn
    assert!(m.handle(UiEvent::WindowCloseRequested, &[]).is_empty());
}

#[test]
fn mouse_drag_out_cancels_click_esc_closes_dialog_and_live_teams_close_prompts() {
    let mut m = UiModel::new_for_test();
    // Review Focus #3: Bấm ✕ trên TeamsStageSink khi đang Live phải mở hộp xác nhận
    let cmds_live = m.handle(UiEvent::TeamsStageCloseRequested { is_live: true }, &[]);
    assert!(cmds_live.is_empty());
    assert!(matches!(m.dialog, DialogState::CloseTeamsConfirm));
    // Esc đóng hộp xác nhận
    let cmds = m.handle(UiEvent::KeyDown { vk: 0x1B, shift: false, ctrl: false, is_repeat: false }, &[]);
    assert!(cmds.is_empty());
    assert!(matches!(m.dialog, DialogState::None));
    // Nhấn trên một nút rồi nhả chuột ngoài vùng nút -> không phát command
    let (_, _, pill_rects) = compute_pill_layout(&m, 1.0);
    m.pressed = Some(Target::PillFreeze);
    let cmds2 = m.handle(UiEvent::MouseUp(-10.0, -10.0), &pill_rects);
    assert!(cmds2.is_empty());
}

// layout.rs
#[test]
fn control_center_and_pill_have_no_overlapping_targets_across_dpis() {
    let m = UiModel::new_for_test();
    for scale in [1.0f32, 1.25, 1.5, 2.0] {
        for tab in [ControlCenterTab::Present, ControlCenterTab::Privacy, ControlCenterTab::Hotkeys, ControlCenterTab::Display, ControlCenterTab::Settings] {
            let mut mt = m.clone();
            mt.tab = tab;
            let rects = compute_control_center_layout(&mt, 960.0 * scale, 640.0 * scale, scale);
            assert_no_overlaps(&rects);
        }
        let (_, _, pill_rects) = compute_pill_layout(&m, scale);
        assert_no_overlaps(&pill_rects);
    }
}
```

- [ ] **Step 2: Run tests to verify failure**
  - Run: `cargo test -p ui-hud` -> Expected: FAIL.

- [ ] **Step 3: Implement `text_input.rs`, `model.rs`, `layout.rs`**
  - `layout.rs`: mọi kích thước logic × `scale` làm tròn pixel: titlebar `32 px`, nút `─ □ ✕` `46 px`, `NavigationView` `280 px` (tự thu `48 px` khi logical width `< 860`), `SettingsCard` `64–68 px` (48 px không mô tả) đệm `16 px`, `ToggleSwitch` `40 × 20`, `Button` cao `32 px` rộng tối thiểu `120 px`, `ContentDialog` đệm `24 px` chân `80 px`.
  - `model.rs`: `Tab`/`Shift+Tab` chỉ vòng qua `focusable == true` (bỏ qua nút tiêu đề), xóa focus khi đổi tab; `WindowActivated` luôn phát `UiCommand::ReloadRealState`.

- [ ] **Step 4: Run tests and verify pass**
  - Run: `cargo test -p ui-hud` -> Expected: PASS.

- [ ] **Step 5: Commit**
  - `git add crates/ui-hud; git commit -m "feat(ui-hud): implement pure Win11 UI model, Vietnamese IME input, and multi-DPI layout"`

---

### Task 11: `ui-hud` Pure `tiny-skia` Renderer (`paint.rs`) & Headless Dual-Theme PNG Tests

**Files:**
- Create: `crates/ui-hud/src/paint.rs`, `crates/ui-hud/tests/dump_png.rs`
- Modify: `crates/ui-hud/src/lib.rs`
- Reference (chỉ đọc tham khảo): `D:\Code\offtab\crates\offtab-setup\src\ui\paint.rs` & `D:\Code\windock\src\{settings.rs, settings_frame.rs}`
- Test: inline `#[cfg(test)]` in `paint.rs` + `crates/ui-hud/tests/dump_png.rs`

**Interfaces:**
- Consumes: `Theme`, `Palette`, `FontFace`, `draw_text`, `fit_text`, `wrap_text`, `strings` từ Task 9; `UiModel`, `LayoutRect`, `Target`, `DialogState`, `ControlCenterTab` từ Task 10.
- Produces:
  - `pub struct PipFrameRef<'a> { pub width: u32, pub height: u32, pub rgba: &'a [u8] }`
  - `pub fn paint_control_center(pm: &mut PixmapMut, model: &UiModel, rects: &[LayoutRect], theme: &Theme, pip: Option<PipFrameRef>, has_mica: bool, scale: f32)`
  - `pub fn paint_floating_pill(pm: &mut PixmapMut, model: &UiModel, rects: &[LayoutRect], theme: &Theme, has_acrylic: bool, scale: f32)`
  - `pub fn paint_pip_flyout(pm: &mut PixmapMut, status_text: &str, pip: Option<PipFrameRef>, theme: &Theme, has_acrylic: bool, scale: f32)`
  - `pub fn paint_quick_switcher(pm: &mut PixmapMut, model: &UiModel, rects: &[LayoutRect], theme: &Theme, has_acrylic: bool, scale: f32)`

- [ ] **Step 1: Write failing paint & headless PNG dump tests**
```rust
// paint.rs tests
#[test]
fn paint_all_screens_both_themes_no_panic_and_close_hover_is_red() {
    for theme in [Theme::dark([0x4C, 0xC2, 0xFF, 0xFF]), Theme::light([0x00, 0x67, 0xC0, 0xFF])] {
        let mut m = UiModel::new_for_test();
        m.hover = Some(Target::Close);
        let rects = compute_control_center_layout(&m, 960.0, 640.0, 1.0);
        let mut pm = tiny_skia::Pixmap::new(960, 640).unwrap();
        paint_control_center(&mut pm.as_mut(), &m, &rects, &theme, None, false, 1.0);
        // Điểm giữa nút ✕ phải mang màu đỏ #C42B1C (196, 43, 28)
        let px = pm.pixel(960 - 23, 16).unwrap();
        assert_eq!((px.red(), px.green(), px.blue()), (196, 43, 28));
    }
}
```
  - Trong `crates/ui-hud/tests/dump_png.rs`: test `#[ignore] fn dump_png()` đọc biến môi trường `SHARESTAGE_UI_DUMP`, vẽ toàn bộ 5 tab Control Center, Floating Pill, PiP Flyout (kèm ảnh mock `240x135`), Quick Switcher và `ContentDialog` mở khóa ở cả **Sáng & Tối** × scale **`1.0` & `2.0`** lên nền `fallback_bg` và lưu PNG bằng crate `png`.

- [ ] **Step 2: Run tests to verify failure**
  - Run: `cargo test -p ui-hud` -> Expected: FAIL.

- [ ] **Step 3: Implement `crates/ui-hud/src/paint.rs` and `crates/ui-hud/tests/dump_png.rs`**
  - Tuân thủ chính xác từng token WinUI 3: `SettingsCard` bo 6 + viền `1 px` ở `+0.5 px`; `ToggleSwitch` `40 × 20` nhãn `"Bật"`/`"Tắt"` bên trái, núm màu `text_on_accent` (đen ở tối, trắng ở sáng); `NavigationView` vạch nhấn `3 × 16` bo `1.5`; `ContentDialog` phủ `smoke`, bo 8, chân `80 px`; viền focus `2 px` ngoài `2 px` chỉ hiện khi `model.keyboard_focus.is_some()`; vẽ gạch chân nét mảnh dưới `ime_composition` của `TextInput`; thanh cuộn mảnh `3 px`.

- [ ] **Step 4: Run tests and verify pass**
  - Run: `cargo test -p ui-hud` -> Expected: PASS.

- [ ] **Step 5: Commit**
  - `git add crates/ui-hud; git commit -m "feat(ui-hud): implement pure tiny-skia Win11 painter and dual-theme PNG dump harness"`

---

### Task 12: `ui-hud` Win32 Windows, Acrylic Tray Menu, IME & Global Hotkeys

**Files:**
- Create: `crates/ui-hud/src/{menu.rs, hotkeys.rs, tray.rs, window.rs}`
- Modify: `crates/ui-hud/src/lib.rs`
- Reference (chỉ đọc tham khảo): `D:\Code\windock\src\menu.rs` & `D:\Code\offtab\crates\offtab-setup\src\ui\window.rs`
- Test: unit tests in `menu.rs` & `hotkeys.rs`, plus `#[cfg(feature = "win-integration")]` DWM/WDA readback test in `window.rs`

**Interfaces:**
- Consumes: `HotkeysConfig` từ Task 2; `apply_exclude_from_capture`, `read_windows_theme` từ Task 4; `Theme`, `DibSurface`, `style_mica_alt_window`, `style_acrylic_popup`, `strings` từ Task 9; `UiModel`, `UiEvent`, `UiCommand`, `layout`, `paint` từ Tasks 10–11.
- Produces:
  - `pub enum MenuAction { OpenControlCenter, OpenSwitcher, ToggleFreeze, ToggleCurtain, ToggleHdmi, ToggleTeams, Exit }`
  - `pub struct MenuItem { pub id: MenuAction, pub icon: char, pub label: &'static str, pub enabled: bool }`
  - `pub fn clamp_popup_origin(anchor_x: i32, anchor_y: i32, popup_w: i32, popup_h: i32, work_rect: (i32, i32, i32, i32)) -> (i32, i32)`
  - `pub struct AcrylicMenu` (`show_at(anchor_x, anchor_y, items, theme, scale)`) — `DWMSBT_TRANSIENTWINDOW` + tint `#2C2C2C` alpha 217 (tối) / `#F9F9F9` alpha 224 (sáng), hàng `32 px`, KHÔNG tô đỏ mục `Thoát`, hỗ trợ `↑/↓/Enter/Esc`, `WDA_EXCLUDEFROMCAPTURE`.
  - `pub enum HotkeyAction { QuickSwitcher, ToggleFreeze, ToggleCurtain, ToggleHdmi, ToggleTeamsStage, ToggleSplit, ResumeShield }`
  - `pub struct HotkeyConflict { pub action: HotkeyAction, pub chord: String, pub reason: String }`
  - `pub fn parse_hotkey_chord(chord: &str) -> Option<global_hotkey::hotkey::HotKey>`
  - `pub struct HotkeyManager` (`register_from_config(&mut self, cfg: &HotkeysConfig) -> Vec<HotkeyConflict>`, `poll_action(&self) -> Option<HotkeyAction>`)
  - `pub struct TrayController` (`create(owner_hwnd: HWND, tooltip: &str) -> Result<Self>`, `handle_tray_message(...)`)
  - `pub struct HudWindowSet` (quản lý Control Center Mica Alt **không `WS_SYSMENU`**, Floating Pill Acrylic, PiP Flyout Acrylic, Spotlight Quick Switcher Acrylic; tất cả gọi `apply_exclude_from_capture`; xử lý `WM_NCCALCSIZE`, `WM_NCHITTEST`, `WM_SETTINGCHANGE("ImmersiveColorSet")`, `WM_DWMCOLORIZATIONCOLORCHANGED`, `WM_DPICHANGED`, `WM_ACTIVATE`, `WM_IME_COMPOSITION` qua `ImmGetContext`/`ImmGetCompositionStringW`, `TrackMouseEvent(TME_LEAVE)`, `SetCapture`).

- [ ] **Step 1: Write failing unit tests in `menu.rs` and `hotkeys.rs`**
```rust
// menu.rs
#[test]
fn clamp_popup_origin_keeps_acrylic_menu_inside_monitor_work_area() {
    // Góc dưới phải màn 1920x1040 (gần tray icon) -> lật lên trên và sang trái
    let (x, y) = clamp_popup_origin(1890, 1030, 220, 200, (0, 0, 1920, 1040));
    assert!(x >= 0 && x + 220 <= 1920);
    assert!(y >= 0 && y + 200 <= 1040);
}

// hotkeys.rs
#[test]
fn parses_default_hotkey_chords_and_rejects_invalid_strings() {
    assert!(parse_hotkey_chord("Ctrl+Alt+Space").is_some());
    assert!(parse_hotkey_chord("Ctrl+Alt+F").is_some());
    assert!(parse_hotkey_chord("Invalid+???").is_none());
}
```

- [ ] **Step 2: Run tests to verify failure**
  - Run: `cargo test -p ui-hud` -> Expected: FAIL.

- [ ] **Step 3: Implement `menu.rs`, `hotkeys.rs`, `tray.rs`, `window.rs`**
  - Đảm bảo mọi cửa sổ `ui-hud` trả `1` cho `WM_ERASEBKGND`, luôn `bytes.fill(0)` + swap `R<->B` trước `BitBlt`, và Control Center bỏ `WS_SYSMENU` (`WS_OVERLAPPED | WS_CAPTION | WS_MINIMIZEBOX | WS_THICKFRAME | WS_MAXIMIZEBOX`).

- [ ] **Step 4: Run tests and verify pass**
  - Run: `cargo test -p ui-hud` -> Expected: PASS.

- [ ] **Step 5: Commit**
  - `git add crates/ui-hud; git commit -m "feat(ui-hud): add Win32 Mica/Acrylic windows, IME, tray menu, and global hotkeys"`

---

## Milestone 4: App Wiring, Hardening, Packaging & QA Verification

### Task 13: `app` Entrypoint, Event Loop Wiring, Worker Thread, Panic Curtain Hook & Manifest

**Files:**
- Modify: `Cargo.toml` (thêm `"crates/app"`)
- Create: `crates/app/Cargo.toml`, `crates/app/build.rs`, `crates/app/app.manifest`, `crates/app/src/{main.rs, logging.rs, panic_hook.rs, worker.rs, runtime.rs}`
- Test: inline `#[cfg(test)]` in `logging.rs` & `panic_hook.rs`, plus `cargo build --release`

**Interfaces:**
- Consumes: Toàn bộ 5 crate `core-domain`, `win-platform`, `capture-wgc`, `render-d3d11`, `ui-hud`.
- Produces:
  - `pub fn run_panic_cleanup_guard<F: FnOnce()>(cleanup: F)` & `pub fn install_panic_curtain_hook(sink_hwnds: Arc<parking_lot::Mutex<Vec<isize>>>)`
  - Binary `target/release/sharestage.exe` (`#![windows_subsystem = "windows"]`, `< 8 MB`).

- [ ] **Step 1: Create `crates/app/Cargo.toml`, `app.manifest`, `build.rs` & write failing tests**
  - `app.manifest`: `PerMonitorV2`, Common-Controls `6.0.0.0`, `asInvoker`, `activeCodePage = UTF-8`.
  - `build.rs`: sinh icon PNG/ICO tối giản bằng `tiny-skia` (hoặc file `.ico` nhúng) + nhúng `app.manifest` qua `winresource`.
```rust
// panic_hook.rs
#[test]
fn panic_hook_invokes_curtain_cleanup_callback() {
    use std::sync::{Arc, atomic::{AtomicBool, Ordering}};
    let cleaned = Arc::new(AtomicBool::new(false));
    let c2 = cleaned.clone();
    run_panic_cleanup_guard(move || c2.store(true, Ordering::SeqCst));
    assert!(cleaned.load(Ordering::SeqCst));
}
```

- [ ] **Step 2: Run tests to verify failure**
  - Run: `cargo test -p app` -> Expected: FAIL.

- [ ] **Step 3: Implement `logging.rs`, `panic_hook.rs`, `worker.rs`, `runtime.rs`, `main.rs`**
  - `logging.rs`: `tracing_appender::rolling` tại `%LOCALAPPDATA%\ShareStage\logs\sharestage.log` kèm chính sách giữ tối đa 5 file × 2 MB; chỉ nhận `PiiSafeWindowLog` cho sự kiện cửa sổ.
  - `panic_hook.rs`: đăng ký `std::panic::set_hook` ẩn/xóa đen mọi `HWND` Sink (`ShowWindow(SW_HIDE)` ngay lập tức để không treo ảnh nhạy cảm trên máy chiếu) rồi ghi log crash không PII.
  - `worker.rs`: luồng phụ duy nhất xử lý `SaveConfig`, `SetAutostart` (`HKCU\Software\Microsoft\Windows\CurrentVersion\Run`), `RefreshWindowIcons` và gửi kết quả qua `crossbeam-channel` + `PostMessageW(WM_APP_WORKER_DONE)`.
  - `runtime.rs`: nối toàn bộ `StageMachine`, `PrivacyRuleEngine`, `WgcCaptureManager`, `D3d11Context` + `StageCompositor` + `PipDownsampler`, `HdmiSink`, `TeamsStageSink`, `WinEventHooks` + `TitleWatchdog` + `SmartCursorGuard`, `HudWindowSet` + `TrayController` + `HotkeyManager`:
    - Xử lý `WM_DISPLAYCHANGE`: tự tạo/hủy `HdmiSink` không đụng `TeamsStageSink`.
    - Xử lý `DXGI_ERROR_DEVICE_REMOVED`: hủy sạch D3D11 + Sinks + WGC và dựng lại theo backoff `100 / 500 / 1000 ms` (tối đa 5 lần).
    - Xử lý `close_request_msg` từ `TeamsStageSink` (Review Focus #3): nếu đang `Live` thì bật `DialogState::CloseTeamsConfirm` trên Control Center/HUD thay vì tắt ngay; nếu không `Live` hoặc người dùng xác nhận thì tắt `TeamsStageSink` gọn gàng.
    - Mở thư mục log / `config.toml` bằng `ShellExecuteW` (tuyệt đối không mở console đen).

- [ ] **Step 4: Run workspace tests and release build**
  - Run: `cargo test --workspace` -> Expected: PASS 100%.
  - Run: `cargo build --release -p app` -> Expected: PASS, kiểm tra `(Get-Item target\release\sharestage.exe).Length -lt 8MB`.

- [ ] **Step 5: Commit**
  - `git add Cargo.toml crates/app; git commit -m "feat(app): wire full ShareStage runtime, worker, panic curtain hook, and release manifest"`

---

### Task 14: End-to-End Verification, Dual-Theme PNG Visual Inspection & QA Record

**Files:**
- Create: `docs/kiem-thu/2026-12-15-v1-verification.md`

**Interfaces:**
- Consumes: Toàn bộ workspace đã build xanh ở Task 13.
- Produces: Biên bản kiểm thử đầy đủ (kết quả tự động, ảnh PNG Sáng/Tối đã kiểm trực quan, kết quả integration trên Windows 11, và danh sách trung thực các mục cần kiểm thử thủ công với cáp HDMI / Teams / Google Meet thật).

- [ ] **Step 1: Run full unit test suite & clippy/warnings check**
  - Run: `cargo test --workspace` và `cargo clippy --workspace --all-targets`.
  - Expected: `0` failures, không có warning nghiêm trọng.

- [ ] **Step 2: Export and visually inspect Light & Dark PNGs at `1.0` and `2.0` DPI**
  - Run: `$env:SHARESTAGE_UI_DUMP="d:\Code\ShareScreen\docs\kiem-thu\png-dump"; cargo test -p ui-hud dump_png -- --ignored` (tuyệt đối KHÔNG đổi theme Windows người dùng!).
  - Dùng `read_file` mở và kiểm tra trực quan ảnh PNG **cả Sáng lẫn Tối** ở `1.0` & `2.0` DPI (độ đọc chữ trên thẻ, núm công tắc bật màu `text_on_accent`, bo góc, viền `1 px`, dấu tiếng Việt, `ContentDialog`, PiP bo góc 6 px).

- [ ] **Step 3: Run Windows integration tests (`--features win-integration`)**
  - Run: `cargo test --workspace --features win-integration`
  - Xác nhận: `DwmGetWindowAttribute` (Mica Alt / Acrylic / Dark / Corner), `WDA_EXCLUDEFROMCAPTURE`, `TeamsStageSink` `SC_MINIMIZE -> IsIconic == false`, WGC capture cửa sổ mẫu, `PipDownsampler` trả `129_600` byte, Watchdog `< 16 ms`.

- [ ] **Step 4: Verify release binary constraints**
  - Kiểm kích thước `target\release\sharestage.exe < 8 MB`, kiểm PE header là `WINDOWS_GUI` (không mở cửa sổ console), chạy thử ngắn để xác nhận khởi động sạch & `SingleInstanceGuard` hoạt động.

- [ ] **Step 5: Write `docs/kiem-thu/2026-12-15-v1-verification.md` & Commit**
  - Ghi rõ từng bước đã chạy, kết quả đạt/không, Checklist §15 của `SKILL-ui-windows-11.md`, và ghi rõ phần **chưa thử tự động** (cắm/rút nóng cáp HDMI vật lý, cuộc gọi Teams & Google Meet thực tế, soak test 2 giờ).
  - `git add docs/kiem-thu/2026-12-15-v1-verification.md; git commit -m "docs(qa): record v1.0 verification results and checklist"`
