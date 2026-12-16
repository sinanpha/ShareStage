# Thiết kế ngắn: Quick Switcher — Ghim cửa sổ & Sắp xếp theo ứng dụng

- **Ngày:** `2026-12-16`
- **Phạm vi:** `crates/ui-hud` (`model.rs`, `layout.rs`, `paint.rs`, `strings.rs`) + đồng bộ danh sách trong `crates/app/src/runtime.rs`
- **Cỡ việc:** Thay đổi nhỏ (không thêm crate, không đổi `config.toml`)

## 1. Mục đích (Why)
Khi họp, người dùng đổi qua lại giữa vài cửa sổ chiếu thường xuyên. Hiện Quick Switcher đánh số `1–9` theo thứ tự dùng gần nhất (z-order) nên số của từng cửa sổ thay đổi liên tục, khó nhớ phím. Cần:
1. **Ghim nhiều cửa sổ lên đầu** để chúng giữ số cố định `1, 2, 3…`.
2. **Sắp xếp phần còn lại theo ứng dụng** để dễ tìm.

## 2. Mục tiêu / Ngoài phạm vi / Điều tránh
- **Mục tiêu:** Ghim/bỏ ghim từng cửa sổ bằng 1 click (hoặc `Tab` + `Space`); cửa sổ ghim nằm trên cùng theo thứ tự ghim; phần còn lại sắp theo tên ứng dụng.
- **Ngoài phạm vi:** Lưu ghim qua lần tắt/mở app (người dùng đã chốt **chỉ trong phiên**); dòng tiêu đề nhóm theo ứng dụng (phương án B, đã loại); thanh cuộn cho danh sách > 9 cửa sổ.
- **Điều tránh:** Không được để ghim làm lộ cửa sổ nhạy cảm (ghim không bao giờ vượt qua Privacy Engine); không đổi hành vi số `1–9` / `Shift+số` hiện có ngoài thứ tự hàng.

## 3. Các phương án đã cân nhắc
| Phương án | Mô tả | Đánh đổi |
| :--- | :--- | :--- |
| **A. Chỉ sắp xếp (ĐÃ CHỌN)** | Ghim trên cùng + vạch ngăn mảnh; phần còn lại sắp theo ứng dụng, không có dòng tiêu đề | Gọn, giữ 9 hàng có số, chiều cao switcher gần như không đổi |
| B. Dòng tiêu đề theo ứng dụng | Thêm hàng "Excel · 2", "Chrome · 3"… | Trực quan hơn nhưng tốn ~5 hàng, vượt chiều cao màn laptop, cần thanh cuộn |

Người dùng chọn **A**.

## 4. Thiết kế

### 4.1 Trạng thái (`model.rs`)
- Thêm `UiModel::pinned_windows: Vec<WindowId>` — thứ tự trong `Vec` là thứ tự ghim. Không ghi vào `AppConfig`.
- **Vòng đời:** Khi runtime nạp danh sách cửa sổ mới (`apply_refreshed_window_list`), loại khỏi `pinned_windows` mọi `WindowId` không còn tồn tại (cửa sổ đã đóng). Thoát app = mất ghim.
- **Riêng tư (fail-closed):** Cửa sổ ghim mà bị Privacy Engine đánh giá `Blocked` (ví dụ tab đổi sang Gmail) **không** xuất hiện ở phần an toàn; ghim vẫn được giữ im lặng và cửa sổ tự quay lại vị trí ghim khi an toàn trở lại. Cửa sổ trong mục "Đã khóa riêng tư" không có nút ghim. *(Quyết định của người triển khai.)*

### 4.2 Thứ tự hiển thị
Hàm thuần mới thay cho thứ tự hiện tại của `filtered_safe_windows()` (dùng chung cho layout, paint, phím số và `Enter`):
1. Lọc: `Allowed` + khớp ô tìm kiếm (giữ như cũ).
2. Nhóm ghim: theo thứ tự trong `pinned_windows`.
3. Nhóm còn lại: gom theo `process_name` (không phân biệt hoa/thường); các ứng dụng xếp theo cửa sổ dùng gần nhất của ứng dụng đó (thứ tự liệt kê gốc, z-order); cùng ứng dụng thì giữ thứ tự dùng gần nhất. Cửa sổ không có tên tiến trình xuống cuối. *(Sửa 2026-12-16: bản đầu xếp A→Z, nhưng switcher chỉ hiện 9 hàng nên ứng dụng tên cuối bảng chữ cái như WINWORD.EXE bị đẩy ra ngoài và không bao giờ thấy. Người dùng chọn "ứng dụng dùng gần nhất".)*
4. Chỉ 9 hàng đầu hiển thị và có số `1–9` (giữ như cũ).

### 4.3 Giao diện (`layout.rs`, `paint.rs`, `strings.rs`)
```
 1  Phiếu giải trình… · WINWORD.EXE        [Đang chiếu]  📌  +2
 2  Book1 - Excel · EXCEL.EXE                            📌  +2
 ───────────────────────────────────────────────────────────────   <- vạch ngăn 1 px (divider), chỉ khi có ≥1 ghim và ≥1 không ghim
 3  YouTube · chrome.exe                                  ○  +2
```
- Thêm `Target::SwitcherTogglePin(idx)`: nút vuông cùng cỡ nút `+2`, đặt ngay bên trái `+2`, glyph `Segoe Fluent Icons` có sẵn trong `paint.rs`: chưa ghim `GLYPH_PIN (U+E718)` màu `text2`; đã ghim `GLYPH_PINNED (U+E840)` màu nhấn (`accent`) — giống nút ghim trên Floating Pill.
- Vạch ngăn dùng token `divider`, chèn giữa nhóm ghim và nhóm còn lại; chiều cao switcher tăng đúng phần vạch ngăn.
- Nút ghim tham gia vòng `Tab`/`Shift+Tab`; `Space`/`Enter` trên nút = bật/tắt ghim (không chiếu, không đóng switcher).
- Tooltip/nhãn truy cập trong `strings.rs`: `"Ghim lên đầu"` / `"Bỏ ghim"`.

### 4.4 Kiểm thử
- `model`: thứ tự ghim → theo ứng dụng; bỏ ghim; dọn ghim khi cửa sổ biến mất; ghim + bị `Blocked` không lộ ở phần an toàn; phím số trỏ đúng hàng sau sắp xếp; bật/tắt ghim không phát `UiCommand` chiếu.
- `layout`: không chồng lấn nút ghim / `+2` / nhãn ở DPI `1.0/1.25/1.5/2.0`; có vạch ngăn đúng điều kiện.
- `dump_png`: thêm trạng thái switcher có 2 cửa sổ ghim (sáng/tối, `1x/2x`).

## 5. Để người triển khai tự quyết
Tên hàm/biến cụ thể, cách truyền danh sách đã sắp xếp giữa `model` và `layout`, chiều rộng chính xác của nút ghim (miễn đúng chuẩn kích thước WinUI trong spec gốc).
