# Tài Liệu Thiết Kế Kỹ Thuật: ShareStage

> **Lưu ý về tên gọi *(Đề xuất kỹ thuật / Engineering Call)*:** Tài liệu sử dụng tên tạm **`ShareStage`** (tên binary `sharestage.exe`) để tham chiếu nhất quán trong kiến trúc. Tên thương hiệu và tên file thực thi có thể đổi bất kỳ lúc nào mà không ảnh hưởng thiết kế lõi.

---

## 1. Thông tin tài liệu & Tổng quan (Metadata & Executive Summary)

| Thuộc tính | Giá trị |
| :--- | :--- |
| **Tên dự án** | ShareStage *(đề xuất)* |
| **Phiên bản tài liệu** | `v1.1` — Đã tích hợp chuẩn giao diện Windows 11 gốc (`SKILL-ui-windows-11.md`), chờ phê duyệt trước khi lập Implementation Plan |
| **Ngày lập** | `2026-12-15` |
| **Nền tảng mục tiêu** | Windows 10 (1903+, Build 18362+) & Windows 11 (`x86_64`); tối ưu đặc biệt cho Windows 11 22H2+ (Mica Alt, Acrylic, tắt viền vàng WGC) |
| **Ngôn ngữ & Stack** | **100% Rust** (`#![windows_subsystem = "windows"]`, không Electron, không WebView2, không Node/Python runtime, không kernel driver, không yêu cầu quyền Administrator) |
| **Chuẩn giao diện bắt buộc** | Tuân thủ đầy đủ `D:\Obsidian\Nam\SKILL-ui-windows-11.md` — Windows 11 gốc (Fluent / WinUI 3): Win32 tự vẽ (`tiny-skia` + `DirectWrite` + `DWM Mica Alt / Acrylic`), đồng bộ trực tiếp sáng/tối & màu nhấn theo Windows |
| **Phạm vi tài liệu** | Kiến trúc hệ thống, thiết kế chi tiết phân hệ, hợp đồng đa luồng, bảo mật riêng tư, thiết kế UI Windows 11 chi tiết, ma trận sự cố, kiểm thử & lộ trình phát hành |

### 1.1 Bối cảnh & Bài toán thực tế (Intent & The Why)
Người dùng thường xuyên tham gia họp trực tuyến qua **Microsoft Teams / Google Meet** và trình chiếu trực tiếp trong phòng họp qua **cáp HDMI** (chế độ màn hình mở rộng — Extend) đối mặt với ba nỗi đau lặp đi lặp lại:

1. **Đánh đổi giữa bảo mật và tốc độ trên máy chiếu HDMI:** Dùng chế độ **Duplicate (Mirror)** khiến toàn bộ màn hình chính — gồm tin nhắn Zalo, email, thông báo hệ thống, ghi chú cá nhân — bị phơi bày trước phòng họp. Chuyển sang chế độ **Extend** giúp tách biệt không gian riêng tư, nhưng mỗi lần cần mở hoặc đổi tài liệu giữa PowerPoint, Excel, trình duyệt, PDF lại phải kéo thả cửa sổ qua mép màn hình và dò tìm con trỏ chuột trên màn chiếu, chậm và dễ thao tác nhầm.
2. **Ma sát và rủi ro khi họp Microsoft Teams / Google Meet:** Nếu chia sẻ toàn màn hình thì dễ lộ thông tin cá nhân; nếu chia sẻ từng cửa sổ thì mỗi lần chuyển sang ứng dụng khác đều phải dừng chia sẻ rồi chọn lại cửa sổ mới.
3. **Thiếu lớp bảo vệ chủ động trước sơ suất con người:** Ngay cả khi chỉ chia sẻ một cửa sổ trình duyệt, thói quen bấm nhầm sang tab Gmail, Zalo Web, Messenger hoặc trang ngân hàng vẫn có thể làm lộ thông tin nhạy cảm trong tích tắc.

**Giải pháp lõi:** `ShareStage` tạo ra một **"Sân khấu chiếu ảo" (Live Mirror Stage)** chạy hoàn toàn bằng GPU zero-copy trên Windows, kết hợp giao diện điều khiển **Windows 11 gốc siêu gọn**. Người dùng làm việc hoàn toàn tự nhiên trên màn hình laptop (không bao giờ phải kéo cửa sổ sang màn chiếu), chọn 1 hoặc 2 cửa sổ muốn trình bày bằng 1 click hoặc phím tắt; ứng dụng trích xuất **riêng hình ảnh của cửa sổ đó** và phát đồng thời lên **máy chiếu HDMI** lẫn **1 cửa sổ Public Stage duy nhất** dành cho Teams / Google Meet.

### 1.2 Triết lý sản phẩm ("Tiện – Gọn – Thông minh") & Ngân sách hiệu năng (Non-Functional Budgets)

| Chỉ số (Metric) | Ngân sách mục tiêu (Target Budget) | Cách đo kiểm |
| :--- | :--- | :--- |
| **Khởi động nguội (Cold Start)** | `< 150 ms` đến khi Floating Pill & Tray sẵn sàng | Timestamp từ `main()` đến `WM_PAINT` đầu tiên |
| **RAM ở trạng thái nghỉ (Standby)** | `< 20 MB` Working Set | Windows Task Manager / `GetProcessMemoryInfo` |
| **RAM khi đang chiếu 1080p60 (1–2 cửa sổ)** | `< 60 MB` Working Set | Soak test 2 giờ liên tục |
| **Tải GPU (iGPU Intel Iris Xe / AMD Radeon)** | `< 3%` ở 1080p60; `0%` khi tĩnh (Standby / Frozen / Curtain) | Windows Performance Monitor (3D Engine) |
| **Độ trễ chuyển nguồn cửa sổ (Switch Latency)** | `< 50 ms` từ lúc bấm phím chọn đến frame đầu tiên lên Stage | Tracing span `switch_source` |
| **Độ trễ lá chắn riêng tư (Auto-Shield Latency)** | `< 16 ms` (chặn trước lần `Present` kế tiếp ở 60 Hz) | Benchmark `EVENT_OBJECT_NAMECHANGE` -> `AutoShielded` |
| **Kích thước phát hành (Binary Size)** | **`< 8 MB`** cho 1 file portable `sharestage.exe` duy nhất | Cargo release build (`lto = "thin"`, `tiny-skia` + `DirectWrite`) |
| **Kết nối mạng & Quyền riêng tư dữ liệu** | `0` kết nối mạng, `0` telemetry, `0` ảnh màn hình lưu ra đĩa | Static dependency audit & Firewall check |

---

## 2. Mục tiêu, Ngoài phạm vi & Điều tuyệt đối tránh (Goals, Non-Goals, Anti-Goals)

### 2.1 Mục tiêu — Phạm vi MVP `v1.0`
1. **Live Mirror Stage (1 cửa sổ & Chia đôi 2 cửa sổ):**
   - Chiếu 1 cửa sổ (`Single Focus`) tự động căn tỷ lệ gốc (letterbox/pillarbox sắc nét, không méo hình).
   - Chiếu song song 2 cửa sổ (`Split 2-Up`) với tỷ lệ chọn nhanh `50/50`, `60/40`, `40/60`.
2. **Đầu ra Dual-Sink độc lập:**
   - **HDMI Projector Sink:** Tự nhận màn hình mở rộng (non-primary), phủ toàn màn hình không viền (borderless fullscreen), tự xử lý cắm/rút nóng cáp HDMI.
   - **Teams / Google Meet Stage Sink:** Một cửa sổ chuẩn 16:9 dễ nhận diện để chọn share **một lần duy nhất** trên Teams hoặc Google Meet; tách biệt hoàn toàn với `HDMI Sink` nên rút cáp HDMI giữa buổi họp hybrid không làm rớt share online.
3. **Giao diện Windows 11 gốc ("Tiện – Gọn", tuân thủ `SKILL-ui-windows-11.md`):**
   - **Control Center / Cửa sổ Cài đặt (Mica Alt):** Nền `DWMSBT_TABBEDWINDOW` (fallback `DWMSBT_MAINWINDOW` -> `fallback_bg`), thanh tiêu đề tự vẽ không dùng `WS_SYSMENU`, thanh điều hướng kiểu Task Manager (`NavigationView` 280 px tự thu gọn 48 px khi `< 860 px`), `SettingsCard`, `ToggleSwitch`, đồng bộ tức thì chế độ sáng/tối và màu nhấn của Windows mà không cần mở lại app.
   - **Floating Control Pill (Acrylic):** Thanh nổi siêu gọn trên nền `DWMSBT_TRANSIENTWINDOW` bo góc 8 px, gắn `WDA_EXCLUDEFROMCAPTURE` để ẩn tuyệt đối khỏi Teams/Meet/máy chiếu; di chuột lên chấm trạng thái sẽ mở **Live PiP Preview Flyout (`240x135`)** ngay trên bề mặt Acrylic.
   - **Spotlight Quick Switcher (`Ctrl + Alt + Space`) & Hộp xác nhận (`ContentDialog`):** Popup Acrylic gõ lọc tức thì hoặc bấm số `1–9` để đổi cửa sổ; khi người dùng chủ động mở khóa tạm một cửa sổ riêng tư (ví dụ Zalo), hiển thị đúng hộp xác nhận `ContentDialog` chuẩn WinUI 3 (`smoke` backdrop, chân hộp cao 80 px, nút chính + "Huỷ", `Esc = Huỷ`).
   - **System Tray & Menu chuột phải Acrylic:** Menu popup tự vẽ kiểu WinDock (`DWMSBT_TRANSIENTWINDOW`, hàng 32 px, icon `Segoe Fluent Icons` 16 px, điều hướng bàn phím đầy đủ, tự kẹp trong vùng làm việc màn hình, không tô đỏ mục thoát/nguy hiểm).
4. **Bộ 3 tính năng bảo vệ riêng tư thông minh ("Thông minh"):**
   - **Freeze (`Ctrl + Alt + F`):** Đóng băng khung hình đang chiếu trên máy chiếu & Teams để người dùng thoải mái mở file, kiểm tra tin nhắn hoặc sửa tài liệu trên laptop.
   - **Privacy Curtain (`Ctrl + Alt + B`):** Che màn chiếu tức thì bằng màn chờ tối dịu chuyên nghiệp.
   - **Auto-Privacy Guard (Default-Deny + Blocklist + Title Watchdog):** Mặc định không chiếu gì khi khởi động; khóa sẵn các app/tab nhạy cảm phổ biến tại Việt Nam & doanh nghiệp (Zalo, Telegram, Messenger, Gmail, Outlook, Password Manager, Ngân hàng/OTP, Incognito/InPrivate); tự động kích hoạt lá chắn `AutoShielded` trong `< 16 ms` nếu tiêu đề cửa sổ đang chiếu đổi sang tab nhạy cảm.
5. **Smart Cursor Privacy:** Khi một cửa sổ riêng tư (ví dụ Zalo) nằm đè lên cửa sổ đang chiếu (ví dụ Chrome), WGC vốn không hiển thị cửa sổ Zalo, nhưng con trỏ chuột mặc định vẫn có thể "bay lơ lửng" trên nền Chrome. `ShareStage` tự động tắt capture con trỏ ngay khi chuột di chuyển sang cửa sổ riêng tư và bật lại khi chuột quay về cửa sổ đang chiếu.
6. **Chịu lỗi thực tế trên Windows:** Xử lý êm ái khi cửa sổ bị thu nhỏ (auto-freeze khung hình cuối thay vì màn đen), bị đóng đột ngột (chuyển về Curtain), thay đổi kích thước/DPI giữa laptop (`125–200%`) và máy chiếu (`100%`), hoặc reset driver GPU.

### 2.2 Hậu `v1.0` (Deferred — Có điểm mở rộng trong kiến trúc, chưa build ở `v1.0`)
- Con trỏ Laser / Spotlight shader (`Ctrl + Alt + L`) render trực tiếp trên pixel shader của Stage.
- Smart Titlebar / Bookmark-bar Cropper (cắt bỏ thanh tab & bookmark trình duyệt theo profile từng app).
- Scene Presets (lưu nhanh các bộ cửa sổ theo từng loại cuộc họp, ví dụ "Họp khách hàng", "Demo kỹ thuật").
- Điều khiển định tuyến hoặc tắt tiếng âm thanh hệ thống nhanh.

### 2.3 Ngoài phạm vi (Non-Goals)
- Không xây dựng phần mềm quay phim, livestream đa lớp hay studio phát sóng như OBS Studio.
- Không truyền hình ảnh qua mạng LAN/Wi-Fi hay thay thế Miracast/AirPlay.
- Không hỗ trợ macOS / Linux trong phiên bản `v1.0` (tập trung khai thác sâu WinRT WGC + Direct3D 11 + Win32/DWM/DirectWrite trên Windows).
- Không viết Virtual Camera driver hay Virtual Display driver (tránh yêu cầu quyền Administrator/UAC và rủi ro ký driver kernel).
- Không can thiệp hay vượt cơ chế bảo vệ bản quyền DRM (Netflix, trình phát có Protected Media Path).

### 2.4 Điều tuyệt đối tránh (Anti-Goals)
Sản phẩm bị coi là **thất bại** ngay cả khi biên dịch và chạy không lỗi nếu vi phạm bất kỳ điều nào sau đây:
1. **Lộ khung hình nhạy cảm do lỗi thiết kế (Fail-Closed):** Tuyệt đối không lộ dù chỉ 1 khung hình đối với các trường hợp do `ShareStage` kiểm soát (Default-Deny, Static Blocklist, chuyển nguồn, lỗi/panic). Với tình huống người dùng đổi tab ngay trong cùng cửa sổ trình duyệt đang chiếu *(Đề xuất kỹ thuật)*: do giới hạn hệ điều hành khi Chromium/Edge có thể vẽ tab mới trước `1–2` khung hình (`16–33 ms`) rồi mới phát `EVENT_OBJECT_NAMECHANGE`, hệ thống bảo đảm cắt màn hình trong `< 16 ms` kể từ thời điểm nhận sự kiện đổi tiêu đề mà không thêm độ trễ giả lập vào pipeline (khuyến nghị bấm `Freeze` trước khi đổi sang tab nhạy cảm trong cùng cửa sổ trình duyệt, hoặc tách cửa sổ trình duyệt riêng).
2. **Yêu cầu quyền Admin hoặc cài đặt rườm rà:** Người dùng công ty thường không có quyền Administrator trên máy tính làm việc; app phải chạy tốt với `asInvoker`.
3. **Làm rớt phiên chia sẻ Teams / Google Meet:** Cắm/rút dây HDMI hoặc thu nhỏ/đóng cửa sổ nguồn tuyệt đối không được làm cửa sổ Stage biến mất hay crash.
4. **Rò rỉ thông tin riêng tư qua file log:** Không bao giờ ghi tiêu đề cửa sổ nhạy cảm dạng văn bản rõ (plaintext) xuống ổ cứng.
5. **Vi phạm kỷ luật giao diện Windows 11 (`SKILL-ui-windows-11.md`):**
   - Không bao giờ làm chớp cửa sổ console đen từ ứng dụng có giao diện.
   - Không bao giờ để giao diện báo "đã bật/đã xong" trước khi thao tác thật hoàn tất (tránh lỗi "công tắc nháy").
   - Không bao giờ thay đổi theme Windows của người dùng để kiểm thử chế độ sáng/tối — luôn xuất ảnh PNG bằng bộ màu kia trong test tự động.

---

## 3. Các phương án kiến trúc đã đánh giá & Các quyết định kỹ thuật (Approaches & ADRs)

### 3.1 ADR-001: Cơ chế quản lý & chia sẻ cửa sổ lõi *(Đã chốt với người dùng)*

| Tiêu chí | Phương án 1: Live Mirror Stage (WGC + D3D11 Zero-Copy) | Phương án 2: Smart Extend Teleport (Win32 Move + DWM) | Phương án 3: Hybrid (Live Mirror + Push cửa sổ thật) |
| :--- | :--- | :--- | :--- |
| **Cách hoạt động** | Chiếu bản sao GPU trực tiếp của 1–2 cửa sổ lên HDMI Extend và cửa sổ Teams Stage; cửa sổ thật vẫn nằm trên laptop | Dịch chuyển cửa sổ thật sang màn HDMI Extend bằng Win32 API + khung preview nhỏ trên laptop | Mặc định chạy Phương án 1 + thêm chế độ đẩy cửa sổ thật sang HDMI cho PowerPoint gốc / DRM |
| **Kéo cửa sổ / Tìm chuột trên màn chiếu** | **Không bao giờ** — thao tác 100% trên laptop | Chuột vẫn phải chạy sang màn chiếu khi cuộn/bấm | Không cần cho 90% tác vụ; vẫn phát sinh ở chế độ đẩy cửa sổ thật |
| **Họp Teams / Meet khi không cắm HDMI** | **Hoạt động trọn vẹn** (1 cửa sổ Stage đổi nhiều app mượt) | **Không giải quyết được** | Hoạt động trọn vẹn |
| **Freeze & Auto-Privacy Watchdog** | **Hỗ trợ tự nhiên, chính xác tuyệt đối** | Không thể làm Freeze | Hỗ trợ ở chế độ Mirror; mất bảo vệ ở chế độ Push thật |
| **Độ phức tạp & Độ ổn định đa DPI** | **Gọn, ổn định cao** — chỉ quản lý 2 cửa sổ đầu ra cố định | Trung bình — hay lệch DPI/tọa độ khi thu hồi cửa sổ | Cao — phải lưu/khôi phục trạng thái, tọa độ & DPI của cửa sổ ứng dụng bên thứ 3 |
| **Giới hạn** | Tốn ~1–3% iGPU; nội dung DRM hiện màn đen | Không có Freeze; trải nghiệm kém khi chỉ có 1 màn hình | Tăng diện tích bề mặt lỗi khi rút nóng HDMI |

**Quyết định:** Chọn **Phương án 1 — Live Mirror Stage** vì đáp ứng trọn vẹn triết lý **tiện – gọn – thông minh**, thống nhất cả **máy chiếu phòng họp HDMI** lẫn **Microsoft Teams / Google Meet** trong một pipeline duy nhất, và mở khóa toàn bộ lớp bảo vệ riêng tư chủ động.

### 3.2 ADR-003: Stack & Kiến trúc Giao diện — Win32 tự vẽ chuẩn Windows 11 *(Đã chốt theo yêu cầu người dùng)*

Tuân thủ trọn vẹn tài liệu `D:\Obsidian\Nam\SKILL-ui-windows-11.md` (đã kiểm chứng thực tế trên hai dự án Rust `OffTab Setup` và `WinDock`), toàn bộ lớp giao diện điều khiển (`crates/ui-hud`) sử dụng kiến trúc **Win32 tự vẽ với `tiny-skia` + `DirectWrite` + `DWM Mica Alt / Acrylic`**, tách riêng khỏi pipeline video 60fps:

- **Vì sao vượt trội so với framework GUI bên thứ ba:**
  1. **Trông đúng 100% ứng dụng gốc Microsoft Windows 11:** Đúng token màu WinUI 3 (cả sáng và tối), đúng màu nhấn lấy từ Windows Registry, nền Mica Alt & Acrylic thật của DWM, phông `Segoe UI Variable` + icon `Segoe Fluent Icons` qua `DirectWrite`.
  2. **Siêu nhẹ & không phụ thuộc runtime:** Giữ tổng dung lượng toàn ứng dụng `< 8 MB` cho 1 file `.exe` duy nhất, khởi động tức thì `< 150 ms`.
  3. **Kiến trúc kiểm thử thuần (`model.rs -> layout.rs -> paint.rs`):** Tách hoàn toàn trạng thái, hình học và vẽ ra khỏi Win32 -> test được mọi luồng bàn phím/chuột/DPI và xuất ảnh PNG **cả hai chế độ sáng/tối** trong `cargo test` mà không cần mở cửa sổ hay đổi theme Windows.
- **Cầu nối Live PiP Preview giữa `render-d3d11` và `ui-hud` *(Đề xuất kỹ thuật / Engineering Call)*:**
  - Thay vì lồng cửa sổ con `HWND` D3D11 vào bên trong bề mặt Acrylic/Mica (dễ gặp lỗi airspace, mất bo góc và không thể test PNG headless), `render-d3d11` duy trì một RenderTarget thu nhỏ **`pip_rt` (`240x135` BGRA8)** và cặp texture staging luân phiên (`D3D11_USAGE_STAGING`, `129 KB`).
  - **Chỉ khi** Live PiP Flyout hoặc thẻ xem trước trên tab `Trình chiếu` đang mở, Compositor mới chạy 1 pass vẽ thu nhỏ trực tiếp từ texture nguồn/đóng băng xuống `pip_rt` (giới hạn `15–20 fps`, tương đương `< 2.5 MB/s`), đọc bất đồng bộ không chặn (`D3D11_MAP_READ` + `D3D11_MAP_FLAG_DO_NOT_WAIT`) và truyền slice RGBA sang `paint.rs`.
  - Khi PiP đóng, pass này tắt hoàn toàn (`0%` chi phí). Nhờ đó `paint.rs` vẫn 100% thuần `tiny-skia`, bo góc 6 px sắc nét, vẽ nhãn trạng thái chồng lên preview mượt trên nền Acrylic/Mica, và dùng ảnh mock `240x135` trong bộ test xuất PNG sáng/tối.

### 3.3 Các quyết định kỹ thuật đề xuất khác *(Engineering Calls — mời bạn rà soát khi duyệt)*

- **ADR-002 — Backend Video Pipeline: Native Direct3D 11 (`windows` crate `0.61+`) thay vì `wgpu`**
  - *Lý do:* Windows Graphics Capture (`Direct3D11CaptureFramePool`) xuất trực tiếp `ID3D11Texture2D`. Dùng trực tiếp một `ID3D11Device` riêng cho pipeline capture & Stage Compositor đạt **100% GPU zero-copy** (không copy về RAM cho luồng 60fps, không phải qua lớp interop DXGI Shared Handle phức tạp của `wgpu`) và tách biệt sạch sẽ khỏi lớp UI `tiny-skia`.
- **ADR-004 — Kiến trúc Đầu ra Dual-Sink kết xuất trực tiếp theo độ phân giải gốc (`Per-Sink Direct Composition`) *(Đề xuất kỹ thuật)*:**
  - *Lý do:* Thay vì vẽ qua một RenderTarget trung gian cố định `1920x1080` (vốn giới hạn máy chiếu 4K xuống 1080p và gây viền đen 4 cạnh / windowboxing khi chiếu cửa sổ `16:10` hoặc `4:3` lên máy chiếu `16:10` / `4:3`), Compositor giữ texture nguồn trực tiếp (`slot_a_tex`, `slot_b_tex`) cùng cặp snapshot đóng băng độc lập từng slot (`freeze_tex_a`, `freeze_tex_b`), rồi chạy pixel shader HLSL siêu nhẹ (`< 0.1 ms`/sink) **vẽ thẳng lên backbuffer ở đúng độ phân giải và tỷ lệ gốc** của từng Sink độc lập (`HdmiSink`, `TeamsStageSink`, và `pip_rt` khi mở). Cách này vừa tiết kiệm ~8 MB VRAM trung gian, vừa hỗ trợ máy chiếu 4K / 16:10 / 4:3 sắc nét tối đa, vừa bảo đảm rút nóng cáp HDMI chỉ tháo `HdmiSink` mà không ảnh hưởng `TeamsStageSink`.
- **ADR-005 — Chính sách phục hồi sau `AutoShielded`: Fail-Safe yêu cầu xác nhận thủ công mặc định**
  - *Lý do:* Khi Title Watchdog tự che màn hình vì phát hiện tab nhạy cảm (ví dụ lỡ bấm sang Gmail), hệ thống **giữ màn che** và hiện thông báo cục bộ trên Floating Pill cho đến khi người dùng bấm **"Tiếp tục chiếu"** hoặc `Ctrl + Alt + R`. Tránh chớp nháy hoặc lộ lại quá sớm khi người dùng vẫn đang chuyển tab. (Có tùy chọn bật "Tự mở lại sau 1.5 giây khi rời tab nhạy cảm" trong Cài đặt).
- **ADR-006 — An toàn khi gặp lỗi nghiêm trọng (`panic = "unwind"` + Panic Curtain Hook)**
  - *Lý do:* Thay vì `panic = "abort"` có thể làm màn chiếu treo ở khung hình cuối, bản release giữ `panic = "unwind"` kèm custom panic hook: lập tức ẩn/xóa đen `HdmiSink` và `TeamsStageSink`, ghi log đã lọc PII rồi mới thoát.

---

## 4. Kiến trúc hệ thống & Tổ chức Cargo Workspace

### 4.1 Sơ đồ kiến trúc tổng thể

```mermaid
flowchart TD
    subgraph OS["Windows 10/11 OS & Desktop"]
        Apps["Cửa sổ ứng dụng (Chrome, Excel, PDF, PowerPoint)"]
        WinEv["WinEvent Hook, WM_DISPLAYCHANGE, WM_SETTINGCHANGE"]
        Input["Global Hotkeys & System Tray (Shell_NotifyIconW)"]
    end

    subgraph Platform["Platform & Capture Layer"]
        WinPlat["crates/win-platform (Window Enum, Monitor, WinEvent, WDA, Registry)"]
        WGC["crates/capture-wgc (WGC FreeThreaded Pool, Slot A & B)"]
    end

    subgraph Core["Core Logic Layer (OS-Independent)"]
        Domain["crates/core-domain (Stage State Machine, Privacy Engine, Layout Math, Config)"]
    end

    subgraph Video["Direct3D 11 Video Pipeline (1 ID3D11Device, Zero-Copy 60fps)"]
        Comp["crates/render-d3d11 (HLSL Per-Sink Compositor + freeze_tex_a/b)"]
        HdmiSink["HDMI Projector Sink (Native Res Borderless SwapChain)"]
        TeamsSink["Teams/Meet Stage Sink (Persistent 16:9 SwapChain)"]
    end

    subgraph UI["Windows 11 Native UI Layer (tiny-skia + DirectWrite + DWM, WDA_EXCLUDEFROMCAPTURE)"]
        Hud["crates/ui-hud (model -> layout -> paint: Mica Alt Control Center, Acrylic Pill, Switcher, Tray Menu)"]
    end

    Apps -->|"DWM Surface (GPU)"| WGC
    WinEv --> WinPlat
    Input --> Hud
    WinPlat -->|"Metadata, Title Change, Cursor Window, Display, Theme"| Domain
    WinPlat -.->|"Light/Dark & Accent Registry"| Hud
    Hud -->|"User Commands (Switch, Freeze, Curtain, Split)"| Domain
    Domain -->|"State & Privacy Gate"| WGC
    Domain -->|"Render Plan & Layout Rects"| Comp
    WGC -->|"ID3D11Texture2D Zero-Copy"| Comp
    Comp -->|"Direct HLSL Pass < 0.1ms"| HdmiSink
    Comp -->|"Direct HLSL Pass < 0.1ms"| TeamsSink
    Comp -.->|"On-demand 240x135 PiP RGBA (15-20fps chỉ khi mở)"| Hud
```

### 4.2 Cấu trúc Cargo Workspace (Modular Monolith)

Phụ thuộc giữa các crate đi theo một chiều nghiêm ngặt (không phụ thuộc vòng), tách biệt hoàn toàn logic nghiệp vụ và logic giao diện khỏi Win32/GPU để đảm bảo kiểm thử tự động toàn diện:

```text
ShareScreen/
├── Cargo.toml                  # Workspace manifest + release profile
├── docs/
│   ├── superpowers/specs/      # Tài liệu thiết kế kỹ thuật
│   └── kiem-thu/               # Bảng kiểm thử thực tế (đạt/không & hạng mục chưa thử)
└── crates/
    ├── core-domain/            # Pure Rust (0 Win32/GPU): State Machine, Privacy Rules, Layout Math, Config
    ├── win-platform/           # Win32 adapters: EnumWindows, Monitor/HDMI, WinEventHook, Icons, Registry, Mutex, WDA
    ├── capture-wgc/            # WinRT WGC session manager (Slot A & Slot B), dynamic border/cursor control
    ├── render-d3d11/           # ID3D11Device, HLSL per-sink shaders, freeze_tex_a/b, pip_rt, HdmiSink, TeamsStageSink
    ├── ui-hud/                 # Chuẩn SKILL-ui-windows-11.md: Win32 tự vẽ (tiny-skia + DirectWrite + DWM)
    │   └── src/
    │       ├── model.rs        # Trạng thái UI thuần & luật: UiEvent -> Vec<UiCommand> (0 Win32)
    │       ├── layout.rs       # Hình học thuần: (model, scale) -> Vec<(Target, Rect)>, hit-test (0 Win32)
    │       ├── paint.rs        # Vẽ thuần tiny-skia: (model, rects, hover, pressed, palette, accent, pip, scale) -> Pixmap
    │       ├── theme.rs        # Token WinUI 3 sáng/tối + đọc AppsUseLightTheme & AccentPalette + test tương phản
    │       ├── text.rs         # DirectWrite: đo, ngắt dòng theo từ, cắt "…" nhị phân, Segoe UI Variable & Fluent Icons
    │       ├── gfx.rs          # tiny-skia helpers + DIB 32-bit (clear alpha 0, swap R<->B) + DWM Mica Alt / Acrylic
    │       ├── window.rs       # Win32 mỏng: custom titlebar (không WS_SYSMENU), DPI, focus, hotkeys, message pump
    │       ├── menu.rs         # Menu chuột phải / flyout Acrylic kiểu WinDock (32px rows, phím mũi tên/Esc)
    │       └── strings.rs      # Tập trung toàn bộ chuỗi tiếng Việt chuẩn Windows (ngắn, không chấm than)
    └── app/                    # Binary entrypoint (sharestage.exe), DI wiring, Manifest, Panic Hook, PII Logging
```

| Crate nội bộ | Phụ thuộc nội bộ | Trách nhiệm chính & Ranh giới |
| :--- | :--- | :--- |
| `core-domain` | *(Không)* | State machine 6 trạng thái, bộ lọc riêng tư (process + Unicode NFC regex), tính toán hình chữ nhật letterbox/split, schema `config.toml`, enum `Command` / `Event`. |
| `win-platform` | `core-domain` | Liệt kê cửa sổ sạch (loại bỏ `DWMWA_CLOAKED`, `WS_EX_TOOLWINDOW`, cửa sổ 0x0 và chính các `HWND` của `ShareStage`), đọc `QueryFullProcessImageNameW`, trích xuất icon RGBA, `EnumDisplayMonitors`, `SetWinEventHook`, đọc Registry sáng/tối & màu nhấn, `SetWindowDisplayAffinity`, single-instance Mutex `Local\ShareStage.UI`. |
| `capture-wgc` | `core-domain`, `win-platform` | Tạo `GraphicsCaptureItem` từ `HWND` qua `IGraphicsCaptureItemInterop`, quản lý `Direct3D11CaptureFramePool::CreateFreeThreaded` (2 buffers), bắt `ContentSize` thay đổi để `Recreate` pool, điều khiển `SetIsBorderRequired(false)` và `SetIsCursorCaptureEnabled`, chuyển giao texture mới nhất cho Compositor. |
| `render-d3d11` | `core-domain` | Khởi tạo `ID3D11Device` (`D3D11_CREATE_DEVICE_BGRA_SUPPORT`), xử lý `DXGI_ERROR_DEVICE_REMOVED`, biên dịch/nạp HLSL shaders, sao chép `freeze_tex_a` / `freeze_tex_b`, kết xuất trực tiếp theo độ phân giải gốc ra `HdmiSink` & `TeamsStageSink` (`DXGI_SWAP_EFFECT_FLIP_DISCARD`), và vẽ thu nhỏ on-demand `pip_rt (240x135)`. |
| `ui-hud` | `core-domain`, `win-platform` | Toàn bộ 4 bề mặt giao diện Windows 11 gốc (Mica Alt Control Center, Acrylic Floating Pill + PiP Flyout, Acrylic Quick Switcher + `ContentDialog`, Acrylic Tray Menu), quản lý `global-hotkey` và biểu tượng System Tray (`Shell_NotifyIconW`). Không phụ thuộc trực tiếp vào Direct3D 11 — chỉ nhận dữ liệu trạng thái & slice RGBA `240x135` tùy chọn. |
| `app` | Toàn bộ 5 crate trên | `#![windows_subsystem = "windows"]`, khởi tạo `tracing` có bộ lọc PII, cài custom panic hook, kết nối vòng lặp sự kiện giữa `ui-hud`, `core-domain`, `capture-wgc` và `render-d3d11`, build script `winresource` nhúng icon & manifest (`PerMonitorV2`, Common-Controls 6, `asInvoker`, UTF-8). |

### 4.3 Danh mục Crates bên thứ ba cốt lõi

| Crate | Phiên bản mục tiêu | Vai trò |
| :--- | :--- | :--- |
| `windows` | `0.61+` | Binding chính thức của Microsoft: `Graphics_Capture`, `Win32_Graphics_Direct3D11`, `Win32_Graphics_Dxgi`, `Win32_Graphics_DirectWrite`, `Win32_Graphics_Dwm`, `Win32_Graphics_Gdi`, `Win32_UI_WindowsAndMessaging`, `Win32_UI_Shell`, `Win32_System_Registry`, `Win32_Foundation`. |
| `tiny-skia` | `0.11+` | Rasterizer 2D thuần Rust siêu nhẹ để vẽ toàn bộ thành phần UI Win11 (thẻ, nút, công tắc, bo góc, viền 1 px `+0.5 px`, khung PiP) vào Pixmap RGBA thuần. |
| `global-hotkey` | `0.6+` | Đăng ký phím tắt toàn cục trên luồng Win32 message loop. |
| `serde` & `toml` | `1.x` / `0.8+` | Đọc/ghi cấu hình người dùng tại `%APPDATA%\ShareStage\config.toml`. |
| `directories` | `5.x` / `6.x` | Truy xuất chuẩn đường dẫn `AppData\Roaming` và `AppData\Local` trên Windows. |
| `regex` & `unicode-normalization` | `1.x` / `0.1+` | Biên dịch luật lọc tiêu đề nhạy cảm, chuẩn hóa Unicode NFC cho tiếng Việt có dấu. |
| `crossbeam-channel` & `parking_lot` | `0.5+` / `0.12+` | Hàng đợi bounded không khóa (lock-free) và Mutex hiệu năng cao giữa các luồng. |
| `tracing`, `tracing-subscriber`, `tracing-appender` | `0.1+` / `0.3+` / `0.2+` | Structured logging xoay vòng có tầng che giấu PII. |
| `sha2` | `0.10+` | Băm rút gọn `title_hash` (8 ký tự hex) cho log chẩn đoán mà không lưu tiêu đề thật. |
| `thiserror` | `2.x` | Định nghĩa lỗi có cấu trúc cho từng crate. |
| `winresource` *(build-dep)* | `0.1+` | Nhúng icon ứng dụng và Windows Manifest (`PerMonitorV2`, Common-Controls 6, `asInvoker`, UTF-8) vào file `.exe`. |
| `png` *(dev-dep cho `ui-hud`)* | `0.17+` | Xuất ảnh chụp PNG sáng/tối của mọi màn hình trong test tự động `dump_png`. |

---

## 5. Luồng dữ liệu, Mô hình đa luồng & Hợp đồng đồng bộ (Threading & Concurrency)

### 5.1 Biểu đồ tuần tự: Pipeline Zero-Copy & Cắt màn hình `< 16 ms`

```mermaid
sequenceDiagram
    participant WGC as "WGC Thread (WinRT MTA)"
    participant Slot as "LatestFrameSlot (Atomic/TryLock)"
    participant WinEv as "WinEvent Hook (Main Thread)"
    participant Core as "Core State Machine"
    participant GPU as "D3D11 Compositor (Main Thread)"
    participant Out as "HDMI & Teams Sinks"
    participant UI as "Win11 UI (tiny-skia, Main Thread)"

    Note over WGC,UI: Luồng A — Cập nhật khung hình Live Zero-Copy bình thường
    WGC->>WGC: FrameArrived -> Lấy ID3D11Texture2D từ Direct3D11CaptureFrame
    WGC->>Slot: Kiểm tra AtomicGate == AcceptingFrames?
    alt Gate mở (Live)
        WGC->>Slot: Trao đổi con trỏ ID3D11Texture2D mới nhất (giữ ref COM, không gọi DeviceContext)
        WGC->>GPU: PostMessageW(WM_APP_FRAME_READY)
        GPU->>Slot: Lấy texture mới nhất -> Vẽ thẳng bằng HLSL lên backbuffer từng Sink
        GPU->>Out: Present HdmiSink & TeamsStageSink ở đúng độ phân giải gốc
        opt PiP Flyout đang mở (15-20fps)
            GPU->>UI: Vẽ thu nhỏ pip_rt (240x135) non-blocking -> InvalidateRect(PiP)
        end
    else Gate đóng (Frozen / Curtain / AutoShielded)
        WGC->>WGC: Hủy frame ngay lập tức (0 GPU work)
    end

    Note over WinEv,UI: Luồng B — Watchdog phát hiện người dùng đổi sang tab nhạy cảm (< 16 ms)
    WinEv->>Core: EVENT_OBJECT_NAMECHANGE(hwnd, "Inbox - Gmail - Chrome")
    Core->>Core: So khớp PrivacyRuleEngine (Unicode NFC + Regex) -> KHỚP!
    Core->>Slot: Đặt AtomicGate = Blocked (Ordering::SeqCst)
    Core->>Core: Chuyển trạng thái -> AutoShielded(reason = "Gmail")
    Core->>GPU: Yêu cầu Render Curtain ngay lập tức
    GPU->>Out: Present màn hình che (trước khung hình VSync kế tiếp)
    Core->>UI: Cập nhật Floating Pill (huy hiệu trạng thái + nút Tiếp tục cục bộ)
```

### 5.2 Phân rã luồng & Quyền sở hữu tài nguyên (Thread Ownership Matrix)

| Nhóm luồng | Mô hình COM | Tài nguyên sở hữu độc quyền | Nguyên tắc hoạt động |
| :--- | :--- | :--- | :--- |
| **1. Main Thread** *(UI + Compositor)* | Win32 STA (`CoInitializeEx(COINIT_APARTMENTTHREADED)`) | Tất cả `HWND` (Control Center, Pill, Switcher, PiP, Tray Menu, HdmiSink, TeamsStageSink), `tiny-skia` 32-bit DIB buffers, DirectWrite factory, DWM backdrop/dark attributes, `GlobalHotKeyManager`, `SetWinEventHook`, **`ID3D11DeviceContext`** (Immediate Context), và mọi `IDXGISwapChain1::Present` | Vòng lặp `GetMessageW` hoàn toàn **event-driven**: chỉ render D3D11 khi có `WM_APP_FRAME_READY` hoặc đổi trạng thái; chỉ vẽ lại `tiny-skia` + `BitBlt` khi `WM_PAINT` kích hoạt (hover, click, đổi state, đổi DPI, `WM_SETTINGCHANGE`, `WM_DWMCOLORIZATIONCOLORCHANGED`, hoặc PiP 15–20fps). Ở trạng thái tĩnh tiêu thụ `0%` GPU & CPU. |
| **2. WGC Capture Threads** *(Tối đa 2 phiên)* | WinRT MTA (`CreateFreeThreaded`) | `GraphicsCaptureSession`, `Direct3D11CaptureFramePool` (Slot A & Slot B) | **Không bao giờ gọi `ID3D11DeviceContext` từ luồng WGC.** Khi `FrameArrived` chạy, chỉ kiểm tra `AtomicU8` gate; nếu đang Live thì trích `ID3D11Texture2D` từ `IDirect3DDxgiInterfaceAccess`, đẩy vào `LatestFrameSlot` (giữ 1 frame mới nhất, tự drop frame cũ nếu Main chưa kịp vẽ) và gọi `PostMessageW(main_hwnd, WM_APP_FRAME_READY, slot_id, 0)`. |
| **3. Background Worker Thread** | Non-UI Worker | Ghi/đọc `config.toml` (atomic write), cập nhật Registry khởi động cùng Windows (`HKCU\...\Run`), trích xuất icon cửa sổ (`SHGetFileInfoW`), nạp tên tiến trình | Nhận `WorkerJob` qua bounded `crossbeam-channel`, trả `WorkerResult` qua hàng đợi + `PostMessageW(main_hwnd, WM_APP_WORKER_DONE, 0, 0)`. Luồng giao diện không bao giờ bị chặn vì I/O hay Registry. |

### 5.3 Quy tắc chống Deadlock & Kỷ luật Trạng thái UI ("Chống công tắc nháy")
1. **Single-Owner Immediate Context:** Dù bật `ID3D11Multithread::SetMultithreadProtected(true)` làm lưới an toàn nội bộ với WGC runtime, mọi lệnh `ID3D11DeviceContext` của ứng dụng đều tập trung **duy nhất trên Main Thread** — không có tranh chấp khóa GPU.
2. **Không giữ lock qua lời gọi hệ điều hành:** Tuyệt đối không giữ `parking_lot::Mutex` khi gọi `SendMessageW`, `IDXGISwapChain1::Present`, hay các phương thức WinRT `GraphicsCaptureSession`.
3. **Chống lỗi "công tắc nháy" (theo `SKILL-ui-windows-11.md` §2, §11, §14):**
   - Mọi thao tác bất đồng bộ trên UI (ví dụ gạt công tắc `Khởi động cùng Windows`, lưu cấu hình, áp dụng phím tắt hoặc gắn/tháo Sink) đưa `model.rs` vào trạng thái `"đang áp dụng"` đối với mục đó (vô hiệu hóa click/phím lặp và chặn `WM_CLOSE` nếu đang ghi cấu hình quan trọng; nút thu nhỏ vẫn hoạt động).
   - Giao diện **chỉ cập nhật công tắc sang trạng thái mới sau khi luồng phụ hoàn tất và đọc lại trạng thái thật**.
   - Mỗi khi cửa sổ nhận `WM_ACTIVATE`, `model.rs` yêu cầu đọc lại trạng thái thật (ví dụ trạng thái HDMI, phím tắt, Registry khởi động cùng Windows) phòng trường hợp người dùng đã đổi từ nơi khác.

---

## 6. Thiết kế chi tiết từng phân hệ (Detailed Subsystem Design)

### 6.1 Stage State Machine (`crates/core-domain`)

```mermaid
stateDiagram-v2
    [*] --> Standby: Khởi động ứng dụng (Default Deny)

    Standby --> LiveSingle: Chọn 1 cửa sổ an toàn
    Standby --> Curtain: Bật Privacy Curtain (Ctrl+Alt+B)

    LiveSingle --> LiveSingle: Đổi sang cửa sổ an toàn khác
    LiveSingle --> LiveSplit: Thêm cửa sổ thứ 2 (Split)
    LiveSingle --> Frozen: Freeze (Ctrl+Alt+F) / Cửa sổ bị thu nhỏ
    LiveSingle --> Curtain: Bật Curtain / Cửa sổ nguồn bị đóng
    LiveSingle --> AutoShielded: Watchdog phát hiện tab nhạy cảm

    LiveSplit --> LiveSingle: Gỡ 1 slot / 1 cửa sổ nguồn bị đóng
    LiveSplit --> Frozen: Freeze (Ctrl+Alt+F)
    LiveSplit --> Curtain: Bật Curtain / Cả 2 cửa sổ bị đóng
    LiveSplit --> AutoShielded: Watchdog phát hiện tab nhạy cảm ở bất kỳ slot nào

    Frozen --> LiveSingle: Unfreeze (trước đó là Single)
    Frozen --> LiveSplit: Unfreeze (trước đó là Split)
    Frozen --> Curtain: Bật Curtain (Ctrl+Alt+B)
    Frozen --> AutoShielded: Watchdog phát hiện tab nhạy cảm lúc đang unfreeze

    Curtain --> LiveSingle: Tắt Curtain (nếu nguồn cũ còn sống)
    Curtain --> LiveSplit: Tắt Curtain (nếu 2 nguồn cũ còn sống)
    Curtain --> Standby: Tắt Curtain (khi chưa có nguồn sống)

    AutoShielded --> LiveSingle: Xác nhận Tiếp tục (Ctrl+Alt+R) & title đã an toàn
    AutoShielded --> LiveSplit: Xác nhận Tiếp tục (Ctrl+Alt+R) & cả 2 title đã an toàn
    AutoShielded --> Curtain: Chuyển hẳn sang Curtain
```

#### Bảng bất biến trạng thái (State Invariants & GPU Actions)

| Trạng thái | Cổng nhận frame (`AtomicGate`) | Nội dung Compositor vẽ ra từng Sink | Ghi chú hành vi quan trọng |
| :--- | :--- | :--- | :--- |
| `Standby` | `Blocked` | Màn chờ tối giản ("Sẵn sàng trình chiếu") | Trạng thái mặc định lúc khởi động. WGC chưa chạy -> 0% GPU. |
| `LiveSingle { slot_a }` | `Accepting` | Texture Slot A căn giữa đúng tỷ lệ gốc theo độ phân giải từng Sink | Tự động chạy Watchdog & Smart Cursor Privacy. |
| `LiveSplit { slot_a, slot_b, ratio }` | `Accepting` *(độc lập từng slot)* | Texture Slot A (trái) + đường ngăn 2px + Texture Slot B (phải) theo `ratio` (`0.5`, `0.6`, `0.4`) | Mỗi slot có cờ trạng thái riêng `SlotFeed::Live \| SlotFeed::SoftFrozen` *(Đề xuất kỹ thuật)*. Nếu người dùng thu nhỏ **1 trong 2 cửa sổ** trong `LiveSplit`, **chỉ slot bị thu nhỏ** đóng băng trên `freeze_tex_a`/`freeze_tex_b`, slot còn lại tiếp tục chạy `60 fps` bình thường; Pill hiển thị nhắc khôi phục đúng cửa sổ đang thu nhỏ. |
| `Frozen { previous, soft_minimize }` | `Blocked` *(cả 2 slot)* | Hiển thị **`freeze_tex_a`** (và **`freeze_tex_b`** nếu trước đó là Split) bất biến | Ngay khoảnh khắc vào `Frozen`, Main Thread gọi `CopyResource` sao chép texture nguồn đang active vào `freeze_tex_a` / `freeze_tex_b` (`< 0.05 ms`). Mọi frame WGC đến sau bị loại bỏ. Nếu `soft_minimize == true` (thu nhỏ cửa sổ duy nhất ở `LiveSingle`), HUD báo *"Cửa sổ đang thu nhỏ — đang giữ khung hình cuối"* kèm nút `Mở lại` và tự Unfreeze khi phục hồi. |
| `Curtain { previous }` | `Blocked` | Màn hình che trung tính / văn bản tùy chỉnh | `freeze_tex_a` & `freeze_tex_b` bị xóa sạch về màu nền Curtain; không lưu giữ hình ảnh cũ. |
| `AutoShielded { previous, rule_id, rule_label }` | `Blocked` | Màn hình che trung tính (giống hệt Curtain, **không bao giờ in lý do lên màn chiếu**) | Chỉ hiển thị cảnh báo cục bộ trên Floating Pill: *"Đã tự che vì phát hiện tab nhạy cảm — chuyển tab khác rồi chọn Tiếp tục"*. Khi người dùng bấm Tiếp tục (`Ctrl+Alt+R`), hệ thống kiểm tra lại tiêu đề hiện tại; nếu vẫn khớp luật nhạy cảm thì yêu cầu đổi tab hoặc mở hộp xác nhận `ContentDialog` để cấp quyền tạm cho đúng cặp `(hwnd, rule_id)`. |

### 6.2 Privacy & Security Engine (3 lớp bảo vệ Fail-Closed)

#### Lớp 1: Default-Deny (Cách ly mặc định)
- Khởi động luôn ở `Standby`, không bao giờ tự động chọn màn hình desktop hay cửa sổ đang mở sẵn.
- Toàn bộ cửa sổ nội bộ của `ShareStage` (Control Center, Floating Pill, PiP Flyout, Quick Switcher, Tray Menu) đều gọi `SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)` ngay sau `CreateWindowExW` và kiểm tra kết quả trả về.

#### Lớp 2: Static Blocklist & Pattern Matcher (`crates/core-domain`)
Mọi cửa sổ khi liệt kê và trước khi đưa lên Stage đều đi qua `PrivacyRuleEngine::evaluate(process_name, window_class, window_title)`:
- **Chuẩn hóa đầu vào:** Chuyển `process_name` về chữ thường; chuẩn hóa `window_title` về **Unicode NFC** trước khi khớp regex để xử lý chính xác tiếng Việt gõ bằng cả Telex/VNI dựng sẵn lẫn tổ hợp.
- **Mô hình luật riêng tư có định danh từng mục *(Đề xuất kỹ thuật / Engineering Call)*:**
  - Thay vì gom thành 1 chuỗi regex nguyên khối khó sửa, `PrivacyRuleEngine` quản lý 3 danh sách riêng biệt, mỗi luật có `rule_id` và `label` rõ ràng (để hiển thị chính xác số lượng trên UI, báo nhãn cục bộ trên HUD và ghi `matched_rule_id` an toàn trong log):
    1. **Tiến trình chặn (`blocked_processes`):** `zalo.exe`, `telegram.exe`, `whatsapp.exe`, `signal.exe`, `viber.exe`, `1password.exe`, `keepassxc.exe`, `bitwarden.exe`, `enpass.exe`, `olk.exe`, `outlook.exe`, `thunderbird.exe`.
    2. **Từ khóa tiêu đề đơn lẻ (`blocked_title_keywords` — biên dịch thành regex ranh giới từ không phân biệt hoa/thường sau NFC):** `"Gmail"`, `"Messenger"`, `"Zalo"`, `"InPrivate"`, `"Incognito"`, `"Ẩn danh"`, `"OTP"`, `"Mật khẩu"`, `"Password"`, `"Ngân hàng"`, `"Banking"`, `"Vietcombank"`, `"Techcombank"`, `"MB Bank"`, `"VPBank"`.
    3. **Regex nâng cao có đặt tên (`blocked_title_regexes` — tùy chọn cho người dùng nâng cao):** Mảng `{ label, pattern }` biên dịch độc lập từng luật; nếu 1 regex sai cú pháp chỉ vô hiệu hóa đúng luật đó và báo lỗi trên UI.
- **Quy tắc cấp quyền mở khóa tạm (`TemporaryGrant`) chặt chẽ *(Đề xuất kỹ thuật / Fail-Closed)*:**
  - Khi người dùng mở khóa tạm một cửa sổ bị chặn qua `ContentDialog` (hoặc xác nhận tiếp tục tại `AutoShielded`), hệ thống chỉ cấp quyền bỏ qua cho **đúng cặp `(hwnd, rule_id)`** vừa khớp — **tuyệt đối KHÔNG** tắt toàn bộ luật Watchdog trên `hwnd` đó. Ví dụ: nếu tạm mở khóa `Chrome — Gmail` (`rule = "Gmail"`), sau đó lỡ bấm sang tab `Ngân hàng` hoặc `OTP` trên cùng cửa sổ Chrome đó, Watchdog vẫn lập tức bật `AutoShielded`.
  - **Vòng đời quyền mở khóa tạm:** Tự động thu hồi ngay khi `hwnd` rời khỏi slot đang chiếu (đổi sang cửa sổ khác), bị đóng, hoặc thoát ứng dụng. Trong `LiveSplit`, việc đổi cửa sổ ở *slot kia* vẫn giữ nguyên quyền mở khóa tạm của slot không đổi.

#### Lớp 3: Runtime Title Watchdog & Smart Cursor Privacy
1. **Runtime Title Watchdog:**
   - Main Thread cài `SetWinEventHook(EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_NAMECHANGE, ...)` theo dõi thay đổi tiêu đề của đúng `hwnd` đang ở Slot A / Slot B.
   - Bổ sung **Timer dự phòng nhẹ mỗi `250 ms`** gọi `GetWindowTextW` trên tối đa 2 `hwnd` đang live (tốn `< 0.02 ms` CPU) để bắt cả ứng dụng Chromium/Electron hoặc custom-titlebar không phát WinEvent.
   - Khi tiêu đề mới khớp luật -> đặt `AtomicGate = Blocked`, chuyển sang `AutoShielded`, và Present Curtain ngay trong cùng nhịp (`< 16 ms`).
2. **Smart Cursor Privacy:**
   - Khi ở `LiveSingle` hoặc `LiveSplit`, lắng nghe `EVENT_SYSTEM_FOREGROUND` kết hợp kiểm tra chuột tiết lưu ở `30 Hz` (`GetCursorPos` -> `WindowFromPoint` -> `GetAncestor(GA_ROOT)`).
   - Nếu cửa sổ trên cùng ngay dưới con trỏ chuột **không phải** `hwnd` đang chiếu (ví dụ đang trả lời Zalo nằm đè trên Chrome đang chiếu) -> gọi `session.SetIsCursorCaptureEnabled(false)`.
   - Ngay khi chuột quay về cửa sổ đang chiếu -> khôi phục `SetIsCursorCaptureEnabled(user_cursor_pref)`.
   - Kiểm tra `ApiInformation::IsPropertyPresent` lúc khởi tạo để tự bỏ qua êm ái trên bản Windows 10 1903–1909 chưa hỗ trợ thuộc tính này.

### 6.3 Output Sinks & Tương thích Microsoft Teams / Google Meet

#### A. HDMI Projector Sink (`HdmiSink`)
- Quét danh sách màn hình qua `EnumDisplayMonitors` + `GetMonitorInfoW`.
- Tự chọn màn hình mở rộng đầu tiên không mang cờ `MONITORINFOF_PRIMARY` (hoặc màn hình theo `DeviceName` đã lưu trong `config.toml` khi máy có >= 3 màn hình).
- Tạo cửa sổ không viền (`WS_POPUP | WS_VISIBLE`) phủ chính xác tọa độ vật lý `rcMonitor` (có tùy chọn topmost trong tab Hiển thị để tránh taskbar phụ che mất nội dung).
- Khi nhận `WM_DISPLAYCHANGE`:
  - **Cắm nóng màn hình phụ mới:** Tự động gắn `HdmiSink` (nếu `auto_attach_hdmi = true`) hoặc hiện thông báo trên Floating Pill.
  - **Rút nóng màn hình phụ:** Giải phóng `HdmiSink` SwapChain và hủy cửa sổ HDMI sạch sẽ; `TeamsStageSink` chạy tiếp không gián đoạn dù 1 khung hình.

#### B. Teams / Google Meet Stage Sink (`TeamsStageSink`)
Bảo đảm hiển thị 100% trong danh sách **"Chia sẻ cửa sổ" (Share a Window)** của cả **Microsoft Teams** lẫn **Google Meet (Chrome / Edge `getDisplayMedia`)**:
- Kiểu cửa sổ bắt buộc: `WS_OVERLAPPEDWINDOW` chuẩn, **KHÔNG** đặt `WS_EX_TOOLWINDOW`, **KHÔNG** gọi `ShowWindow(SW_MINIMIZE)` / `SW_HIDE`, **KHÔNG** `DWMWA_CLOAK`.
- Tiêu đề cố định dễ nhận diện: **`ShareStage — Chọn cửa sổ này để share`** kèm icon tương phản cao.
- **Kích thước & bảo vệ chống rớt phiên trên laptop 1080p *(Đề xuất kỹ thuật / Engineering Call)*:**
  - Kích thước vùng client mặc định: **`1280x720` pixel vật lý** (tỷ lệ 16:9, nằm gọn trong vùng làm việc của mọi laptop 1080p kể cả ở DPI 125–150%, đồng thời sắc nét tối đa cho băng thông share của Teams/Meet). Tùy chọn `1920x1080` trong tab `Hiển thị` sẽ tự giới hạn bằng `WM_GETMINMAXINFO` không vượt quá vùng làm việc màn hình; hỗ trợ đổi cỡ tự do và tự resize SwapChain trên `WM_SIZE`.
  - **Chặn bấm nhầm Thu nhỏ (`─`) & Đóng (`✕`):** Bắt `WM_SYSCOMMAND(SC_MINIMIZE)` -> tự chuyển thành **`Tuck Behind (HWND_BOTTOM)`** thay vì thu nhỏ thật (ngăn người dùng vô tình làm đứng hình Teams/Meet). Bắt `WM_CLOSE`: nếu đang ở trạng thái `Live`, bật `ContentDialog` xác nhận ngắn trước khi tắt `TeamsStageSink` (phòng tránh rớt cuộc họp do bấm nhầm `✕`).
- **Tính năng "Ẩn xuống nền" (`Tuck Behind` — 1 click hoặc `Ctrl + Alt + T`):** Gọi `SetWindowPos(stage_hwnd, HWND_BOTTOM, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE)` để đưa cửa sổ xuống sau mọi app làm việc nhưng vẫn ở trạng thái non-minimized trên cùng Virtual Desktop -> DWM tiếp tục cấp khung hình `60 fps` cho Teams/Google Meet mà không chiếm màn hình laptop.
- Chỉ khởi tạo `TeamsStageSink` khi người dùng bật `[Teams]` hoặc bấm `Ctrl + Alt + T`, giữ thanh taskbar sạch sẽ khi chỉ chiếu HDMI offline.

### 6.4 Thiết kế Giao diện chuẩn Windows 11 (Theo `D:\Obsidian\Nam\SKILL-ui-windows-11.md`)

Toàn bộ giao diện `crates/ui-hud` bắt buộc tuân thủ hệ thống token, vật liệu bề mặt, hành vi bàn phím/chuột và câu chữ sau:

#### A. Vật liệu bề mặt DWM & Quy trình tạo cửa sổ
Thứ tự gọi sau `CreateWindowExW` (`crates/ui-hud/src/gfx.rs`):
1. `DWMWA_USE_IMMERSIVE_DARK_MODE` = `1` nếu chế độ tối, `0` nếu sáng.
2. `DWMWA_WINDOW_CORNER_PREFERENCE` = `DWMWCP_ROUND` (bo góc 8 px chuẩn Windows 11).
3. `DwmExtendFrameIntoClientArea` với lề `-1` cả bốn cạnh.
4. `DWMWA_SYSTEMBACKDROP_TYPE`:
   - **Control Center / Cài đặt:** Thử `DWMSBT_TABBEDWINDOW` (**Mica Alt**), lỗi thì `DWMSBT_MAINWINDOW` (**Mica**); nếu không hỗ trợ (Windows 10 / trước 22H2) -> tự tô nền đặc `fallback_bg`.
   - **Floating Control Pill, PiP Flyout, Spotlight Quick Switcher, Tray Context Menu:** Dùng `DWMSBT_TRANSIENTWINDOW` (**Acrylic**) + lớp tô popup (`#2C2C2C` alpha `217` ở tối; `#F9F9F9` alpha `224` ở sáng; nền đặc khi không có Acrylic) + viền `DWMWA_BORDER_COLOR` (`#3A3A3A` tối / `#E5E5E5` sáng) + bắt buộc `SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE)`.
5. `SetWindowPos(... SWP_FRAMECHANGED)`.
6. **Quy tắc vẽ lộ Mica/Acrylic:** Vẽ bằng `tiny-skia` vào DIB 32-bit, gọi `bytes.fill(0)` xóa alpha về `0` ở đầu mỗi khung hình, đổi chỗ kênh `R <-> B` tại chỗ từ RGBA sang BGRA rồi `BitBlt` trong `WM_PAINT`. Trả `1` cho `WM_ERASEBKGND` để không nháy.

#### B. Thanh tiêu đề tự vẽ (Control Center / Settings)
- `WM_NCCALCSIZE` (`wParam != 0`) -> trả `0`; `WM_NCHITTEST` gọi `DefWindowProc` trước (giữ mép kéo giãn), nếu rơi vào dải tiêu đề ngoài các nút -> trả `HTCAPTION` (hỗ trợ kéo, nhấp đúp, Aero Snap).
- Chiều cao: `32 px` (khi không có ô tìm kiếm trên thanh tiêu đề) hoặc `48 px` (khi có ô tìm kiếm ở giữa kiểu Task Manager).
- Icon app `16 px` tại `x = 16`, tiêu đề Caption cỡ `12` tại `x = 44–48`, căn giữa dọc.
- Nút `─ □ ✕` rộng `46 px`, cao bằng thanh tiêu đề, glyph `Segoe Fluent Icons` cỡ `10`: `─` (`U+E921`), `□` (`U+E922`), khôi phục (`U+E923`), `✕` (`U+E8BB`). Hover `✕`: nền `#C42B1C` chữ trắng; nhấn: `#C42B1C` alpha `230`.
- **Kiểu cửa sổ:** `WS_OVERLAPPED | WS_CAPTION | WS_MINIMIZEBOX | WS_THICKFRAME | WS_MAXIMIZEBOX` — **TUYỆT ĐỐI BỎ `WS_SYSMENU`** để DWM không vẽ bộ nút hệ thống đè lên nút tự vẽ (`Alt+F4` và đóng từ taskbar `SC_CLOSE` vẫn hoạt động bình thường). `WM_CLOSE` đi qua `model.rs` để khóa đóng khi đang áp dụng tác vụ quan trọng.

#### C. Đồng bộ Sáng/Tối, Màu nhấn & Token WinUI 3 (`theme.rs`)
- **Đọc trực tiếp từ Windows Registry:**
  - Chế độ: `HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize` -> `AppsUseLightTheme` (`0` = tối, `1` hoặc thiếu = sáng).
  - Màu nhấn: `HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Accent` -> `AccentPalette` (32 byte = 8 màu RGBA): **Tối dùng `Light2` (chỉ số 1)**, fallback `#4CC2FF`; **Sáng dùng `Dark1` (chỉ số 4)**, fallback `#0067C0`.
- **Cập nhật tức thì khi đang mở:** Lắng nghe `WM_SETTINGCHANGE` (`lParam == "ImmersiveColorSet"`) và `WM_DWMCOLORIZATIONCOLORCHANGED` -> đọc lại Registry, cập nhật `DWMWA_USE_IMMERSIVE_DARK_MODE`, vẽ lại toàn bộ các cửa sổ `ui-hud`.
- **Bảng Token màu bắt buộc (RGBA thẳng, chưa nhân alpha):**

| Token | Tối (Dark) | Sáng (Light) | Vai trò sử dụng |
| :--- | :--- | :--- | :--- |
| `text` | `255, 255, 255, 255` | `0, 0, 0, 228` | Chữ chính |
| `text2` | `255, 255, 255, 200` | `0, 0, 0, 158` | Mô tả, chữ phụ, viền công tắc tắt |
| `text3` | `255, 255, 255, 139` | `0, 0, 0, 114` | Chú thích mờ |
| `text_disabled` | `255, 255, 255, 93` | `0, 0, 0, 92` | Chữ điều khiển bị tắt |
| `card` | `255, 255, 255, 13` | `255, 255, 255, 179` | Nền `SettingsCard` (trên Mica) |
| `card_stroke` | `0, 0, 0, 26` | `0, 0, 0, 15` | Viền thẻ `1 px` (vẽ tại `+0.5 px`) |
| `control` | `255, 255, 255, 15` | `255, 255, 255, 179` | Nền nút phụ, ô tìm kiếm |
| `control_stroke` | `255, 255, 255, 18` | `0, 0, 0, 15` | Viền nút phụ |
| `hover` | `255, 255, 255, 15` | `0, 0, 0, 9` | Lớp phủ rê chuột |
| `pressed` | `255, 255, 255, 11` | `0, 0, 0, 6` | Lớp phủ khi nhấn |
| `fallback_bg` | `32, 32, 32` | `243, 243, 243` | Nền đặc khi không có Mica |
| `text_on_accent` | **`0, 0, 0`** | **`255, 255, 255`** | Chữ nút chính & núm công tắc bật (tuyệt đối không dùng màu cứng) |
| `accent_disabled` | `255, 255, 255, 40` | `0, 0, 0, 55` | Nút chính / công tắc bật khi tắt |
| `text_on_accent_disabled` | `255, 255, 255, 135` | `255, 255, 255, 255` | Chữ trên nút chính bị tắt |
| `switch_off` | `0, 0, 0, 26` | `0, 0, 0, 6` | Nền `ToggleSwitch` tắt |
| `focus` | `255, 255, 255` | `0, 0, 0, 228` | Viền focus bàn phím `2 px` (ngoài điều khiển `2 px`) |
| `dialog` / `dialog_footer` | `43, 43, 43` / `32, 32, 32` | `255, 255, 255` / `243, 243, 243` | Hộp xác nhận `ContentDialog` |
| `dialog_stroke` / `smoke` | `117, 117, 117, 102` / `0, 0, 0, 77` | `117, 117, 117, 102` / `0, 0, 0, 77` | Viền hộp & lớp phủ tối nền sau |
| `critical` | `255, 153, 164` | `196, 43, 28` | Thông báo lỗi / cảnh báo Auto-Shield |
| `divider` | `255, 255, 255, 21` | `0, 0, 0, 15` | Đường kẻ ngăn nhóm |

#### D. Phông chữ (`DirectWrite`), Hình dạng, Tương tác & Câu chữ (`strings.rs`)
- **Phông chữ:** `Segoe UI Variable Text` (thường / Semibold) và `Segoe UI Variable Display` (tiêu đề lớn), dự phòng `Segoe UI`; icon dùng `Segoe Fluent Icons` (dự phòng `Segoe MDL2 Assets` trên Windows 10). Thang chữ logic: `Caption 12`, `Body 14`, `Body Strong 14 Semibold`, `Subtitle 20 Semibold Display`, `Title 28 Semibold Display`. Đo và cắt chuỗi `"…"` bằng tìm nhị phân trên DirectWrite, đảm bảo không vỡ dấu tiếng Việt.
- **Kích thước & Bo góc (đơn vị logic × `GetDpiForWindow / 96`, làm tròn pixel):**
  - Bo góc: điều khiển/nút/ô nhập/hàng menu = `4 px`; thẻ (`SettingsCard`) = `6 px`; lớp nổi (`ContentDialog`, flyout, Pill, Switcher) = `8 px`.
  - Lề cửa sổ `24 px`; `SettingsCard` cao `64–68 px` (có mô tả) / `48 px` (không mô tả), đệm trong `16 px`, khe cùng nhóm `2–4 px`, giữa nhóm `16 px`.
  - Nút cao `32 px`, rộng tối thiểu `120 px` (mỗi màn hình tối đa 1 nút chính màu nhấn); `ToggleSwitch` `40 × 20 px`, nhãn `"Bật"`/`"Tắt"` đặt bên trái cách `12 px`, núm bán kính `6 px` (`7 px` khi hover).
  - Hàng menu `32 px`; thanh cuộn mảnh `3 px` bo `1.5 px` sát mép phải cách `6 px`, cao tối thiểu `34 px`.
- **Tương tác chuột, bàn phím & Nhập liệu tiếng Việt IME (`TextInput` dùng chung) *(Đề xuất kỹ thuật)*:**
  - Chuột/bàn phím: `WM_MOUSEMOVE` + `TrackMouseEvent(TME_LEAVE)`; `SetCapture` khi nhấn và chỉ kích hoạt khi nhả chuột trên cùng mục (xử lý `WM_CAPTURECHANGED`); `Tab`/`Shift+Tab` đi vòng điều khiển (bỏ qua nút tiêu đề); `Space`/`Enter` kích hoạt và **bỏ qua phím lặp (bit 30 của `lParam`)**; viền focus `2 px` chỉ hiện sau khi bấm `Tab` và tự xóa khi đổi màn hình; `Esc` đóng hộp xác nhận/flyout.
  - **Ô nhập chữ 1 dòng dùng chung (`TextInput`, ~200 LOC trên `tiny-skia` + `DirectWrite`):** Hỗ trợ đầy đủ gõ tiếng Việt **IME Telex/VNI** qua `Imm32` (`WM_IME_COMPOSITION` đọc `GCS_COMPSTR` có gạch chân tạm & `GCS_RESULTSTR`), `WM_CHAR`, con trỏ caret, `Backspace`/`Delete`/`Home`/`End`/`←`/`→`, `Ctrl+A` và `Ctrl+V` dán từ Clipboard. Tái sử dụng duy nhất thành phần này cho 3 chỗ: ô lọc `Spotlight Quick Switcher`, ô thêm tên app/từ khóa trong tab `Riêng tư`, và ô sửa lời nhắn `curtain_message` trong tab `Hiển thị`. (Các regex nâng cao phức tạp có thêm nút `Mở config.toml` cho người dùng kỹ thuật).
  - **Ô ghi phím tắt (`HotkeyRecorder`):** Không cần nhập chữ — bấm `Đổi phím` chuyển sang chế độ lắng nghe `WM_KEYDOWN`/`WM_SYSKEYDOWN` (tổ hợp modifier + phím chính), bấm `Esc` để hủy.
- **Phạm vi chi tiết 5 mục của Control Center (`NavigationView`) *(Đề xuất kỹ thuật)*:**
  1. **`Trình chiếu`:** Giao diện trạng thái gọn — thẻ xem trước **Live PiP (`240x135`)** + tên cửa sổ đang chiếu + hàng nút thao tác nhanh (`Đổi cửa sổ` mở Spotlight Quick Switcher, `Đóng băng`, `Che màn`, chọn bố cục `1 cửa sổ` / `Chia đôi 50-50 / 60-40 / 40-60`) + 2 `SettingsCard` bật/tắt `Máy chiếu HDMI` và `Cửa sổ Teams / Meet`. Không lặp lại toàn bộ danh sách cửa sổ ở trang này để giữ gọn.
  2. **`Riêng tư`:** 3 `SettingsCard` công tắc (`Tự che khi mở tab nhạy cảm`, `Tự mở lại sau khi rời tab`, `Ẩn con trỏ trên cửa sổ riêng tư`) + trang con quản lý danh sách tiến trình chặn & từ khóa tiêu đề (thêm nhanh bằng `TextInput` + nút `Xóa` từng mục + `Khôi phục mặc định`).
  3. **`Phím tắt`:** 7 hàng `SettingsCard` hiển thị tên lệnh, tổ hợp phím hiện tại, nút `Đổi phím` (`HotkeyRecorder`) và cảnh báo màu `critical` nếu phím bị trùng với ứng dụng khác.
  4. **`Hiển thị`:** `SettingsCard` chọn màn hình HDMI đích (khi có >= 2 màn phụ), chọn độ phân giải `Teams Stage` (`1280x720` mặc định / `1920x1080`), công tắc `Luôn nổi trên taskbar màn phụ` cho HDMI, chọn kiểu màn che (`Màn chờ tối dịu` / `Đen thuần`) và `TextInput` sửa thông điệp `curtain_message`.
  5. **Chân thanh điều hướng (sau `divider`):** `Cài đặt` (`Khởi động cùng Windows`, `Tự gắn máy chiếu khi cắm HDMI`, `Mở file config.toml`, `Mở thư mục log`, thông tin phiên bản) và `Thoát` (dọn sạch Sink về Curtain rồi thoát êm).
- **Câu chữ (`strings.rs`):** Tập trung toàn bộ chuỗi UI vào `strings.rs`. Viết ngắn gọn kiểu Windows, động từ ở đầu nút (`Chiếu`, `Đóng băng`, `Che màn`, `Mở khóa`, `Tiếp tục`, `Huỷ`, `Đóng`), **không dùng dấu chấm than**, nhãn trạng thái nói rõ việc tiếp theo cho người dùng, không lặp tên app trong nội dung.

#### E. Phác thảo 4 bề mặt giao diện chính (ASCII Wireframes)

**1. Floating Control Pill (Acrylic, bo 8 px, `WDA_EXCLUDEFROMCAPTURE`) & Live PiP Flyout**
```text
+------------------------------------------------------------------------------+
|  ● Đang chiếu: Bao_cao_Q4.xlsx  | [Đổi] [Đóng băng] [Che] | [HDMI] [Teams] ⚙ |
+------------------------------------------------------------------------------+
     |
     +--> (Hover chấm trạng thái -> bung Flyout Acrylic 256x175):
          +-----------------------------------+
          | +-------------------------------+ |
          | |   Live PiP Preview 240x135    | |  <- RGBA từ pip_rt, bo góc 6 px
          | +-------------------------------+ |
          | Đang phát tới HDMI & Teams        |
          +-----------------------------------+
```

**2. Spotlight Quick Switcher (`Ctrl + Alt + Space`, Acrylic) & Hộp xác nhận mở khóa (`ContentDialog`)**
```text
+----------------------------------------------------------------------+
|  Tìm cửa sổ cần chiếu...                        [1 cửa sổ | Chia đôi]|
+----------------------------------------------------------------------+
|  [1]  Excel — Bao_cao_Q4.xlsx                       Đang chiếu  [+2] |
|  [2]  Chrome — Google Slides: Ke hoach Q1            An toàn    [+2] |
|  [3]  Edge — Hop_dong_dich_vu.pdf                    An toàn    [+2] |
|  [4]  VS Code — sharescreen-core                     An toàn    [+2] |
+----------------------------------------------------------------------+
|  Đã khóa riêng tư (2 cửa sổ ẩn khỏi phím số 1–9)              [Xem v]|
|       Zalo — Nhóm Dự án                                 [Mở khóa tạm]|
|       Chrome — Hộp thư đến (Gmail)                      [Mở khóa tạm]|
+----------------------------------------------------------------------+
|  Enter: Chiếu ngay   |   Shift+Enter: Chia đôi   |   Esc: Đóng       |
+----------------------------------------------------------------------+

  (Khi bấm "Mở khóa tạm" -> ContentDialog chuẩn WinUI 3 trên nền smoke):
  +----------------------------------------------------+
  |  Cho phép chiếu Zalo trong phiên này               |
  |                                                    |
  |  Cửa sổ Zalo sẽ hiển thị lên máy chiếu và Teams    |
  |  cho tới khi bạn đổi cửa sổ hoặc thoát ứng dụng.   |
  +----------------------------------------------------+
  |                           [ Mở khóa ]   [  Huỷ   ] |  <- chân hộp 80px
  +----------------------------------------------------+
```

**3. Control Center / Cửa sổ Cài đặt (Mica Alt + Custom Titlebar không `WS_SYSMENU` + `NavigationView`)**
```text
+------------------------------------------------------------------------------------+
| [Icon] ShareStage                                                      ─   □   ✕   | <- 32px
+--------------------+---------------------------------------------------------------+
| [≡]                |  Riêng tư                                                     |
|                    |                                                               |
|   Trình chiếu      |  +---------------------------------------------------------+  |
| | Riêng tư         |  | [Icon] Tự che khi mở tab nhạy cảm         Bật  (====●)  |  | <- SettingsCard 64px
|   Phím tắt         |  |        Tự chuyển sang màn che khi phát hiện Gmail, Zalo |  |
|   Hiển thị         |  +---------------------------------------------------------+  |
|                    |  +---------------------------------------------------------+  |
|                    |  | [Icon] Ẩn con trỏ trên cửa sổ riêng tư    Bật  (====●)  |  |
|                    |  |        Khán giả không thấy chuột khi bạn gõ app đè lên  |  |
|                    |  +---------------------------------------------------------+  |
|                    |  +---------------------------------------------------------+  |
|                    |  | [Icon] Ứng dụng bị khóa mặc định           [Quản lý ▸]  |  |
|                    |  |        12 ứng dụng và 15 từ khóa tiêu đề đang được chặn |  |
|                    |  +---------------------------------------------------------+  |
| ------------------ |                                                               |
|   Cài đặt          |                                                               |
|   Thoát            |                                                               |
+--------------------+---------------------------------------------------------------+
  <- Nav 280px (thu còn 48px khi cửa sổ < 860px); vạch nhấn 3x16 ở mục đang chọn
```

**4. Màn hình Standby / Privacy Curtain (Khán giả nhìn thấy trên HDMI & Teams)**
```text
+----------------------------------------------------------------------+
|                                                                      |
|                                                                      |
|                       [ Biểu tượng khóa tối giản ]                   |
|                                                                      |
|                 Đang chuẩn bị nội dung trình chiếu                   |
|                                                                      |
|                                                                      |
+----------------------------------------------------------------------+
   (Nền tối dịu #0F172A hoặc đen thuần #000000; không lộ desktop,
    taskbar, đồng hồ hay lý do Auto-Shield)
```

#### F. Bảng Phím tắt Toàn cục mặc định (Customizable Global Hotkeys)

| Phím tắt mặc định | Hành động | Mô tả nhanh |
| :--- | :--- | :--- |
| `Ctrl + Alt + Space` | Mở / Đóng Quick Switcher | Chọn/đổi cửa sổ siêu tốc bằng bàn phím hoặc chuột |
| `Ctrl + Alt + F` | Freeze / Unfreeze | Đóng băng màn chiếu để lén tìm file/đọc tin nhắn |
| `Ctrl + Alt + B` | Bật / Tắt Privacy Curtain | Che đen / màn chờ tức thì bằng 1 phím |
| `Ctrl + Alt + P` | Bật / Tắt HDMI Projector Sink | Gắn hoặc tháo màn chiếu HDMI nhanh |
| `Ctrl + Alt + T` | Bật / Tuck Teams Stage Sink | Mở cửa sổ cho Teams/Meet hoặc ẩn xuống nền |
| `Ctrl + Alt + S` | Đổi bố cục `1 cửa sổ` <-> `Chia đôi` | Chuyển nhanh giữa Single Focus và Split 2-Up |
| `Ctrl + Alt + R` | Tiếp tục sau `AutoShielded` | Xác nhận quay lại trình chiếu khi đã rời tab nhạy cảm |

---

## 7. Ma trận xử lý sự cố & Trường hợp biên (Edge Cases & Resilience Matrix)

| # | Tình huống biên | Nguyên nhân kỹ thuật trên Windows | Hành vi hệ thống mong muốn | Trạng thái Audience / HUD |
| :--- | :--- | :--- | :--- | :--- |
| 1 | **Thu nhỏ cửa sổ đang chiếu** | Khi `IsIconic(hwnd) == true`, DWM ngừng cập nhật framebuffer nên WGC không có frame mới hoặc xuất khung đen | Bắt `EVENT_SYSTEM_MINIMIZESTART`: ở `LiveSingle` -> vào `Frozen { soft_minimize: true }`; ở `LiveSplit` -> chỉ chuyển **đúng slot bị thu nhỏ** sang `SoftFrozen` giữ `freeze_tex_a/b`, slot còn lại vẫn chạy `60 fps`. Khi bắt `EVENT_SYSTEM_MINIMIZEEND` -> tự khôi phục live | Khán giả thấy hình đứng yên mượt (không chớp đen); Pill báo nhắc kèm nút `Mở lại` |
| 2 | **Đóng/Crash cửa sổ đang chiếu** | WGC bắn `GraphicsCaptureItem::Closed` và Win32 bắn `EVENT_OBJECT_DESTROY` | Đang `LiveSingle` -> dọn session và chuyển về `Curtain`; đang `LiveSplit` -> thu gọn về `LiveSingle` với cửa sổ còn lại | Khán giả thấy chuyển mượt sang Curtain hoặc cửa sổ còn lại |
| 3 | **Thay đổi kích thước / Khác DPI (100%–200%)** | Laptop thường ở 125–200% DPI còn máy chiếu 100% DPI; `frame.ContentSize()` thay đổi | Manifest khai báo `PerMonitorV2`; WGC gọi `frame_pool.Recreate(...)` khi đổi kích thước; `ui-hud` xử lý `WM_DPICHANGED` đặt theo `RECT` gợi ý, nạp lại icon theo `GetSystemMetricsForDpi`, tính lại bố cục & vẽ lại | Hình chiếu sắc nét đúng tỷ lệ; UI Windows 11 căng nét trên mọi màn hình, kéo qua màn khác DPI không vỡ |
| 4 | **Cắm / Rút nóng cáp HDMI giữa cuộc họp** | Windows phát `WM_DISPLAYCHANGE` và vô hiệu hóa `HMONITOR` cũ | Quét lại `EnumDisplayMonitors`: tháo `HdmiSink` khi mất màn phụ, tự gắn lại khi có màn phụ mới. `TeamsStageSink` chạy hoàn toàn độc lập | Người họp online trên Teams/Meet **không bị gián đoạn**; máy chiếu tự phục hồi trong `< 1 s` |
| 5 | **Reset driver GPU / Ngủ máy tỉnh dậy** | `Present()` trả `DXGI_ERROR_DEVICE_REMOVED` hoặc `DXGI_ERROR_DEVICE_RESET` | Hủy sạch SwapChains, shaders, `freeze_tex_a/b`, `pip_rt`, WGC sessions và `ID3D11Device` -> tạo lại theo backoff (`100 ms`, `500 ms`, `1000 ms`, tối đa 5 lần) và nối lại nguồn cũ nếu còn tồn tại | Tạm ẩn Sink trong tích tắc rồi tự phục hồi sạch; nếu thất bại sau 5 lần thì hiện thông báo màu `critical` trên HUD |
| 6 | **Cửa sổ chạy quyền Administrator (Elevated)** | UIPI chặn tiến trình non-elevated capture cửa sổ elevated (`E_ACCESSDENIED`) | Bắt lỗi cụ thể khi `CreateForWindow`, giữ nguyên trạng thái trước đó | HUD thông báo rõ: *"Cửa sổ này đang chạy quyền Quản trị. Mở lại ShareStage với quyền Quản trị để chiếu"* |
| 7 | **Nội dung DRM (Netflix, video bản quyền)** | Protected Media Path ép WGC trả khung đen | Không vượt DRM; giữ ứng dụng ổn định | Ghi rõ giới hạn Windows DRM trong phần trợ giúp |
| 8 | **Xung đột phím tắt toàn cục** | Ứng dụng khác đã đăng ký cùng tổ hợp phím (`RegisterHotKey` thất bại) | Không crash khởi động; đánh dấu phím bị trùng trong tab `Phím tắt` | Người dùng thấy trạng thái trùng và gán phím mới ngay |
| 9 | **Mở đúp ứng dụng lần thứ 2** | Mở lại `sharestage.exe` khi app đã chạy | Mutex `Local\ShareStage.UI` phát hiện bản đang chạy -> tìm cửa sổ theo tên lớp, đưa lên trước rồi thoát | Chỉ có đúng 1 phiên bản chạy; không xung đột ghi cài đặt |
| 10 | **Windows 10 / bản Windows cũ không có Mica Alt hoặc Acrylic** | `DWMWA_SYSTEMBACKDROP_TYPE` trả lỗi trên Windows 10 / Win11 < 22H2 | Tự động rơi về nền đặc `fallback_bg` (`#202020` tối / `#F3F3F3` sáng) cho cửa sổ chính và nền đặc `#2C2C2C` / `#F9F9F9` cho popup | Giao diện vẫn sắc nét, đủ độ tương phản, không bị trong suốt vỡ hình |
| 11 | **Lỗi vẽ Win32/DWM kinh điển (`SKILL-ui-windows-11.md` §14)** | Dùng `WS_SYSMENU` làm DWM vẽ đè `─ □ ✕`; quên đổi `R<->B` cho GDI; quên `bytes.fill(0)` làm mất Mica; dùng `DETACHED_PROCESS \| CREATE_NO_WINDOW` làm lộ console đen | Bắt buộc bỏ `WS_SYSMENU` trên cửa sổ tiêu đề tự vẽ; luôn `bytes.fill(0)` + đổi `R<->B` + `WM_ERASEBKGND = 1`; `#![windows_subsystem = "windows"]` và chỉ dùng `CREATE_NO_WINDOW` nếu có tiến trình phụ | Đúng chuẩn Win11 từng pixel, đúng màu nhấn, không nháy, không bao giờ hiện cửa sổ console đen |
| 12 | **Laptop bật HDR + Máy chiếu SDR** | WGC mặc định capture `B8G8R8A8UIntNormalized` (SDR) | Chuẩn hóa pixel format SDR cho `v1.0`; ghi nhận tone-mapping HDR (`R16G16B16A16Float`) cho phiên bản sau | Ổn định trên mọi máy chiếu phòng họp SDR |

---

## 8. Cấu hình, Lưu trữ & Giám sát (Configuration & Observability)

### 8.1 File cấu hình (`%APPDATA%\ShareStage\config.toml`)
Lưu bằng **Atomic Write** (ghi vào `config.toml.tmp` -> `sync_all()` -> đổi tên ghi đè `config.toml`) trên Background Worker Thread. Chế độ sáng/tối và màu nhấn **luôn đồng bộ trực tiếp từ Windows** (không lưu màu cứng trong config).

```toml
schema_version = 1

[general]
start_with_windows = false
auto_attach_hdmi = true
preferred_hdmi_device = ""           # Để trống = tự chọn màn hình phụ đầu tiên
teams_stage_resolution = "1280x720"  # "1280x720" (mặc định gọn laptop) | "1920x1080"
pill_position = [760, 12]            # Tọa độ logic nhớ từ lần kéo gần nhất

[stage]
default_split_ratio = 0.5            # 0.5 | 0.6 | 0.4
show_cursor_when_live = true
smart_cursor_privacy = true          # Tự ẩn con trỏ khi di trên cửa sổ riêng tư đè lên
curtain_style = "slate_text"         # "slate_text" | "pure_black"
curtain_message = "Đang chuẩn bị nội dung trình chiếu"

[privacy]
auto_shield_on_title_change = true
auto_resume_after_shield = false     # Mặc định false (Fail-Safe: bấm Tiếp tục thủ công)
auto_resume_delay_ms = 1500
blocked_processes = [
    "zalo.exe", "telegram.exe", "whatsapp.exe", "signal.exe", "viber.exe",
    "1password.exe", "keepassxc.exe", "bitwarden.exe", "enpass.exe",
    "olk.exe", "outlook.exe", "thunderbird.exe"
]
blocked_title_keywords = [
    "Gmail", "Messenger", "Zalo", "InPrivate", "Incognito", "Ẩn danh",
    "OTP", "Mật khẩu", "Password", "Ngân hàng", "Banking",
    "Vietcombank", "Techcombank", "MB Bank", "VPBank"
]
# Tùy chọn nâng cao (mảng rỗng mặc định):
# [[privacy.blocked_title_regexes]]
# label = "Nội bộ"
# pattern = "(?i)\\b(lương|confidential)\\b"
blocked_title_regexes = []

[hotkeys]
quick_switcher = "Ctrl+Alt+Space"
toggle_freeze = "Ctrl+Alt+F"
toggle_curtain = "Ctrl+Alt+B"
toggle_hdmi = "Ctrl+Alt+P"
toggle_teams_stage = "Ctrl+Alt+T"
toggle_split = "Ctrl+Alt+S"
resume_shield = "Ctrl+Alt+R"
```

### 8.2 Logging & Chính sách lọc PII (PII-Redacted Observability)
- **Đường dẫn log:** `%LOCALAPPDATA%\ShareStage\logs\sharestage.log` (xoay vòng theo dung lượng: tối đa `5 file x 2 MB`, mức mặc định `INFO`, có nút `Mở thư mục log` trong tab `Cài đặt`).
- **Quy tắc bảo mật log cứng:**
  - Mọi struct log sự kiện cửa sổ **KHÔNG chứa trường `window_title: String`**.
  - Chỉ ghi `hwnd: u64`, `process_name_category` (hoặc tên tiến trình không thuộc blacklist), `title_hash: String` (8 ký tự đầu SHA-256) và `matched_rule_id: Option<usize>`.
  - Tuyệt đối không ghi tiêu đề trình duyệt, tên tài liệu nhạy cảm hay ảnh chụp màn hình xuống ổ cứng ở bất kỳ mức log nào.

---

## 9. Chiến lược Kiểm thử, Nghiệm thu & Đóng gói Phát hành (Testing, QA & Release)

### 9.1 Chiến lược Kiểm thử 4 tầng (Kết hợp Video Pipeline + Chuẩn kiểm thử UI `SKILL-ui-windows-11.md` §13)

1. **Tầng 1 — Unit Tests thuần (`cargo test`, chạy tự động trên CI không cần GPU/cửa sổ):**
   - `core-domain`: Toàn bộ chuyển trạng thái `StageStateMachine`; `PrivacyRuleEngine` với tiếng Việt NFC/NFD và regex lỗi; `LayoutMath` cho tỷ lệ `16:9`, `16:10`, `4:3`, `21:9`; đọc/ghi `config.toml`; kiểm thử bộ lọc PII.
   - `ui-hud::model`: Mọi luồng chuyển trang, khóa tương tác & chặn đóng khi đang áp dụng, `Esc` đóng hộp xác nhận, vòng `Tab`/`Shift+Tab`, bỏ phím lặp (bit 30 `lParam`), không nháy công tắc.
   - `ui-hud::layout`: Hit-test chính xác, không chồng lấn vùng điều khiển ở tất cả mức DPI `1.0`, `1.25`, `1.5`, `2.0`.
   - `ui-hud::theme`: Kiểm thử độ tương phản tự động — trộn `text` lên `card` lên `fallback_bg` đạt chênh độ sáng `>= 150` (`text2 >= 100`) ở **cả hai bộ sáng và tối**; kiểm thử hover nút `✕` ra màu `#C42B1C`.
   - `ui-hud::text`: Kiểm thử đo, ngắt dòng và cắt `"…"` bằng chuỗi tiếng Việt có dấu (`"Đóng băng màn chiếu"`, `"Mở khóa tạm Zalo"`).

2. **Tầng 1.5 — Xuất ảnh PNG giao diện Headless hai chế độ Sáng/Tối:**
   - Lệnh chuẩn: `SHARESTAGE_UI_DUMP=<thư mục> cargo test -p ui-hud dump_png -- --ignored`.
   - Tự động kết xuất PNG (trên nền `fallback_bg` thay cho Mica/Acrylic, dùng ảnh mock `240x135` cho PiP) của **tất cả màn hình** (Floating Pill, PiP Flyout, Quick Switcher, `ContentDialog` mở khóa, 5 tab Control Center, Tray Menu) ở **cả hai bộ màu Sáng và Tối** và ở ít nhất 2 mức DPI (`1.0` & `2.0`).
   - Kiểm tra trực quan bằng mắt mà **tuyệt đối không thay đổi theme Windows của người dùng**.

3. **Tầng 2 — Integration Tests trên Windows (`cargo test --features win-integration`):**
   - Khởi tạo cửa sổ Win32 mẫu -> `capture-wgc` xác nhận nhận `ID3D11Texture2D` đúng kích thước; kiểm thử `pip_rt` đọc non-blocking trả RGBA hợp lệ.
   - Xác minh `GetWindowDisplayAffinity` trên các cửa sổ `ui-hud` trả về `WDA_EXCLUDEFROMCAPTURE`.
   - Đọc lại `DwmGetWindowAttribute` trên cửa sổ thật để chắc chắn Mica Alt (`DWMSBT_TABBEDWINDOW`), Acrylic (`DWMSBT_TRANSIENTWINDOW`), dark mode và bo góc đã kích hoạt; chụp xác nhận bằng `PrintWindow`.
   - Benchmark độ trễ `EVENT_OBJECT_NAMECHANGE -> AutoShielded` đạt `< 16 ms`.
   - Kiểm thử vòng đời SwapChain với D3D11 Debug Layer (0 rò rỉ COM refcount).

4. **Tầng 3 — Ma trận Nghiệm thu thực tế (Manual QA Acceptance Matrix — lưu kết quả vào `docs/kiem-thu/`):**

| STT | Kịch bản kiểm thử thực tế | Tiêu chí đạt (Pass Criteria) |
| :--- | :--- | :--- |
| QA-1 | **Microsoft Teams Desktop (New Teams)** | Cửa sổ `ShareStage — Chọn cửa sổ này để share` hiển thị rõ trong bộ chọn Share Window; sau `Tuck Behind`, luồng share giữ `60 fps` mượt trong khi người dùng thao tác đè cửa sổ khác |
| QA-2 | **Google Meet (Chrome & Edge)** | Nhận diện đúng cửa sổ Stage; chuyển qua lại 5 ứng dụng bằng `Ctrl+Alt+Space` + phím `1–5` không cần chạm lại nút Share của Google Meet |
| QA-3 | **Họp Hybrid + Cắm/Rút nóng HDMI** | Vừa chiếu HDMI vừa share Teams; rút/cắm dây HDMI 5 lần -> luồng Teams **không rớt, không đen**, máy chiếu HDMI tự nối lại trong `< 1 s` |
| QA-4 | **Kiểm thử chống lộ thông tin (Anti-Leak)** | (a) Đặt Zalo đè kín lên Chrome đang chiếu -> khán giả không thấy Zalo và không thấy chuột di trên Zalo; (b) Chuyển tab sang Gmail / Zalo Web -> màn chiếu chuyển Curtain ngay; (c) Kiểm tra `sharestage.log` không chứa tiêu đề nhạy cảm |
| QA-5 | **Soak Test 2 giờ liên tục (1080p60)** | RAM ổn định `< 60 MB`, số `Handle / GDI / USER` không tăng tuyến tính, iGPU `< 3%`, không rò rỉ VRAM |
| QA-6 | **Kiểm chuẩn Windows 11 UI & Đa DPI (`SKILL-ui-windows-11.md` §15)** | Mica Alt & Acrylic xác nhận qua `DwmGetWindowAttribute`; ảnh PNG sáng + tối đã xem; đổi sáng/tối & màu nhấn Windows khi app đang mở -> đổi theo ngay; thanh tiêu đề kéo/nhấp đúp/Aero Snap mượt, `✕` đỏ; đúng ở `100% / 125% / 200%` & kéo qua màn khác DPI không vỡ; `Tab`/`Shift+Tab`/`Space`/`Enter`/`Esc`/`Alt+F4` đầy đủ; không cửa sổ console đen; bảng kiểm tại `docs/kiem-thu/` ghi rõ mọi hạng mục **chưa** thử được |

### 9.2 Đóng gói & Phân phối (Build & Release Profile)
- **Cargo Release Profile:**
  ```toml
  [profile.release]
  opt-level = 3
  lto = "thin"
  codegen-units = 1
  panic = "unwind"           # Giữ unwind để Panic Hook kịp che màn chiếu an toàn (ADR-006)
  debug = "line-tables-only"
  split-debuginfo = "packed" # Tách .pdb riêng, giữ sharestage.exe gọn < 8 MB
  ```
- **Windows Manifest (nhúng qua `winresource`):**
  - `dpiAwareness`: `PerMonitorV2`
  - `Common-Controls`: phiên bản `6.0.0.0`
  - `requestedExecutionLevel`: `asInvoker` (không yêu cầu UAC/Admin)
  - `activeCodePage`: `UTF-8`
- **Kênh phân phối:**
  - Mặc định phát hành **1 file portable `sharestage.exe` (`< 8 MB`)** — tải về chạy ngay trên máy công ty, không cần cài đặt.
  - Tùy chọn đóng gói `.msi` (WiX Toolset) và ký số **Authenticode** cho môi trường doanh nghiệp.

---

## 10. Lộ trình triển khai theo Milestone (Phased Delivery Roadmap)

```mermaid
flowchart LR
    M1["Milestone 1: Core Engine & D3D11 Pipeline"] --> M2["Milestone 2: Privacy Engine & Reliability"]
    M2 --> M3["Milestone 3: Windows 11 Native UI & Split-Screen"]
    M3 --> M4["Milestone 4: Hardening, QA Matrix & Release"]
```

| Milestone | Mục tiêu bàn giao có thể chạy thử (Deliverables) | Tiêu chí hoàn tất (Exit Criteria) |
| :--- | :--- | :--- |
| **Milestone 1** — Core Engine & D3D11 Pipeline | Khởi tạo Cargo workspace 6 crates; hoàn thiện `core-domain` + unit tests; dựng `ID3D11Device` + `capture-wgc` 1 cửa sổ -> blit ra `HdmiSink` & `TeamsStageSink` cơ bản + pass downsample `pip_rt` (`240x135`) | Chiếu được 1 cửa sổ ở 60fps lên HDMI và Stage Window; `cargo test -p core-domain` xanh 100% |
| **Milestone 2** — Privacy Engine & Reliability | `SetWinEventHook` + 250ms fallback Auto-Shield (`< 16 ms`); Smart Cursor Privacy; Freeze GPU snapshot; Privacy Curtain; xử lý thu nhỏ/đóng cửa sổ; `WDA_EXCLUDEFROMCAPTURE`; PII-redacted logging & Panic Curtain Hook | Vượt qua toàn bộ **QA-4 (Anti-Leak)** và integration test độ trễ `< 16 ms` |
| **Milestone 3** — Windows 11 Native UI & Split-Screen | Hoàn thiện trọn vẹn `crates/ui-hud` theo `SKILL-ui-windows-11.md` (`model/layout/paint/theme/text/gfx/window/menu/strings`): Control Center Mica Alt (`NavigationView`, `SettingsCard`, `ToggleSwitch`), Floating Pill Acrylic + Live PiP Flyout, Spotlight Quick Switcher + `ContentDialog`, Acrylic Tray Menu, shader chia đôi 2 cửa sổ, Global Hotkeys, lưu `config.toml` | Bộ test thuần `ui-hud` xanh 100%; xuất & duyệt đủ ảnh PNG **Sáng + Tối** ở `1.0` & `2.0` DPI; khởi động `< 150 ms` |
| **Milestone 4** — Hardening, QA Matrix & Release | Cắm/rút nóng HDMI, `WM_DPICHANGED`, phục hồi `DXGI_ERROR_DEVICE_REMOVED`, Single-Instance Mutex `Local\ShareStage.UI`, chạy đủ **QA-1 -> QA-6**, ghi biên bản vào `docs/kiem-thu/`, tối ưu & đóng gói `sharestage.exe` `< 8 MB` | Vượt qua đủ **QA-1 -> QA-6**, toàn bộ Checklist §15 của `SKILL-ui-windows-11.md` và ngân sách hiệu năng Mục 1.2 |

---

## 11. Phần để đội triển khai tự quyết (Explicitly Left to the Builder)

Mọi token màu WinUI 3, phông chữ `Segoe UI Variable` / `Segoe Fluent Icons`, kích thước thành phần, vật liệu Mica Alt / Acrylic và cấu trúc phân lớp `model -> layout -> paint` là **yêu cầu bắt buộc** theo `SKILL-ui-windows-11.md`. Đội triển khai được tự quyết các chi tiết kỹ thuật bên dưới miễn đạt đúng ngân sách hiệu năng và tiêu chí kiểm thử:

1. **Cơ chế biên dịch HLSL Shaders:** Biên dịch sẵn thành bytecode `.cso` trong `build.rs` (qua `fxc`/`dxc`) hoặc biên dịch lúc khởi động bằng `D3DCompile` từ chuỗi HLSL nhúng trong binary.
2. **Cách gắn biểu tượng System Tray:** Gọi trực tiếp Win32 `Shell_NotifyIconW` hoặc dùng crate `tray-icon` ở chế độ icon-only (menu chuột phải vẫn bắt buộc dùng `crates/ui-hud/src/menu.rs` Acrylic tự vẽ theo `SKILL-ui-windows-11.md` §9).
3. **Lựa chọn mã glyph `Segoe Fluent Icons` cho các nút phụ:** Ngoại trừ các glyph chuẩn đã chốt (`─ U+E921`, `□ U+E922`, khôi phục `U+E923`, `✕ U+E8BB`, hamburger `U+E700`, thông tin `U+E946`, xong `U+E930`, lỗi `U+E783`, màn hình `U+E7F8`), đội kỹ thuật chọn mã glyph phù hợp nhất cho Freeze, Curtain, Split và Privacy Lock.
4. **Cấu trúc tên file nội bộ bên trong các crate ngoài `ui-hud`:** Cách chia nhỏ file `.rs` bên trong `core-domain`, `win-platform`, `capture-wgc`, `render-d3d11` và `app`.
