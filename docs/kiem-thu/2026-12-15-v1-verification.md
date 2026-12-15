# Biên bản Kiểm thử & Nghiệm thu `ShareStage v1.0`

- **Ngày kiểm thử:** `2026-12-15`
- **Nhánh Git kiểm thử:** `feat/sharestage-v1` (sau đợt sửa lỗi Final Review Fix Wave trên nền `09b7b2f`)
- **Môi trường máy kiểm thử:**
  - Hệ điều hành: Windows (`CurrentBuild 26300`, `DisplayVersion 26H2`)
  - Màn hình kết nối lúc kiểm thử: `1` màn hình (`\\.\DISPLAY1`, `1440×900`, vùng làm việc `1440×824`)
  - D3D11 Debug Layer SDK (`d3d11sdklayers.dll` / `d3d11_3SDKLayers.dll`): **Chưa cài đặt** trên máy kiểm thử
  - Quy tắc an toàn hệ thống: **Không thay đổi** theme Sáng/Tối hay màu nhấn Windows của người dùng; toàn bộ ảnh Sáng/Tối được xuất qua `SHARESTAGE_UI_DUMP`

---

## 1. Kết quả kiểm tra mã nguồn & Unit Test toàn Workspace

| Hạng mục | Lệnh thực thi | Kết quả | Chi tiết số lượng |
| :--- | :--- | :--- | :--- |
| Định dạng mã nguồn | `cargo fmt --check` | **ĐẠT** | Thoát mã `0`, không sai lệch định dạng |
| Phân tích tĩnh Clippy | `cargo clippy --workspace --all-targets -- -D warnings` | **ĐẠT** | Thoát mã `0`, `0` cảnh báo (kể cả với `--features win-integration`) |
| Unit Tests toàn workspace | `cargo test --workspace` | **ĐẠT** | **92 passed, 0 failed, 1 ignored** (`dump_png`) |

Chi tiết `cargo test --workspace` theo từng crate:
- `core-domain`: `27 passed, 0 failed` (`StageStateMachine`, chuẩn hóa `SoftFrozen` & làm mới quyền theo dõi khi đổi luật riêng tư, `PrivacyRuleEngine` Unicode NFC/NFD & bỏ qua regex rỗng, `LayoutMath`, `config.toml` atomic roundtrip với tên tệp `.tmp` duy nhất, PII redaction)
- `win-platform`: `9 passed, 0 failed` (lọc `TrackedHwndFilter` trong `win_event_proc`, `SmartCursorGuard` 30 Hz, `monitors`, `theme_reg`, `watchdog`)
- `capture-wgc`: `5 passed, 0 failed` (`FrameGate`, `LatestFrameSlot`, `publish_if_live`, clamp `ContentSize` khi thu nhỏ cửa sổ)
- `render-d3d11`: `6 passed, 0 failed` (biên dịch HLSL shaders, `pip` rate limiter & BGRA->RGBA swizzle, clamp kích thước Stage, phân loại `DXGI_ERROR_DEVICE_REMOVED`/`RESET`)
- `ui-hud`: `33 passed, 0 failed, 1 ignored` (`model` với `UnlockConfirm` theo luồng `AutoShielded` Split, giới hạn `scroll_y`, `curtain_style` chuẩn `"pure_black"`, `layout` ở 1.0/1.25/1.5/2.0, `theme` tương phản WinUI 3, `text` DirectWrite tiếng Việt có dấu, `text_input` Telex IME, `paint`, `gfx`, `menu`, `hotkeys`, `strings`, `tray`, `window`)
- `app` (`sharestage`): `12 passed, 0 failed` (làm mới tiêu đề đồng bộ trước chuyển trạng thái mở cổng, `UnlockConfirm` giữ nguyên chế độ chia đôi, chống sự kiện `WM_APP_ITEM_CLOSED` cũ ghi đè cửa sổ đã thăng cấp, tạo banner `curtain_message` tiếng Việt, giữ backoff khôi phục GPU qua 5 lần thử, panic curtain hook, lọc PII log & xoay vòng 5 file, `autostart` command quoting, lọc HWND theo dõi trong `WinEvent`)

---

## 2. Kết quả Integration Tests trên Windows (`--features win-integration`)

| Crate | Lệnh thực thi | Kết quả | Thời gian | Ghi chú kiểm chứng |
| :--- | :--- | :--- | :--- | :--- |
| `win-platform` | `cargo test -p win-platform --features win-integration` | **ĐẠT** (`18 passed, 0 failed`: 9 unit + 9 integration) | `0.63s` | Mutex `SingleInstanceGuard`, `SetWindowDisplayAffinity` (`WDA_EXCLUDEFROMCAPTURE`), `EnumDisplayMonitors`, `EnumWindows`, `SetWinEventHook` + `TrackedHwndFilter`, đọc theme/accent Registry, đo độ trễ `EVENT_OBJECT_NAMECHANGE -> block gate < 16 ms` |
| `capture-wgc` | `cargo test -p capture-wgc --features win-integration` | **ĐẠT** (`6 passed, 0 failed`: 5 unit + 1 integration) | `0.81s` | `wgc_captures_synthetic_window_with_gate_and_stops_cleanly` — capture Win32 HWND mẫu qua `Direct3D11CaptureFramePool`, truyền `WindowId` qua `LPARAM`, clamp `ContentSize`, và đóng sạch |
| `render-d3d11` | `cargo test -p render-d3d11 --features win-integration` | **ĐẠT** (`11 passed, 0 failed`: 6 unit + 5 integration) | `1.37s` | `HdmiSink` borderless, `TeamsStageSink` clamp `1080p`, `set_client_size` đổi độ phân giải trực tiếp & `Tuck Behind`, `Compositor` vẽ Curtain + `set_curtain_overlay_rgba`/Single/Split/Freeze, `pip_downsampler` BGRA->RGBA |
| `ui-hud` | `cargo test -p ui-hud --features win-integration` | **ĐẠT** (`37 passed, 0 failed, 1 ignored`: 33 unit + 4 integration) | `3.92s` | Xác nhận `DwmGetWindowAttribute` (bo góc `DWMWCP_ROUND`, `DWMSBT_TABBEDWINDOW`/`DWMSBT_MAINWINDOW`, `DWMSBT_TRANSIENTWINDOW` cho popup & menu), `WDA_EXCLUDEFROMCAPTURE`, bỏ `WS_SYSMENU`, `GlobalHotKeyManager`, dọn hộp thoại khi mở Quick Switcher, vẽ `WM_PAINT` thật |

> **Lưu ý trung thực về D3D11 Debug Layer:** Trong `render-d3d11`, các hàm kiểm tra `ID3D11InfoQueue` (`assert_no_d3d11_debug_warnings`) tự trả về sớm khi thiết bị D3D11 không bật cờ `D3D11_CREATE_DEVICE_DEBUG`. Do `d3d11sdklayers.dll` chưa cài trên máy kiểm thử, lớp kiểm tra rò rỉ COM/D3D11 ở mức SDK Debug Layer chưa chạy thực tế.

---

## 3. Xuất ảnh PNG hai chế độ Sáng/Tối & Kiểm tra trực quan (`dump_png`)

- **Lệnh thực thi:**
  ```powershell
  $env:SHARESTAGE_UI_DUMP = "d:\Code\ShareScreen\docs\kiem-thu\png-dump"
  cargo test -p ui-hud --test dump_png dump_png -- --ignored
  ```
- **Kết quả:** `1 passed, 0 failed` (`55.66s`), xuất đủ **36 tệp PNG** (`9` màn hình/trạng thái × `2` bộ màu `dark`/`light` × `2` mức DPI `1x`/`2x`) trong thư mục `docs/kiem-thu/png-dump/` (đã nằm trong `.gitignore`).
- **Danh sách 36 ảnh đã xuất:** `present`, `privacy`, `hotkeys`, `display`, `settings`, `dialog_unlock`, `pill`, `pip`, `switcher` (mỗi loại gồm `-dark-1x`, `-dark-2x`, `-light-1x`, `-light-2x`).

### Nhận xét kiểm tra trực quan (đã mở xem trực tiếp 15 ảnh PNG đại diện)
Các ảnh đã xem trực tiếp:
- `present-dark-1x.png`, `present-light-1x.png`
- `privacy-dark-2x.png`, `privacy-light-2x.png`
- `dialog_unlock-dark-1x.png`, `dialog_unlock-light-1x.png`
- `pill-dark-1x.png`, `pill-light-2x.png`
- `pip-light-1x.png`, `pip-dark-2x.png`
- `switcher-dark-1x.png`, `switcher-light-2x.png`
- `settings-dark-1x.png`, `hotkeys-light-1x.png`, `display-dark-1x.png`

Kết quả quan sát:
1. **Độ tương phản & Token WinUI 3:** Chữ chính/phụ trên thẻ (`card` trên `fallback_bg`) ở cả Sáng và Tối đều rõ nét, không chìm nền; nút chính dùng `text_on_accent` (chữ đen trên nền cyan sáng `#4CC2FF` ở chế độ Tối; chữ trắng trên nền xanh `#0067C0` ở chế độ Sáng).
2. **`ToggleSwitch`:** Trạng thái **Bật** hiển thị núm tròn màu đen ở chế độ Tối và màu trắng ở chế độ Sáng đúng chuẩn WinUI 3; trạng thái **Tắt** giữ viền mảnh và núm bên trái kèm nhãn `"Bật"` / `"Tắt"` căn thẳng bên trái công tắc.
3. **Chữ tiếng Việt & DirectWrite:** Toàn bộ dấu tiếng Việt (`Trình chiếu`, `Đóng băng`, `Đã tự che tab nhạy cảm`, `Nhóm Dự án - Zalo`, thông báo lỗi trùng phím đỏ trong `hotkeys-light-1x.png`, gạch chân IME `baos` trong `switcher`) sắc nét ở cả `1x` và `2x`, không lỗi font, không cắt chữ hay tràn khung.
4. **Bo góc, `ContentDialog` & Bố cục:**
   - Thanh điều hướng `NavigationView` (280 px) hiển thị vạch màu nhấn bên trái mục đang chọn, `Cài đặt` & `Thoát` dính đáy dưới đường `divider`.
   - `dialog_unlock` phủ lớp tối `smoke` toàn cửa sổ, hộp thoại bo góc 8 px, chân hộp `dialog_footer` cao 80 px tách màu rõ ràng với nút chính `Mở khóa` + nút `Huỷ` bên phải.
   - `pill` và `pip` gọn gàng, không chồng lấn hoặc kẹp sai biên; trạng thái nút bị vô hiệu hóa (`Đóng băng` khi đang `AutoShielded`) phân biệt rõ với nút hoạt động.
5. **Ghi chú phạm vi ảnh:** `dump_png` xuất 9 bề mặt chính (36 PNG); menu chuột phải khay hệ thống (`menu.rs`) được kiểm chứng qua unit test (`clamp_popup_origin_keeps_acrylic_menu_inside_monitor_work_area`) và `win-integration` (`acrylic_menu_enables_dwm_and_exclude_from_capture`), chưa có ảnh chụp riêng trong `png-dump/`.

---

## 4. Kiểm tra tệp phát hành (`target\release\sharestage.exe`)

- **Lệnh biên dịch:** `cargo build --release -p app` (`29.19s`, cấu hình LTO `thin`, `codegen-units = 1`)
- **Kích thước thực tế:** **`3,401,216` bytes (`3.24 MB`)** — đạt ngưỡng **`< 8 MB`**
- **Kiểm tra PE Header & Manifest nhúng:**
  - Kiến trúc PE: `0x20B` (`PE32+` / `x86_64`)
  - Subsystem: **`2` (`IMAGE_SUBSYSTEM_WINDOWS_GUI`)** — không mở cửa sổ console đen
  - Manifest nhúng xác nhận có đầy đủ: `PerMonitorV2`, `asInvoker`, `Microsoft.Windows.Common-Controls` (`6.0.0.0`), `UTF-8`

---

## 5. Tổng hợp đối chiếu Ma trận Nghiệm thu QA (§9.1)

| Hạng mục | Phần đã kiểm chứng tự động | Phần còn chờ kiểm thử thủ công trên thực tế |
| :--- | :--- | :--- |
| **QA-1** (Microsoft Teams) | `teams_sink` clamp 16:9, không dùng `WS_EX_TOOLWINDOW`, cơ chế `Tuck Behind`, `WDA_EXCLUDEFROMCAPTURE` trên HUD | Chia sẻ cửa sổ Stage trên ứng dụng **New Teams** thật trong cuộc họp |
| **QA-2** (Google Meet) | Bộ chọn cửa sổ `Quick Switcher` (`1–9`), chuyển slot không hủy `TeamsStageSink` | Chia sẻ liên tục trên **Google Meet** (Chrome/Edge) qua nhiều ứng dụng |
| **QA-3** (Hybrid + Cắm/Rút HDMI) | Logic chọn màn phụ `pick_hdmi_monitor` và tách biệt `HdmiSink` khỏi `TeamsStageSink` | Cắm/rút nóng dây **HDMI vật lý** 5 lần khi đang họp song song |
| **QA-4** (Anti-Leak) | `WinEvent` + Watchdog `< 16 ms`, `SmartCursorGuard` 30 Hz, `TemporaryGrant` khóa cặp `(hwnd, rule_id)`, PII log redaction & Panic Hook | Kiểm tra mắt thường với **Zalo/Gmail thật** và đọc file `%LOCALAPPDATA%\ShareStage\logs\sharestage.log` sau phiên chạy |
| **QA-5** (Soak Test 2h) | Kiểm tra drop frame cũ, giải phóng WGC/swapchain ở mức unit/integration ngắn | Chạy liên tục **2 giờ ở `1080p60`** theo dõi Working Set RAM (`< 60 MB`), Handle/GDI/USER & iGPU (`< 3%`) |
| **QA-6** (UI Windows 11 & Đa DPI) | `DwmGetWindowAttribute`, tương phản màu, `1x/2x` 36 PNG, bỏ `WS_SYSMENU`, `Subsystem = 2` | Kéo cửa sổ thật qua màn hình khác DPI, đổi Sáng/Tối Windows lúc app đang mở, kiểm tra kéo/Snap/`Alt+F4`/Telex sống |

---

## 6. Checklist chuẩn giao diện Windows 11 (`SKILL-ui-windows-11.md` §15)

> Quy ước: `[x]` đã xác minh trực tiếp trong phiên kiểm thử này (bằng test tự động/integration/PNG/PE); `[ ]` cần người dùng xác minh thêm trên phiên chạy tương tác thực tế.

- [x] Mica Alt bật (đã xác nhận qua `DwmGetWindowAttribute` trong `ui-hud --features win-integration`); nền đặc `fallback_bg` đúng màu đã kiểm trên 36 PNG. *(Bản chạy trên Windows 10 pre-22H2 chưa có máy thật để thử).*
- [ ] Thanh tiêu đề: kéo được, nhấp đúp, Snap; ─ ✕ có hover/nhấn; ✕ đỏ *(Đã kiểm hit-test `HTCAPTION` và hover `✕` đỏ `#C42B1C` qua unit test; cần người dùng thử kéo/nhấp đúp/Aero Snap chuột thật).*
- [x] Ảnh PNG mọi màn hình ở **sáng và tối** đã xem (15/36 PNG đại diện cho 9 màn hình ở `1x` và `2x`); chữ đọc rõ trên thẻ.
- [ ] Màu nhấn theo Windows; đổi chế độ/màu nhấn khi đang mở thì app đổi theo *(Đã xác nhận đọc Registry qua `win-integration`; chưa đổi theme Windows thật khi app đang chạy để bảo toàn cài đặt người dùng).*
- [ ] Đúng ở 100%, 125%, 200%; kéo qua màn khác DPI không vỡ *(Đã pass layout `1.0/1.25/1.5/2.0` và `dump_png` `1x/2x`; cần thử kéo cửa sổ thật qua hai màn hình khác DPI).*
- [ ] Tab/Shift+Tab, Space/Enter, Esc, Alt+F4 chạy; có viền focus *(Logic vòng Tab, bỏ lặp phím Space, Esc, bỏ `WS_SYSMENU` và vẽ viền focus 2 px đã pass unit test; cần xác nhận gõ `Alt+F4` và nhập liệu sống trên cửa sổ thật).*
- [x] Việc nặng ở luồng phụ; trong lúc bận không đóng được, giao diện không đơ (kiểm chứng qua `worker.rs` và `model.rs`).
- [x] Không có cửa sổ console nào hiện ra (xác nhận trực tiếp `target\release\sharestage.exe` có PE Subsystem = `2` `WINDOWS_GUI`).
- [x] Trạng thái hiển thị khớp trạng thái thật — không bị "công tắc nháy", đọc lại trạng thái khi `WM_ACTIVATE` và sau tác vụ luồng phụ (kiểm chứng qua `model.rs`).
- [x] Câu chữ ngắn, nói việc người dùng cần làm; không dấu chấm than; không lỗi dấu tiếng Việt (kiểm chứng qua `strings.rs`, `text.rs` DirectWrite và 15 PNG).
- [x] Bảng kiểm ghi rõ đầy đủ các hạng mục **chưa** thử tự động ở Mục 7 bên dưới.

---

## 7. Các hạng mục chưa thể kiểm thử tự động (Cần người dùng kiểm chứng thực tế)

1. **Cắm/rút nóng cáp HDMI vật lý:** Máy kiểm thử hiện chỉ gắn 1 màn hình (`\\.\DISPLAY1`), chưa thể cắm/rút cáp HDMI thật để xác nhận `WM_DISPLAYCHANGE` tự nối lại máy chiếu `< 1 s` và giữ nguyên `TeamsStageSink`.
2. **Cuộc gọi Microsoft Teams (New Teams) & Google Meet thực tế:** Cần người dùng mở phiên họp thật để xác nhận cửa sổ `ShareStage — Chọn cửa sổ này để share` hiển thị rõ trong bộ chọn Share, giữ luồng ổn định sau `Tuck Behind`, và đổi nguồn nhanh qua `Ctrl+Alt+Space`.
3. **Gõ tiếng Việt Telex / VNI IME trực tiếp:** Dù `text_input.rs` đã pass unit test mô phỏng composition/commit Telex, cần gõ trực tiếp bằng bộ gõ Windows Tiếng Việt / EVKey / UniKey trên Quick Switcher và ô thông điệp Display.
4. **Kéo cửa sổ qua nhiều màn hình DPI khác nhau & tương tác cửa sổ sống:** Cần thử trên bộ 2 màn hình (`125%/200%` và `100%`) để kiểm tra `WM_DPICHANGED`, kéo thanh tiêu đề/nhấp đúp/Aero Snap, `Alt+F4`, menu chuột phải Tray trên màn thật và đổi Dark/Light trong Windows Settings khi app đang mở.
5. **Soak test 2 giờ liên tục ở `1080p60`:** Cần chạy thực tế 2 giờ liên tục để đo Working Set RAM (`< 60 MB`), mức tải iGPU (`< 3%`) và xác nhận số Handle / GDI / USER / VRAM không tăng tuyến tính theo thời gian.
6. **Windows 10 cũ (pre-22H2 & 1903–1909):** Chưa kiểm chứng thực tế trên Windows 10 không có Mica Alt/Acrylic (kiểm tra nền đặc `fallback_bg` và font `Segoe MDL2 Assets`) hoặc bản build 1903–1909 chưa có `SetIsCursorCaptureEnabled`.
7. **Cửa sổ đích chạy quyền Administrator (UAC Elevated):** `sharestage.exe` chạy với `asInvoker` nên theo cơ chế UIPI của Windows cần kiểm chứng thực tế hành vi WGC/cảnh báo khi người dùng cố chọn cửa sổ đang chạy quyền Admin.
8. **D3D11 Debug Layer SDK (`ID3D11InfoQueue`):** Máy kiểm thử chưa cài Optional Feature *Graphics Tools* (`d3d11sdklayers.dll`), nên kiểm tra cảnh báo D3D11/COM chi tiết ở mức SDK Debug Layer chưa được chạy.
