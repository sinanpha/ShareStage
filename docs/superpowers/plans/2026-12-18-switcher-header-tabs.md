# Quick Switcher Header Tabs Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace the Quick Switcher's top row (`status title + [HDMI] [Meet] [● Quay]` / `[← Trình chiếu]`) with a `Trình chiếu | Quay video` mode tab control on the left, output toggles with an on/off dot on the right, and one context hint line underneath.

**Architecture:** All changes stay inside `crates/ui-hud`. `layout.rs` places the two tab halves in both modes plus a new hint row; `model.rs` renames the two mode targets and gives them tab semantics; `paint.rs` draws the tab control, the dotted toggles and the hint line; `strings.rs` gets the new copy in five languages. Stage, recording and `app` logic do not change.

**Tech Stack:** Rust, tiny-skia painting, DirectWrite text (`ui-hud::text`), existing `cargo test` unit tests and the `win-integration` feature tests.

**Spec:** `docs/superpowers/specs/2026-12-18-switcher-header-tabs-design.md`

## Global Constraints

- Every new string has all five languages in order `vi | en | zh | ja | ko`, no `!`, and the English text has no Vietnamese letters (enforced by existing tests in `strings.rs`).
- Light and dark themes, system accent, DPI scales 1.0 / 1.25 / 1.5 / 2.0 (layout tests) up to 3.0 must not overlap or overflow.
- HDMI / Meet / Mic / Stop keep their current commands (`UiCommand::ToggleHdmi`, `ToggleTeams`, mic persist, `StopRecording` + close). Switching tabs never starts or stops anything.
- Header controls stay pushed after the window list in `rects` so Tab from the search box reaches the windows first.
- `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked` must pass (CI).
- Commits: no `Co-Authored-By: Claude` trailer (user rule).

## Review Focus

1. Vietnamese at 2x DPI: the idle hint "Bật HDMI hoặc Meet để người xem thấy cửa sổ bạn chọn" and the record status line must fit or ellipsize via `fit_text`, never spill under the toggles — covered by the manual fit test in Task 3.
2. Keyboard user presses Enter on a tab: the mode changes and focus stays on the activated tab instead of being dropped — test in Task 1.
3. Recording, then switching to the Present tab: the `Quay video` tab half still shows `● MM:SS` (or paused / saving) — test in Task 3 (`record_tab_label`).
4. Hovering the HDMI or Meet toggle while Meet is on shows that toggle's explanation, not the "Bước tiếp" line; leaving restores it — test in Task 2.
5. Light theme: the off-state dot on a Secondary toggle must stay visible — checked in the `dump_png` review in Task 3.

---

### Task 1: Tab targets and header layout

**Files:**
- Modify: `crates/ui-hud/src/model.rs` (Target enum ~l.281, `activate_target` ~l.1488, test `switcher_record_tab_toggles_and_starts_or_stops_recording` ~l.3179)
- Modify: `crates/ui-hud/src/layout.rs` (constants ~l.89–103, `compute_switcher_layout` ~l.955–1011, test ~l.1465)
- Modify: `crates/ui-hud/src/window.rs` (win-integration test ~l.2905)
- Modify: `crates/ui-hud/src/paint.rs` (only rename uses of the two targets so it compiles; real painting is Task 3)

**Interfaces:**
- Produces: `Target::SwitcherTabPresent`, `Target::SwitcherTabRecord` (replace `SwitcherBackToPresent`, `SwitcherOpenRecord`); `pub const SWITCHER_TAB_W: f32 = 112.0`, `pub const SWITCHER_HINT_ROW_H: f32 = 20.0`, `SWITCHER_OUTPUT_W` changed to `84.0`; constants `SWITCHER_RECORD_HEADER_BTN_W` and `SWITCHER_BACK_W` removed.
- Layout (logical px, row `y = 12`): both modes push `SwitcherTabPresent` at `(16, y+4, 112, 32)` and `SwitcherTabRecord` at `(128, y+4, 112, 32)`. Present: `SwitcherTeams` at `x = 760-16-84`, `SwitcherHdmi` 6 px left of it. Record: Mic and Stop exactly as today. Then `y += SWITCHER_OUTPUT_ROW_H + SWITCHER_HINT_ROW_H + 10.0` before the search box.

- [ ] **Step 1: Update the model test to the tab semantics**

In `switcher_record_tab_toggles_and_starts_or_stops_recording`, replace the opening block with:

```rust
assert!(m.activate_target(Target::SwitcherTabRecord).is_empty());
assert_eq!(m.switcher_mode, SwitcherMode::Record);
// Choosing the tab you are already on changes nothing.
assert!(m.activate_target(Target::SwitcherTabRecord).is_empty());
assert_eq!(m.switcher_mode, SwitcherMode::Record);
assert!(m.activate_target(Target::SwitcherTabPresent).is_empty());
assert_eq!(m.switcher_mode, SwitcherMode::Present);

// A keyboard user who activates a tab keeps focus on that tab.
m.keyboard_focus = Some(Target::SwitcherTabPresent);
assert!(m.activate_target(Target::SwitcherTabRecord).is_empty());
assert_eq!(m.keyboard_focus, Some(Target::SwitcherTabRecord));
// A mouse click (no tab focused) leaves no focus ring behind.
m.keyboard_focus = None;
assert!(m.activate_target(Target::SwitcherTabPresent).is_empty());
assert_eq!(m.keyboard_focus, None);

assert!(m.activate_target(Target::SwitcherTabRecord).is_empty());
```

Keep the rest of the test unchanged.

- [ ] **Step 2: Rewrite the layout test**

Rename `switcher_record_tab_has_no_overlaps_when_idle_or_recording_across_dpis` to `switcher_header_tabs_and_toggles_have_no_overlaps_across_dpis`. For each `scale` in `[1.0, 1.25, 1.5, 2.0]` and each case (Present idle; Record with `Idle`, `Recording{elapsed_ms:125_000}`, `AutoPausedPrivacy{elapsed_ms:3_665_000}`), keep `assert_no_overlaps` and the existing per-row checks, and add:

```rust
let tp = rect_of(&rects, Target::SwitcherTabPresent);
let tr = rect_of(&rects, Target::SwitcherTabRecord);
assert!((tp.x + tp.width - tr.x).abs() <= 1.0, "tabs touch");
assert_eq!(tp.y, tr.y);
let search = rect_of(&rects, Target::SwitcherSearchInput);
assert!(search.y >= tp.y + tp.height + SWITCHER_HINT_ROW_H * scale - 1.0);
```

Present case: `hdmi.x + hdmi.width < teams.x`, `tr.x + tr.width < hdmi.x`, and no `SwitcherToggleMic`. Record idle: `tr.x + tr.width < mic.x`, no `SwitcherHeaderStopRecord`. Record active: `tr.x + tr.width < stop.x` and `stop.x + stop.width < mic.x`.

- [ ] **Step 3: Run the tests to see them fail**

Run: `cargo test -p ui-hud switcher_`
Expected: compile errors for the unknown `SwitcherTabPresent` / `SwitcherTabRecord` / `SWITCHER_HINT_ROW_H`.

- [ ] **Step 4: Implement**

- `model.rs`: rename the two variants (doc comments: "Switcher mode tab: Present" / "Switcher mode tab: Record"). In `activate_target`, each tab sets `switcher_mode`; then `keyboard_focus = Some(<that tab>)` if `keyboard_focus` was `Some(SwitcherTabPresent | SwitcherTabRecord)`, else `None`. Return `Vec::new()`.
- `layout.rs`: constants and geometry from the Interfaces block.
- `window.rs`: the integration test clicks `Target::SwitcherTabPresent` instead of `SwitcherBackToPresent`.
- `paint.rs`: rename target uses only (temporary; Task 3 replaces this code).

- [ ] **Step 5: Run the tests to see them pass**

Run: `cargo test -p ui-hud`
Expected: all pass. Also run `cargo test -p ui-hud --features win-integration switcher` and expect pass.

- [ ] **Step 6: Commit**

```bash
git add crates/ui-hud/src/model.rs crates/ui-hud/src/layout.rs crates/ui-hud/src/window.rs crates/ui-hud/src/paint.rs
git commit -m "feat(ui-hud): switcher mode tabs in the header layout"
```

### Task 2: New copy and the Present hint line

**Files:**
- Modify: `crates/ui-hud/src/strings.rs` (block ~l.328–352)
- Modify: `crates/ui-hud/src/paint.rs` (`switcher_header_hint` ~l.225, test `switcher_hint_names_the_window_to_share_once_meet_is_on` ~l.3773)

**Interfaces:**
- Consumes: `Target::SwitcherHdmi`, `Target::SwitcherTeams`, `UiModel::{hover, keyboard_focus, output_notice, teams_enabled, hdmi_enabled}`.
- Produces: strings `SWITCHER_TAB_PRESENT`, `SWITCHER_TAB_RECORD`, `SWITCHER_OUTPUTS_LABEL`, `SWITCHER_HINT_IDLE`, `SWITCHER_HINT_HDMI_ON`, `SWITCHER_HINT_HDMI`, `SWITCHER_HINT_MEET`; removed `SWITCHER_OUTPUTS_DESC`, `SWITCHER_BACK_TO_PRESENT`, `SWITCHER_RECORD_TITLE`. `fn switcher_header_hint(model: &UiModel, cx: &PaintCtx<'_>) -> (String, Rgba)` keeps its signature.

- [ ] **Step 1: Extend the hint test**

Rename it `switcher_hint_says_the_next_step_and_explains_the_toggle_under_the_pointer` and assert, in this order:

```rust
// Nothing on: what to do next, quiet color.
assert_eq!(hint(&m).0, strings::SWITCHER_HINT_IDLE.get());
assert_eq!(hint(&m).1, theme.palette.text3);
// HDMI on, Meet off.
m.hdmi_enabled = true;
assert_eq!(hint(&m).0, strings::SWITCHER_HINT_HDMI_ON.get());
// Meet on: the existing next step naming the stage window.
m.teams_enabled = true;
assert!(hint(&m).0.contains(strings::TEAMS_STAGE_WINDOW_TITLE.get()));
// Pointer (or keyboard focus) on a toggle explains that toggle, even with Meet on.
m.hover = Some(Target::SwitcherHdmi);
assert_eq!(hint(&m).0, strings::SWITCHER_HINT_HDMI.get());
m.hover = None;
m.keyboard_focus = Some(Target::SwitcherTeams);
assert_eq!(hint(&m).0, strings::SWITCHER_HINT_MEET.get());
m.keyboard_focus = None;
// A one-off notice wins over everything, in the primary text color.
m.hover = Some(Target::SwitcherHdmi);
m.output_notice = Some("no second display".into());
assert_eq!(hint(&m), ("no second display".to_string(), theme.palette.text));
```

where `hint` builds a fresh `PaintCtx::new(&theme, m, 1.0)` and calls `switcher_header_hint`.

- [ ] **Step 2: Run it to see it fail**

Run: `cargo test -p ui-hud switcher_hint_says`
Expected: compile errors for the new string names.

- [ ] **Step 3: Add the strings** (exact copy, after `SWITCHER_FOOTER_HINT`; delete the three removed ones)

```
SWITCHER_TAB_PRESENT = "Trình chiếu" | "Present" | "演示" | "プレゼン" | "발표";
SWITCHER_TAB_RECORD = "Quay video" | "Record" | "录制" | "録画" | "녹화";
SWITCHER_OUTPUTS_LABEL = "Chiếu ra:" | "Show on:" | "投放到：" | "出力先:" | "출력:";
SWITCHER_HINT_IDLE = "Bật HDMI hoặc Meet để người xem thấy cửa sổ bạn chọn" | "Turn on HDMI or Meet so viewers see the window you pick" | "打开 HDMI 或 Meet，观众才能看到你选的窗口" | "HDMI か Meet をオンにすると、選んだウィンドウが相手に表示されます" | "HDMI나 Meet를 켜면 선택한 창이 시청자에게 보입니다";
SWITCHER_HINT_HDMI_ON = "Đang chiếu ra màn phụ · bật Meet nếu cần chia sẻ online" | "Showing on the second display · turn on Meet to share online too" | "正在投到副屏 · 需要线上共享时打开 Meet" | "サブディスプレイに表示中 · オンライン共有には Meet をオン" | "보조 디스플레이에 표시 중 · 온라인 공유는 Meet 켜기";
SWITCHER_HINT_HDMI = "HDMI: chiếu toàn màn hình ra màn phụ hoặc máy chiếu" | "HDMI: full screen on a second display or projector" | "HDMI：全屏投到副屏或投影仪" | "HDMI: サブディスプレイやプロジェクターに全画面表示" | "HDMI: 보조 디스플레이·프로젝터에 전체 화면 표시";
SWITCHER_HINT_MEET = "Meet: mở cửa sổ để chia sẻ một lần qua Meet, Teams, Zoom" | "Meet: opens a window you share once in Meet, Teams or Zoom" | "Meet：打开一个窗口，在 Meet、Teams、Zoom 中共享一次即可" | "Meet: Meet・Teams・Zoom で一度共有するだけのウィンドウを開きます" | "Meet: Meet·Teams·Zoom에서 한 번만 공유하면 되는 창을 엽니다";
```

- [ ] **Step 4: Rewrite `switcher_header_hint`**

Priority: `output_notice` (`pal.text`) → `hover.or(keyboard_focus)` is `SwitcherHdmi` / `SwitcherTeams` (`pal.text2`) → `teams_enabled` next step (`pal.text2`, unchanged template) → `hdmi_enabled` (`pal.text2`) → idle (`pal.text3`). Update the manual `switcher_hints_fit_in_every_language` test: available width is now `hdmi.x - 16*scale` measured on the hint row; iterate the five Present hints.

- [ ] **Step 5: Run the tests**

Run: `cargo test -p ui-hud`
Expected: all pass, including the `strings.rs` checks (placeholders, no `!`, English without Vietnamese letters).

- [ ] **Step 6: Commit**

```bash
git add crates/ui-hud/src/strings.rs crates/ui-hud/src/paint.rs
git commit -m "feat(ui-hud): switcher hint says the next step and explains each output"
```

### Task 3: Paint the tabs, dotted toggles and hint row

**Files:**
- Modify: `crates/ui-hud/src/paint.rs` (`paint_quick_switcher` header section ~l.3012–3340, tests module)
- Modify: `crates/ui-hud/tests/dump_png.rs` (add a Present case with HDMI on and a Present case while recording)

**Interfaces:**
- Consumes: Task 1 targets and constants, Task 2 strings and `switcher_header_hint`.
- Produces (private to `paint.rs`): `fn record_tab_label(status: &RecordUiStatus) -> String`; `fn switcher_record_hint(model: &UiModel, cx: &PaintCtx<'_>) -> (String, Rgba)`; `fn draw_mode_tabs(pm: &mut PixmapMut<'_>, cx: &PaintCtx<'_>, model: &UiModel, rects: &[LayoutRect])`.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn record_tab_shows_the_recording_state_in_place_of_its_name() {
    assert_eq!(record_tab_label(&RecordUiStatus::Idle), strings::SWITCHER_TAB_RECORD.get());
    let rec = RecordUiStatus::Recording { hwnd: WindowId(1), title: "A".into(), elapsed_ms: 125_000 };
    assert_eq!(record_tab_label(&rec), strings::format_elapsed_hms(125_000));
    let paused = RecordUiStatus::AutoPausedPrivacy { hwnd: WindowId(1), title: "A".into(), elapsed_ms: 3_665_000, rule_label: "x".into() };
    assert_eq!(record_tab_label(&paused), strings::format_elapsed_hms(3_665_000));
    assert_eq!(record_tab_label(&RecordUiStatus::Finalizing), strings::PILL_RECORD_FINALIZING.get());
}

#[test]
fn record_hint_is_the_status_while_recording_and_the_description_otherwise() {
    // Idle -> SWITCHER_RECORD_DESC (text3); Recording -> switcher_recording_status(title, elapsed);
    // AutoPausedPrivacy -> switcher_record_paused_status(title, elapsed) (text2);
    // Finalizing -> SWITCHER_RECORD_FINALIZING.
}
```

Fill the second test with one `assert_eq!` per state exactly as its comment lists.

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p ui-hud record_tab_shows record_hint_is`
Expected: compile errors (functions not defined).

- [ ] **Step 3: Implement painting**

- `draw_mode_tabs`: one rounded track spanning both tab rects (`RADIUS_CONTROL`, subtle fill + stroke as Secondary buttons use); the selected half gets the card/selected fill with a stroke, label `pal.text`; the other half label `pal.text2`. Present half label `SWITCHER_TAB_PRESENT`. Record half label `record_tab_label(...)` with a leading mark: red dot (`RECORD_RED` / `RECORD_RED_DARK_DOT`) while Recording, amber `GLYPH_PRIVACY` while paused, none otherwise. Called in both modes; replaces the old `[● Quay]` and `[← Trình chiếu]` drawing.
- Present right side: `SWITCHER_OUTPUTS_LABEL` in `FS_CAPTION`, `pal.text2`, right-aligned 10 px before `SwitcherHdmi`, vertically centered on the toggles. Each toggle: `draw_button` (Primary when on, Secondary when off) plus `draw_leading_mark_text_centered` with `LeadingMark::Dot { radius: 3.5 * scale }` colored `pal.text_on_accent` when on and `pal.text3` when off.
- Remove the old Present title line (`PIP_OUTPUT_*` stays used by the PiP flyout and `window.rs`).
- Hint row: baseline at `row_top + (SWITCHER_OUTPUT_ROW_H + 14.0) * scale`, x from `pad`, width to `pm_w - pad`, `FS 11.5`, `fit_text`. Present uses `switcher_header_hint`; Record uses `switcher_record_hint` with the existing leading red dot / amber glyph while active.
- Record right side (Mic, Stop) painting stays as is.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p ui-hud`
Expected: all pass.

- [ ] **Step 5: Visual check**

Run:
```powershell
$env:SHARESTAGE_UI_DUMP = "D:\Code\ShareScreen\docs\kiem-thu\png-dump"; cargo test -p ui-hud --test dump_png dump_png -- --ignored
```
Expected: pass. Open `switcher-dark-1x.png`, `switcher-light-2x.png`, the record switcher images and the two new Present cases. Check: tabs read as one control with the selected half clear; off dot visible in light theme; on toggle unmistakable; hint not clipped; nothing overlaps. Then run `cargo test -p ui-hud switcher_hints_fit_in_every_language -- --ignored --nocapture` and confirm every line says `fits=true` (or the text is acceptably ellipsized).

- [ ] **Step 6: Commit**

```bash
git add crates/ui-hud/src/paint.rs crates/ui-hud/tests/dump_png.rs
git commit -m "feat(ui-hud): paint switcher mode tabs, dotted output toggles and hint row"
```

### Task 4: Whole-workspace check and real app

- [ ] **Step 1:** Run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked`. Expected: all exit 0.
- [ ] **Step 2:** `cargo build --release -p app`, launch `target\release\sharestage.exe`, open the switcher (`Ctrl+Alt+Space`): click both tabs, toggle HDMI and Meet, hover each toggle, start a recording from the Record tab, go back to Present and confirm the tab shows the timer, stop it. Expected: behaviors match the spec; no clipping in Vietnamese.
