# Nút tạm dừng / tiếp tục quay video

Ngày: 2026-12-20. Người dùng nói "thiếu nút tạm dừng quay" và duyệt đề xuất ("Làm theo đề xuất").

## Mục đích

Ngừng quay giữa chừng (sang việc khác, mở thứ không muốn quay) rồi quay tiếp vào **cùng một file liền mạch**, không phải dừng hẳn rồi quay file mới. Hiện bản quay chỉ tự tạm dừng vì riêng tư; người dùng không tự dừng được.

## Hành vi

- **Nút:**
  - Thanh nổi: nút **⏸** trong cụm quay màu đỏ, giữa đồng hồ và Mic (thứ tự: đồng hồ · ⏸/▶ · Mic · ■). Không đặt cạnh nút ⏸ "đóng băng hình trình chiếu" để khỏi nhầm.
  - Tab Quay video: nút **⏸ Tạm dừng** cạnh nút ■ Dừng ở đầu khung.
  - Đang tạm dừng: nút thành **▶ Tiếp tục**.
  - Bấm có tác dụng ngay, không hỏi; khung chọn không đóng.
  - Trong lúc đang lưu file (Finalizing) nút không bấm được (giống Mic).
- **Khi tạm dừng (do người dùng):**
  - Không ghi hình, không ghi tiếng; đồng hồ đứng yên (thời lượng file không tính phần tạm dừng) và **nhấp nháy** (~1 lần/giây).
  - Thanh nổi ghi "**Tạm dừng: <tiêu đề>**", chấm màu vàng.
  - Dòng trạng thái tab Quay: "**Tạm dừng · 00:20 · <tiêu đề>**".
  - Hình xem trước của cửa sổ đang quay vẫn chạy (để biết lúc tiếp tục sẽ quay gì).
- **Quy tắc:**
  - Dừng hẳn khi đang tạm dừng: vẫn hỏi "Dừng quay và lưu video?" như hiện tại, rồi lưu.
  - **Riêng tư luôn thắng:** đang tạm dừng vì riêng tư thì bấm Tiếp tục chỉ bỏ lựa chọn tạm dừng của người dùng — vẫn chưa ghi cho tới khi hết nội dung riêng tư; hiển thị giữ trạng thái riêng tư.
  - Người dùng đang tạm dừng mà gặp rồi hết nội dung riêng tư: vẫn **giữ tạm dừng**, không tự quay tiếp.
  - Quay nối sang cửa sổ khác khi đang tạm dừng: vẫn giữ tạm dừng.
  - Lựa chọn tạm dừng mất khi bản quay kết thúc (dừng, cửa sổ đóng); bản quay mới luôn bắt đầu ở trạng thái đang ghi.
  - Mic giữ nguyên lựa chọn bật/tắt.
- **Chữ mới** (đủ 5 ngôn ngữ): "Tạm dừng", "Tiếp tục", "Tạm dừng: {title}", "Tạm dừng · {elapsed} · {title}", gợi ý khi rê chuột "Tạm dừng quay" / "Quay tiếp".

## Không làm

Phím tắt riêng cho tạm dừng (thêm sau nếu cần).

## Ràng buộc

- Phần ghi video (`record-mf`) đã có "cổng" (`RecordGate`) đóng/mở không để lại khoảng trống và không tính thời gian khi đóng — dùng lại, không sửa `record-mf`.
- Trạng thái tạm dừng của người dùng nằm trong máy trạng thái quay (`core-domain`, `RecordMachine`) để mọi chỗ quyết định mở cổng (kể cả `desired_gate` trong runtime) đều tôn trọng nó.

## Các cách đã cân nhắc

1. **Cờ "người dùng tạm dừng" trong `RecordMachine`, cổng mở chỉ khi đang ghi và không tạm dừng — đã chọn.** Dùng lại cơ chế cổng, riêng tư và tạm dừng độc lập nhau.
2. Thêm trạng thái mới `UserPaused` vào máy trạng thái. Phải xử lý tổ hợp với tạm dừng riêng tư (thêm trạng thái chồng), nhiều chỗ khớp mẫu phải sửa — dễ sai.
3. Dừng file rồi nối file khi tiếp tục. Phức tạp, chất lượng nối kém — loại.
