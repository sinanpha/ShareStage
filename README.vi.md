<div align="center">

<img src="docs/images/logo.png" width="96" alt="Logo ShareStage" />

# ShareStage: chia sẻ màn hình riêng tư cho Windows

**Chỉ chiếu đúng một cửa sổ lên máy chiếu HDMI, Google Meet hoặc Microsoft Teams. Phần còn lại trên màn hình của bạn vẫn riêng tư.**

[English](README.md) · **Tiếng Việt** · [简体中文](README.zh-CN.md) · [日本語](README.ja.md) · [한국어](README.ko.md)

[![Bản mới nhất](https://img.shields.io/github/v/release/sinanpha/ShareStage?label=t%E1%BA%A3i%20v%E1%BB%81&color=4cc2ff)](https://github.com/sinanpha/ShareStage/releases/latest)
[![Lượt tải](https://img.shields.io/github/downloads/sinanpha/ShareStage/total?label=l%C6%B0%E1%BB%A3t%20t%E1%BA%A3i&color=4cc2ff)](https://github.com/sinanpha/ShareStage/releases)
[![CI](https://img.shields.io/github/actions/workflow/status/sinanpha/ShareStage/ci.yml?branch=main&label=CI)](https://github.com/sinanpha/ShareStage/actions/workflows/ci.yml)
[![Giấy phép MIT](https://img.shields.io/github/license/sinanpha/ShareStage?color=green)](LICENSE)
![Windows 10 | 11](https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4?logo=windows&logoColor=white)
![Viết bằng Rust](https://img.shields.io/badge/vi%E1%BA%BFt%20b%E1%BA%B1ng-Rust-dea584?logo=rust&logoColor=white)

[**Tải bộ cài cho Windows**](https://github.com/sinanpha/ShareStage/releases/latest/download/ShareStage-Setup-x64.exe) ·
[Bản portable (ZIP)](https://github.com/sinanpha/ShareStage/releases/latest/download/ShareStage-Portable-x64.zip) ·
[Tính năng](#tinh-nang) ·
[Cách hoạt động](#cach-hoat-dong) ·
[Hỏi đáp](#hoi-dap)

<img src="docs/images/hero.vi.png" alt="Thanh điều khiển nổi và bộ chuyển cửa sổ của ShareStage trên Windows 11, đang chiếu một file Excel lên HDMI và Google Meet" width="100%" />

</div>

---

## Vì sao cần ShareStage?

Nếu bạn hay thuyết trình trong các buổi họp vừa trực tiếp vừa online, chắc hẳn bạn từng phải chọn một trong ba cách:

- **Nhân bản cả màn hình** lên máy chiếu, và cả phòng thấy tin nhắn, email, thông báo của bạn.
- **Chia sẻ toàn màn hình** trên Google Meet hoặc Microsoft Teams, với cùng rủi ro đó.
- **Chia sẻ từng cửa sổ**, rồi mỗi lần đổi sang app khác lại phải dừng và chia sẻ lại.

**ShareStage** giải quyết cả ba. Nó tạo cho bạn một **sân khấu trình chiếu**. Bạn chọn cửa sổ nào lên sân khấu ngay trên một thanh nổi nhỏ, và nó chỉ hiện **đúng cửa sổ đó**:

- toàn màn hình trên **máy chiếu HDMI hoặc màn hình phụ**, và
- trong một cửa sổ **"ShareStage · Trình chiếu"** mà bạn chỉ cần chia sẻ **một lần** trên Google Meet, Microsoft Teams, Zoom hay bất kỳ app họp nào.

Bạn đổi cửa sổ trình chiếu bao nhiêu lần cũng được. Cuộc họp không cần chia sẻ lại, và không có gì khác trên màn hình bị lộ ra.

<a id="tinh-nang"></a>

## Tính năng

### 🎯 Chiếu đúng một cửa sổ, hoặc hai cửa sổ cạnh nhau
- Đưa bất kỳ app nào lên sân khấu (PowerPoint, Excel, tab trình duyệt, PDF, VS Code) chỉ bằng **một cú bấm** hoặc **phím tắt**.
- **Chia đôi** để chiếu hai cửa sổ cùng lúc, theo tỉ lệ **50/50, 60/40 hoặc 40/60**.
- Hình giữ đúng tỉ lệ, có viền đen gọn gàng, và được lấy thẳng từ GPU bằng **Windows Graphics Capture** và **Direct3D 11**.

### 🖥️ Máy chiếu HDMI và họp online cùng lúc
- **Đầu ra HDMI** phủ kín màn hình mở rộng, không viền, không phải kéo cửa sổ sang hay dò tìm con trỏ trên màn chiếu.
- **Cửa sổ Meet / Teams**: chia sẻ một lần, rồi thoải mái đổi nội dung bên dưới.
- Hai đầu ra độc lập: rút cáp HDMI giữa buổi họp cũng không làm rớt phần chia sẻ online.

### 🔒 Bảo vệ riêng tư có sẵn
- **Mở app lên chưa chiếu gì cả.** Bạn tự chọn nội dung trình chiếu.
- **App riêng tư bị chặn khỏi sân khấu:** mặc định chặn Zalo, Telegram, WhatsApp, Signal, Viber, 1Password, KeePassXC, Bitwarden, Enpass, Outlook và Thunderbird. Bạn sửa danh sách lúc nào cũng được.
- **Tự che:** thêm quy tắc tiêu đề của riêng bạn (ví dụ *Gmail*, *OTP*, *Bảng lương*). Nếu cửa sổ đang chiếu chuyển sang tab khớp quy tắc, sân khấu tự che trước khung hình kế tiếp.
- **Đóng băng** (`Ctrl+Alt+F`) giữ nguyên hình đang chiếu trong lúc bạn tra cứu việc khác.
- **Che màn hình** (`Ctrl+Alt+B`) hiện màn chờ dịu mắt chỉ bằng một phím.
- **Thanh điều khiển không lọt vào hình chia sẻ**, nên người xem không bao giờ thấy thanh của ShareStage. Con trỏ chuột cũng có thể được ẩn khi nằm trên cửa sổ riêng tư.
- **Hoàn toàn offline:** không tài khoản, không gửi dữ liệu thống kê, không kết nối mạng, không lưu ảnh màn hình ra ổ đĩa.

<p align="center">
  <img src="docs/images/floating-bar.vi.png" alt="Thanh nổi gọn của ShareStage ở chế độ tối và sáng, với các nút đóng băng, che, ghim và cài đặt" width="70%" />
</p>

### ⚡ Đổi cửa sổ nhanh, ưu tiên bàn phím
- **Bộ chuyển nhanh** (`Ctrl+Alt+Space`): gõ để tìm cửa sổ, hoặc bấm **1–9** để đưa cửa sổ lên sân khấu.
- **Ghim** các cửa sổ hay dùng lên đầu, sắp xếp theo ứng dụng.
- **Rê chuột lên thanh** để xem ảnh thu nhỏ trực tiếp của đúng những gì người xem đang thấy.

<p align="center">
  <img src="docs/images/quick-switcher.vi.png" alt="Bộ chuyển cửa sổ của ShareStage liệt kê cửa sổ để chiếu, cửa sổ đã ghim và các app riêng tư bị chặn" width="85%" />
</p>

### 🪟 Giao diện chuẩn Windows 11
- Thanh nổi gọn, không chiếm chỗ làm việc, bấm ⚙ là mở rộng thành cửa sổ Cài đặt đầy đủ.
- Hiệu ứng Mica và Acrylic, bo góc, chế độ sáng và tối, theo **màu nhấn** của Windows, cập nhật ngay không cần mở lại app.
- Biểu tượng ở khay hệ thống, tùy chọn **khởi động cùng Windows**, hiển thị sắc nét ở mọi mức thu phóng từ 100% đến 200% trở lên.
- Giao diện có **Tiếng Việt, English, 简体中文, 日本語 và 한국어**.

<p align="center">
  <img src="docs/images/control-center.vi.png" alt="Cửa sổ Cài đặt của ShareStage: xem trước trực tiếp, kiểu chia đôi, bật tắt máy chiếu HDMI và cửa sổ Meet, cùng các tùy chọn riêng tư" width="100%" />
</p>

### 🪶 Nhỏ gọn và nhẹ
- **Một file chạy 3,5 MB**, viết bằng **Rust**. Không Electron, không WebView, không cần .NET, không driver, và **không cần quyền quản trị (admin)**.
- Đo thực tế khi chiếu một cửa sổ có chuyển động lên Google Meet: khoảng **7% của một nhân CPU, 2% GPU và 43 MB RAM**. Khi đóng băng hoặc che, chỉ còn khoảng **1–2% CPU và 0% GPU**.

## Tải về và cài đặt

| Gói | Phù hợp với |
| --- | --- |
| [**ShareStage-Setup-x64.exe**](https://github.com/sinanpha/ShareStage/releases/latest/download/ShareStage-Setup-x64.exe) | Đa số người dùng. Cài riêng cho tài khoản của bạn (không hỏi quyền admin), có lối tắt trong Start menu và mục gỡ cài đặt. |
| [**ShareStage-Portable-x64.zip**](https://github.com/sinanpha/ShareStage/releases/latest/download/ShareStage-Portable-x64.zip) | USB và máy bị khóa quyền cài đặt. Giải nén rồi chạy `sharestage.exe`. |

**Yêu cầu:** Windows 10 bản 2004 trở lên, hoặc Windows 11 (64-bit). Một số điểm cộng của Windows 11, như chụp không viền và nền Mica, được dùng khi máy hỗ trợ.

> **Windows SmartScreen:** bộ cài chưa được ký số, nên Windows có thể báo *"Windows protected your PC"*. Bấm **More info → Run anyway**. Mỗi bản phát hành đều kèm mã SHA-256 để bạn kiểm tra file tải về.

<a id="cach-hoat-dong"></a>

## Cách hoạt động

```mermaid
flowchart LR
    A["Cửa sổ bạn chọn<br/>(PowerPoint, Excel, trình duyệt…)"] -->|Windows Graphics Capture| S(("Sân khấu<br/>ShareStage"))
    P["App riêng tư<br/>(chat, mail, mật khẩu)"] -. bị chặn .-x S
    S -->|toàn màn hình| H["Máy chiếu HDMI /<br/>màn hình phụ"]
    S -->|chia sẻ một lần| M["Cửa sổ “ShareStage · Trình chiếu”<br/>→ Google Meet · Microsoft Teams · Zoom"]
    B["Thanh nổi &amp; bộ chuyển<br/>(ẩn khỏi hình chia sẻ)"] -->|đổi · đóng băng · che| S
```

1. **Mở ShareStage.** Thanh nổi nhỏ hiện ra và biểu tượng ở khay hệ thống sẵn sàng. Chưa có gì được chiếu.
2. **Chọn cửa sổ** trên thanh, hoặc bấm `Ctrl+Alt+Space`.
3. **Bật đầu ra:**
   - **HDMI** phủ kín màn hình phụ hoặc máy chiếu.
   - **Meet** mở cửa sổ *ShareStage · Trình chiếu*. Trên Google Meet hoặc Microsoft Teams, bấm **Chia sẻ màn hình → Cửa sổ** và chọn nó một lần.
4. **Trình chiếu.** Đổi cửa sổ, chia đôi, đóng băng hay che lúc nào cũng được. Người xem chỉ luôn thấy sân khấu.

## Phím tắt

| Thao tác | Phím mặc định |
| --- | --- |
| Mở bộ chuyển cửa sổ | `Ctrl+Alt+Space` |
| Đóng băng / tiếp tục hình | `Ctrl+Alt+F` |
| Bật / tắt màn che | `Ctrl+Alt+B` |
| Bật / tắt máy chiếu HDMI | `Ctrl+Alt+P` |
| Mở / ẩn cửa sổ Meet | `Ctrl+Alt+T` |
| Một cửa sổ ↔ chia đôi | `Ctrl+Alt+S` |
| Tiếp tục sau khi tự che | `Ctrl+Alt+R` |
| Chiếu cửa sổ số 1–9 (trong bộ chuyển) | `1` – `9` |

Bạn đổi được mọi phím trong **Cài đặt → Phím tắt**. ShareStage sẽ báo nếu phím đó đã bị app khác dùng.

## Cấu hình

Cài đặt được lưu ở `%APPDATA%\ShareStage\config.toml` và thay đổi ngay từ cửa sổ Cài đặt. Để thêm quy tắc tự che, sửa phần privacy:

```toml
[privacy]
blocked_processes = ["zalo.exe", "telegram.exe", "mybank.exe"]

[[privacy.blocked_title_regexes]]
label = "Mail và mã xác thực"
pattern = "(?i)\\b(gmail|otp|lương|mật)\\b"
```

Nhật ký (đã lọc bỏ thông tin cá nhân) nằm ở `%LOCALAPPDATA%\ShareStage\logs`.

<details>
<summary><b>Thêm ảnh chụp màn hình</b></summary>

<p align="center">
  <img src="docs/images/live-preview.vi.png" alt="Ảnh xem trước trực tiếp hiện ra khi rê chuột lên thanh ShareStage" width="60%" /><br/>
  <em>Rê chuột lên thanh để thấy đúng những gì người xem đang thấy.</em>
</p>

<p align="center">
  <img src="docs/images/light-and-dark.vi.png" alt="Cửa sổ Cài đặt của ShareStage ở chế độ sáng và tối" width="100%" />
</p>

<p align="center">
  <img src="docs/images/unlock-dialog.vi.png" alt="Hộp xác nhận khi muốn tạm chiếu một app riêng tư" width="60%" /><br/>
  <em>Muốn chiếu app riêng tư phải xác nhận rõ ràng, và chỉ mở khóa tạm thời.</em>
</p>

</details>

<a id="hoi-dap"></a>

## Hỏi đáp

<details>
<summary><b>Làm sao chia sẻ đúng một cửa sổ trên Google Meet hoặc Microsoft Teams mà không phải chia sẻ lại mỗi lần đổi?</b></summary>

Bật **Meet** trong ShareStage rồi chia sẻ cửa sổ *ShareStage · Trình chiếu* trong cuộc họp **một lần**. Từ đó trở đi, bạn đổi nội dung trên thanh ShareStage hoặc bằng `Ctrl+Alt+Space`. Cuộc họp vẫn chia sẻ đúng cửa sổ đó nên không bao giờ phải dừng và chia sẻ lại.
</details>

<details>
<summary><b>Làm sao chiếu lên máy chiếu mà không lộ desktop, thông báo hay tin nhắn?</b></summary>

Bật **HDMI** trong ShareStage, trước hay sau khi cắm dây đều được: có màn hình là chiếu ngay. Nếu Windows đang nhân đôi màn hình hoặc tắt máy chiếu, ShareStage tự chuyển sang chế độ **Mở rộng (Extend)** cho bạn. Máy chiếu chỉ hiện cửa sổ bạn chọn, toàn màn hình. Màn hình laptop vẫn là của riêng bạn.
</details>

<details>
<summary><b>Có dùng được với Zoom, Webex, Discord hay OBS không?</b></summary>

Được. Cửa sổ trình chiếu là một cửa sổ bình thường, nên app nào chia sẻ hoặc quay được một cửa sổ đều dùng được. Nút ghi *Meet* chỉ vì Google Meet và Microsoft Teams là phổ biến nhất.
</details>

<details>
<summary><b>Người xem có thấy thanh điều khiển của ShareStage không?</b></summary>

Không. Thanh nổi, bộ chuyển, ảnh xem trước và menu đều được chính Windows loại khỏi mọi bản chụp màn hình, nên không xuất hiện trên Meet, Teams, bản ghi hình, ảnh chụp hay máy chiếu.
</details>

<details>
<summary><b>ShareStage có miễn phí không? Có thu thập dữ liệu không?</b></summary>

ShareStage miễn phí và mã nguồn mở theo giấy phép MIT. App **không kết nối mạng**, không thu thập dữ liệu và không cần tài khoản. Mọi thứ nằm trên máy bạn.
</details>

<details>
<summary><b>Có cần quyền quản trị (admin) không?</b></summary>

Không. Bộ cài chỉ cài cho tài khoản của bạn, còn bản portable chạy được từ bất kỳ thư mục nào.
</details>

## Tự build từ mã nguồn

Bạn cần [Rust](https://rustup.rs/) (bản stable, toolchain MSVC) trên Windows 10 hoặc 11.

```powershell
git clone https://github.com/sinanpha/ShareStage.git
cd ShareStage
cargo build --release -p app
.\target\release\sharestage.exe
```

Chạy test: `cargo test --workspace`. Cấu trúc mã nguồn và cách build bộ cài được mô tả trong [README tiếng Anh](README.md#build-from-source).

## Đóng góp

Rất hoan nghênh báo lỗi, góp ý và pull request. Với thay đổi lớn, hãy [mở issue](https://github.com/sinanpha/ShareStage/issues) trước. Nếu ShareStage từng cứu bạn khỏi một tình huống khó xử trong cuộc họp, một ⭐ sẽ giúp nhiều người khác tìm thấy nó.

## Giấy phép

[MIT](LICENSE) © 2026 sinanpha

<sub>Từ khóa: chia sẻ màn hình riêng tư, chia sẻ một cửa sổ, chia sẻ màn hình Google Meet, chia sẻ màn hình Microsoft Teams, trình chiếu máy chiếu HDMI, phần mềm thuyết trình Windows 11, ẩn thông báo khi trình chiếu, trình chiếu màn hình phụ.</sub>
