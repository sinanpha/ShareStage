# Cửa sổ đang trình chiếu luôn nằm trên máy tính

**Vì sao:** lớp trình chiếu HDMI phủ kín máy chiếu. Nếu cửa sổ nguồn nằm trên chính máy chiếu thì nó bị che, người dùng không bấm được. Cửa sổ thật phải ở máy tính để thao tác, máy chiếu chỉ hiện hình.

## Hành vi
- Bật HDMI (nút, phím tắt, tự bật khi cắm, gắn lại khi máy chiếu đổi): cửa sổ nguồn nào nằm trên máy chiếu thì chuyển về màn hình chính. Chiếu hai cửa sổ thì áp dụng cho cả hai.
- HDMI đang bật mà chọn một cửa sổ nằm trên máy chiếu, hoặc mở lại một cửa sổ nguồn đang thu nhỏ và nó hiện ra trên máy chiếu: cũng chuyển.
- Cửa sổ đang phóng to thì vẫn phóng to; cửa sổ thường giữ vị trí tương đối, thu vừa vùng làm việc.
- Lớp trình chiếu phủ lên trước rồi mới chuyển, để người xem không thấy cửa sổ chạy.
- Tắt HDMI: cửa sổ ở lại máy tính.
- Báo một dòng "Đã chuyển cửa sổ về máy tính để bạn thao tác".

- Cửa sổ vừa mở lại từ thu nhỏ còn nằm ngoài mọi màn hình trong chốc lát: không coi là đang ở máy chiếu, đợi nó hiện ra rồi mới xét (trong giây đầu).
- Cửa sổ đang chiếu bị chính app của nó ẩn đi (đóng xuống khay, hay thu nhỏ khung nhóm tab) quá 0,4 giây: xử lý như thu nhỏ, thanh nổi báo "Đang giữ hình" và có nút "Mở lại".
- Đóng thanh nổi từ dock, thanh tác vụ hay Alt+F4: ẩn xuống khay như nút X, app vẫn mở lại được.

## Không làm
- Cửa sổ **toàn màn hình** (trình chiếu PowerPoint, F11) giữ nguyên chỗ: chuyển về sẽ che mất Presenter View trên máy tính.
- Không chuyển cửa sổ không được chọn để chiếu. Không cướp tiêu điểm bàn phím.
- Không can thiệp khi người dùng tự kéo cửa sổ sang máy chiếu lúc đang chiếu.

## Cách làm đã cân nhắc
- **Tự chuyển cửa sổ thật (chọn):** thao tác đầy đủ, đúng như app gốc.
- Gửi chuột/phím qua khung xem trước: nhiều app bỏ qua sự kiện giả, kéo thả và gõ dấu không ổn định.
- Chỉ nhắc người dùng tự chuyển: vẫn phải làm tay mỗi lần.
