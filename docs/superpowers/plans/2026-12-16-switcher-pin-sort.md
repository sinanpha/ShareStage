# Quick Switcher — Ghim cửa sổ & Sắp xếp theo ứng dụng Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Cho phép ghim nhiều cửa sổ lên đầu Quick Switcher (giữ số `1, 2, 3…` cố định trong phiên) và sắp phần còn lại theo ứng dụng.

**Architecture:** Toàn bộ thứ tự nằm trong một nguồn sự thật duy nhất: `UiModel::filtered_safe_windows()` trả về danh sách đã sắp (ghim trước, rồi theo `process_name`). Layout, paint, phím số `1–9`, `Enter`, `+2` đều đã dùng hàm này theo chỉ số nên tự động đúng thứ tự mới. Trạng thái ghim là `Vec<WindowId>` trong `UiModel`, không ghi config, được dọn khi runtime nạp danh sách cửa sổ mới.

**Tech Stack:** Rust, `tiny-skia` + DirectWrite (`crates/ui-hud`), kiến trúc `model -> layout -> paint`.

**Spec:** `docs/superpowers/specs/2026-12-16-switcher-pin-sort-design.md`

## Global Constraints

- Ghim **chỉ trong phiên**: không thêm trường nào vào `AppConfig` / `config.toml`.
- Ghim không bao giờ vượt Privacy Engine: chỉ entry `PrivacyDecision::Allowed` xuất hiện ở phần an toàn; cửa sổ trong mục "Đã khóa riêng tư" không có nút ghim.
- Chỉ 9 hàng đầu hiển thị và có số `1–9` (giữ như cũ).
- Glyph: chưa ghim `GLYPH_PIN (U+E718)`; đã ghim `GLYPH_PINNED (U+E840)` màu nhấn — y hệt nút ghim của Floating Pill.
- Token màu WinUI hiện có (`divider`, `control`, `control_stroke`, `hover`, `pressed`, `accent`); không thêm màu cứng.
- Mỗi commit: `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` sạch.
- Lệch spec có chủ đích: **không** thêm chuỗi tooltip `"Ghim lên đầu"`/`"Bỏ ghim"` vì `ui-hud` không có hệ thống tooltip (YAGNI).

## Review Focus

1. **Đang gõ tìm kiếm + có ghim:** cửa sổ ghim không khớp từ khóa phải ẩn, số thứ tự liền mạch `1..n` — test `search_filters_pinned_and_keeps_numbering_contiguous` (Task 1).
2. **Cửa sổ ghim đổi sang tab nhạy cảm (`Blocked`):** biến khỏi phần an toàn nhưng giữ ghim; khi `Allowed` trở lại thì về đúng vị trí ghim — test `blocked_pinned_window_hidden_but_pin_retained` (Task 1).
3. **Ghim bằng bàn phím làm hàng nhảy lên đầu:** focus bàn phím phải đi theo đúng cửa sổ vừa ghim, không rơi sang cửa sổ khác — test `keyboard_pin_toggle_moves_focus_with_window` (Task 1).
4. **Hơn 9 cửa sổ ghim:** chỉ 9 ghim đầu hiển thị, phím `1–9` trỏ đúng 9 ghim theo thứ tự ghim — test `more_than_nine_pins_digits_map_to_first_nine_pins` (Task 1).
5. **Vạch ngăn sai chỗ:** không vẽ khi tất cả hàng đang hiện đều ghim hoặc không có ghim — test `switcher_divider_only_between_pinned_and_unpinned` (Task 2).

---

### Task 1: Trạng thái ghim & thứ tự trong `UiModel` (+ dọn ghim ở runtime)

**Files:**
- Modify: `crates/ui-hud/src/model.rs` (struct `UiModel`, `UiModel::new`, `filtered_safe_windows`, `enum Target`, `activate_target`, tests)
- Modify: `crates/app/src/runtime.rs` (`apply_refreshed_window_list`, dòng `self.hud.model_mut().windows = picker_entries;`)

**Interfaces:**
- Produces:
  - `pub pinned_windows: Vec<WindowId>` trên `UiModel` (khởi tạo `Vec::new()`).
  - `pub fn is_pinned(&self, id: WindowId) -> bool`
  - `pub fn toggle_pin(&mut self, id: WindowId)` — thêm vào cuối nếu chưa ghim, xóa nếu đã ghim.
  - `pub fn set_windows(&mut self, entries: Vec<PickerWindowEntry>)` — thay `self.windows` và `retain` trong `pinned_windows` chỉ các `WindowId` còn có trong `entries` (kể cả entry `Blocked`).
  - `pub fn visible_pinned_count(&self) -> usize` — số entry ghim trong `filtered_safe_windows()` sau khi cắt 9 (`min(9)`).
  - `filtered_safe_windows()` giữ nguyên chữ ký `-> Vec<&PickerWindowEntry>`, đổi thứ tự (xem Step 3).
  - `Target::SwitcherTogglePin(usize)` — chỉ số theo `filtered_safe_windows()`.

- [ ] **Step 1: Viết test thất bại trong `model.rs` `mod tests`**

Dùng fixture `UiModel::new_for_test()` (Excel `101`, Chrome `102`, Zalo `103` bị chặn) và thêm entry `Allowed` khi cần bằng một helper test `fn safe_entry(id: u64, title: &str, process: &str) -> PickerWindowEntry`.

```rust
#[test]
fn pinned_first_in_pin_order_then_sorted_by_app_stable_within_app() {
    let mut m = UiModel::new_for_test();
    m.set_windows(vec![
        safe_entry(1, "Doc A", "WINWORD.EXE"),
        safe_entry(2, "Tab 1", "chrome.exe"),
        safe_entry(3, "Book", "EXCEL.EXE"),
        safe_entry(4, "Tab 2", "chrome.exe"),
        safe_entry(5, "Doc B", "winword.exe"),
    ]);
    m.toggle_pin(WindowId(5));
    m.toggle_pin(WindowId(3));
    let ids: Vec<u64> = m.filtered_safe_windows().iter().map(|e| e.info.id.0).collect();
    assert_eq!(ids, vec![5, 3, 2, 4, 1]); // pins in pin order; then chrome(2,4 keep recency), winword(1)
    assert_eq!(m.visible_pinned_count(), 2);
    m.toggle_pin(WindowId(5));
    assert!(!m.is_pinned(WindowId(5)));
    let ids: Vec<u64> = m.filtered_safe_windows().iter().map(|e| e.info.id.0).collect();
    assert_eq!(ids, vec![3, 2, 4, 1, 5]);
}

#[test]
fn set_windows_prunes_closed_pins_but_keeps_blocked_ones() // pin 101 & 103 (Blocked); set_windows without 101 -> !is_pinned(101), is_pinned(103)

#[test]
fn search_filters_pinned_and_keeps_numbering_contiguous() // pin a window not matching query "slides"; filtered list == only matching entries, index 0 is the match; activate SwitcherSelectSafe(0) emits SelectPrimary for the match

#[test]
fn blocked_pinned_window_hidden_but_pin_retained() // pin 102; flip its decision to Blocked -> absent from filtered_safe_windows, is_pinned(102); flip back to Allowed -> index 0 again

#[test]
fn keyboard_pin_toggle_moves_focus_with_window() // keyboard_focus = Some(SwitcherTogglePin(1)) on window 102 (index 1 unpinned); activate it -> keyboard_focus == Some(SwitcherTogglePin(0)), returned cmds is empty, switcher not closed (no UiCommand::CloseSwitcher)

#[test]
fn more_than_nine_pins_digits_map_to_first_nine_pins() // 11 safe windows, pin ids 11..=1 (reverse); visible_pinned_count() == 9; digit key '1' (vk 0x31) activates SelectPrimary for id 11, '9' for id 3
```

- [ ] **Step 2: Chạy test, xác nhận thất bại**

Run: `cargo test -p ui-hud --lib model::tests`
Expected: FAIL biên dịch — `set_windows`, `toggle_pin`, `is_pinned`, `visible_pinned_count`, `Target::SwitcherTogglePin` chưa tồn tại.

- [ ] **Step 3: Cài đặt trong `model.rs`**

- Các hàm ở mục Interfaces.
- `filtered_safe_windows()`: lọc như cũ (`Allowed` + `matches_query`), sau đó: phần ghim theo thứ tự `pinned_windows`; phần còn lại giữ thứ tự gốc rồi `sort_by_key(|e| e.info.process_name.to_lowercase())` (sort **ổn định** để giữ thứ tự dùng gần nhất trong cùng ứng dụng). Ghép ghim + còn lại.
- `activate_target(Target::SwitcherTogglePin(idx))`: lấy `id` tại `idx`; `toggle_pin(id)`; nếu `keyboard_focus == Some(SwitcherTogglePin(idx))` thì đặt lại thành `SwitcherTogglePin(new_idx)` với `new_idx` là vị trí mới của `id` trong `filtered_safe_windows()` (nếu `< 9`), ngược lại `None`; trả `Vec::new()` (không chiếu, không đóng switcher). Thêm `SwitcherTogglePin(_)` vào mọi `match` trên `Target` bị trình biên dịch yêu cầu.

- [ ] **Step 4: Runtime dùng `set_windows`**

Trong `crates/app/src/runtime.rs` `apply_refreshed_window_list`, thay `self.hud.model_mut().windows = picker_entries;` bằng `self.hud.model_mut().set_windows(picker_entries);`.

- [ ] **Step 5: Chạy test, xác nhận đạt**

Run: `cargo test -p ui-hud --lib && cargo test -p app`
Expected: tất cả PASS (gồm 6 test mới).

- [ ] **Step 6: Commit**

```bash
git add crates/ui-hud/src/model.rs crates/app/src/runtime.rs
git commit -m "feat(ui-hud): session-only window pins and sort-by-app ordering in Quick Switcher"
```

---

### Task 2: Nút ghim & vạch ngăn trong layout/paint của Quick Switcher

**Files:**
- Modify: `crates/ui-hud/src/layout.rs` (`compute_switcher_layout`, tests)
- Modify: `crates/ui-hud/src/paint.rs` (`paint_quick_switcher_inner`; tách helper từ phần vẽ `Target::PillPin`)
- Modify: `crates/ui-hud/tests/dump_png.rs` (thêm ảnh `switcher_pinned`)

**Interfaces:**
- Consumes (Task 1): `UiModel::filtered_safe_windows()`, `UiModel::is_pinned(WindowId) -> bool`, `UiModel::visible_pinned_count() -> usize`, `Target::SwitcherTogglePin(usize)`.
- Produces: `fn draw_pin_toggle(pm: &mut PixmapMut, cx: &PaintCtx, rect: RectF, pinned: bool, target: Target)` trong `paint.rs`, cùng kiểu tham số với `draw_button` (dùng cho cả `PillPin` và `SwitcherTogglePin(i)`).

- [ ] **Step 1: Viết test layout thất bại trong `layout.rs` `mod tests`**

```rust
#[test]
fn switcher_pin_button_sits_left_of_split_without_overlap_at_all_dpis() {
    for scale in [1.0, 1.25, 1.5, 2.0] {
        let m = UiModel::new_for_test();
        let (_, _, rects) = compute_switcher_layout(&m, scale);
        let row = rect_of(&rects, Target::SwitcherSelectSafe(0));
        let pin = rect_of(&rects, Target::SwitcherTogglePin(0));
        let split = rect_of(&rects, Target::SwitcherSplitSafe(0));
        assert!(row.x + row.width <= pin.x);
        assert!(pin.x + pin.width <= split.x);
        assert!((pin.width - pin.height).abs() < 1.0); // square 32x32 logical
        // tab order: select(0) -> pin(0) -> split(0)
        let order: Vec<Target> = rects.iter().filter(|r| r.focusable).map(|r| r.target).collect();
        let si = order.iter().position(|t| *t == Target::SwitcherSelectSafe(0)).unwrap();
        assert_eq!(order[si + 1], Target::SwitcherTogglePin(0));
        assert_eq!(order[si + 2], Target::SwitcherSplitSafe(0));
    }
}

#[test]
fn switcher_divider_only_between_pinned_and_unpinned() // gap between row(k-1).bottom and row(k).top: 4 logical normally; 13 logical (4 + 9 divider band) exactly at k == visible_pinned_count() when 0 < pinned < visible rows; no 13-gap when 0 pins or all visible rows pinned; total height grows by 9*scale only in the mixed case
```

(`rect_of` = helper test nhỏ tìm `LayoutRect` theo `Target`; dùng helper sẵn có nếu file đã có.)

- [ ] **Step 2: Chạy test, xác nhận thất bại**

Run: `cargo test -p ui-hud --lib layout::tests`
Expected: FAIL — không có rect `SwitcherTogglePin`.

- [ ] **Step 3: Cài đặt layout**

Trong `compute_switcher_layout`, với mỗi hàng `i`: `pin_w = BUTTON_HEIGHT (32)`, `pin_x = split_x - 8.0 - pin_w`, rect pin `(pin_x, y + 4.0, pin_w, BUTTON_HEIGHT)`; `main_w = pin_x - pad - 8.0`; thứ tự push: select → pin → split. Sau hàng có chỉ số `visible_pinned_count() - 1`, nếu `0 < pinned < safe_count` thì `y += 9.0` (dải vạch ngăn).

- [ ] **Step 4: Cài đặt paint**

- Tách phần vẽ nút `Target::PillPin` thành `draw_pin_toggle(...)` (nền `control`, phủ accent alpha 38 khi ghim, hover/pressed, viền accent alpha 140 khi ghim, glyph `GLYPH_PINNED`/`GLYPH_PIN` cỡ `13`), gọi lại ở chỗ cũ — Pill phải trông y hệt trước.
- Trong vòng lặp hàng của `paint_quick_switcher_inner`: vẽ `draw_pin_toggle(..., model.is_pinned(entry.info.id), Target::SwitcherTogglePin(i))` nếu có rect.
- Vạch ngăn: nếu `0 < visible_pinned_count() < safe.len().min(9)`, vẽ đường 1 px màu `cx.pal.divider` ở giữa khoảng hở giữa hàng `k-1` và hàng `k` (lấy từ rect `SwitcherSelectSafe`), từ `pad` đến `logical_w - pad`.

- [ ] **Step 5: Thêm ảnh `dump_png`**

Trong `crates/ui-hud/tests/dump_png.rs`, sau khối Quick Switcher: model `populated_model()` + `toggle_pin` 2 cửa sổ an toàn, xuất `switcher_pinned-{theme_name}-{scale_name}.png`.

- [ ] **Step 6: Chạy test + xuất ảnh, xác nhận**

Run: `cargo test -p ui-hud --lib` → PASS.
Run (PowerShell): `$env:SHARESTAGE_UI_DUMP="$env:TEMP\sharestage-dump"; cargo test -p ui-hud --test dump_png dump_png -- --ignored` → PASS; mở `switcher_pinned-dark-1x.png`, `switcher_pinned-light-2x.png`, `pill-dark-1x.png`: nút ghim đúng chỗ, hàng ghim nằm trên, vạch ngăn mảnh, nút ghim Pill không đổi.

- [ ] **Step 7: Commit**

```bash
git add crates/ui-hud/src/layout.rs crates/ui-hud/src/paint.rs crates/ui-hud/tests/dump_png.rs
git commit -m "feat(ui-hud): pin toggle buttons and pinned divider in Quick Switcher"
```

---

### Task 3: Kiểm chứng toàn workspace & bản release

- [ ] **Step 1:** Run `cargo fmt --check; cargo clippy --workspace --all-targets -- -D warnings; cargo test --workspace; cargo test -p ui-hud --features win-integration` → tất cả sạch/PASS.
- [ ] **Step 2:** Người dùng thoát ShareStage đang chạy (khóa `target\release\sharestage.exe`), rồi `cargo build --release -p app` → thành công, exe `< 8 MB`.
- [ ] **Step 3:** Thử thật: mở switcher (`Ctrl+Alt+Space`), ghim 2 cửa sổ, đóng/mở lại switcher → 2 cửa sổ giữ số `1, 2`; đóng một cửa sổ ghim → mất ghim ở lần mở sau; thoát app → mở lại không còn ghim.
