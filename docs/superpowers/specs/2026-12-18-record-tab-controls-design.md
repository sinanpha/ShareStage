# Thiết kế: Tab Quay video — chỉ nút mới quay/dừng, mic bật/tắt mọi lúc, mặc định lưu ra Desktop

- **Ngày:** `2026-12-18`
- **Quy mô:** thay đổi nhỏ–vừa: `ui-hud` (model, layout, paint, strings), `record-mf` (mic bật/tắt khi đang quay, thư mục mặc định), `app` (nối lệnh mic).
- **Trạng thái:** người dùng đã duyệt ("làm đi").

## 1. Vì sao

Dùng thử tab Quay video, người dùng thấy:
- Bấm vào bất kỳ đâu trên dòng cửa sổ cũng bắt đầu/dừng quay (`SwitcherSelectSafe` trong chế độ Record gọi `activate_record_safe`) → rất dễ bấm nhầm.
- Mic bị khóa trong lúc quay (mic chỉ mở lúc bắt đầu) → không bật/tắt linh hoạt được.
- Video mặc định lưu ở `Videos\ShareStage`; người dùng muốn mặc định là Desktop.

## 2. Thiết kế

1. **Chỉ nút có tác dụng (tab Quay video):** bấm chuột vào dòng (`SwitcherSelectSafe(i)` khi `switcher_mode == Record`) không làm gì; dòng không có hiệu ứng hover/pressed ở tab này. Chỉ nút `[● Quay]` / `[■ Dừng]` của dòng (`SwitcherRecordSafe(i)`) và nút `Dừng` ở đầu khung bắt đầu/dừng quay. Phím `1–9` và `Enter` (từ ô tìm kiếm) vẫn là phím tắt cho nút Quay của dòng tương ứng. Tab Trình chiếu giữ nguyên (bấm dòng = chiếu).
2. **Bấm Quay → khung chọn đóng ngay** (giữ hành vi hiện tại). Trạng thái quay hiện trên thanh nổi.
3. **Mic bật/tắt mọi lúc:**
   - Nút Mic ở đầu tab Quay bấm được cả khi đang quay / tự tạm ngưng (không còn khóa). Khi đang lưu (`Finalizing`) thì vẫn vô hiệu.
   - Thanh nổi (và header cửa sổ mở rộng, giữ đồng nhất `pill_row`) khi đang quay / tự tạm ngưng có thêm nút `🎤` giữa chip thời gian và nút Dừng: `[● 03:25] [🎤] [■]`. Trạng thái bật: biểu tượng mic thường; tắt: biểu tượng mic gạch chéo / mờ. Tooltip: "Tắt mic" / "Bật mic".
   - Bấm là đổi `recording.capture_mic`, lưu config ngay, và áp dụng ngay cho bản đang quay.
   - Khi mic tắt, phần mic trong video là im lặng; bật lại thì có tiếng từ thời điểm đó. Mic chỉ thật sự được mở (WASAPI) khi đang bật, để đèn báo mic của Windows luôn đúng.
   - Video luôn có rãnh âm thanh (AAC) kể cả khi lúc bắt đầu không có tiếng ứng dụng lẫn mic, để bật mic giữa chừng vẫn ghi được.
   - Nếu mở mic thất bại giữa chừng: tiếp tục quay không mic và báo bằng cảnh báo âm thanh hiện có (`AudioWarningKind`).
4. **Bấm Dừng** → lưu file, khung đóng, thanh nổi hiện "Đã lưu — mở thư mục" như hiện nay.
5. **Mặc định lưu ra Desktop:** khi `recording.output_dir` rỗng, thư mục lưu là Desktop của người dùng (thư mục đã biết của Windows, đúng cả khi OneDrive chuyển Desktop), không tạo thư mục con. Thẻ Cài đặt ghi "Mặc định: Màn hình nền (Desktop)" (5 ngôn ngữ). Ai đã chọn thư mục riêng thì giữ nguyên.

6. **Vị trí thanh nổi** (yêu cầu bổ sung cùng ngày):
   - **Mặc định ở góc dưới bên phải** vùng làm việc của màn hình chính (cách mép 12 px logic), thay cho vị trí cũ `[760, 12]`.
   - **Nhớ vị trí** người dùng kéo tới (đã có, `general.pill_position`), qua các lần mở app.
   - **Thu gọn cửa sổ mở rộng (nút ⚙) → thanh nổi về đúng vị trí trước khi mở rộng**, kể cả khi cửa sổ mở rộng đã bị đẩy lên/sang trái cho vừa màn hình. Hiện `collapse_to_pill` đặt thanh tại góc trên-trái của cửa sổ mở rộng — đó là lỗi cần sửa.

## 3. Mục tiêu / ngoài phạm vi / tuyệt đối tránh

- **Mục tiêu:** không còn quay/dừng do bấm nhầm; mic điều khiển được trong lúc quay; video ra Desktop mặc định.
- **Ngoài phạm vi:** nút Tạm dừng thủ công, chọn thiết bị mic, mức âm lượng mic, nút "về mặc định" cho thư mục.
- **Tránh:** mở mic khi người dùng chưa bật; file MP4 hỏng khi bật/tắt mic giữa chừng; đổi hành vi tab Trình chiếu; lệch timeline âm thanh/hình.

## 4. Các phương án đã cân nhắc (mic giữa chừng)

| Phương án | Đánh đổi |
| :--- | :--- |
| **Mở/đóng luồng mic WASAPI theo công tắc, bộ trộn coi mic tắt là im lặng; luôn tạo rãnh AAC (ĐÃ CHỌN)** | Đèn mic Windows đúng thực tế, timeline liền mạch vì bộ trộn vẫn chạy theo đồng hồ chung; cần quản lý vòng đời luồng mic trong lúc quay |
| Luôn mở mic từ đầu, chỉ tắt tiếng khi trộn | Đơn giản hơn nhưng đèn mic Windows sáng suốt buổi dù người dùng tắt mic — mất niềm tin về riêng tư |
| Mỗi lần đổi mic thì cắt sang file mới | Không cần đổi bộ trộn nhưng tạo nhiều file, trái kỳ vọng một bản quay một file |

## 5. Để người làm tự quyết

- Cách truyền lệnh mic từ UI xuống bộ quay (lệnh UI mới → runtime → `ActiveRecorder`), cách bộ trộn nhận biết mic đang tắt.
- Biểu tượng mic tắt cụ thể, kích thước nút mic trên thanh nổi (giữ thanh trong work area như `sync_pill_size` hiện làm).
- Cập nhật test/layout/dump ảnh tương ứng.
