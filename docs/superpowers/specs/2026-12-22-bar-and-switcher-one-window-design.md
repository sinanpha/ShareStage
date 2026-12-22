# Thiết kế: thanh nổi và bảng chọn cửa sổ là một cửa sổ, danh sách cuộn được

- **Ngày:** `2026-12-22`
- **Trạng thái:** người dùng chọn phương án A ("Một danh sách cuộn").
- **Phạm vi:** `crates/ui-hud`. Không đổi logic trình chiếu, quay, riêng tư.

## Vì sao

Thanh nổi và bảng chọn là hai cửa sổ rời. Bảng chỉ hiện 9 cửa sổ thường và 6 cửa sổ khóa, phần còn lại không có cách nào thấy ngoài tìm kiếm. Mỗi dòng có ba nút luôn hiện nên rối.

## Cách hoạt động

- **Một cửa sổ:** bấm tên cửa sổ trên thanh thì thanh mở rộng tại chỗ: hàng nút của thanh thành phần đầu, bên dưới là chế độ, đầu ra, ô tìm, danh sách, chân trang. Bấm lại tên cửa sổ, Esc, chọn xong hoặc bấm ra ngoài thì gập lại.
- **Hướng mở:** xuống dưới; khi phía dưới không đủ chỗ và phía trên rộng hơn (thanh ở đáy màn hình) thì mở lên, hàng nút nằm ở đáy. Thanh ở nửa phải giữ mép phải.
- **Kéo:** nắm phần tay cầm để kéo; thanh nhớ chỗ mới.
- **Riêng tư:** HDMI đang bật mà thanh nằm ở màn hình khác màn chính thì bảng mở giữa màn chính, để danh sách cửa sổ không hiện cho người xem.
- **Màn hình nhỏ:** danh sách ngắn lại cho vừa chỗ, các phần khác giữ nguyên.
- **Các nút của thanh khi đang mở:** Cài đặt, Thu nhỏ, Đóng sẽ gập bảng trước rồi mới làm việc của nút; Tạm dừng hình, Che màn, Ghim giữ bảng mở.
- **Danh sách cuộn:** chỉ danh sách cuộn, các phần khác đứng yên. Chiều cao không đổi khi gõ tìm. Nhóm "Đã ghim", "Đang mở", rồi "Đã khóa riêng tư" (nút Xem/Ẩn vẫn được nhớ). Không còn giới hạn số dòng; 9 dòng đầu có phím số. Khi đang tìm, cửa sổ khóa khớp tên luôn hiện dù mục này đang gập.
- **Dòng:** tên cửa sổ trên, tên app dưới; dòng đang chiếu được tô màu. Chia đôi, Ghim, Ẩn chỉ hiện khi rê chuột hoặc chọn bằng bàn phím, có chú thích khi rê. Nút Quay/Dừng/Nối ở tab Quay luôn hiện.
- **Bàn phím:** Lên/Xuống đi qua các dòng và cuộn theo; Tab như cũ.

## Các phương án

| Phương án | Đánh đổi |
| :--- | :--- |
| **A. Một danh sách cuộn (ĐÃ CHỌN)** | Mọi thứ ở một chỗ, tìm một lần ra cả cửa sổ khóa; tên app khóa hiện khi cuộn tới |
| B. Tab "Riêng tư" riêng | Danh sách ngắn hơn, tên app khóa không lộ; mở khóa tốn thêm một lần bấm |

Cách dựng: cửa sổ bảng chọn vẽ luôn hàng nút của thanh và nằm đè đúng lên thanh; thanh thật ở dưới được làm trong suốt nên nút trên taskbar không nhấp nháy. Một HWND đổi kiểu giữa hai dạng đã bị loại từ `2026-12-16-one-window-design.md` (thanh không được lấy focus, bảng thì cần để gõ).
