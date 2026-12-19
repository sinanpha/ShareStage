# Record Pause Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A user pause/resume for a running recording: ⏸/▶ on the bar's record cluster and in the Record tab header. While paused, nothing is recorded, the timer stands still and blinks, and the bar reads "Tạm dừng: <title>" with an amber dot.

**Architecture:**
- core-domain `RecordMachine` gets a `user_paused` flag that is independent of the privacy pause.
- The recorder gate opens only when the state is `Recording` and the user has not paused. Both the machine's effects and the runtime's `desired_gate` enforce this.
- The app maps a new `UiCommand::SetRecordPaused(bool)` to a new `RecordEvent::SetUserPaused(bool)`. It mirrors the flag plus a blink phase into `UiModel`.
- ui-hud adds the two buttons, the strings and the paint.
- record-mf is untouched: its `RecordGate` already pauses with no gap in the file and stops the elapsed time.

**Tech Stack:** Rust workspace (core-domain, app, ui-hud).

**Spec:** docs/superpowers/specs/2026-12-20-record-pause-design.md

## Global Constraints

- New strings in all 5 languages (vi | en | zh | ja | ko). Exact vi copy:
  - "Tạm dừng", "Tiếp tục", "Tạm dừng: {title}", "Tạm dừng · {elapsed} · {title}"
  - tooltips "Tạm dừng quay" / "Quay tiếp"
- Privacy always wins: a user resume never opens the gate while the state is `AutoPausedPrivacy`. While both pauses apply, the UI shows the privacy state, and the button reads "Tiếp tục".
- The user pause survives the privacy pause, its end, and chain switches. It is cleared when the recording ends; a new recording always starts unpaused.
- Pause and Resume act at once, with no confirm, and keep the switcher open. They are disabled (not focusable, no-op) while `Finalizing`.
- No change to `crates/record-mf`.
- Tests that touch strings never assert localized text after setting the process-global language. Use `in_lang`/`_in(lang)` or language-independent checks, because paint tests switch the language in parallel.
- Never call ShowWindow/SetWindowPos/InvalidateRect inside `storage.with_mut`.
- CI gates:
  - `cargo fmt --all -- --check`
  - `cargo clippy --workspace --all-targets --locked -- -D warnings`
  - `cargo test --workspace --locked`
  - `cargo test -p ui-hud --features win-integration --locked -- --test-threads=1`
- Commits never contain a `Co-Authored-By: Claude` line. Work on branch `record-pause` cut from `main`.

## Review Focus

1. **Privacy then resume.** The user pauses, the title turns sensitive (`AutoPausedPrivacy`), then turns safe (`SafeTitleResumed`). The gate must stay closed and the state must stay user-paused. Test: Task 1 `user_pause_survives_a_privacy_pause_and_its_end`.
2. **Resume under privacy.** The user clicks Resume while privacy-paused. The gate stays closed; when the title turns safe, recording resumes. Test: Task 1 `resume_while_privacy_paused_records_only_after_the_title_is_safe`.
3. **Chain switch while paused.** Switching to a new window must not open the gate, whether the new window is allowed or blocked. Test: Task 1 `chain_switch_keeps_the_user_pause`.
4. **The runtime's own gate check.** `apply_desired_gate` runs every 250 ms and must not reopen the gate over a user pause. Test: Task 2 `desired_gate_stays_closed_while_user_paused`.
5. **Stop while paused.** The stop confirm card still shows, and saving works. The next recording starts unpaused. Tests: Task 1 `a_new_recording_starts_unpaused`, Task 3 `stop_button_still_asks_while_paused`.

---

### Task 1: RecordMachine user pause

**Files:**
- Modify: `crates/core-domain/src/record_state.rs`, and `crates/core-domain/src/lib.rs` if the exports need it.
- Test: the `#[cfg(test)]` module in `record_state.rs`.

**Interfaces:**
- Produces:
  - `RecordEvent::SetUserPaused(bool)`.
  - `pub fn is_user_paused(&self) -> bool` on `RecordMachine`.
  - `pub fn gate_should_accept(&self) -> bool` on `RecordMachine`: `matches!(state, Recording{..}) && !user_paused`.
- Rules:
  - `SetUserPaused(p)` in `Recording` or `AutoPausedPrivacy` sets the flag. In `Recording`, a change emits `SetRecorderGate { accepting: !p }`; in `AutoPausedPrivacy` it emits nothing.
  - In `Idle` or `Finalizing` it is a no-op: the flag is unchanged and nothing is emitted.
  - Every existing path that would emit `SetRecorderGate { accepting: true }` emits nothing while `user_paused`: `handle_safe_title_resumed`, and the allowed branch of `handle_switch_target` coming from a privacy pause.
  - When moving from `Recording` to `Allowed` on a switch while user-paused, emit only `SwitchRecorderTarget`. Paths that emit `accepting: false` are unchanged.
  - The flag is cleared on `handle_start` (successful start), on `handle_stop`, and on `handle_window_gone` when it ends the recording.

- [ ] **Step 1: Write the failing tests**

  The privacy rule is set up the way the existing tests do it (a blocked title pattern).

  ```rust
  #[test] fn pause_and_resume_toggle_the_gate_while_recording() {
      // Start → SetUserPaused(true) == [SetRecorderGate{accepting:false}], is_user_paused, !gate_should_accept
      // SetUserPaused(true) again == [] ; SetUserPaused(false) == [SetRecorderGate{accepting:true}], gate_should_accept
  }
  #[test] fn user_pause_survives_a_privacy_pause_and_its_end() {
      // Start, pause; TitleChanged(blocked) → state AutoPausedPrivacy; TitleChanged(safe) then SafeTitleResumed
      // → state Recording, effects contain no SetRecorderGate{accepting:true}, is_user_paused, !gate_should_accept
  }
  #[test] fn resume_while_privacy_paused_records_only_after_the_title_is_safe() {
      // Start, pause, TitleChanged(blocked); SetUserPaused(false) == [] and !gate_should_accept
      // TitleChanged(safe)+SafeTitleResumed → [SetRecorderGate{accepting:true}], gate_should_accept
  }
  #[test] fn chain_switch_keeps_the_user_pause() {
      // Start A, pause; SwitchTarget B (allowed) → effects == [SwitchRecorderTarget{B}] (no accepting:true), still paused
      // From privacy-paused + user-paused, SwitchTarget C (allowed) → no accepting:true
      // SwitchTarget D (blocked) → [SetRecorderGate{accepting:false}, SwitchRecorderTarget{D}] as before
  }
  #[test] fn a_new_recording_starts_unpaused() {
      // Start, pause, Stop, Finalized, Start again → !is_user_paused, gate_should_accept
      // WindowClosed(target) while paused → Finalizing; then Start → unpaused
      // SetUserPaused(true) in Idle → [] and !is_user_paused
  }
  ```

- [ ] **Step 2: Run them to verify they fail**

  Run: `cargo test -p core-domain --locked pause`
  Expected: compile errors.

- [ ] **Step 3: Implement** as in Interfaces.

- [ ] **Step 4: Run them to verify they pass**

  Run: `cargo test -p core-domain --locked`
  Expected: all pass.

- [ ] **Step 5: Commit**

  `git commit -m "feat(core-domain): user pause for a running recording"`

---

### Task 2: Runtime wiring

**Files:**
- Modify: `crates/app/src/runtime.rs`
- Test: the `#[cfg(test)]` module in `runtime.rs`.

**Interfaces:**
- Consumes:
  - `RecordEvent::SetUserPaused`, `RecordMachine::is_user_paused`, `gate_should_accept` (Task 1).
  - `UiCommand::SetRecordPaused(bool)`, `UiModel::record_user_paused`, `UiModel::record_blink_on` (Task 3; this task adds them to ui-hud first if Task 3 is not done yet, see the note below).
- Produces:
  - `desired_gate(state: &RecordState, user_paused: bool, confirmed: Option<WindowId>) -> bool`: false while `user_paused`, otherwise the current rule. Update both callers, `apply_desired_gate` and the `SetRecorderGate` effect handler.
  - `UiCommand::SetRecordPaused(p)` → `handle_record_event(RecordEvent::SetUserPaused(p))`.
  - `sync_ui_record_state` sets two model fields and returns `changed = true` when either changes:
    - `model.record_user_paused = record_machine.is_user_paused()`;
    - `model.record_blink_on = !user_paused || (now_ms / 500) % 2 == 0`, so it blinks about once a second at the 250 ms poll.
- **Note on order:** Task 3 owns the ui-hud side. To keep Task 2 compiling on its own, Task 2 adds just the two `pub` fields to `UiModel` (`record_user_paused: bool`, `record_blink_on: bool`, initialised to `false` / `true` in `UiModel::new`) and the `UiCommand::SetRecordPaused(bool)` variant, with no UI behind them.

- [ ] **Step 1: Write the failing tests**

  ```rust
  #[test] fn desired_gate_stays_closed_while_user_paused() {
      // Recording{hwnd 7}, confirmed Some(7): desired_gate(.., false, ..) == true; desired_gate(.., true, ..) == false
      // AutoPausedPrivacy: false for both
  }
  #[test] fn blink_phase_alternates_every_half_second_only_while_paused() {
      // pure helper record_blink_on(user_paused, now_ms): paused → 0ms true, 600ms false, 1100ms true; not paused → always true
  }
  ```

- [ ] **Step 2: Run them to verify they fail**

  Run: `cargo test -p app --locked desired_gate blink_phase`
  Expected: compile errors.

- [ ] **Step 3: Implement.** Extract `fn record_blink_on(user_paused: bool, now_ms: u64) -> bool` as a pure helper.

- [ ] **Step 4: Run them to verify they pass**

  Run: `cargo test -p app --locked` and `cargo clippy --workspace --all-targets --locked -- -D warnings`
  Expected: pass, clean.

- [ ] **Step 5: Commit**

  `git commit -m "feat(app): wire the recording pause to the recorder gate and the HUD"`

---

### Task 3: HUD model, layout and strings

**Files:**
- Modify: `crates/ui-hud/src/model.rs`, `crates/ui-hud/src/layout.rs`, `crates/ui-hud/src/strings.rs`
- Test: the `#[cfg(test)]` modules in those files.

**Interfaces:**
- Consumes: the `UiModel.record_user_paused`, `UiModel.record_blink_on` and `UiCommand::SetRecordPaused(bool)` added in Task 2.
- Produces:
  - `Target::PillRecordPause` and `Target::SwitcherHeaderPauseRecord`.
    - Activating either while `Recording`/`AutoPausedPrivacy` returns `vec![UiCommand::SetRecordPaused(!self.record_user_paused)]`.
    - While `Finalizing` it returns `Vec::new()`.
    - It never opens the confirm card and never closes the switcher.
  - Bar cluster order: `PillRecordChip`, `PillRecordPause`, `PillRecordMic`, `PillRecordStop`.
    - `PillRecordPause` uses width `rec_mic_w`, the same as Mic, in both the compact and the full bar.
    - It is focusable unless saving.
  - Record tab header, right-aligned: `[■ Dừng] [⏸ Tạm dừng] [Mic] [⛓ Quay nối]`.
    - New const `SWITCHER_PAUSE_HEADER_W = 104.0`. It is pushed only while `Recording`/`AutoPausedPrivacy`, and `SwitcherHeaderStopRecord` moves left of it.
  - Strings (the macro, plus helpers):
    - `RECORD_PAUSE` = "Tạm dừng" | "Pause" | "暂停" | "一時停止" | "일시 중지"
    - `RECORD_RESUME` = "Tiếp tục" | "Resume" | "继续" | "再開" | "계속"
    - `PILL_RECORD_PAUSED_TEMPLATE` = "Tạm dừng: {title}" | "Paused: {title}" | "已暂停：{title}" | "一時停止中: {title}" | "일시 중지됨: {title}". Helper `pill_record_paused_label(title)`.
    - `SWITCHER_RECORD_USER_PAUSED_TEMPLATE` = "Tạm dừng · {elapsed} · {title}" | "Paused · {elapsed} · {title}" | "已暂停 · {elapsed} · {title}" | "一時停止中 · {elapsed} · {title}" | "일시 중지됨 · {elapsed} · {title}". Helper `switcher_record_user_paused_status(title, elapsed)`.
    - `TIP_RECORD_PAUSE` = "Tạm dừng quay" | "Pause recording" | "暂停录制" | "録画を一時停止" | "녹화 일시 중지"
    - `TIP_RECORD_RESUME` = "Quay tiếp" | "Resume recording" | "继续录制" | "録画を再開" | "녹화 계속"
  - `pill_tooltip` for `PillRecordPause`: `TIP_RECORD_RESUME` when `record_user_paused`, otherwise `TIP_RECORD_PAUSE`.

- [ ] **Step 1: Write the failing tests**

  ```rust
  #[test] fn pause_buttons_toggle_the_user_pause_without_closing_or_confirming() {
      // Recording: activate PillRecordPause → [SetRecordPaused(true)]; record_user_paused=true → [SetRecordPaused(false)]
      // same for SwitcherHeaderPauseRecord; record_confirm stays None; no CloseSwitcher command
      // Finalizing → [] for both
  }
  #[test] fn stop_button_still_asks_while_paused() {
      // record_user_paused=true, Recording: activate PillRecordStop / SwitcherHeaderStopRecord → confirm card opens as today
  }
  #[test] fn bar_record_cluster_has_pause_between_timer_and_mic() {
      // compute_pill_layout while Recording: order Chip, Pause, Mic, Stop; Pause width == Mic width; not focusable while Finalizing
  }
  #[test] fn record_tab_header_shows_pause_left_of_mic_only_while_recording() {
      // Record mode Recording: rects contain SwitcherHeaderPauseRecord (width 104 at 1x) between Stop and Mic; Idle: absent
  }
  ```

  In the strings tests, the 6 new strings are non-empty in every `Lang`, and the vi copy is checked via `in_lang(Lang::Vi)`.

- [ ] **Step 2: Run them to verify they fail**

  Run: `cargo test -p ui-hud --locked pause`
  Expected: compile errors or failures.

- [ ] **Step 3: Implement.** Existing layout tests that list the cluster order may need the new target added; update them minimally.

- [ ] **Step 4: Run them to verify they pass**

  Run: `cargo test -p ui-hud --locked`
  Expected: all pass.

- [ ] **Step 5: Commit**

  `git commit -m "feat(ui-hud): pause and resume buttons for a running recording"`

---

### Task 4: HUD paint

**Files:**
- Modify: `crates/ui-hud/src/paint.rs`
- Test: the `#[cfg(test)]` module in `paint.rs`.

**Interfaces:**
- Consumes: the Task 3 targets and strings; `record_user_paused` and `record_blink_on`.
- Produces:
  - **Pause buttons:**
    - `PillRecordPause` draws `GLYPH_PAUSE` when not paused and `GLYPH_PLAY` when paused, in the same button style as Mic.
    - `SwitcherHeaderPauseRecord` draws glyph plus label: "⏸ Tạm dodng"-style `RECORD_PAUSE`, or `RECORD_RESUME` with `GLYPH_PLAY`.
  - **Bar label and dot** (`pill_status_label` / `pill_status_dot_color`): while `Recording` and `record_user_paused`, the label is `pill_record_paused_label(title)` and the dot uses the amber that `record_status_mark` uses for the privacy pause. While `AutoPausedPrivacy`, today's behaviour is unchanged, because privacy wins.
  - **Timer text** (record chip in the bar, and the `Record` half of the mode tabs): while `record_user_paused && !record_blink_on`, skip drawing the elapsed text (the blink). The chip background and dot still draw.
  - **Record tab status line** (`switcher_record_hint`): while `Recording && record_user_paused`, show `switcher_record_user_paused_status(title, elapsed)` in `pal.text2`.

- [ ] **Step 1: Write the failing tests**

  These tests are language-independent: they check that the title is contained, compare against `in_lang` with a single read, and use pixels.

  ```rust
  #[test] fn bar_label_and_dot_show_the_user_pause() {
      // Recording "Deck" + record_user_paused → assert label equals PILL_RECORD_PAUSED_TEMPLATE.in_lang(l).replace("{title}","Deck") for some l in Lang::ALL (single read)
      // dot == amber (dark: STATUS_FROZEN, light: CAUTION_AMBER_LIGHT)
      // AutoPausedPrivacy + record_user_paused → privacy label/dot unchanged
  }
  #[test] fn paused_timer_blinks_off_on_the_off_phase() {
      // paint the bar twice: record_blink_on true vs false while paused → the chip's text pixels differ (text drawn vs not);
      // not paused → identical regardless of record_blink_on
  }
  #[test] fn pause_button_glyph_switches_to_play_while_paused() {
      // paint bar: pixels inside the PillRecordPause rect differ between paused and not paused
  }
  ```

- [ ] **Step 2: Run them to verify they fail**

  Run: `cargo test -p ui-hud --locked bar_label_and_dot paused_timer pause_button_glyph`
  Expected: failures.

- [ ] **Step 3: Implement.**

- [ ] **Step 4: Run all gates**

  Run all four Global Constraints gates.
  Expected: clean, all pass.

- [ ] **Step 5: Commit**

  `git commit -m "feat(ui-hud): paint the recording pause"`

---

## Final verification (controller, after the whole-branch review)

1. Build: `cargo build --release --locked -p app`. If ShareStage is running from `target\release`, build with `--target-dir target/preview-build` instead.
2. Record a test window for about 15 s with a pause in the middle:
   - ⏸ freezes the timer and makes it blink;
   - the bar reads "Tạm dừng: …" with an amber dot;
   - ▶ continues;
   - "Dừng và lưu" saves.
3. Measure the saved file: its duration equals the recorded time without the pause, and there is no frozen stretch where the pause was. Use the decode-frames approach from earlier sessions: frame gaps stay under 300 ms around the pause point.
