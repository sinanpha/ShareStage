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
