# Thiết kế: Quay video cửa sổ độc lập (chất lượng gốc, âm thanh theo ứng dụng)

- **Ngày:** `2026-12-18`
- **Phương án đã chọn:** Phương án 1 — Crate mới `crates/record-mf` dùng trực tiếp WGC + D3D11 + Windows Media Foundation (`IMFSinkWriter`) + WASAPI Process Loopback/Mic trên luồng riêng.
- **Trạng thái:** Chờ người dùng duyệt (chưa triển khai).

---

## 1. Mục đích (Why) & phạm vi

Người dùng ShareStage cần quay video một cửa sổ cụ thể ở **chất lượng gốc sắc nét nhất** mà không làm lộ desktop, thông báo, ứng dụng chat hay chính giao diện điều khiển của ShareStage.

- **Độc lập hoàn toàn với Trình chiếu (Stage):**
  - Có thể chỉ quay (không chiếu), chỉ chiếu (không quay), hoặc **vừa chiếu vừa quay song song** hai cửa sổ khác nhau (hoặc cùng một cửa sổ).
  - Đổi cửa sổ trình chiếu, Đóng băng, Che màn, bật/tắt HDMI hay Meet **không ảnh hưởng** bản quay.
  - Bắt đầu hay dừng quay **không ảnh hưởng** buổi trình chiếu HDMI/Meet.
- **Âm thanh riêng tư theo ứng dụng + Mic tùy chọn:**
  - Mặc định thu tiếng **riêng của tiến trình cửa sổ đang quay** (WASAPI Process Loopback), để tiếng chuông Zalo, Teams hay thông báo hệ thống không lọt vào video.
  - Có công tắc **Mic** (mặc định Tắt, ghi nhớ lựa chọn) để trộn thêm giọng nói khi cần thuyết minh.
- **Quyền riêng tư fail-closed giống Trình chiếu:**
  - Ứng dụng trong danh sách bị khóa (Zalo, Outlook…) vẫn nằm ở mục *Đã khóa riêng tư*, cần mở khóa tạm mới quay được.
  - Nếu cửa sổ đang quay đổi tiêu đề sang nội dung khớp quy tắc `privacy.blocked_title_regexes`, bộ quay **tự tạm ngưng ghi cả hình lẫn tiếng** ngay lập tức và **tự ghi tiếp khi tiêu đề an toàn trở lại**, nối mốc thời gian liền mạch để không lọt dữ liệu nhạy cảm và không tạo khoảng chết trong file MP4.

### Mục tiêu (Goals)
1. Thêm nút **Quay** ngay trên hàng đầu của Quick Switcher cạnh `HDMI` và `Meet`; bấm vào chuyển sang tab **Quay video** có danh sách cửa sổ tương tự tab Trình chiếu để chọn cửa sổ quay bằng 1 click hoặc phím `1–9`.
2. Xuất file **MP4 (H.264 High Profile + AAC 192 kbps)** giữ nguyên độ phân giải gốc (1:1, làm tròn chẵn pixel, trần 4K), mượt tới 60 fps, chuẩn màu BT.709, ưu tiên tăng tốc GPU.
3. Giữ nguyên lợi thế cốt lõi của ShareStage: **100% Rust, 1 file `.exe` gọn nhẹ (~3,5–4 MB), offline hoàn toàn, không kèm FFmpeg, không cần quyền admin**.
4. Hiển thị trạng thái đang quay (`● MM:SS` + nút Dừng) trên thanh nổi / header cửa sổ mở rộng, tự lưu vào `Videos\ShareStage\` và có nút **Mở thư mục** sau khi dừng.
5. Hỗ trợ đủ **5 ngôn ngữ** (`vi`, `en`, `zh`, `ja`, `ko`), Light/Dark, màu nhấn hệ thống, và DPI 100%–300%.

### Ngoài phạm vi (Non-goals — v1)
- Quay toàn màn hình, quay vùng tự chọn hoặc phủ webcam.
- Quay chia đôi 2 cửa sổ cạnh nhau (v1 quay 1 cửa sổ mỗi phiên).
- Nút Tạm dừng thủ công (chỉ có Bắt đầu / Dừng và tự tạm ngưng riêng tư để giữ thanh nổi gọn).
- Quay nhiều cửa sổ ra nhiều file cùng lúc.
- Cắt ghép video trong app, xuất GIF/MKV, hay livestream RTMP.

### Điều tuyệt đối tránh (Anti-goals)
- Không bao giờ để lọt khung hình hoặc âm thanh của cửa sổ/tab nhạy cảm vào file MP4.
- Không bao giờ để việc mã hóa video hay chốt file làm đơ giao diện hoặc tụt khung hình buổi trình chiếu HDMI/Meet.
- Không bao giờ bỏ lại file MP4 hỏng không phát được khi dừng bình thường, khi cửa sổ đang quay bị đóng, hoặc khi thoát app / tắt Windows (`WM_ENDSESSION`).
- Không ghi tiêu đề cửa sổ gốc hoặc đường dẫn riêng tư nhạy cảm vào log (giữ kỷ luật log ẩn danh PII như hiện có).
- Không làm hỏng file `config.toml` cũ của người dùng.

---

## 2. Các phương án đã cân nhắc (Approaches)

| Phương án | Mô tả | Đánh đổi |
| :--- | :--- | :--- |
| **1. `crates/record-mf` dùng WGC + D3D11 + Media Foundation `IMFSinkWriter` + WASAPI trên luồng riêng (ĐÃ CHỌN)** | Phiên WGC + D3D11 device + `IMFDXGIDeviceManager` + `IMFSinkWriter` độc lập với `GpuPipeline` trình chiếu; WASAPI Process Loopback + Mic trộn sang AAC | Không thêm crate ngoài hay FFmpeg (dùng sẵn `windows 0.62`), giữ `.exe` ~3,5–4 MB, nhẹ máy nhờ GPU, kiểm soát chính xác từng frame và timestamp cho tự tạm ngưng riêng tư. Code COM tầng thấp chi tiết hơn và cần test kỹ |
| 2. WinRT `MediaStreamSource` + `MediaTranscoder` | API bậc cao kéo mẫu bất đồng bộ | Cơ chế kéo khó đồng bộ cắt/nối timestamp fail-closed khi tự tạm ngưng riêng tư và khó tinh chỉnh bitrate/High Profile/dải màu |
| 3. Gọi tiến trình `ffmpeg.exe` ngoài | Đẩy raw frame + PCM qua pipe sang FFmpeg | Làm bộ cài phình 40–80 MB hoặc buộc cài thêm, tốn băng thông copy GPU→CPU→pipe, đi ngược triết lý gọn nhẹ của ShareStage |

---

## 3. Trải nghiệm người dùng & giao diện (`crates/ui-hud`)

### 3.1 Quick Switcher: hai tab `Trình chiếu` và `Quay video`
Thêm trạng thái `SwitcherMode::{Present, Record}` trong `UiModel` (mặc định `Present` khi mở từ thanh nổi / `Ctrl+Alt+Space`; mở thẳng `Record` khi bấm `Ctrl+Alt+V` lúc đang rảnh hoặc chọn từ khay hệ thống).

- **Tab `Trình chiếu` (mặc định):**
  ```
  ┌─────────────────────────────────────────────────────────────────────┐
  │ Chưa bật đầu ra trình chiếu                [HDMI] [Meet] [● Quay]   │
  │ HDMI: chiếu ra màn phụ · Meet: share qua Meet, Teams                │
  │ [🔍 Tìm cửa sổ cần chiếu…                                        ]  │
  │  1  Claude - Google Chrome · chrome.exe   [Đang chiếu] [Ẩn][📌][+2] │
  └─────────────────────────────────────────────────────────────────────┘
  ```
  - Thêm nút `[● Quay]` (`Target::SwitcherOpenRecord`) cùng hàng với `HDMI` và `Meet`.
  - Khi đang quay, nút này đổi sang kiểu nhấn màu đỏ kèm đồng hồ gọn (vd `● 01:23`) để bấm vào mở tab Quay xem trạng thái hoặc dừng.
- **Tab `Quay video` (`SwitcherMode::Record`):**
  ```
  ┌─────────────────────────────────────────────────────────────────────┐
  │ [← Trình chiếu]   Quay cửa sổ                      [🎤 Mic: Tắt]   │
  │ Quay độc lập chất lượng gốc · chỉ thu tiếng cửa sổ được chọn        │
  │ [🔍 Tìm cửa sổ cần quay…                                         ]  │
  │  1  Claude - Google Chrome · chrome.exe             [Ẩn][📌][● Quay] │
  │  2  Book1 - Excel · EXCEL.EXE                       [Ẩn][📌][● Quay] │
  │ 🛡 Đã khóa riêng tư (6 cửa sổ ẩn khỏi phím số 1–9)          [Ẩn]   │
  │  🔒 Zalo (Zalo.exe)                                  [Mở khóa tạm]  │
  │ Enter: Quay ngay | Esc: Đóng                    Phím quay: Ctrl+Alt+V│
  └─────────────────────────────────────────────────────────────────────┘
  ```
  - Dùng chung ô tìm kiếm, thứ tự ghim (`pinned_windows`), sắp xếp theo app dùng gần nhất, nút `Ẩn`, và mục `Đã khóa riêng tư` + `Mở khóa tạm` với tab Trình chiếu.
  - Không có nút `+2` chia đôi; thay bằng nút `[● Quay]` (hoặc badge đỏ `Đang quay` + nút `[Dừng]` trên đúng dòng đang quay).
  - **Hành vi khi bấm chọn cửa sổ (click dòng / nút Quay / phím `1–9` / `Enter`):**
    - Nếu đang rảnh: bắt đầu quay ngay cửa sổ đó và đóng Quick Switcher. Nếu cửa sổ đang bị thu nhỏ (`IsIconic`), gọi `restore_window` trước khi chụp để WGC có khung hình đầu tiên.
    - Nếu đang quay đúng cửa sổ đó: bấm dòng hoặc nút `[Dừng]` sẽ dừng và lưu video.
    - *(Quyết định thiết kế)* Nếu đang quay cửa sổ A mà bấm chọn cửa sổ B: tự dừng và lưu file của A trước, ngay khi chốt xong sẽ bắt đầu quay B (người dùng không phải thao tác 2 lần).
  - Khi đang quay, dòng header của tab `Quay video` hiển thị chấm đỏ + tên cửa sổ + đồng hồ `MM:SS` và nút `[Dừng]`; công tắc `🎤 Mic` chuyển sang trạng thái khóa (chỉ đọc) trong lúc đang quay để tránh đổi cấu hình stream giữa chừng.
  - Chân trang có nút `Phím quay: Ctrl+Alt+V` bấm vào nhảy thẳng tới tab Phím tắt để đổi phím quay.

### 3.2 Thanh nổi gọn & Header cửa sổ mở rộng
- **Khi không quay (Idle):** thanh nổi và cửa sổ mở rộng **giữ nguyên 100% như hiện tại**, không thêm nút gây rối.
- **Khi đang quay / tự tạm ngưng riêng tư / đang lưu:** chèn thêm cụm điều khiển quay ngay trước vạch ngăn nút cửa sổ (ở cả thanh nổi gọn và header cửa sổ mở rộng):
  - **Đang quay:** chip `[● 03:25]` (chấm đỏ `critical`, bấm vào mở Quick Switcher ở tab Quay) + nút vuông `[■]` (biểu tượng Stop, tooltip `"Dừng quay · Ctrl+Alt+V"`).
  - **Tự tạm ngưng riêng tư:** chip biểu tượng khiên màu hổ phách (`caution`) + đồng hồ giữ nguyên thời lượng đã ghi + nút `[■]` Dừng (tooltip giải thích đang tạm ngưng vì quy tắc riêng tư).
  - **Đang lưu (`Finalizing`):** chip `"Đang lưu…"` (nút dừng vô hiệu hóa trong thời gian chờ chốt file, thường < 300 ms).
- **Sau khi lưu xong:** hiển thị đúng tại vị trí cụm quay (loại trừ lẫn nhau với trạng thái đang quay, nên giữ nguyên sự đồng nhất hàng điều khiển `pill_row` giữa thanh nổi gọn và header cửa sổ mở rộng, và không làm cửa sổ nhảy bề rộng bất ngờ) một nút ngắn hạn tự ẩn sau 8 giây (hoặc ẩn ngay khi bấm / bắt đầu quay mới):
  - Thanh nổi gọn: nút biểu tượng `[✓ 📁]` (~56 px, tooltip `"Đã lưu — mở thư mục"`).
  - Header cửa sổ mở rộng: nút `[✓ Mở thư mục]` (~110 px, gần bằng bề rộng cụm `[● 03:25] [■]`).
  - Bấm vào sẽ mở File Explorer chọn sẵn đúng file MP4 vừa ghi (`explorer.exe /select,"<đường dẫn>"`) và ẩn chip ngay lập tức.
- `sync_pill_size` tự kẹp thanh nổi trong work area của màn hình như hiện có nên thanh giãn thêm vẫn không tràn ra mép màn hình.

### 3.3 Cài đặt, Phím tắt & Khay hệ thống
- **Tab `Phím tắt`:** thêm hàng thứ 8 — `"Bật hoặc dừng quay video"` (`toggle_record`, mặc định `Ctrl+Alt+V`). Khi đang quay, bấm phím này sẽ dừng và lưu; khi đang rảnh, bấm phím này mở ngay Quick Switcher ở tab `Quay video`.
- **Tab `Cài đặt`:** thêm thẻ `"Thư mục lưu video"` hiển thị đường dẫn hiện tại (mặc định `Videos\ShareStage`), kèm nút `[Đổi]` (mở hộp thoại chọn thư mục chuẩn Windows `IFileOpenDialog` với `FOS_PICKFOLDERS`) và nút `[Mở]`.
- **Menu khay hệ thống (Tray):** thêm mục `"Quay cửa sổ…"` (khi rảnh) hoặc `"Dừng quay (03:25)"` (khi đang quay).

---

## 4. Kiến trúc hệ thống & ranh giới các crate

### 4.1 `crates/core-domain`
- **`config.rs`:**
  - Thêm `RecordingConfig` vào `AppConfig` với `#[serde(default)]` (tương thích ngược hoàn toàn với mọi `config.toml` cũ):
    - `output_dir: String` (chuỗi rỗng = dùng mặc định `%USERPROFILE%\Videos\ShareStage`)
    - `capture_app_audio: bool` (mặc định `true`)
    - `capture_mic: bool` (mặc định `false`)
    - `fps: u32` (mặc định `60`, kẹp trong `15..=60`)
  - Không thêm cờ `show_cursor` riêng lẻ cho bộ quay; thay vào đó bộ quay **tuân theo chính 2 công tắc con trỏ trong tab Riêng tư** (`stage.show_cursor_when_live` và `stage.smart_cursor_privacy`) để đồng nhất hành vi riêng tư.
  - Thêm `toggle_record: String` vào `HotkeysConfig` (mặc định `"Ctrl+Alt+V"`).
- **`record_state.rs` (mới — thuần logic, không phụ thuộc OS):**
  - `RecordTarget { hwnd: WindowId, process_name: String, title: String }`
  - `RecordState`:
    - `Idle`
    - `Recording { target: RecordTarget, output_path: PathBuf }`
    - `AutoPausedPrivacy { target: RecordTarget, rule_id: RuleId, rule_label: String, output_path: PathBuf }`
    - `Finalizing { output_path: PathBuf }`
  - `RecordMachine` quản lý chuyển trạng thái + danh sách `grants: Vec<TemporaryGrant>` độc lập với `StageMachine`:
    - Khi chọn quay cửa sổ bị chặn (chưa có grant): phát `PromptUnlockConfirm`.
    - **Chính sách tự tạm ngưng & tự ghi tiếp (khác biệt có chủ ý với Stage):**
      - Tôn trọng `privacy.auto_shield_on_title_change` (mặc định `true`): khi bật và tiêu đề đổi sang khớp quy tắc trong `Recording`, phát `SetRecorderGate { accepting: false }`, chuyển sang `AutoPausedPrivacy`.
      - **Luôn tự ghi tiếp** khi tiêu đề an toàn liên tục đủ `privacy.auto_resume_delay_ms` (mặc định `1500 ms`), **chủ động bỏ qua `privacy.auto_resume_after_shield`** (vốn mặc định `false` cho Stage vì Stage có nút `[Tiếp tục]` thủ công, còn bộ quay chủ ý không có nút Tạm dừng/Tiếp tục thủ công). Khi mở lại, phát `SetRecorderGate { accepting: true }` và quay về `Recording`.
    - Khi nhận `WindowClosed(hwnd)` hoặc `HideWindow(hwnd)` của cửa sổ đang quay: phát `StopRecorder`, chuyển sang `Finalizing`, thu hồi grant của `hwnd`.

### 4.2 `crates/record-mf` (crate mới trong workspace)
Chỉ dùng crate `windows 0.62` đã có sẵn (bật thêm `Win32_Media_MediaFoundation`, `Win32_Media_Audio`, `Win32_System_Com_StructuredStorage`, `Graphics_Capture`, `Win32_Graphics_Direct3D11`, `Win32_Graphics_Dxgi`, `Win32_System_WinRT`, `Win32_System_WinRT_Direct3D11`, `Win32_System_WinRT_Graphics_Capture`). Không kéo thêm dependency bên ngoài.

#### Pipeline luồng quay riêng (`recorder.rs`)
Chạy trên một thread chuyên biệt (`sharestage-recorder`, khởi tạo COM MTA + `MFStartup`), tách biệt hoàn toàn với Main STA thread và `GpuPipeline` của phần trình chiếu:

1. **Thiết bị GPU độc lập:** tạo `ID3D11Device` riêng (`D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT`, `SetMultithreadProtected(true)`) + `IMFDXGIDeviceManager` + `ID3D11VideoDevice` / `ID3D11VideoContext`.
2. **Phiên chụp WGC riêng & bảo vệ con trỏ riêng tư:** tạo `GraphicsCaptureItem` cho `target_hwnd` + `Direct3D11CaptureFramePool::CreateFreeThreaded` (`B8G8R8A8UIntNormalized`, 2 buffer), tắt viền vàng (`IsBorderRequired(false)` khi OS hỗ trợ). Con trỏ tuân theo `stage.show_cursor_when_live` và `stage.smart_cursor_privacy`: ngay trên luồng recorder, kiểm tra con trỏ mỗi ~33 ms bằng `win_platform::evaluate_cursor_visibility` (cập nhật động `SetIsCursorCaptureEnabled` khi trạng thái đổi, và nhận cập nhật cấu hình qua kênh điều khiển từ Main Thread), nên chuột rê qua cửa sổ riêng tư đè lên trên không bị quay vào video mà vẫn giữ Main Thread rảnh ở nhịp 250 ms.
3. **Khóa độ phân giải gốc & xử lý đổi kích thước:**
   - Kích thước khung MP4 khóa theo khung hình WGC đầu tiên: giữ nguyên pixel vật lý 1:1, làm tròn chẵn xuống (`w & !1`, `h & !1`, tối thiểu `64×64`), trần `3840×2160` (giữ đúng tỉ lệ) để tương thích H.264 Level 5.1/5.2 trên mọi GPU.
   - Nếu cửa sổ bị kéo đổi kích thước giữa chừng: căn vừa tỉ lệ (aspect-fit, nền đen gọn) vào đúng khung khóa ban đầu trước khi chuyển NV12 — video không bao giờ vỡ hay ngắt giữa chừng.
   - Nếu cửa sổ bị thu nhỏ (`IsIconic`) trong lúc quay: giữ nguyên khung hình an toàn cuối cùng (phát nhịp giữ khung ~4 fps khi có âm thanh chạy tiếp để đồng bộ tiếng và cho phép tua mượt), tiếp tục cập nhật khung mới ngay khi cửa sổ mở lại.
4. **Chuyển màu & mã hóa chất lượng gốc (GPU → fallback CPU):**
   - Chuyển `BGRA → NV12` ngay trên GPU bằng `ID3D11VideoProcessor` với không gian màu **BT.709** (`RGB full range → YCbCr BT.709 studio 16–235`), gắn đầy đủ metadata `MF_MT_YUV_MATRIX`, `MF_MT_VIDEO_PRIMARIES`, `MF_MT_TRANSFER_FUNCTION`, `MF_MT_VIDEO_NOMINAL_RANGE` để màu không bị nhạt/lệch khi phát trên Chrome, VLC, Windows Media Player, Teams.
   - `IMFSinkWriter` bật `MF_SINK_WRITER_D3D_MANAGER` + `MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS = 1`, `MF_LOW_LATENCY = 0` (ưu tiên độ nét chữ UI), `MF_TRANSCODE_CONTAINERTYPE = MFTranscodeContainerType_MPEG4`.
   - Video stream: `MFVideoFormat_H264`, `eAVEncH264VProfile_High`, nominal `60/1` fps (VFR theo mốc thời gian thực của khung hình WGC), bitrate cao tự chọn theo số pixel:
     - `≤ 1280×720`: `12 Mbps`
     - `≤ 1920×1080`: `20 Mbps`
     - `≤ 2560×1440`: `32 Mbps`
     - `> 2560×1440` (đến 4K): `45 Mbps`
   - Nếu GPU không có MFT H.264 phần cứng hoặc khởi tạo phần cứng lỗi: tự động hạ êm sang `IMFSinkWriter` phần mềm (chuyển BGRA→NV12 BT.709 trên CPU ở thread recorder).
5. **Âm thanh theo ứng dụng + Mic (`audio.rs`):**
   - **Tiếng của cửa sổ đang quay:** lấy PID cửa sổ qua `win_platform::get_window_pid` (có xử lý đặc biệt cho cửa sổ UWP `ApplicationFrameWindow` bằng cách tìm cửa sổ con `Windows.UI.Core.CoreWindow` để lấy đúng PID app). Kích hoạt WASAPI Process Loopback qua `ActivateAudioInterfaceAsync(VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, ...)` với `PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE` (thu được cả tiến trình con của Chrome/Edge/Electron/Teams). Nếu máy chạy Windows 10 cũ hơn bản 20348 chưa hỗ trợ API này, ghi cảnh báo nhẹ và tiếp tục quay không lỗi.
   - **Mic (khi `capture_mic = true`):** mở thiết bị thu mặc định (`eCapture` / `eConsole`) qua WASAPI shared mode.
   - **Trộn & mã hóa AAC:** cả hai nguồn đưa về Stereo 48 kHz (dùng `AUDCLIENT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLIENT_STREAMFLAGS_SRC_DEFAULT_QUALITY`, có bộ chuyển tần số dự phòng nếu cần), trộn mềm (`clamp [-1.0, 1.0]` sang `i16`) theo gói 20 ms (`960` mẫu), xuất vào stream thứ 2 của `IMFSinkWriter` (`MFAudioFormat_AAC`, `48 kHz`, `2 ch`, `192 kbps`). Nếu cả hai nguồn âm thanh đều tắt hoặc lỗi khởi tạo thì xuất MP4 chỉ có video.
6. **Cổng riêng tư fail-closed & mốc thời gian liền mạch (`RecordGate`):**
   - `Arc<RecordGate>` chứa cờ atomic `accepting` + bộ cộng dồn thời gian tạm ngưng `paused_offset_100ns`, dùng chung với `TitleWatchdog` trên Main Thread.
   - Ngay khi phát hiện tiêu đề nhạy cảm, Main Thread đóng `accepting = false` đồng bộ — thread recorder lập tức bỏ qua mọi khung hình WGC đến mới và ngưng đẩy gói audio.
   - Đồng hồ chính khởi tạo từ khung hình video đầu tiên; mọi mốc thời gian video & audio đều tính bằng `now_100ns - start_100ns - paused_offset_100ns` (đảm bảo đơn điệu tăng nghiêm ngặt, đồng bộ hình–tiếng và không có khoảng trống sau khi mở lại).
7. **Ghi file an toàn:**
   - File đang ghi có hậu tố tạm `.recording.mp4` (vd `2026-12-18 07-16 Excel.recording.mp4`); khi `Finalize()` thành công thì đổi tên nguyên tử sang `2026-12-18 07-16 Excel.mp4` (nếu trùng tên tự thêm ` (2)`, ` (3)`…).
   - Nếu dừng khi chưa có khung hình video nào (vd cửa sổ admin bị WGC từ chối `E_ACCESSDENIED`), tự xóa file tạm và báo lỗi rõ ràng.
   - Trên luồng chính: nhận thông báo hoàn tất / lỗi / cảnh báo âm thanh qua `WM_APP_RECORD_EVENT` gửi tới `ControllerWindow`.

### 4.3 `crates/win-platform` & `crates/app`
- **`win-platform`:** thêm `get_window_pid(id: WindowId) -> Option<u32>` (hỗ trợ cả UWP `ApplicationFrameWindow`) và helper mở hộp thoại chọn thư mục `pick_folder_dialog(owner: isize, initial: Option<&Path>) -> Option<PathBuf>`.
- **`app/src/runtime.rs`:**
  - Nối `RecordMachine` + `Option<ActiveRecorder>` độc lập với `self.stage` và `self.gpu`.
  - Bổ sung HWND đang quay vào `TrackedHwndFilter` và `TitleWatchdog` (kể cả khi `StageState` đang ở `Standby`) để sự kiện đổi tiêu đề, thu nhỏ, mở lại và đóng cửa sổ luôn được bắt tức thì.
  - Quản lý `pending_record_start` khi người dùng chuyển thẳng từ quay cửa sổ A sang B.
  - Khi nhận `ExitApp` hoặc `WM_ENDSESSION`: ra lệnh dừng và chờ `ActiveRecorder` gọi `Finalize()` xong (tối đa ~3 giây) trước khi đóng tiến trình để không bao giờ hỏng file MP4.
  - Cập nhật nhịp timer (250 ms là đủ cho đồng hồ `MM:SS` và watchdog vì toàn bộ nhịp 60 fps của bộ quay chạy trên thread riêng).

---

## 5. Các quyết định đã chốt & phần để người triển khai tự quyết

### Các quyết định thiết kế đã chọn sẵn (mời người dùng kiểm tra)
- **Phím tắt quay mặc định:** `Ctrl+Alt+V` (vì `Ctrl+Alt+R` đang dùng cho *Tiếp tục sau khi tự che*).
- **Codec mặc định:** H.264 High Profile + AAC 192 kbps trong container MP4 (tương thích 100% Windows, Zalo, Teams, điện thoại mà không đòi mua thêm gói HEVC).
- **Chọn cửa sổ mới khi đang quay:** tự dừng & lưu bản quay cũ rồi quay ngay cửa sổ mới.
- **Thông báo sau khi lưu:** dùng cùng một vị trí trong `pill_row` (thay thế cụm đang quay, tự ẩn sau 8 giây hoặc khi bấm): nút `[✓ 📁]` trên thanh nổi gọn / `[✓ Mở thư mục]` trên header mở rộng (giữ nguyên tính nhất quán `pill_row`, không làm cửa sổ nhảy cỡ lớn hay bật popup mới).
- **Cửa sổ thu nhỏ lúc quay:** giữ khung hình an toàn cuối cùng để đồng bộ với âm thanh, mở lại là quay tiếp.
- **Con trỏ chuột khi quay:** dùng chung 2 công tắc con trỏ trong tab *Riêng tư* (`Hiện con trỏ` và `Ẩn con trỏ trên cửa sổ riêng tư`), kiểm tra động trên luồng recorder để không lộ chuyển động chuột trên cửa sổ chat/mật khẩu đè phía trên.
- **Tự tạm ngưng & tự ghi tiếp:** tuân theo `privacy.auto_shield_on_title_change`, nhưng **luôn tự ghi tiếp** sau `privacy.auto_resume_delay_ms` (mặc định `1500 ms`) mà không bị chặn bởi `privacy.auto_resume_after_shield = false` của phần Trình chiếu.

### Phần để người triển khai tự quyết
- Tên hàm/struct nội bộ trong `crates/record-mf`, cách tổ chức submodule (`encoder.rs`, `video_proc.rs`, `audio.rs`, `wgc_source.rs`, `gate.rs`).
- Kích thước bộ đệm ring-buffer giữa luồng WASAPI và bộ trộn PCM.
- Kiểu icon glyph cụ thể từ `Segoe Fluent Icons` cho nút Quay, Dừng, Mic, Mở thư mục (miễn đúng chuẩn `SKILL-ui-windows-11.md`).

---

## 6. Chiến lược kiểm thử
- **`core-domain`:** unit test thuần cho `RecordMachine` (bắt đầu, chặn app riêng tư, tự tạm ngưng khi đổi tiêu đề khớp regex, tự mở lại sau trễ an toàn, dừng khi đóng/ẩn cửa sổ, độc lập với `StageMachine`) và tương thích ngược `config.toml`.
- **`record-mf`:**
  - Unit test thuần cho tính toán kích thước chẵn/trần 4K, bảng bitrate, đặt tên file tránh trùng & lọc ký tự cấm, bộ trộn PCM & `RecordGate` tính mốc thời gian liên tục qua nhiều lần tạm ngưng.
  - Integration test (`--features win-integration`): quay một cửa sổ tổng hợp Win32 trong ~1 giây ra file `.mp4` thật trong thư mục tạm, kiểm tra file > 0 byte, đọc lại bằng Media Foundation `IMFSourceReader` xác nhận có stream H.264 đúng độ phân giải chẵn, số khung hình > 0, và `Finalize()` sạch không rò rỉ COM/D3D11 warning.
- **`ui-hud`:** test model (chuyển tab `Present` ↔ `Record`, mic toggle, chọn quay, dừng, phím tắt `Ctrl+Alt+V`), test `layout` + `stress_layout` không chồng lấn ở DPI `1.0 / 1.25 / 1.75 / 2.0 / 3.0`, test 5 ngôn ngữ không có dấu `!`, và bổ sung ảnh kiểm tra vào `dump_png.rs`.
