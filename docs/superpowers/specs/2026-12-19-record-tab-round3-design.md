# Tab Quay video, vòng 3: khung không tự đóng, hỏi trước khi dừng, quay nối, mic sáng, "Đã lưu" trong tab

Ngày: 2026-12-19. Người dùng duyệt thiết kế ("làm đi") sau đề xuất trong hội thoại.

## 1. Mục đích

Người dùng dùng khung Quick Switcher (tab Quay video) như **bảng điều khiển quay**: bắt đầu quay, chuyển sang cửa sổ khác, dừng, xem file vừa lưu — tất cả tại một chỗ, không bị khung tự đóng làm đứt mạch thao tác. Dừng quay nhầm là mất mạch nội dung, nên cần hỏi lại. Biểu tượng mic gạch chéo bị đọc nhầm là "bị cấm".

## 2. Hành vi

### 2.1 Khung không tự đóng
- Trong tab Quay, bấm **Quay**, **Nối**, **Dừng** (ở dòng hoặc ở đầu khung) **không đóng khung**. Khung chỉ đóng bằng Esc, bấm ra ngoài, hoặc các cách đóng hiện có.
- Phím Enter / 1–9 trong tab Quay hoạt động như nút của dòng tương ứng, cũng không đóng khung.
- Tab Trình chiếu giữ nguyên hành vi hiện tại.

### 2.2 Hỏi xác nhận trước khi dừng
(Người dùng sửa giữa chừng: "không phải bấm hai lần để dừng, mà hỏi trước đồng ý dừng".)
- Bấm **Dừng** (nút Dừng của dòng đang quay, nút Dừng ở đầu khung, Enter/1–9 trên dòng đang quay, nút ■ trên thanh nổi / header cửa sổ mở rộng) → hiện **hộp xác nhận** ngay trong khung Quick Switcher (tab Quay), phủ lên nội dung khung (nền mờ phía sau, khung vẫn thấy):
  - Câu hỏi: **"Dừng quay và lưu video?"**, dòng phụ là tiêu đề cửa sổ đang quay.
  - Hai nút: **[Dừng và lưu]** (nút đỏ) và **[Tiếp tục quay]** (nút thường).
  - Enter = Dừng và lưu; Esc hoặc bấm ra ngoài hộp = Tiếp tục quay (huỷ). Esc lần đầu chỉ đóng hộp, không đóng khung.
  - Khi hộp đang mở, các nút khác trong khung không bấm được (hộp là modal trong khung).
  - Không tự hết hạn.
- Bấm ■ trên thanh nổi / header khi khung đang đóng → mở khung ở tab Quay với hộp xác nhận hiện sẵn. Chọn xong (dừng hoặc huỷ) khung vẫn mở.
- Bản quay tự kết thúc (cửa sổ bị đóng…) hoặc chuyển sang đang lưu khi hộp đang mở → hộp tự đóng.
- Phím tắt toàn cục (nếu có thao tác dừng bằng phím tắt) dừng ngay, không hỏi.

### 2.3 Chế độ quay nối
- Công tắc **"Quay nối"** ở đầu tab Quay, cạnh nút Mic. Nhớ lựa chọn (`recording.chain_mode`, mặc định tắt). Đổi được bất cứ lúc nào trừ lúc đang lưu file.
- **Bật**, khi đang quay (kể cả đang tạm dừng riêng tư): các dòng khác (không phải dòng đang quay) hiện nút **"Nối"** thay cho "Quay". Bấm "Nối" → bản quay chuyển sang cửa sổ đó, **cùng file**, đồng hồ chạy tiếp, không hỏi lại.
  - Khung hình file giữ kích thước của cửa sổ đầu tiên; cửa sổ mới được co/giãn vừa khung, giữ tỉ lệ, phần thừa là viền đen (giống khi cửa sổ đổi kích thước giữa lúc quay).
  - Tiếng ứng dụng chuyển sang tiến trình của cửa sổ mới (nếu bật thu tiếng ứng dụng). Mic không đổi.
  - Tên file giữ theo ứng dụng đầu tiên.
  - Quyền riêng tư: cửa sổ mới phải được phép quay như khi bắt đầu quay (danh sách chỉ hiện cửa sổ an toàn hoặc đã mở khóa tạm). Sau khi chuyển, các quy tắc tự tạm dừng (đổi tiêu đề, cửa sổ bị chặn…) áp dụng cho cửa sổ mới.
  - Nếu không mở được nguồn quay cửa sổ mới: vẫn quay cửa sổ cũ, hiện một thông báo lỗi ngắn ("Không chuyển được sang cửa sổ này").
- **Tắt**, khi đang quay: các dòng khác vẫn hiện "Quay". Bấm → hộp xác nhận (cùng kiểu §2.2): **"Lưu bản đang quay và quay cửa sổ này?"**, nút **[Lưu và quay mới]** / **[Tiếp tục quay]**. Đồng ý → lưu bản đang quay rồi quay cửa sổ đó thành file mới (hành vi hiện có).
- Khi không quay: công tắc không ảnh hưởng gì, các dòng hiện "Quay".

### 2.4 Mic dạng công tắc sáng
- Nút Mic ở đầu tab Quay và nút mic trên thanh nổi / header:
  - **Bật**: nền màu nhấn (accent) sáng, biểu tượng mic màu chữ trên nền nhấn. Nút ở đầu tab ghi "Mic: Bật".
  - **Tắt**: nút thường (nền nút mặc định), biểu tượng mic thường, màu chữ phụ (mờ hơn), **không gạch chéo**. Nút ở đầu tab ghi "Mic: Tắt".
  - Khi đang lưu file (Finalizing): kiểu vô hiệu như hiện tại.
- Công tắc "Quay nối" dùng cùng kiểu sáng/thường.

### 2.5 "Đã lưu" trong tab Quay
- Sau khi lưu xong một bản quay, dòng trạng thái dưới hai tab của tab Quay hiện: **"✓ Đã lưu · <tên file>"** và nút **"Mở thư mục"** (mở Explorer, chọn file — như chip hiện tại). Dòng này giữ cho tới khi bắt đầu quay bản mới (không tự hết hạn); nếu mở app lại thì không còn.
- Thanh nổi / header **không còn** chip "✓ 📁" (trạng thái Saved hiển thị như Idle trên thanh).
- Dừng bằng phím tắt khi khung đang đóng: người dùng thấy dòng "Đã lưu" ở lần mở khung tiếp theo.

## 3. Ngoài phạm vi
- Ghép nhiều file đã quay; chọn kích thước khung hình file; quay nối giữa hai lần mở app.
- Hộp thoại xác nhận dạng cửa sổ hệ thống riêng.
- Hỏi xác nhận cho phím tắt toàn cục.

## 4. Ràng buộc
- Chuỗi mới: đủ 5 ngôn ngữ (vi/en/zh/ja/ko), không dấu `!`, tiếng Anh không có chữ tiếng Việt, cùng placeholder.
- Thanh nổi và header giữ parity `pill_row`; thanh nổi nằm trong vùng làm việc ở mọi DPI; neo mép (vòng 2) giữ nguyên.
- Cấu hình cũ vẫn đọc được (`chain_mode` mặc định false qua serde default).
- Không bao giờ quay cửa sổ không được phép; chuyển nguồn không làm hỏng file (file vẫn hoàn tất được nếu chuyển lỗi).
- CI: fmt, clippy `-D warnings`, test toàn workspace. Commit không có dòng `Co-Authored-By: Claude`.

## 5. Các cách đã cân nhắc
- **Xác nhận dừng**: (a) bấm hai lần tại chỗ — đề xuất ban đầu, người dùng bác; (b) hộp xác nhận trong khung — chọn theo yêu cầu người dùng ("hỏi trước đồng ý dừng"), không cần cửa sổ hệ thống; (c) MessageBox của Windows — lệch phong cách app, che màn hình đang quay.
- **Quay nối**: (a) công tắc chế độ, nút "Nối" trên từng dòng — chọn: người dùng nói "có chế độ quay nối"; (b) luôn nối, muốn file mới thì Dừng trước — mất cách nhanh để bắt đầu file mới; (c) ghép file sau khi quay — nặng, không đúng ý "quay nối vào".
- **Cách chuyển nguồn trong bộ ghi**: (a) trong luồng ghi, thay nguồn WGC và luồng tiếng ứng dụng, khung hình đi qua đường co giãn sẵn có — chọn: tái dùng cơ chế đổi kích thước đã có test; (b) mở bộ ghi mới và nối file sau — phức tạp, dễ lệch tiếng/hình.

## 6. Để lại cho người làm
- Vị trí chính xác của công tắc "Quay nối" trong hàng đầu khung, độ rộng nút, kích thước và vị trí hộp xác nhận trong khung (gợi ý: thẻ giữa khung, rộng ~420 px logic).
