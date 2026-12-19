# Window Preview Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Live window previews: a 320×180 flyout beside the Quick Switcher for the hovered or keyboard-focused row (both tabs), and while recording the bar says "Đang quay: <title>" with the recorded window live in the bar's PiP flyout and in the Record tab status line.

**Architecture:** All live images are DWM thumbnails (`DwmRegisterThumbnail`) that Windows composes onto our own HUD windows; the app never copies pixels. ui-hud gets a pure `preview` module (what to preview, its state) and pure layout helpers, a small Win32 wrapper (`thumbnail.rs`) that keeps one registration per destination slot and re-registers only when the source window changes, and a new no-activate, mouse-transparent `PreviewFlyout` surface. The app crate needs no change: it already feeds the window list and `record_status` into `UiModel`.

**Tech Stack:** Rust, `windows` crate (Win32_Graphics_Dwm, Gdi, WindowsAndMessaging), tiny-skia painting into a GDI DIB.

**Spec:** docs/superpowers/specs/2026-12-19-window-preview-design.md

## Global Constraints

- Every new user-visible string exists in all 5 languages (vi | en | zh | ja | ko) through the `strings.rs` macro.
- Exact copy (vi): "Đang quay: {title}", "Cửa sổ đang thu nhỏ", "Không xem trước được", "Đã tạm dừng vì riêng tư".
- Switcher flyout image area: 320×180 logical px (× DPI scale); Record tab thumbnail 96×54; bar PiP keeps its 240×135 box.
- Source image is always aspect-fit (never stretched) and centered in its box.
- A window that is blocked by a privacy rule *ignoring every temporary unlock* is never previewed in the switcher (both the "Đã khóa riêng tư" rows and unlocked rows in the safe list).
- The recorded window may be previewed while recording even if it was unlocked to record it; while the recording is auto-paused for privacy no live image of it is shown anywhere.
- The flyout never takes focus or mouse input, and gets `set_exclude_from_capture` like every other HUD window.
- Re-register a thumbnail only when its source window changes; same source → update rect/visibility only.
- CI gates: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked`, and `cargo test -p ui-hud --features win-integration --locked`.
- Commits never contain a `Co-Authored-By: Claude` line.
- Work on branch `window-preview` cut from `main`.

## Review Focus

1. Confirm card ("Dừng quay và lưu video?") or a dialog opens while the Record tab thumbnail is live → the thumbnail must disappear (DWM draws it above our own painting, so it would cover the card). Test: Task 2 `record_tab_preview_hidden_while_confirm_card_or_dialog_is_open`.
2. The previewed source window closes while previewed → registration dropped, "Không xem trước được" shown, no crash. Test: Task 1 `thumb_slot_reports_unavailable_after_source_is_destroyed`.
3. Typing in the search box changes which window sits under a stationary mouse → the preview follows the window now in that row, never a stale hwnd. Test: Task 2 `preview_follows_the_window_now_in_the_hovered_row_after_search_filters`.
4. The recorded window gets auto-paused for privacy mid-recording → no live image in the bar flyout or the Record tab. Test: Task 2 `recording_preview_is_privacy_paused_without_a_window_while_auto_paused`.
5. Switcher near the right screen edge, or on a monitor left of the primary (negative coordinates) → the flyout goes to the left side and stays inside the work area. Test: Task 3 `preview_flyout_goes_left_when_right_has_no_room_on_a_negative_origin_monitor`.

---

### Task 1: DWM thumbnail wrapper (with spike)

**Files:**
- Create: `crates/ui-hud/src/thumbnail.rs`
- Modify: `crates/ui-hud/src/lib.rs` (`mod thumbnail;`, crate-private)
- Test: in `thumbnail.rs`, `#[cfg(all(test, feature = "win-integration"))]`

**Interfaces:**
- Consumes: `crate::preview::PreviewState` from Task 2. To keep Task 1 standalone, Task 1 creates `crates/ui-hud/src/preview.rs` with only this enum; Task 2 adds the rest:
  `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum PreviewState { Live, Minimized, Unavailable, PrivacyPaused }`
- Produces:
  - `pub(crate) struct ThumbSlot` (`Default`), owning at most one `HTHUMBNAIL`; unregisters in `Drop`.
  - `pub(crate) fn sync(&mut self, dest: HWND, want: Option<(HWND, RECT)>) -> Option<PreviewState>`
    - `None` → unregister, return `None`.
    - `Some((source, rect))`, where `rect` is the image box in `dest` client pixels:
      - `!IsWindow(source)` or `DWMWA_CLOAKED != 0` → unregister, `Some(Unavailable)`.
      - `IsIconic(source)` → unregister, `Some(Minimized)`.
      - Otherwise:
        - Register if the source differs from the current one (unregister the old one first).
        - Query `DwmQueryThumbnailSourceSize`. A failure or zero size → `Unavailable`.
        - Set `rcDestination` = `preview::fit_rect` (Task 3 signature, see below) of `rect` for that size, `fVisible = TRUE`, `fSourceClientAreaOnly = TRUE`, opacity 255.
        - Call `DwmUpdateThumbnailProperties` only when the destination rect or visibility changed since the last call.
        - Return `Some(Live)`.
      - A register or update failure → `Some(Unavailable)`.
  - Task 1 also adds the pure `fit_rect` to `preview.rs` (Task 3 tests it further):
    `pub fn fit_rect(dst: (i32, i32, i32, i32), src_w: u32, src_h: u32) -> (i32, i32, i32, i32)` (left, top, right, bottom; aspect-fit, centered, rounded; returns `dst` when either source side is 0).

- [ ] **Step 1: Write the spike / integration tests**

  Helpers inside the test module:
  - `solid_window(color: COLORREF, x, y, w, h, ex_style) -> HWND`: registers a class whose `hbrBackground` is `CreateSolidBrush(color)` and shows a `WS_POPUP` window. The message loop is pumped with `PeekMessageW`/`DispatchMessageW` for ~200 ms.
  - `screen_pixel(x, y) -> (u8, u8, u8)`: `GetDC(None)` and `BitBlt(..., SRCCOPY | CAPTUREBLT)` 1×1 into a memory DC, then `GetPixel`.

  ```rust
  #[test]
  fn thumbnail_of_a_red_window_shows_on_an_opaque_popup() {
      // source red 300x200 at (40,40); dest gray 340x200 TOPMOST at (500,300)
      // slot.sync(dest, Some((source, RECT{left:10,top:10,right:330,bottom:190})))
      assert_eq!(state, Some(PreviewState::Live));
      // pump 300 ms; sample dest client centre in screen coords
      let (r, g, b) = screen_pixel(cx, cy);
      assert!(r > 200 && g < 60 && b < 60, "thumbnail not composed: {r},{g},{b}");
  }

  #[test]
  fn thumbnail_shows_on_a_layered_mouse_transparent_toolwindow() {
      // same, dest ex_style = WS_EX_TOPMOST|WS_EX_TOOLWINDOW|WS_EX_NOACTIVATE|WS_EX_LAYERED|WS_EX_TRANSPARENT,
      // SetLayeredWindowAttributes(dest, 0, 255, LWA_ALPHA)
      assert!(r > 200 && g < 60 && b < 60);
  }

  #[test]
  fn thumb_slot_reports_minimized_and_never_registers_for_an_iconic_source() {
      // ShowWindow(source, SW_MINIMIZE); pump
      assert_eq!(slot.sync(dest, Some((source, rect))), Some(PreviewState::Minimized));
      assert!(!slot.is_registered());
  }

  #[test]
  fn thumb_slot_reports_unavailable_after_source_is_destroyed() {
      // sync Live first, then DestroyWindow(source)
      assert_eq!(slot.sync(dest, Some((source, rect))), Some(PreviewState::Unavailable));
      assert!(!slot.is_registered());
  }

  #[test]
  fn thumb_slot_keeps_one_registration_while_the_source_stays_the_same() {
      // sync twice with different rects → same handle (slot.handle_for_test() equal), state Live both times
      // sync(dest, None) → None and !is_registered()
  }
  ```

  Add `pub(crate) fn is_registered(&self) -> bool` and a `#[cfg(test)] fn handle_for_test(&self) -> isize` to `ThumbSlot`.

- [ ] **Step 2: Run them to verify they fail**

  Run: `cargo test -p ui-hud --features win-integration --locked thumb -- --test-threads=1`
  Expected: compile failure (`ThumbSlot` not defined).

- [ ] **Step 3: Implement `ThumbSlot`, `PreviewState` and `fit_rect`** as in Interfaces.

  Use `DwmGetWindowAttribute(source, DWMWA_CLOAKED, ..)` for the cloaked check.

- [ ] **Step 4: Run the tests to verify they pass**

  Run: same command. Expected: 5 passed.

  **Spike ruling:** if the layered/transparent test fails, the flyout in Task 5 drops `WS_EX_LAYERED | WS_EX_TRANSPARENT` and answers `WM_NCHITTEST` with `HTTRANSPARENT` instead. In that case:
  - Change that test to use the fallback styles.
  - Write the ruling in the report.

  If the opaque-popup test fails, stop and report BLOCKED: the approach the spec chose does not work.

- [ ] **Step 5: Commit**

  ```bash
  git add crates/ui-hud/src/thumbnail.rs crates/ui-hud/src/preview.rs crates/ui-hud/src/lib.rs
  git commit -m "feat(ui-hud): DWM thumbnail slot for live window previews"
  ```

---

### Task 2: What to preview (model rules and strings)

**Files:**
- Modify: `crates/ui-hud/src/preview.rs`, `crates/ui-hud/src/model.rs`, `crates/ui-hud/src/strings.rs`
- Test: `#[cfg(test)]` modules in `model.rs` and `strings.rs`

**Interfaces:**
- Consumes: `PreviewState` (Task 1).
- Produces (all on `UiModel`, `pub`):
  - `fn is_previewable(&self, entry: &PickerWindowEntry) -> bool`: `entry.decision == Allowed && self.unlock_rule(entry).is_none() && !self.is_app_hidden(entry)`.
  - `fn switcher_preview_entry(&self) -> Option<&PickerWindowEntry>`. Picks the row index from `self.hover` when it is a safe-row target, otherwise from `self.keyboard_focus` when that is a safe-row target.
    - Safe-row targets: `SwitcherSelectSafe(i)`, `SwitcherRecordSafe(i)`, `SwitcherSplitSafe(i)`, `SwitcherTogglePin(i)`, `SwitcherQuickHide(i)`.
    - Looks the entry up in `filtered_safe_windows()` at that index (`i < min(len, 9)`).
    - Returns it only if `is_previewable`, `record_confirm.is_none()` and `dialog == DialogState::None`.
    - A hovered row that is not previewable returns `None`; it does not fall back to keyboard focus.
  - In `preview.rs`: `#[derive(Debug, Clone, PartialEq, Eq)] pub enum RecordingPreview { Live { hwnd: WindowId, title: String }, PrivacyPaused { title: String } }`.
  - `fn recording_preview(&self) -> Option<RecordingPreview>`: `Recording{hwnd,title,..}` → `Live`; `AutoPausedPrivacy{title,..}` → `PrivacyPaused`; else `None`.
  - `fn record_tab_preview_visible(&self) -> bool`: `switcher_mode == Record && recording_preview().is_some() && record_confirm.is_none() && dialog == DialogState::None`.
  - Strings (macro entries + helpers):
    - `PILL_RECORDING_TEMPLATE` = "Đang quay: {title}" | "Recording: {title}" | "正在录制：{title}" | "録画中: {title}" | "녹화 중: {title}". Helper `pub fn pill_recording_label(title: &str) -> String`.
    - `PREVIEW_MINIMIZED` = "Cửa sổ đang thu nhỏ" | "Window is minimized" | "窗口已最小化" | "ウィンドウは最小化されています" | "창이 최소화됨".
    - `PREVIEW_UNAVAILABLE` = "Không xem trước được" | "Preview unavailable" | "无法预览" | "プレビューできません" | "미리 볼 수 없음".
    - `PREVIEW_PRIVACY_PAUSED` = "Đã tạm dừng vì riêng tư" | "Paused for privacy" | "因隐私已暂停" | "プライバシーのため一時停止" | "개인정보 보호로 일시 중지됨".
  - In `preview.rs`: `pub fn placeholder_text(state: PreviewState) -> Option<&'static str>`: `Live` → `None`, others → the matching string above.

- [ ] **Step 1: Write the failing tests** (model.rs tests; build entries the way existing switcher tests do)

  ```rust
  #[test]
  fn hovered_safe_row_is_previewed_and_hover_beats_keyboard_focus() {
      // windows A, B allowed; hover = SwitcherTogglePin(1), keyboard_focus = SwitcherSplitSafe(0)
      assert_eq!(m.switcher_preview_entry().map(|e| e.info.id), Some(B_ID));
      m.hover = Some(Target::SwitcherTabRecord); // not a row
      assert_eq!(m.switcher_preview_entry().map(|e| e.info.id), Some(A_ID));
      m.hover = None; m.keyboard_focus = None;
      assert_eq!(m.switcher_preview_entry(), None);
  }

  #[test]
  fn locked_and_unlocked_windows_are_never_previewed() {
      // C blocked by a rule; D blocked by a rule its app is unlocked from (listed in the safe list)
      assert!(!m.is_previewable(&c)); assert!(!m.is_previewable(&d));
      // hover D's safe row → None (no fallback to keyboard focus on A)
      assert_eq!(m.switcher_preview_entry(), None);
  }

  #[test]
  fn preview_follows_the_window_now_in_the_hovered_row_after_search_filters() {
      // rows [A "Chrome docs", B "Excel"]; hover SwitcherSelectSafe(0) → A
      // type "excel" into switcher_search → row 0 is now B
      assert_eq!(m.switcher_preview_entry().map(|e| e.info.id), Some(B_ID));
  }

  #[test]
  fn recording_preview_is_privacy_paused_without_a_window_while_auto_paused() {
      // Recording{hwnd: 7, title: "Deck"} → Live{hwnd: WindowId(7), title: "Deck"}
      // AutoPausedPrivacy{title: "Deck", ..} → PrivacyPaused{title: "Deck"}
      // Idle / Finalizing / Saved → None
  }

  #[test]
  fn record_tab_preview_hidden_while_confirm_card_or_dialog_is_open() {
      // Record mode + Recording → true; record_confirm = Some(RecordConfirm::Stop) → false;
      // confirm None, dialog = DialogState::CloseTeamsConfirm → false; Present mode → false
  }
  ```

  In `strings.rs` tests: for each `Lang`, the four new strings are non-empty. Also assert `pill_recording_label("Deck") == "Đang quay: Deck"` under `Lang::Vi`.

- [ ] **Step 2: Run them to verify they fail**

  Run: `cargo test -p ui-hud --locked preview`
  Expected: compile errors (missing methods).

- [ ] **Step 3: Implement** the Interfaces items.

- [ ] **Step 4: Run them to verify they pass**

  Run: `cargo test -p ui-hud --locked`
  Expected: all pass.

- [ ] **Step 5: Commit**

  ```bash
  git add crates/ui-hud/src/preview.rs crates/ui-hud/src/model.rs crates/ui-hud/src/strings.rs
  git commit -m "feat(ui-hud): decide which window to preview and when"
  ```

---

### Task 3: Preview layout

**Files:**
- Modify: `crates/ui-hud/src/layout.rs`, `crates/ui-hud/src/model.rs` (one new `Target`), `crates/ui-hud/src/preview.rs` (tests for `fit_rect`)
- Test: `#[cfg(test)]` in `layout.rs` and `preview.rs`

**Interfaces:**
- Consumes: `UiModel::record_tab_preview_visible` (Task 2) — note: the *layout* uses `switcher_mode == Record && recording_preview().is_some()` (row height must not jump when the confirm card opens); only the thumbnail's visibility uses `record_tab_preview_visible`.
- Produces:
  - Consts in `layout.rs`:
    - `PREVIEW_PAD = 8.0`, `PREVIEW_IMAGE_W = 320.0`, `PREVIEW_IMAGE_H = 180.0`, `PREVIEW_CAPTION_H = 24.0`, `PREVIEW_GAP = 8.0`
    - `SWITCHER_RECORD_PREVIEW_W = 96.0`, `SWITCHER_RECORD_PREVIEW_H = 54.0`, `SWITCHER_RECORD_PREVIEW_ROW_H = 62.0`
  - `pub fn compute_preview_flyout_layout(scale: f32) -> (f32, f32, RectF, RectF)` → (w, h, image, caption).
    - At 1×: w = 336, h = 220.
    - image = (8, 8, 320, 180); caption = (8, 188, 320, 24).
    - All values ×scale and snapped like the other layouts.
  - `pub fn place_preview_flyout(anchor: (i32, i32, i32, i32), row_mid_y: i32, size: (i32, i32), work: (i32, i32, i32, i32), gap: i32) -> (i32, i32)`
    - Rects are (left, top, right, bottom).
    - x: `anchor.right + gap` if `anchor.right + gap + w <= work.right`, else `anchor.left - gap - w`; then clamped into `[work.left, work.right - w]`.
    - y: `row_mid_y - h/2` clamped into `[work.top, work.bottom - h]`.
  - `Target::SwitcherRecordPreview` (new variant, documented "Record tab: live thumbnail of the recorded window; not a button").
  - `compute_switcher_layout`, in Record mode while `recording_preview().is_some()`:
    - The hint row is `SWITCHER_RECORD_PREVIEW_ROW_H` tall instead of `SWITCHER_HINT_ROW_H`.
    - Pushes `LayoutRect { target: SwitcherRecordPreview, rect: snap_rect(pad, y + SWITCHER_OUTPUT_ROW_H + 4.0, 96.0, 54.0, scale), focusable: false }`. Here `y` is the top-row y used for the tabs.
    - Everything below moves down by the difference. The rect is never focusable, and clicking it does nothing: `activate_target` arm returns `Vec::new()`.

- [ ] **Step 1: Write the failing tests**

  ```rust
  #[test]
  fn preview_flyout_is_336_by_220_with_a_320_by_180_image_at_1x() { /* exact values above; at 1.5x w=504,h=330 */ }

  #[test]
  fn preview_flyout_sits_right_of_the_switcher_centred_on_the_row() {
      // anchor (100,100,740,600), row_mid 300, size (336,220), work (0,0,1920,1040), gap 8
      assert_eq!(place_preview_flyout(..), (748, 190));
  }

  #[test]
  fn preview_flyout_goes_left_when_right_has_no_room_on_a_negative_origin_monitor() {
      // work (-1920,0,0,1040), anchor (-700,100,-60,600), row_mid 120
      assert_eq!(place_preview_flyout(..), (-1044, 0)); // left side, y clamped to top
  }

  #[test]
  fn fit_rect_letterboxes_wide_and_pillarboxes_tall_sources() {
      assert_eq!(fit_rect((0,0,320,180), 1920, 1080), (0,0,320,180));
      assert_eq!(fit_rect((0,0,320,180), 1000, 1000), (70,0,250,180));
      assert_eq!(fit_rect((0,0,320,180), 2000, 500), (0,50,320,130));
      assert_eq!(fit_rect((10,10,330,190), 0, 500), (10,10,330,190));
  }

  #[test]
  fn record_tab_gets_a_96_by_54_thumbnail_row_only_while_recording() {
      // Record mode Idle: no SwitcherRecordPreview rect.
      // Recording: rect present, 96x54 at 1x, not focusable, and search box y grows by 42 (62-20).
      // AutoPausedPrivacy: rect present. Present mode while recording: absent.
      // record_confirm = Some(Stop): rect still present and search y unchanged (no jump).
  }
  ```

- [ ] **Step 2: Run them to verify they fail**

  Run: `cargo test -p ui-hud --locked preview_flyout record_tab_gets fit_rect`
  Expected: compile errors / failures.

- [ ] **Step 3: Implement** the Interfaces items. Existing switcher layout tests must still pass unchanged.

- [ ] **Step 4: Run them to verify they pass**

  Run: `cargo test -p ui-hud --locked`
  Expected: all pass.

- [ ] **Step 5: Commit**

  ```bash
  git add crates/ui-hud/src/layout.rs crates/ui-hud/src/model.rs crates/ui-hud/src/preview.rs
  git commit -m "feat(ui-hud): lay out the preview flyout and the Record tab thumbnail"
  ```

---

### Task 4: Painting (bar label, flyout, PiP overlay, Record tab line)

**Files:**
- Modify: `crates/ui-hud/src/paint.rs`
- Test: `#[cfg(test)]` in `paint.rs`

**Interfaces:**
- Consumes:
  - `recording_preview`, `pill_recording_label`, `placeholder_text`, `PreviewState` (Task 2).
  - `compute_preview_flyout_layout`, `Target::SwitcherRecordPreview` (Task 3).
- Produces:
  - Extract the bar chip text (today inline in `paint_floating_pill`, the `match &model.stage_state` after `PillStatusDot`) into `fn pill_status_label(model: &UiModel, compact: bool, pal: &Palette) -> (String, Rgba)`.
    - New first rule: if `model.recording_preview()` is `Some(Live{title,..} | PrivacyPaused{title})` → `(strings::pill_recording_label(&title), pal.text)`, whatever the stage state is.
  - `fn pill_status_dot_color(model: &UiModel, cx: &PaintCtx) -> Rgba`.
    - `Recording` → `RECORD_RED_DARK_DOT` when `cx.is_dark`, else `RECORD_RED`.
    - `AutoPausedPrivacy` → the amber used by `record_status_mark`.
    - Otherwise `stage_dot_color(..)` as today.
  - `pub fn paint_preview_flyout(pm: &mut PixmapMut<'_>, title: &str, state: PreviewState, theme: &Theme, has_acrylic: bool, scale: f32)`:
    - Popup backdrop.
    - Image box: rounded card at `compute_preview_flyout_layout(scale).2`. Fill `Rgba(0,0,0,255)` when `Live` (so letterbox bars are black); otherwise `cx.pal.card` with `placeholder_text(state)` centred.
    - Caption: `fit_text`-truncated title, `FS_CAPTION`, `pal.text2`.
  - `paint_pip_flyout` gains a last parameter `overlay: Option<PreviewState>`.
    - `Some(Live)` → image box filled black, no frame blit.
    - `Some(other)` → placeholder with `placeholder_text(other)`.
    - `None` → today's behaviour.
    - The window layer passes the status text: `pill_recording_label(title)` while `recording_preview()` is `Some`.
  - Record tab hint (`switcher_record_hint` caller in `paint_quick_switcher`): when a `SwitcherRecordPreview` rect exists:
    - Paint that rect as a rounded black box (`Live` image goes over it). The window layer passes `record_thumb_state: Option<PreviewState>` into `paint_quick_switcher` as a new last parameter. When the state is not `Live`, paint the placeholder glyph: `GLYPH_PRIVACY` for `PrivacyPaused`, `GLYPH_PRESENT` otherwise.
    - Draw the hint text starting at `rect.right + 10*scale`, vertically centred on the rect.

- [ ] **Step 1: Write the failing tests**

  ```rust
  #[test]
  fn bar_label_names_the_recorded_window_even_while_presenting() {
      // stage Standby + Recording{title:"Deck"} → ("Đang quay: Deck", pal.text)
      // stage Live(Single "Slides") + Recording "Deck" → "Đang quay: Deck"
      // AutoPausedPrivacy "Deck" → "Đang quay: Deck"
      // Idle + Standby → PILL_PICK_WINDOW (unchanged)
  }

  #[test]
  fn bar_dot_is_red_while_recording() { /* Recording → RECORD_RED (light theme), Idle → stage_dot_color */ }

  #[test]
  fn preview_flyout_paints_black_image_box_when_live_and_text_when_minimized() {
      // 336x220 pixmap at 1x; Live → pixel at image centre (168,98) is black;
      // Minimized → that pixel is not black (card colour + text)
  }

  #[test]
  fn record_tab_line_text_moves_right_of_the_thumbnail() {
      // Recording in Record mode: paint switcher; the 96x54 box at the SwitcherRecordPreview rect is black
      // (sample its centre) when record_thumb_state = Some(Live)
  }
  ```

  Update existing `paint_pip_flyout` / `paint_quick_switcher` call sites in tests with `None`.

- [ ] **Step 2: Run them to verify they fail**

  Run: `cargo test -p ui-hud --locked bar_label bar_dot preview_flyout_paints record_tab_line`
  Expected: compile errors.

- [ ] **Step 3: Implement** the Interfaces items. Keep `stage_dot_color` for non-recording states.

- [ ] **Step 4: Run them to verify they pass**

  Run: `cargo test -p ui-hud --locked`
  Expected: all pass.

- [ ] **Step 5: Commit**

  ```bash
  git add crates/ui-hud/src/paint.rs
  git commit -m "feat(ui-hud): paint recording label, preview flyout and thumbnail boxes"
  ```

---

### Task 5: Window layer wiring

**Files:**
- Modify: `crates/ui-hud/src/window.rs`
- Test: `#[cfg(feature = "win-integration")]` tests in `window.rs`'s test module

**Interfaces:**
- Consumes:
  - `ThumbSlot::sync` (Task 1).
  - `switcher_preview_entry`, `recording_preview`, `record_tab_preview_visible` (Task 2).
  - `compute_preview_flyout_layout`, `place_preview_flyout`, `PREVIEW_GAP`, `Target::SwitcherRecordPreview` (Task 3).
  - `paint_preview_flyout`, the new `paint_pip_flyout` / `paint_quick_switcher` params (Task 4).
- Produces:
  - `SurfaceKind::PreviewFlyout` and a `preview: WindowSlot` in `HudShared`. It is created in `HudWindowSet::create` after the switcher:
    - Class `PREVIEW_CLASS`; styles `WS_POPUP`.
    - Ex-styles `WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT`, with `SetLayeredWindowAttributes(alpha 255)`. If Task 1 ruled the fallback, use its styles instead.
    - Unowned; `set_exclude_from_capture`; `style_acrylic_popup`.
    - Its hwnd is included in `all_hwnds()` and in `set_exclude_from_capture`.
  - `HudShared` fields:
    - `preview_thumb`, `switcher_thumb`, `pip_thumb`: `ThumbSlot`.
    - `preview_content: Option<(String, PreviewState)>`, `switcher_thumb_state: Option<PreviewState>`, `pip_thumb_state: Option<PreviewState>`.
  - `fn sync_switcher_preview(storage: &Rc<HudStorage>)`:
    - If the switcher is not visible or `switcher_preview_entry()` is `None`: hide the flyout, `preview_thumb.sync(.., None)`, `preview_content = None`.
    - Otherwise:
      - Find the row's `SwitcherSelectSafe(i)` rect from `compute_switcher_layout` to get the row's mid-y in screen coordinates.
      - Get the flyout size from `compute_preview_flyout_layout(scale)` and its position from `place_preview_flyout(switcher window rect, row_mid, size, work area, PREVIEW_GAP*scale)`.
      - `SetWindowPos(.., SWP_NOACTIVATE | SWP_SHOWWINDOW)`, `HWND_TOPMOST`.
      - `preview_thumb.sync(preview_hwnd, Some((entry hwnd, image rect)))` → store `(title, state)` in `preview_content`; invalidate the flyout.
    - Called:
      - after the switcher's `WM_PAINT` (outside `storage.with_mut`);
      - from the switcher hide path, so the flyout hides with it;
      - after `set_windows`-style model updates through `invalidate_all`.
  - `fn sync_record_thumb(storage: &Rc<HudStorage>)`: called after the switcher's `WM_PAINT`. Calls `switcher_thumb.sync(switcher_hwnd, ..)`:
    - `want` is `Some((hwnd, SwitcherRecordPreview rect))` only when `record_tab_preview_visible()` and `recording_preview()` is `Live`. Otherwise `None`.
    - Stores the state; `PrivacyPaused` is stored as `Some(PrivacyPaused)` without a source.
    - Invalidates the switcher only if the stored state changed, so there is no paint loop.
  - `fn sync_pip_thumb(storage: &Rc<HudStorage>)`: called after the PiP's `WM_PAINT` and from `sync_pip_flyout`'s hide branch. Same pattern with the PiP image box (`compute_pip_layout(scale).2`):
    - Active only while `pip_hovered` and `recording_preview()` is `Some`.
    - Invalidates the PiP only on a state change.
  - `paint_surface` arms:
    - `PreviewFlyout` → `paint_preview_flyout(title, state, ..)`.
    - `PipFlyout` → pass `pip_thumb_state` as `overlay`, and the status text `pill_recording_label(title)` while recording.
    - `QuickSwitcher` → pass `switcher_thumb_state`.
  - Every `ThumbSlot` is dropped (unregistered) before its destination window is destroyed in teardown.

- [ ] **Step 1: Write the failing integration tests**

  ```rust
  #[cfg(feature = "win-integration")]
  #[test]
  fn hovering_a_switcher_row_shows_the_preview_flyout_beside_the_switcher() {
      // model with one allowed window whose hwnd is a real test window (solid colour popup)
      // hud.open_switcher(); set hover = SwitcherSelectSafe(0); invalidate + pump; call sync_switcher_preview
      // assert preview window visible, its rect.left == switcher.right + 8*scale (or left side if no room),
      // NOACTIVATE ex-style set, GetForegroundWindow() != preview hwnd
      // hover = None → preview hidden
  }

  #[cfg(feature = "win-integration")]
  #[test]
  fn locked_rows_never_show_the_preview_flyout() {
      // same window but decision Blocked → hover its row (open the locked group) → preview hidden,
      // and preview_thumb not registered
  }

  #[cfg(feature = "win-integration")]
  #[test]
  fn closing_the_switcher_hides_the_preview_flyout() { /* show via hover, close_switcher → hidden, unregistered */ }

  #[cfg(feature = "win-integration")]
  #[test]
  fn record_tab_thumbnail_unregisters_while_the_stop_confirm_card_is_open() {
      // Record mode, record_status Recording{hwnd: test window}; pump → switcher_thumb registered
      // record_confirm = Some(Stop); invalidate + pump → not registered
  }
  ```

- [ ] **Step 2: Run them to verify they fail**

  Run: `cargo test -p ui-hud --features win-integration --locked preview_flyout record_tab_thumbnail -- --test-threads=1`
  Expected: failures / compile errors.

- [ ] **Step 3: Implement** the Interfaces items.

- [ ] **Step 4: Run all gates**

  Run: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked`, `cargo test -p ui-hud --features win-integration --locked -- --test-threads=1`.
  Expected: all clean / all pass.

- [ ] **Step 5: Commit**

  ```bash
  git add crates/ui-hud/src/window.rs
  git commit -m "feat(ui-hud): live window previews in the switcher, Record tab and bar flyout"
  ```

---

## Final verification (controller, after the whole-branch review)

1. Build: `cargo build --release --locked -p app`.
2. Run `target\release\sharestage.exe`.
3. Check in the real app:
   - Hovering rows in both tabs shows a live flyout.
   - A locked row shows nothing.
   - While recording, the bar reads "Đang quay: …" with a red dot, hovering it shows the recorded window live, and the Record tab line has the 96×54 live thumbnail.
   - The stop confirm card is not covered.
   - A Win+Shift+S screenshot does not contain the flyout.
