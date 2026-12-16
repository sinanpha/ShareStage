# Quick Switcher: mở khóa trong phiên và nút "Ẩn nhanh"

Ngày: 2026-12-16 · Trạng thái: đã duyệt (sửa lần 2 cùng ngày: bỏ hộp xác nhận, "Ẩn nhanh" trên mọi dòng)

## Mục đích

Người dùng muốn đưa một cửa sổ bị khóa riêng tư (Zalo, Telegram…) vào danh sách chiếu được để chọn khi cần, thay vì bấm "Mở khóa tạm" là chiếu ngay. Họ cũng muốn giấu nhanh bất kỳ cửa sổ nào khỏi danh sách chiếu bằng một nút.

## Hành vi

1. Phần "Đã khóa riêng tư" trong Quick Switcher mở sẵn khi mở switcher; nút "Ẩn" vẫn thu gọn được.
2. "Mở khóa tạm" không hỏi lại: một lần bấm là cửa sổ chuyển lên danh sách chiếu được, không chiếu, switcher vẫn mở.
3. Mọi dòng trong danh sách chiếu được có nút "Ẩn nhanh" thay cho nhãn "An toàn"; dòng đang chiếu vẫn có nhãn "Đang chiếu".
4. "Ẩn nhanh" đưa cửa sổ xuống vùng "Đã khóa riêng tư" (cả cửa sổ vốn an toàn lẫn cửa sổ đã mở khóa). Bấm "Mở khóa tạm" ở đó để đưa nó lên lại.
5. Mở khóa và ẩn sống suốt phiên: tới khi đổi lại bằng nút, đóng cửa sổ, hoặc thoát app. Đổi cửa sổ chiếu không làm mất chúng.
6. Mở khóa gắn với đúng cặp (cửa sổ, luật đã khớp). Nếu tiêu đề đổi và một luật khác khớp (vd "OTP"), cửa sổ quay về vùng khóa; nếu đang chiếu, Watchdog che ngay như cũ.
7. "Ẩn nhanh" khi cửa sổ đang chiếu: cửa sổ rời Stage ngay như khi nó bị đóng. Còn cửa sổ khác thì Stage tiếp tục với cửa sổ đó; không còn gì thì Stage chuyển sang che màn.

## Thay đổi so với thiết kế gốc

Thiết kế gốc (2026-12-15, mục TemporaryGrant) thu hồi quyền mở khóa khi cửa sổ rời slot. Lõi `StageMachine` vẫn giữ đúng quy tắc đó. Phần "sống suốt phiên" nằm ở UI (`UiModel::session_unlocks`): mỗi lần chọn chiếu một cửa sổ đã mở khóa, UI gửi lại `GrantTemporaryUnlock` cho đúng cặp (cửa sổ, luật) trước `SelectPrimary`/`SelectSecondary`.

## Cách làm

- `core-domain`: `StageEvent::HideWindow(hwnd)` xử lý như `WindowClosed` (gỡ khỏi Stage, thu hồi mọi quyền của `hwnd`). Runtime đôn slot B lên khi slot A bị ẩn, như khi A đóng.
- `ui-hud` model: `session_unlocks: Vec<(WindowId, RuleId)>` và `session_hidden: Vec<WindowId>`. Một dòng thuộc vùng khóa khi bị ẩn, hoặc bị luật chặn mà chưa mở khóa đúng luật đó; còn lại thuộc danh sách chiếu được. `Target::SwitcherQuickHide(i)` = "Ẩn nhanh"; `Target::SwitcherUnlockBlocked(j)` bỏ ẩn và (nếu bị luật chặn) mở khóa. Dọn mở khóa và ẩn của cửa sổ đã đóng theo cùng quy tắc với ghim.
- Khi cửa sổ đã mở khóa đang chiếu, runtime đánh giá nó kèm quyền nên trả về `Allowed`; sau "Ẩn nhanh" nó vẫn ở vùng khóa nhờ `session_hidden`.
- Layout: mọi dòng chừa chỗ cho nút "Ẩn nhanh" giữa dòng và nút ghim; thứ tự Tab: dòng → Ẩn nhanh → ghim → +2.
- Hộp xác nhận mở khóa vẫn còn cho luồng "Tiếp tục chiếu" khi Stage đang bị che tự động.
