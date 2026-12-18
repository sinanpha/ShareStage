# Thiết kế: Hàng đầu Quick Switcher rõ ràng hơn (tab chế độ + công tắc đầu ra)

- **Ngày:** `2026-12-18`
- **Quy mô:** thay đổi nhỏ, chỉ trong `crates/ui-hud` (layout, paint, model, strings), không đụng logic trình chiếu hay quay.
- **Trạng thái:** đã được người dùng duyệt hướng thiết kế.

## 1. Vì sao

Hàng đầu hiện tại (`Chưa bật đầu ra trình chiếu` + `[HDMI] [Meet] [● Quay]`) làm người dùng thấy rối:

- Ba nút trông giống hệt nhau nhưng làm ba kiểu việc: HDMI và Meet là **công tắc bật/tắt đầu ra**, còn `● Quay` chỉ **chuyển sang tab Quay video** (chấm đỏ lại gợi ý "bấm là quay ngay").
- Quay nằm chung hàng với đầu ra trình chiếu nên trông như một đầu ra của sân khấu, trong khi nó độc lập.
- Bật/tắt chỉ phân biệt bằng màu nút; tiêu đề nói trạng thái bằng từ kỹ thuật ("đầu ra") thay vì nói bước tiếp theo.
- Dòng chú thích cho hai nút nằm xa hai nút đó.

**Mục tiêu:** nhìn một giây là biết đang ở chế độ nào, cái gì đang bật, và bấm vào đâu thì chuyện gì xảy ra.

## 2. Thiết kế

```
Tab Trình chiếu
┌──────────────────────────────────────────────────────────────────┐
│ ┃ Trình chiếu ┃  Quay video        Chiếu ra:  [○ HDMI]  [● Meet] │
│ Bước tiếp: vào Meet/Teams → Chia sẻ → chọn “ShareStage · …”      │
│ [🔍 Tìm cửa sổ cần chiếu…                                      ] │

Tab Quay video (đang quay)
┌──────────────────────────────────────────────────────────────────┐
│  Trình chiếu  ┃ ● 01:23 ┃                     [■ Dừng] [🎤 Mic] │
│ ● Đang quay “Book1 - Excel” · 01:23                              │
│ [🔍 Tìm cửa sổ cần quay…                                       ] │
```

1. **Tab chế độ bên trái (cả hai tab):** một khối điều khiển hai nửa `Trình chiếu | Quay video`, nửa đang chọn được tô nền. Thay cho nút `● Quay` (Present) và nút `← Trình chiếu` (Record). Bấm nửa còn lại = đổi tab, không bắt đầu/dừng gì.
2. **Khi đang quay / tự tạm ngưng / đang lưu:** nửa `Quay video` hiển thị trạng thái thay cho chữ — `● MM:SS` đỏ khi quay, khiên hổ phách + giờ khi tự tạm ngưng, `Đang lưu…` khi chốt file — ở cả hai tab, để đứng ở tab Trình chiếu vẫn thấy đang quay.
3. **Bên phải tab Trình chiếu:** nhãn phụ `Chiếu ra:` rồi hai công tắc `HDMI`, `Meet`. Mỗi công tắc có chấm trạng thái (○ tắt / ● bật) cộng màu nền nhấn khi bật, để bật/tắt không chỉ dựa vào màu.
4. **Bên phải tab Quay video:** giữ như hiện có — công tắc `🎤 Mic` ở mép phải, nút `Dừng` bên trái nó khi đang quay.
5. **Bỏ dòng tiêu đề trạng thái.** Dưới hàng điều khiển là một dòng gợi ý theo ngữ cảnh:
   - Rê chuột / focus bàn phím lên `HDMI` hoặc `Meet`: giải thích công tắc đó (ví dụ "HDMI: chiếu toàn màn hình ra màn phụ hoặc máy chiếu").
   - Có `output_notice` (thông báo một lần, ví dụ không có màn phụ): hiện thông báo đó.
   - Meet đang bật: giữ câu `Bước tiếp: …` hiện có.
   - HDMI đang bật, Meet tắt: "Đang chiếu ra màn phụ · bật Meet nếu cần chia sẻ online".
   - Chưa bật gì: "Bật HDMI hoặc Meet để người xem thấy cửa sổ bạn chọn".
   - Tab Quay video: giữ dòng trạng thái/mô tả quay hiện có (đang quay "…" · giờ, tạm ngưng vì riêng tư, hoặc mô tả quay độc lập).
6. Đủ 5 ngôn ngữ (`vi`, `en`, `zh`, `ja`, `ko`), sáng/tối, màu nhấn hệ thống, DPI 100%–300%; mọi điều khiển mới vẫn đi được bằng bàn phím (Tab/Enter/Space) như hiện có.

## 3. Mục tiêu / ngoài phạm vi / tuyệt đối tránh

- **Mục tiêu:** phân biệt rõ "đổi chế độ" với "bật đầu ra"; trạng thái bật/tắt và trạng thái quay đọc được ngay.
- **Ngoài phạm vi:** thanh nổi, cửa sổ Cài đặt, khay hệ thống, danh sách cửa sổ, chân trang.
- **Tránh:** đổi hành vi của HDMI/Meet/quay; làm chữ bị cắt ở ngôn ngữ dài (Việt) hoặc DPI cao; chồng lấn điều khiển (test layout hiện có phải tiếp tục đạt).

## 4. Các phương án đã cân nhắc

| Phương án | Đánh đổi |
| :--- | :--- |
| **Tab chế độ bên trái + công tắc đầu ra bên phải (ĐÃ CHỌN)** | Tách bạch hai loại thao tác, đồng nhất vị trí giữa hai tab; cần thêm một dòng gợi ý nên switcher cao hơn khoảng 18 px |
| Giữ một hàng nút, chỉ đổi kiểu nút Quay (viền, mũi tên `›`) | Ít thay đổi nhất nhưng vẫn để Quay lẫn với đầu ra, không giải quyết tiêu đề khó hiểu |
| Đưa HDMI/Meet xuống dòng riêng có mô tả cạnh từng nút | Rõ nhất về chú thích nhưng tốn chiều cao gấp đôi, đẩy danh sách cửa sổ xuống |

## 5. Để người làm tự quyết

- Kích thước chính xác của khối tab và công tắc, khoảng cách, tăng chiều cao switcher bao nhiêu (đề xuất: hàng điều khiển 40 px giữ nguyên, thêm ~18 px cho dòng gợi ý).
- Đặt tên `Target` mới cho hai nửa tab (có thể dùng lại `SwitcherOpenRecord` / `SwitcherBackToPresent` với nghĩa "chọn tab").
- Câu chữ chính xác cho 4 ngôn ngữ còn lại, theo đúng ý câu tiếng Việt ở trên.
- Cập nhật `dump_png` và test layout cho bố cục mới.
