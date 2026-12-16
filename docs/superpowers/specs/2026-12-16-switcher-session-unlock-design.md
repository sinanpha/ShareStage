# Quick Switcher: mở khóa / ẩn theo app, có ghi nhớ

Ngày: 2026-12-16 · Trạng thái: đã duyệt (sửa lần 3 cùng ngày: bỏ hộp xác nhận, nút "Ẩn" trên mọi dòng, nhớ lựa chọn theo app)

## Mục đích

Người dùng muốn đưa một cửa sổ bị khóa riêng tư (Zalo, Telegram…) vào danh sách chiếu được để chọn khi cần, thay vì bấm "Mở khóa tạm" là chiếu ngay. Họ cũng muốn giấu nhanh bất kỳ cửa sổ nào khỏi danh sách chiếu bằng một nút.

## Hành vi

1. Phần "Đã khóa riêng tư" mở sẵn lần đầu; nút thu gọn/mở rộng nhớ lựa chọn cho lần sau.
2. "Mở khóa tạm" không hỏi lại: một lần bấm là cửa sổ chuyển lên danh sách chiếu được, không chiếu, switcher vẫn mở.
3. Mọi dòng trong danh sách chiếu được có nút "Ẩn" thay cho nhãn "An toàn"; dòng đang chiếu vẫn có nhãn "Đang chiếu".
4. "Ẩn" áp cho cả app (theo tên tiến trình): mọi cửa sổ của app đó xuống vùng "Đã khóa riêng tư" và rời Stage. Bấm "Mở khóa tạm" ở đó để đưa app lên lại.
5. Lựa chọn ẩn / mở khóa được lưu vào `config.toml` ngay khi bấm và còn nguyên sau khi tắt mở lại app, cho tới khi người dùng đổi lại bằng nút.
6. Mở khóa gắn với đúng cặp (app, nhãn luật đã khớp). Nếu tiêu đề đổi và một luật khác khớp (vd "OTP"), cửa sổ quay về vùng khóa; nếu đang chiếu, Watchdog che ngay như cũ.
7. "Ẩn" khi cửa sổ đang chiếu: cửa sổ rời Stage ngay như khi nó bị đóng. Còn cửa sổ khác thì Stage tiếp tục với cửa sổ đó; không còn gì thì Stage chuyển sang che màn.

## Thay đổi so với thiết kế gốc

Thiết kế gốc (2026-12-15, mục TemporaryGrant) thu hồi quyền mở khóa khi cửa sổ rời slot. Lõi `StageMachine` vẫn giữ đúng quy tắc đó. Phần ghi nhớ nằm ở cấu hình (`privacy.switcher_unlocked_apps`): mỗi lần chọn chiếu một cửa sổ của app đã mở khóa, UI gửi lại `GrantTemporaryUnlock` cho đúng luật trước `SelectPrimary`/`SelectSecondary`.

## Cách làm

- `core-domain`: `StageEvent::HideWindow(hwnd)` xử lý như `WindowClosed` (gỡ khỏi Stage, thu hồi mọi quyền của `hwnd`). Runtime đôn slot B lên khi slot A bị ẩn, như khi A đóng.
- `core-domain` config (`PrivacyConfig`): `switcher_hidden_apps: Vec<String>` (tên tiến trình, chữ thường), `switcher_unlocked_apps: Vec<UnlockedApp { process, rule }>` (`rule` = nhãn luật), `switcher_show_blocked: bool` (mặc định `true`). File cấu hình cũ không có các trường này vẫn đọc được.
- `ui-hud` model: đọc thẳng ba trường trên. Bấm nút thì sửa `UiModel::config` ngay (switcher đổi tức thì) rồi phát `SaveConfig` để lưu. Một dòng thuộc vùng khóa khi app bị ẩn, hoặc bị luật chặn mà app chưa mở khóa đúng luật đó. `unlock_cache` nhớ luật của cửa sổ đã mở khóa để vẫn nhận ra nó khi đang chiếu (lúc đó runtime trả về `Allowed`).
- Layout: mọi dòng chừa chỗ cho nút "Ẩn" giữa dòng và nút ghim; thứ tự Tab: dòng → Ẩn → ghim → +2.
- Hộp xác nhận mở khóa vẫn còn cho luồng "Tiếp tục chiếu" khi Stage đang bị che tự động.
