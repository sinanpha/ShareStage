# Record Tab Controls Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** In the Record tab only the Record/Stop buttons start or stop recording, the mic can be switched on and off at any time (also mid-recording, from the switcher and from a new mic button on the floating bar), and recordings go to the Desktop by default.

**Architecture:** `record-mf` gets a live mic switch (`ActiveRecorder::set_mic_enabled`) that opens/closes the WASAPI mic stream inside the recording loop while the mixer treats a missing mic as silence, and the encoder always gets an AAC track. `ui-hud` stops treating a row click as Record in the Record tab, unlocks the mic toggle, and adds `Target::PillRecordMic` to the bar's recording cluster. `app` forwards a `recording.capture_mic` change to the running recorder in `apply_config_update`.

**Tech Stack:** Rust, `windows` 0.62 (WASAPI, Media Foundation), tiny-skia/DirectWrite UI, `directories` crate.

**Spec:** `docs/superpowers/specs/2026-12-18-record-tab-controls-design.md`

## Global Constraints

- The mic is only opened (WASAPI) while `recording.capture_mic` is on; turning it off closes the stream.
- Switching the mic never breaks the MP4: one recording = one file, audio timeline continuous (silence while off).
- Present tab behavior is unchanged (row click = present).
- New strings: five languages `vi | en | zh | ja | ko`, no `!`, English without Vietnamese letters.
- Floating bar and expanded-window header keep exact `pill_row` parity; the bar stays inside the work area at every DPI.
- CI: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked`.
- Commits: no `Co-Authored-By: Claude` trailer (user rule).

## Review Focus

1. Mic device missing/denied and the user turns the mic on mid-recording: one `MicUnavailable` warning, recording continues, no retry every 10 ms tick — test in Task 1 (`next_mic_action` with `start_failed`).
2. Fast on/off/on clicks mid-recording: never two mic capture threads; a stopped stream's leftover samples are dropped — test in Task 1.
3. Recording started with app audio unavailable and mic off, then mic turned on: the file must still get mic audio (track always exists) — `VideoEncoderConfig.has_audio` always `true`, asserted in Task 1.
4. Clicking anywhere on the row of the window being recorded must not stop it — test in Task 3.
5. Bar with the extra mic button at 2.0 DPI in the longest language must not overflow — Task 4 layout test.

---

### Task 1: Live mic switch in the recorder

**Files:**
- Modify: `crates/record-mf/src/recorder.rs` (`ActiveRecorder` ~l.105–200, `recorder_worker_entry`/audio start ~l.395–465, `start_audio_streams_with` ~l.570–642, `pump_recording_loop` ~l.715–815, `stop_audio_threads` ~l.971, tests module)

**Interfaces:**
- Produces: `pub fn set_mic_enabled(&self, enabled: bool)` on `ActiveRecorder` (stores into a new `mic_wanted: Arc<AtomicBool>`, initialised from `RecorderOptions::capture_mic`); private `enum MicAction { Start, Stop, Keep }` and `fn next_mic_action(wanted: bool, running: bool, start_failed: bool) -> MicAction`.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn mic_switch_starts_stops_and_does_not_retry_a_failed_start() {
    assert_eq!(next_mic_action(true, false, false), MicAction::Start);
    assert_eq!(next_mic_action(true, false, true), MicAction::Keep); // failed: wait for off→on
    assert_eq!(next_mic_action(true, true, false), MicAction::Keep);
    assert_eq!(next_mic_action(false, true, false), MicAction::Stop);
    assert_eq!(next_mic_action(false, true, true), MicAction::Stop);
    assert_eq!(next_mic_action(false, false, true), MicAction::Keep);
}
```

```rust
#[test]
fn every_recording_gets_an_audio_track_so_the_mic_can_join_later() {
    let cfg = video_encoder_config(1920, 1080, 60, 12_000_000);
    assert!(cfg.has_audio);
    assert_eq!((cfg.width, cfg.height, cfg.fps, cfg.bitrate), (1920, 1080, 60, 12_000_000));
}
```

where `fn video_encoder_config(width: u32, height: u32, fps: u32, bitrate: u32) -> VideoEncoderConfig` is the new helper the worker uses to build the encoder config (match the field types of `VideoEncoderConfig`).

- [ ] **Step 2: Run to see them fail**

Run: `cargo test -p record-mf mic_switch`
Expected: compile error (`next_mic_action` not defined).

- [ ] **Step 3: Implement**

- `ActiveRecorder` gains `mic_wanted: Arc<AtomicBool>`; pass a clone into the worker; `set_mic_enabled` stores with `Release`.
- Mic stream gets its own stop flag (separate from the shared `audio_stop`): keep `(AudioCaptureHandle, Arc<AtomicBool>)` for the mic; `stop_audio_threads` sets both flags and joins both.
- Each loop iteration in `pump_recording_loop`, before audio pumping: compute `next_mic_action(mic_wanted, mic_running, mic_start_failed)`. `Start` → `AudioCaptureHandle::start_mic` with a fresh stop flag; on `Err` emit `RecorderEvent::AudioWarning { kind: MicUnavailable, .. }` and set `mic_start_failed = true`. `Stop` → set its flag, join, `drain_ring(mic_ring)`. When `mic_wanted` is false, reset `mic_start_failed = false`.
- `has_mic_audio` passed to `pump_audio_chunks` becomes the per-iteration `mic_running`; the initial mic start at worker startup follows the same path (`RecorderOptions::capture_mic` seeds `mic_wanted`).
- Encoder: `has_audio: true` always; `pump_recording_loop`'s `has_audio` (heartbeat + pumping) is therefore always true.

- [ ] **Step 4: Run tests**

Run: `cargo test -p record-mf` and `cargo clippy -p record-mf --all-targets -- -D warnings`
Expected: pass. If Windows integration tests exist for the recorder (`--features win-integration`), run `cargo test -p record-mf --features win-integration` too and expect pass.

- [ ] **Step 5: Commit**

```bash
git add crates/record-mf/src/recorder.rs
git commit -m "feat(record-mf): switch the microphone on and off while recording"
```

### Task 2: Desktop as the default recording folder

**Files:**
- Modify: `crates/record-mf/src/naming.rs` (`resolve_output_dir` l.15, its doc comment, tests)
- Modify: `crates/ui-hud/src/strings.rs` (`SETTINGS_RECORD_DIR_DEFAULT` l.287)

**Interfaces:**
- Produces: `resolve_output_dir("")` returns `UserDirs::new()?.desktop_dir()` (no subfolder); fallback `%USERPROFILE%\Desktop`.

- [ ] **Step 1: Write the failing test**

```rust
#[test]
fn empty_setting_saves_to_the_desktop() {
    let expected = directories::UserDirs::new().and_then(|u| u.desktop_dir().map(|d| d.to_path_buf()));
    if let Some(desktop) = expected {
        assert_eq!(resolve_output_dir(""), desktop);
        assert_eq!(resolve_output_dir("   "), desktop);
    }
    assert_eq!(resolve_output_dir(r"D:\Rec"), std::path::PathBuf::from(r"D:\Rec"));
}
```

- [ ] **Step 2: Run to see it fail**

Run: `cargo test -p record-mf empty_setting_saves_to_the_desktop`
Expected: FAIL (returns `...\Videos\ShareStage`).

- [ ] **Step 3: Implement** the new default, and set the string to:

```
SETTINGS_RECORD_DIR_DEFAULT = "Mặc định: Màn hình nền (Desktop)" | "Default: Desktop" | "默认：桌面" | "既定: デスクトップ" | "기본값: 바탕 화면";
```

Update any other test that asserted the old `Videos\ShareStage` default (fixtures that merely use such a path as sample data stay).

- [ ] **Step 4: Run tests**

Run: `cargo test -p record-mf` and `cargo test -p ui-hud`
Expected: pass.

- [ ] **Step 5: Commit**

```bash
git add crates/record-mf/src/naming.rs crates/ui-hud/src/strings.rs
git commit -m "feat: save recordings to the Desktop by default"
```

### Task 3: Only the buttons record or stop in the Record tab

**Files:**
- Modify: `crates/ui-hud/src/model.rs` (`activate_target` `SwitcherSelectSafe` ~l.1638, Enter-from-search ~l.1091, digit keys ~l.1123, test `switcher_record_tab_toggles_and_starts_or_stops_recording` ~l.3179)
- Modify: `crates/ui-hud/src/layout.rs` (safe rows in `compute_switcher_layout`: `focusable` false for `SwitcherSelectSafe(i)` in Record mode)
- Modify: `crates/ui-hud/src/paint.rs` (row hover/pressed fill ~l.3402 skipped in Record mode)

**Interfaces:**
- Consumes/produces nothing new; `SwitcherRecordSafe(i)` stays the only row action in Record mode.

- [ ] **Step 1: Update the model test**

In `switcher_record_tab_toggles_and_starts_or_stops_recording`, replace the `SwitcherSelectSafe(0)` expectations with:

```rust
// A click on the row itself does nothing in the Record tab, even on the row being recorded.
assert!(m.activate_target(Target::SwitcherSelectSafe(0)).is_empty());
assert!(m.activate_target(Target::SwitcherSelectSafe(1)).is_empty());
// Only the row's button stops / starts.
assert_eq!(
    m.activate_target(Target::SwitcherRecordSafe(0)),
    vec![UiCommand::StopRecording, UiCommand::CloseSwitcher]
);
```

and replace `cmds_a = m.activate_target(Target::SwitcherSelectSafe(0))` with `SwitcherRecordSafe(0)`. Add a key test `record_tab_keys_press_the_record_button`: in Record mode with the search focused, `KeyDown(VK_RETURN)` returns `StartRecording` for row 0 (+ `CloseSwitcher`), and with search unfocused digit `0x32` returns `StartRecording` for row 1; in Present mode the same keys still return `Stage(SelectPrimary)`.

- [ ] **Step 2: Run to see it fail**

Run: `cargo test -p ui-hud record_tab`
Expected: FAIL (row click still records).

- [ ] **Step 3: Implement**

`SwitcherSelectSafe(_)` in Record mode returns `Vec::new()`. Enter-from-search and digit keys in Record mode activate `SwitcherRecordSafe(idx)`. Layout: Record-mode rows `focusable: false`. Paint: no hover/pressed fill on Record-mode rows.

- [ ] **Step 4: Run tests**

Run: `cargo test -p ui-hud` (also `cargo test -p ui-hud --features win-integration switcher`)
Expected: pass.

- [ ] **Step 5: Commit**

```bash
git add crates/ui-hud/src/model.rs crates/ui-hud/src/layout.rs crates/ui-hud/src/paint.rs
git commit -m "feat(ui-hud): only the Record and Stop buttons record in the Record tab"
```

### Task 4: Mic button on the bar and an unlocked mic toggle

**Files:**
- Modify: `crates/ui-hud/src/model.rs` (`Target` enum: add `PillRecordMic` after `PillRecordChip`; `SwitcherToggleMic` ~l.1503; `pill_tooltip` ~l.483)
- Modify: `crates/ui-hud/src/layout.rs` (pill metrics: add `rec_mic_w` equal to `rec_stop_w` in both metric sets ~l.813/831; recording cluster ~l.885: chip → mic → stop; parity test ~l.1553)
- Modify: `crates/ui-hud/src/paint.rs` (pill recording cluster ~l.2605–2695; switcher Mic button ~l.3315)
- Modify: `crates/ui-hud/src/strings.rs`
- Modify: `crates/ui-hud/tests/dump_png.rs` (pill while recording with mic on and with mic off)

**Interfaces:**
- Produces: `Target::PillRecordMic`; `fn toggle_record_mic(&mut self) -> Vec<UiCommand>` on `UiModel` (returns `[SaveConfig]` flipping `recording.capture_mic`, or empty while `RecordUiStatus::Finalizing`); strings `TIP_MIC_TURN_OFF`, `TIP_MIC_TURN_ON`; `const GLYPH_MIC_OFF: char = '\u{EC54}'` in `paint.rs`.

- [ ] **Step 1: Write the failing tests**

Model test `mic_toggles_any_time_except_while_saving`: Idle → `SwitcherToggleMic` flips `capture_mic` and returns `[SaveConfig]`; `Recording{..}` → `SwitcherToggleMic` and `PillRecordMic` each flip it and return `[SaveConfig]`; `AutoPausedPrivacy{..}` → flips; `Finalizing` → both return empty and do not flip. Tooltip: `hover = Some(PillRecordMic)` gives `TIP_MIC_TURN_OFF` when mic on, `TIP_MIC_TURN_ON` when off.

Layout: in `pill_and_header_keep_exact_parity_across_recording_paused_finalizing_and_saved_states`, for Recording / AutoPaused / Finalizing assert the order `PillRecordChip < PillRecordMic < PillRecordStop` in both bar and header, `PillRecordMic` absent for Idle and Saved, and `focusable == false` on `PillRecordMic` while Finalizing. Existing no-overflow checks across scales and languages must include the new button.

- [ ] **Step 2: Run to see them fail**

Run: `cargo test -p ui-hud mic_toggles_any_time pill_and_header_keep`
Expected: compile error (`PillRecordMic` not defined).

- [ ] **Step 3: Implement**

Strings:
```
TIP_MIC_TURN_OFF = "Tắt mic" | "Turn off mic" | "关闭麦克风" | "マイクをオフ" | "마이크 끄기";
TIP_MIC_TURN_ON = "Bật mic" | "Turn on mic" | "打开麦克风" | "マイクをオン" | "마이크 켜기";
```
`SwitcherToggleMic` and `PillRecordMic` both call `toggle_record_mic`. Switcher Mic button: `focusable` and painted enabled unless `Finalizing`. Bar mic button: icon-only `draw_button` Secondary with `GLYPH_MIC` when on, `GLYPH_MIC_OFF` in `pal.text2` when off; disabled look while `Finalizing`.

- [ ] **Step 4: Run tests and dump**

Run: `cargo test -p ui-hud`, `cargo clippy -p ui-hud --all-targets -- -D warnings`, then
```powershell
$env:SHARESTAGE_UI_DUMP = "D:\Code\ShareScreen\docs\kiem-thu\png-dump"; cargo test -p ui-hud --test dump_png dump_png -- --ignored
```
Expected: pass; open the new pill-recording PNGs (dark/light, 1x/2x) and check the mic button reads as on/off and nothing clips.

- [ ] **Step 5: Commit**

```bash
git add crates/ui-hud/src crates/ui-hud/tests/dump_png.rs
git commit -m "feat(ui-hud): mic button on the bar while recording; mic toggle never locked"
```

### Task 5: Forward the mic switch to the running recorder

**Files:**
- Modify: `crates/app/src/runtime.rs` (`apply_config_update` ~l.2203, next to the existing `rec.update_cursor_policy(...)` ~l.2298)

**Interfaces:**
- Consumes: `ActiveRecorder::set_mic_enabled(bool)` (Task 1); `recording.capture_mic` flipped by `UiModel::toggle_record_mic` (Task 4).

- [ ] **Step 1: Write the failing test**

Extract `fn mic_switch_for_update(prev: &AppConfig, next: &AppConfig) -> Option<bool>` returning `Some(next.recording.capture_mic)` only when it changed. Test `mic_switch_is_forwarded_only_when_it_changes`: unchanged → `None`; off→on → `Some(true)`; on→off → `Some(false)`.

- [ ] **Step 2: Run to see it fail**

Run: `cargo test -p app mic_switch_is_forwarded`
Expected: compile error.

- [ ] **Step 3: Implement** — in `apply_config_update`, `if let (Some(on), Some(rec)) = (mic_switch_for_update(&prev_cfg, &next_cfg), &self.active_recorder) { rec.set_mic_enabled(on); }`.

- [ ] **Step 4: Run** `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked`. Expected: all pass.

- [ ] **Step 5: Commit**

```bash
git add crates/app/src/runtime.rs
git commit -m "feat(app): apply the mic switch to the recording in progress"
```

### Task 6: Bar starts bottom-right and comes back to its place after collapsing

**Files:**
- Modify: `crates/core-domain/src/config.rs` (`GeneralConfig::pill_position` default ~l.45, test ~l.531)
- Modify: `crates/ui-hud/src/window.rs` (bar creation ~l.569–580, `collapse_to_pill` ~l.1226, tests incl. the win-integration expand/collapse test ~l.3175)

**Interfaces:**
- Produces: `pub const PILL_POSITION_AUTO: [i32; 2] = [i32::MIN, i32::MIN];` and `impl GeneralConfig { pub fn pill_position_is_auto(&self) -> bool }` in `core-domain` (true for `PILL_POSITION_AUTO` and for the old default `[760, 12]`, which older config files saved); `fn default_pill_origin(w: i32, h: i32, work: (i32, i32, i32, i32), margin: i32) -> (i32, i32)` in `window.rs`.

- [ ] **Step 1: Write the failing tests**

```rust
// core-domain config tests
#[test]
fn bar_position_defaults_to_auto_and_old_default_counts_as_auto() {
    let cfg = AppConfig::default();
    assert_eq!(cfg.general.pill_position, PILL_POSITION_AUTO);
    assert!(cfg.general.pill_position_is_auto());
    let mut old = AppConfig::default();
    old.general.pill_position = [760, 12];
    assert!(old.general.pill_position_is_auto());
    old.general.pill_position = [120, 24];
    assert!(!old.general.pill_position_is_auto());
}

// window.rs tests
#[test]
fn default_bar_sits_in_the_bottom_right_corner_of_the_work_area() {
    let work = (0, 0, 1920, 1032);
    assert_eq!(default_pill_origin(580, 44, work, 12), (1920 - 580 - 12, 1032 - 44 - 12));
    let right_mon = (1920, 0, 3840, 1040);
    assert_eq!(default_pill_origin(580, 44, right_mon, 18), (3840 - 580 - 18, 1040 - 44 - 18));
    // A bar wider than the work area still starts at the left edge.
    assert_eq!(default_pill_origin(2000, 44, work, 12).0, 0);
}
```

Update the existing config test that asserted `[760, 12]` to expect `PILL_POSITION_AUTO`. In the win-integration expand/collapse test, add: place the bar at the bottom-right corner, expand (the expanded window is pushed up/left to fit), collapse, and assert the bar's `GetWindowRect` origin equals the origin before expanding.

- [ ] **Step 2: Run to see them fail**

Run: `cargo test -p core-domain bar_position_defaults` and `cargo test -p ui-hud default_bar_sits`
Expected: compile errors (names not defined).

- [ ] **Step 3: Implement**

- Default `pill_position: PILL_POSITION_AUTO`.
- Bar creation: if `pill_position_is_auto()`, origin = `default_pill_origin(pill_w, pill_h, work, (12.0 * scale).round() as i32)` on the primary work area, and store that as `pill_logical_pos` (logical px) so the runtime persists it like a drag.
- `collapse_to_pill`: stop overwriting `pill_logical_pos` with the expanded window's rect; `show_pill_window` already places the bar at `pill_logical_pos` (clamped).

- [ ] **Step 4: Run tests**

Run: `cargo test -p core-domain`, `cargo test -p ui-hud`, `cargo test -p ui-hud --features win-integration`, `cargo test -p app`, clippy `-D warnings`.
Expected: pass.

- [ ] **Step 5: Commit**

```bash
git add crates/core-domain/src/config.rs crates/ui-hud/src/window.rs
git commit -m "feat: bar starts bottom-right and returns to its place after collapsing"
```
