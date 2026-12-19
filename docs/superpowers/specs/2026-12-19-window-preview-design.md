# Xem trước cửa sổ khi chọn và khi đang quay

Ngày: 2026-12-19. Người dùng chọn "cả hai tab" và cách "hình thu nhỏ của Windows" sau đề xuất trong hội thoại.

## 1. Mục đích

Khung chọn cửa sổ hiện chỉ có chữ (tiêu đề · tên chương trình). Khi có nhiều cửa sổ cùng chương trình (nhiều cửa sổ Chrome) người dùng khó biết dòng nào là cái cần chiếu / cần quay. Trong lúc quay, thanh nổi vẫn ghi "Chọn cửa sổ…", nên nhìn vào không biết đang quay gì — người dùng muốn "biết được đang quay gì như trình chiếu ấy" (trình chiếu đã có khung xem trước nhỏ khi rê chuột lên nhãn trên thanh nổi).

Thành công là: rê chuột (hoặc dùng phím mũi tên) lên một dòng là thấy ngay hình chạy trực tiếp của cửa sổ đó; khi đang quay, thanh nổi nói rõ đang quay cửa sổ nào và rê lên thấy hình trực tiếp của nó.

## 2. Hành vi

### 2.1 Xem trước khi chọn (cả tab Trình chiếu và tab Quay video)
- Dòng cửa sổ đang được **rê chuột** lên, hoặc đang được **chọn bằng phím** (mũi tên lên/xuống) khi không rê chuột, có xem trước. Rê chuột thắng phím: khi chuột nằm trên một dòng thì xem trước dòng đó.
- Xem trước là một **khung nổi riêng** đặt **cạnh khung chọn**: bên phải khung chọn nếu đủ chỗ trong vùng làm việc của màn hình, không thì bên trái; theo chiều dọc canh giữa với dòng đang xem, kẹp trong vùng làm việc.
- Khung nền tối bo góc (cùng kiểu với khung xem trước của trình chiếu), **vùng hình 320×180** (theo DPI), hình cửa sổ được **giữ đúng tỉ lệ** và căn giữa trong vùng đó. Dưới hình một dòng chữ nhỏ: tiêu đề cửa sổ (cắt "…" nếu dài).
- Hình chạy **trực tiếp** (video trong cửa sổ cũng chạy), do Windows vẽ bằng cơ chế hình thu nhỏ (DWM thumbnail, như hình thu nhỏ trên thanh taskbar). App không chụp, không chép hình.
- Cửa sổ đang **thu nhỏ** (`IsIconic`): không có hình, vùng hình hiện chữ "Cửa sổ đang thu nhỏ".
- Cửa sổ **không xem trước được** (đã đóng, đang ở màn hình ảo khác, chạy quyền admin nên Windows từ chối, hoặc đăng ký thumbnail lỗi): vùng hình hiện chữ "Không xem trước được". *(Quyết định của người làm thiết kế.)*
- Chỉ dòng cửa sổ mới có xem trước; dòng tiêu đề nhóm, nút, ô tìm kiếm thì không.
- Phím mũi tên dùng đúng "dòng đang chọn" mà khung chọn đã có (dòng Enter sẽ tác động), không thêm trạng thái chọn mới. Khi gõ tìm kiếm làm danh sách đổi, xem trước theo dòng đang chọn / dòng dưới chuột sau khi lọc. Chỉ đăng ký lại thumbnail khi **cửa sổ nguồn đổi**; cùng cửa sổ thì chỉ cập nhật vị trí — để gõ tìm kiếm không bị giật. *(Quyết định của người làm thiết kế.)*
- Rời chuột khỏi các dòng (và không còn dòng nào chọn bằng phím), đổi tab, đóng khung, hoặc hộp xác nhận dừng quay đang mở → khung xem trước ẩn.
- Hiện ngay khi rê, không trễ cố ý; đổi dòng thì đổi hình ngay.

### 2.2 Riêng tư (bắt buộc)
- Các dòng trong nhóm **"Đã khóa riêng tư"** (kể cả khi người dùng mở nhóm đó ra) **không bao giờ** có xem trước.
- Một cửa sổ khớp luật riêng tư mà đang được **mở khóa tạm** (nên đang nằm trong danh sách thường) vẫn không có xem trước trong khung chọn (mở khóa tạm là để quay/chiếu, không phải để xem lướt). Điều kiện chặn: quyết định riêng tư của cửa sổ là "bị khóa" **nếu bỏ qua mọi mở khóa tạm** — tức là cả dòng bị khóa lẫn dòng đã mở khóa tạm đều không có xem trước.
- **Ngoại lệ — cửa sổ đang quay:** xem trước của chính cửa sổ đang quay (2.3, 2.4) vẫn hiện kể cả khi nó là cửa sổ đã mở khóa tạm để quay, vì người dùng đã chủ động chọn quay nó và hình chỉ hiện trên màn hình của họ (khung xem trước bị loại khỏi chụp màn hình). Chỉ khi bản quay **tạm dừng vì riêng tư** mới thay hình bằng chữ. *(Quyết định của người làm thiết kế — người dùng kiểm tra lại.)*
- Khi đang quay mà bản quay **tạm dừng vì riêng tư**, mọi xem trước của cửa sổ đang quay (2.3, 2.4) hiện chữ "Đã tạm dừng vì riêng tư" thay cho hình.

### 2.3 Thanh nổi khi đang quay
- Khi đang quay (kể cả tạm dừng riêng tư), nhãn cửa sổ trên thanh nổi (chỗ đang ghi "Chọn cửa sổ…" hoặc tên cửa sổ đang chiếu) ghi **"Đang quay: <tiêu đề cửa sổ>"**, chấm tròn bên trái **màu đỏ**. Khi đồng thời đang trình chiếu, nhãn vẫn ưu tiên hiện "Đang quay: …" (việc quay quan trọng hơn để biết; tên cửa sổ trình chiếu vẫn thấy trong khung chọn).
- Rê chuột lên nhãn đó khi đang quay → khung xem trước nhỏ sẵn có của thanh nổi (khung PiP 240×135) hiện **hình trực tiếp của cửa sổ đang quay** (cùng cơ chế hình thu nhỏ của Windows), thay cho hình đầu ra trình chiếu: trong lúc đó khung PiP không vẽ hình đầu ra (chỉ vẽ nền và chữ trạng thái), thumbnail phủ vùng hình. Hết quay, hoặc rời chuột, thì huỷ đăng ký thumbnail; khung PiP trở lại hiện đầu ra trình chiếu như cũ. *(Quyết định của người làm thiết kế.)*
- Khi chuyển cửa sổ quay (quay nối), nhãn và hình đổi theo cửa sổ mới.

### 2.4 Tab Quay video khi đang quay
- Dòng trạng thái "Đang quay · 00:20 · <tiêu đề>" ở đầu tab Quay **của khung chọn** có thêm một **hình nhỏ trực tiếp** của cửa sổ đang quay (khoảng 96×54, theo DPI) ở đầu dòng. Chiều cao dòng tăng vừa đủ cho hình; các phần khác của khung giữ nguyên bố cục.
- Tạm dừng riêng tư / thu nhỏ: ô hình hiện nền tối với biểu tượng tương ứng (không hiện hình).

### 2.5 Ngôn ngữ
Chuỗi mới có đủ 5 ngôn ngữ như mọi chuỗi khác:
- "Đang quay: {title}" — nhãn thanh nổi.
- "Cửa sổ đang thu nhỏ".
- "Không xem trước được".
- "Đã tạm dừng vì riêng tư" (dùng lại chuỗi sẵn có nếu đã có câu tương đương).

## 3. Mục tiêu / không làm / không được xảy ra

- **Mục tiêu:** chọn đúng cửa sổ nhanh hơn ở cả hai tab; luôn biết đang quay gì.
- **Không làm:** ảnh nhỏ trong từng dòng (danh sách sẽ dài gấp mấy lần); xem trước cho màn hình HDMI hay cửa sổ Meet; thay đổi khung xem trước khi trình chiếu (ngoài việc nó hiện cửa sổ đang quay khi đang quay).
- **Không được xảy ra:** hình của cửa sổ bị khóa riêng tư lọt ra bất kỳ đâu; xem trước làm khung chọn chậm hay giật khi gõ tìm kiếm; khung xem trước chặn chuột hoặc lấy tiêu điểm bàn phím của khung chọn; khung xem trước bị lọt vào hình chiếu / video quay (nó phải bị loại khỏi chụp màn hình giống các khung khác của app).

## 4. Ràng buộc

- Windows 11, app Rust hiện có (crate `ui-hud` cho cửa sổ HUD, `app` cho runtime). Cơ chế: `DwmRegisterThumbnail` / `DwmUpdateThumbnailProperties` / `DwmUnregisterThumbnail` (feature `Win32_Graphics_Dwm` đã có trong `ui-hud`).
- Các cửa sổ HUD là popup thường có nền acrylic, vẽ bằng BitBlt — DWM thumbnail vẽ chồng lên được. Thumbnail của tab Quay (2.4) đăng ký trực tiếp lên cửa sổ khung chọn với vùng đích lấy từ `layout.rs`; của thanh nổi (2.3) lên cửa sổ PiP. **Việc đầu tiên khi làm:** thử nhanh (spike) rằng thumbnail hiện đúng trên cửa sổ acrylic + loại khỏi chụp màn hình của app; nếu không, dùng một cửa sổ phủ nhỏ riêng không acrylic cho mỗi vùng hình. Riêng khi người dùng đặt độ mờ cửa sổ < 100% thì cửa sổ thành loại layered (`apply_window_opacity`); cần kiểm tra thumbnail vẫn hiện trong trường hợp đó, nếu không thì khung xem trước riêng (2.1) không áp độ mờ.
- Khung xem trước mới phải `set_exclude_from_capture` như các khung khác, không lấy tiêu điểm (`WS_EX_NOACTIVATE`), không nhận chuột (trong suốt với chuột).
- Một thumbnail chỉ được đăng ký cho cửa sổ hợp lệ (còn sống, không phải của chính app, không bị khóa riêng tư); huỷ đăng ký khi ẩn, khi đổi dòng, khi cửa sổ nguồn đóng.
- Giữ nguyên các test hiện có; thêm test cho: chọn dòng nào được xem trước (luật rê chuột/phím/riêng tư), vị trí khung (phải/trái, kẹp vùng làm việc), tỉ lệ hình trong vùng 320×180, nhãn "Đang quay: …" trên thanh nổi, chuỗi đủ 5 ngôn ngữ.

## 5. Các cách đã cân nhắc

1. **Hình thu nhỏ của Windows (DWM thumbnail) — đã chọn.** Trực tiếp, mượt, gần như không tốn máy, hiện ngay. Đổi lại: hình nằm trong vùng do Windows vẽ (không vẽ lẫn được bằng tiny-skia), cửa sổ thu nhỏ không có hình.
2. **Chụp bằng WGC như trình chiếu.** Vẽ được trong giao diện, dùng lại khung PiP; nhưng mỗi lần đổi dòng phải mở phiên chụp mới (trễ 0,1–0,2 s), tốn GPU/CPU hơn, hình kém mượt.
3. **Ảnh tĩnh (PrintWindow).** Rẻ nhất nhưng không chạy, nhiều app ra hình đen; không đáp ứng "biết đang quay gì".

## 6. Để người làm quyết định

- Cấu trúc code: khung xem trước mới là một `SurfaceKind` mới trong `ui-hud` hay dùng lại cửa sổ PiP cho cả hai việc (miễn hành vi 2.1 và 2.3 đúng).
- Chỗ giữ trạng thái "dòng đang xem trước" trong `UiModel` và cách runtime/window layer đăng ký thumbnail theo trạng thái đó.
- Kích thước chữ, khoảng cách, bóng/viền của khung xem trước theo hệ thiết kế sẵn có của HUD.
