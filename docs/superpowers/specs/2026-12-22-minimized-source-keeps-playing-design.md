# Thu nhỏ cửa sổ đang chiếu mà hình vẫn chạy

**Vì sao:** Windows ngừng vẽ cửa sổ đã thu nhỏ, nên máy chiếu và Meet đứng hình. Người dùng cần dẹp cửa sổ nguồn để làm việc khác trong lúc video vẫn chiếu.

## Đã đo (Chrome, 1,5 giây, qua chính bộ thu của app)
| Trạng thái cửa sổ nguồn | Khung hình |
|---|---|
| Hiện bình thường | ~85 |
| Thu nhỏ thật | 0 |
| Nằm dưới một cửa sổ phóng to (Chrome tự ngừng vẽ khi bị che kín) | 0 |
| Ngoài hẳn màn hình | 0 |
| Chừa 1 điểm ảnh ở góc màn hình, luôn trên cùng | ~84 |
| Như trên nhưng còn ở trạng thái phóng to | 0–12, hình tối |
| Như trên, bỏ phóng to nhưng giữ kích thước | ~85 |

## Hành vi
- HDMI hoặc Meet đang bật mà cửa sổ nguồn bị thu nhỏ: app "đỗ" nó ở góc màn hình chính, chỉ chừa 1 điểm ảnh (nằm trong viền trong suốt của cửa sổ), giữ kích thước. Máy chiếu giữ khung hình cuối trong khoảnh khắc chuyển rồi chạy tiếp.
- Bấm cửa sổ đó trên thanh tác vụ, Alt+Tab, hoặc chọn lại trong khung chọn: nó về đúng chỗ cũ, đúng trạng thái phóng to.
- Windows tự nhảy vào nó khi cửa sổ khác vừa đóng hoặc thu nhỏ: chuyển tiêu điểm sang cửa sổ kế tiếp, cửa sổ nguồn vẫn đỗ.
- Tắt hết HDMI và Meet, đổi sang nguồn khác, thoát app: cửa sổ được thu nhỏ thật, mở lại thì về đúng chỗ cũ.
- Góc đỗ không được tràn sang màn hình khác. Không còn góc nào trống, hoặc cửa sổ chạy quyền quản trị: giữ khung hình cuối như trước.

## Không làm
- Cửa sổ nguồn bị cửa sổ khác **che kín** (không thu nhỏ): Chrome vẫn tự ngừng vẽ. Cách tránh là thu nhỏ nó.
- App bị tắt đột ngột thì cửa sổ có thể còn nằm ở góc; mở lại bằng Win+Mũi tên lên.

## Changes after the first live use

- **Only a playing source is parked.** It must have given new pictures steadily for the last 1.5 s
  before it was minimized. Any other source (Word, Slack) is simply minimized: its held picture is
  the same one.
- **A source that does not stay parked is minimized for real** and not parked again while it is
  presented. Word returns to its place within 0.3 s, every time it was tried.
- **A click on a parked source always brings it back.** Windows activates the next window at once
  when the active one is closed or minimized, so only an activation within 300 ms of that is
  passed on to another window.
- **A source minimized while parked returns to its old place**, not to the corner.
- **The mouse stays on the user's own displays** while the HDMI stage covers the projector
  (`cursor_fence.rs`), and a window the user switches to is brought over from the projector.
  Neither applies while the stage is not kept on top, nor (for the mouse) when the projector
  stands between two other displays.
