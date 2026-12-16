# Quick Switcher: mở khóa trong phiên và nút "Ẩn nhanh"

Ngày: 2026-12-16 · Trạng thái: đã duyệt

## Mục đích

Người dùng muốn đưa một cửa sổ bị khóa riêng tư (Zalo, Telegram…) vào danh sách chiếu được để chọn khi cần, thay vì bấm "Mở khóa tạm" là chiếu ngay. Họ cũng muốn khóa lại nhanh bằng một nút.

## Hành vi

1. Phần "Đã khóa riêng tư" trong Quick Switcher mở sẵn khi mở switcher; nút "Ẩn" vẫn thu gọn được.
2. "Mở khóa tạm" vẫn hiện hộp xác nhận. Câu chữ nói rõ cửa sổ sẽ vào danh sách chiếu được, chưa chiếu ngay. Bấm "Mở khóa" thì cửa sổ chuyển lên danh sách an toàn, không chiếu, switcher vẫn mở.
3. Dòng đã mở khóa có số thứ tự và chọn chiếu được như mọi dòng (Enter, phím số, "+2"). Thay nhãn "An toàn" bằng nút "Ẩn nhanh"; khi đang chiếu, nhãn "Đang chiếu" vẫn hiện.
4. Mở khóa sống suốt phiên: tới khi bấm "Ẩn nhanh", đóng cửa sổ, hoặc thoát app. Đổi cửa sổ chiếu không làm mất mở khóa.
5. Mở khóa gắn với đúng cặp (cửa sổ, luật đã khớp). Nếu tiêu đề đổi và một luật khác khớp (vd "OTP"), cửa sổ quay về vùng khóa; nếu đang chiếu, Watchdog che ngay như cũ.
6. "Ẩn nhanh" khi cửa sổ đang chiếu: Stage chuyển sang AutoShielded ngay (đóng cổng, vẽ lại).

## Thay đổi so với thiết kế gốc

Thiết kế gốc (2026-12-15, mục TemporaryGrant) thu hồi quyền mở khóa khi cửa sổ rời slot. Lõi `StageMachine` vẫn giữ đúng quy tắc đó: quyền (`TemporaryGrant`) vẫn bị thu hồi khi đổi cửa sổ. Phần "sống suốt phiên" nằm ở UI (`UiModel::session_unlocks`): mỗi lần chọn chiếu một cửa sổ đã mở khóa, UI gửi lại `GrantTemporaryUnlock` cho đúng cặp (cửa sổ, luật) trước `SelectPrimary`/`SelectSecondary`.

## Cách làm

- `core-domain`: thêm `StageEvent::RevokeTemporaryUnlock { hwnd }`. Thu hồi mọi quyền của `hwnd`; nếu `hwnd` đang Live và giờ bị chặn thì chuyển sang AutoShielded.
- `ui-hud` model: `session_unlocks: Vec<(WindowId, RuleId)>`; `filtered_safe_windows` gồm cả dòng đã mở khóa, `filtered_blocked_windows` loại chúng ra. `Target::SwitcherRelock(i)` = "Ẩn nhanh". Dọn mở khóa của cửa sổ đã đóng theo cùng quy tắc với ghim.
- Khi cửa sổ đang chiếu, runtime đánh giá nó kèm quyền nên trả về `Allowed`; model vẫn nhận ra đó là mở khóa trong phiên và giữ nút "Ẩn nhanh".
- Layout: dòng đã mở khóa thu hẹp để chừa chỗ cho nút "Ẩn nhanh" giữa dòng và nút ghim; thứ tự Tab: dòng → Ẩn nhanh → ghim → +2.
