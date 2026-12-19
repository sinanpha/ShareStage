# Record Tab Round 3 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** In the Record tab the switcher stays open on Record/Stop, stopping asks for confirmation in a prompt inside the switcher, a "chain" mode switches a running recording to another window in the same file, the mic/chain toggles light up when on, and the "Saved" notice lives inside the Record tab instead of on the bar.

**Architecture:** core-domain gets a `SwitchTarget` record event and a `chain_mode` config flag; record-mf's recording thread learns to swap its WGC source and app-audio loopback for another window mid-recording (frames reuse the existing resize/fit path); ui-hud's model owns a modal confirm prompt state shown inside the switcher; the app wires the new UI command to the record machine and recorder.

**Tech Stack:** Rust workspace (core-domain, record-mf, ui-hud, app), WGC, Media Foundation, WASAPI, tiny-skia/DirectWrite.

**Spec:** docs/superpowers/specs/2026-12-19-record-tab-round3-design.md

## Global Constraints

- In the Record tab, Record / Join (chain) / Stop — row buttons, header Stop, Enter, digits 1–9 — never close the switcher. Present tab unchanged.
- Stopping asks first (user correction: a confirm prompt, NOT two clicks). Clicking the active row's Stop, header Stop, Enter/digit on the active row, or bar/header `PillRecordStop` opens a modal confirm card inside the switcher (Record tab): question "Dừng quay và lưu video?", sub-line = recorded window title, buttons [Dừng và lưu] (danger) and [Tiếp tục quay]. Enter = confirm, Esc or a click outside the card = cancel (Esc closes only the card, not the switcher). While the card is open no other switcher control reacts. No timeout. `PillRecordStop` with the switcher closed opens the switcher in the Record tab with the card shown. After either answer the switcher stays open. Chain off + recording, clicking Record on another row opens the same card with "Lưu bản đang quay và quay cửa sổ này?" and [Lưu và quay mới] / [Tiếp tục quay]. If the recording ends on its own or enters Finalizing while the card is open, the card closes. Global hotkeys stop immediately.
- `recording.chain_mode: bool`, default false, serde default, remembered via `SaveConfig`; toggle blocked only while `Finalizing`.
- Chain on + recording/privacy-paused: non-active rows show "Join"; clicking switches the recording to that window in the same file with no confirm; output frame size stays the first window's; new window fitted with aspect kept and black bars; app audio follows the new window's process; mic unchanged; file name unchanged. Only windows allowed for recording can be targets; after the switch privacy rules apply to the new window. If the new source cannot start, recording continues on the old window and a short notice shows.
- Mic and chain toggles: on = accent fill, glyph/text in on-accent color; off = default button, text2 glyph, no slash (`GLYPH_MIC_OFF` no longer used for the bar). Finalizing = disabled look.
- After a recording is saved, the Record tab status line shows "✓ Saved · <file name>" plus an "Open folder" button until the next recording starts; the bar/header no longer show the saved chip (`Saved` lays out like `Idle` on the bar).
- New strings in all five languages, no `!`, English without Vietnamese letters, same placeholders across languages (placeholder style `{name}`).
- Bar and header keep exact `pill_row` parity; bar stays inside the work area at every DPI; right-edge anchoring from round 2 untouched.
- CI: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked`. No `Co-Authored-By: Claude` trailer in commits.

## Review Focus

1. Switching while privacy-paused (gate closed): the new window, if allowed, resumes recording; timestamps stay continuous (no jump, no rewind) across the switch.
2. Switching to a window of very different size/aspect (tiny or very wide): frames stay inside the original frame size, letterboxed, no encoder error.
3. The old window closes right after switching: no `TargetClosed` for the old window, recording keeps going on the new one.
4. Confirm card state: open the card, then the recording ends by itself (target closed) — the card disappears and a later Enter does nothing; card open + Esc closes only the card; clicks on rows/tabs behind the card do nothing.
5. Switch request arriving while finalizing or after stop: ignored, no panic, no second file.

---

### Task 1: Record machine `SwitchTarget` and `chain_mode` config (core-domain)

**Files:**
- Modify: `crates/core-domain/src/record_state.rs`
- Modify: `crates/core-domain/src/config.rs`

**Interfaces:**
- Produces: `RecordEvent::SwitchTarget { hwnd: WindowId, process_name: String, title: String }`; `RecordEffect::SwitchRecorderTarget { hwnd: WindowId }`; `RecordingConfig::chain_mode: bool` (default `false`).

- [ ] **Step 1: Failing tests** in record_state.rs tests:
  - `switch_target_while_recording_retargets_and_emits_switch_effect`: Start on A (allowed) → `SwitchTarget{B,..}` with B allowed → state is `Recording` with hwnd B and title of B; effects contain `SwitchRecorderTarget{hwnd: B}` and no `StopRecorder`.
  - `switch_target_while_privacy_paused_resumes_when_new_window_is_allowed`: get into `AutoPausedPrivacy` on A → `SwitchTarget{B}` (allowed) → `Recording` on B, effects contain `SwitchRecorderTarget{B}` and `SetRecorderGate{accepting: true}`.
  - `switch_target_is_ignored_when_idle_or_finalizing`: effects empty, state unchanged.
  - `switch_target_to_blocked_window_pauses`: B matches a block rule → state `AutoPausedPrivacy` on B, effects include `SwitchRecorderTarget{B}` and `SetRecorderGate{accepting: false}` (mirror how `Start` evaluates privacy for a blocked target; follow the existing Start path's rule evaluation and grant handling).
  - config.rs: `chain_mode_defaults_off_and_old_files_load` — `RecordingConfig::default().chain_mode == false`; a TOML `[recording]` table without `chain_mode` deserializes with `false`.
- [ ] **Step 2: Run** `cargo test -p core-domain` — new tests fail to compile.
- [ ] **Step 3: Implement** the event in `RecordMachine::handle`, reusing the privacy evaluation `Start` uses for the target window; add the effect variant; add the config field.
- [ ] **Step 4: Run** `cargo test -p core-domain` — pass. Fix any exhaustive `match` on `RecordEffect` in `crates/app` with a no-op arm for now so `cargo check --workspace` passes.
- [ ] **Step 5: Commit** `feat(core-domain): switch a running recording to another window; chain_mode setting`.

### Task 2: Recorder can switch its source window mid-recording (record-mf)

**Files:**
- Modify: `crates/record-mf/src/recorder.rs` (and `wgc_source.rs` / `audio.rs` only if needed)

**Interfaces:**
- Consumes: none from Task 1.
- Produces: `ActiveRecorder::switch_target(&self, hwnd: WindowId, target_pid: Option<u32>)` (non-blocking; queues a request); `RecorderEvent::TargetSwitched { hwnd: WindowId }` on success; `RecorderEvent::SwitchFailed { hwnd: WindowId, reason: String }` on failure (old source kept).

- [ ] **Step 1: Failing tests.**
  - Unit (no hardware): a pure decision helper for pending switch requests, e.g. `fn take_latest_switch(rx: &Receiver<SwitchRequest>) -> Option<SwitchRequest>` returns only the newest queued request (fast double switch collapses to the last one); test `only_the_latest_switch_request_is_applied`.
  - `--features win-integration` test `recording_switches_to_another_window_in_the_same_file`: create test windows A (e.g. 640×360) and B (e.g. 300×500, different aspect) like the existing resize test; start on A; after some frames `switch_target(B, None)`; expect `TargetSwitched{B}`; destroy A → no `TargetClosed`; then stop → `Finished` with `frame_count > 0`; the output's video frame size equals A's initial size (reuse the existing helper that reads the MP4's media type, or the encoder config captured at start).
  - win-integration `switch_to_invalid_window_keeps_recording_old_one`: `switch_target(WindowId(0x7fff_fff0), None)` (a non-window) → `SwitchFailed`, then stop → `Finished`, frames > 0.
- [ ] **Step 2: Run** `cargo test -p record-mf` and `cargo test -p record-mf --features win-integration switch` — fail.
- [ ] **Step 3: Implement.** An `unbounded` request channel owned by `ActiveRecorder`, polled with `try_recv` once per loop iteration of the recording thread (same place mic sync runs). On a request: start a new `WgcSource` for the hwnd with the same device, current cursor policy and gate; on success drop the old source, mark target-closed detection to follow the new source, and if `capture_app_audio` restart the app-audio loopback for `resolve_loopback_pid(target_pid, hwnd)` (stop the old loopback first; failure → existing `AudioWarning{AppAudioUnavailable}` once, recording continues); emit `TargetSwitched`. On failure emit `SwitchFailed` and keep the old source. Frames from the new source flow through the existing size-change/fit path (output size never changes). Must not block the loop for long: WGC source creation is fast; if loopback start can block, start it the way the mic switch does (helper thread, polled).
- [ ] **Step 4: Run** both test commands and `cargo clippy -p record-mf --all-targets -- -D warnings` — pass.
- [ ] **Step 5: Commit** `feat(record-mf): switch the recorded window mid-recording into the same file`.

### Task 3: Model — stay open, confirm prompt, chain mode, saved path (ui-hud model)

**Files:**
- Modify: `crates/ui-hud/src/model.rs`

**Interfaces:**
- Consumes: `RecordingConfig::chain_mode` (Task 1).
- Produces:
  - `UiCommand::SwitchRecordTarget { hwnd: WindowId, process_name: String, title: String }`
  - `Target::SwitcherToggleChain`, `Target::SwitcherOpenSavedFolder`
  - `Target::RecordConfirmYes`, `Target::RecordConfirmNo`
  - `pub enum RecordConfirm { Stop, Replace { hwnd: WindowId, process_name: String, title: String } }` and field `pub record_confirm: Option<RecordConfirm>`
  - `pub fn drop_stale_record_confirm(&mut self) -> bool` (clears the card when `record_status` is not `Recording`/`AutoPausedPrivacy`; true if it cleared → repaint)
  - field `pub last_saved_path: Option<PathBuf>` (set/cleared by the app in Task 5)
  - `fn toggle_chain_mode(&mut self) -> Vec<UiCommand>` (flips `config.recording.chain_mode`, returns `[SaveConfig]`; empty while `Finalizing`)

- [ ] **Step 1: Failing tests** in model.rs:
  - `record_tab_record_and_stop_keep_the_switcher_open`: Record tab, idle, click `SwitcherRecordSafe(0)` → commands contain `StartRecording` and **no** `CloseSwitcher`-type command (whatever `close_switcher` pushes); switcher still open.
  - `stop_asks_first_then_stops_on_yes`: recording row 0; click `SwitcherRecordSafe(0)` → no `StopRecording`, `record_confirm == Some(Stop)`; click `RecordConfirmYes` → `[StopRecording]`, card cleared, switcher still open. Same opening behaviour for `SwitcherHeaderStopRecord`.
  - `cancel_keeps_recording`: card open, click `RecordConfirmNo` → no commands except none/repaint, card cleared; Esc with card open → card cleared, switcher still open (second Esc closes the switcher as today).
  - `enter_confirms_the_card`: card open, Enter → `[StopRecording]`.
  - `card_is_modal`: card open, click `SwitcherRecordSafe(1)`, `SwitcherTabPresent`, `SwitcherToggleMic` → no commands, card still open.
  - `bar_stop_opens_the_switcher_with_the_card`: switcher closed, recording, click `PillRecordStop` → `switcher_mode == Record`, commands contain `OpenRecordSwitcher`, `record_confirm == Some(Stop)`, no `StopRecording`.
  - `stale_card_is_dropped_when_recording_ends`: card open, set `record_status = Finalizing` → `drop_stale_record_confirm()` returns true and clears; Enter afterwards emits nothing.
  - `chain_on_join_switches_without_confirm`: chain on, recording row 0, click `SwitcherRecordSafe(1)` → commands are the record grant cmds for row 1 followed by `SwitchRecordTarget{hwnd of row 1, ..}`; no `StopRecording`, no `StartRecording`.
  - `chain_off_record_on_other_row_asks_then_replaces`: chain off, recording row 0, click row 1 → no commands, `record_confirm == Some(Replace{hwnd1,..})`; `RecordConfirmYes` → grant cmds for row 1 + `StartRecording{row 1}`.
  - `enter_and_digits_follow_the_row_button_rules`: digit `2` while recording row 0 with chain on → grant cmds + `SwitchRecordTarget`; digit `1` → opens the Stop card.
  - Join emits the row's `record_grant_cmds_for` commands **before** `SwitchRecordTarget` (the record machine revokes the old window's grant on switch and needs the new one first).
  - `chain_toggle_saves_and_is_blocked_while_finalizing`.
  - `open_saved_folder_from_the_tab`: `last_saved_path = Some(..)`, click `SwitcherOpenSavedFolder` → `[OpenSavedRecordingFolder]`.
  - Update `switcher_record_tab_toggles_and_starts_or_stops_recording`, `record_tab_keys_press_the_record_button`, `mic_toggles_any_time_except_while_saving`, the busy-gate test for `PillRecordStop`, and any test asserting the switcher closes on Record/Stop or that `PillRecordStop` stops on one click.
- [ ] **Step 2: Run** `cargo test -p ui-hud --lib` — fail.
- [ ] **Step 3: Implement.** Remove `close_switcher` from the Record-tab start/stop paths. Every stop-intent sets `record_confirm = Some(Stop)` (opening the Record switcher first if it is closed); chain-off replace sets `Some(Replace{..})`. While `record_confirm.is_some()`, mouse activation only reacts to `RecordConfirmYes`/`RecordConfirmNo` (a click anywhere else in the switcher = No), Enter = Yes, Esc = No. `close_switcher` clears the card. Add `RecordConfirmYes`/`RecordConfirmNo`/`SwitcherToggleChain`/`SwitcherOpenSavedFolder` to `clickable_while_busy` alongside the record controls.
- [ ] **Step 4: Run** `cargo test -p ui-hud --lib` — pass (layout/paint may still compile with the new targets unused; add `_ => {}`-free exhaustive handling where matches require it).
- [ ] **Step 5: Commit** `feat(ui-hud): record tab stays open, confirm before stop, chain mode`.

### Task 4: Layout, paint, strings — Join label, confirm card, lit toggles, saved line, bar without saved chip (ui-hud)

**Files:**
- Modify: `crates/ui-hud/src/layout.rs`, `crates/ui-hud/src/paint.rs`, `crates/ui-hud/src/strings.rs`, `crates/ui-hud/tests/dump_png.rs`, `crates/ui-hud/tests/stress_layout.rs`

**Interfaces:**
- Consumes: Task 3 targets/fields.
- Produces: strings, exactly:
  - `RECORD_CONFIRM_STOP_TITLE = "Dừng quay và lưu video?" | "Stop recording and save the video?" | "停止录制并保存视频？" | "録画を停止して動画を保存しますか?" | "녹화를 중지하고 동영상을 저장할까요?";`
  - `RECORD_CONFIRM_STOP_YES = "Dừng và lưu" | "Stop and save" | "停止并保存" | "停止して保存" | "중지하고 저장";`
  - `RECORD_CONFIRM_REPLACE_TITLE = "Lưu bản đang quay và quay cửa sổ này?" | "Save the current recording and record this window?" | "保存当前录制并录制此窗口？" | "現在の録画を保存して、このウィンドウを録画しますか?" | "현재 녹화를 저장하고 이 창을 녹화할까요?";`
  - `RECORD_CONFIRM_REPLACE_YES = "Lưu và quay mới" | "Save and start new" | "保存并重新录制" | "保存して新規録画" | "저장하고 새로 녹화";`
  - `RECORD_CONFIRM_CANCEL = "Tiếp tục quay" | "Keep recording" | "继续录制" | "録画を続ける" | "계속 녹화";`
  - `SWITCHER_RECORD_JOIN = "Nối" | "Join" | "接续" | "続けて録画" | "이어서";`
  - `SWITCHER_CHAIN_TOGGLE = "Quay nối" | "Chain" | "接续录制" | "連続録画" | "이어 녹화";`
  - `TIP_CHAIN_TOGGLE = "Bật: bấm Nối ở cửa sổ khác để quay tiếp vào cùng file" | "On: press Join on another window to keep recording into the same file" | "开启：在其他窗口点“接续”可继续录到同一文件" | "オン: 別のウィンドウで「続けて録画」を押すと同じファイルに録画を続けます" | "켜짐: 다른 창에서 이어서를 누르면 같은 파일에 계속 녹화합니다";`
  - `SWITCHER_SAVED_LINE = "Đã lưu · {name}" | "Saved · {name}" | "已保存 · {name}" | "保存しました · {name}" | "저장됨 · {name}";`
  - `NOTICE_RECORD_SWITCH_FAILED = "Không chuyển được sang cửa sổ này" | "Could not switch to this window" | "无法切换到此窗口" | "このウィンドウに切り替えられません" | "이 창으로 전환할 수 없습니다";`
  - Reuse `PILL_RECORD_SAVED_OPEN` ("Mở thư mục") for the tab's Open folder button and `SWITCHER_MIC_ON/OFF` for the header mic label.

- [ ] **Step 1: Failing tests.**
  - layout: with `record_confirm = Some(..)` the switcher layout contains a card with `RecordConfirmYes` and `RecordConfirmNo` centred in the switcher, inside it at all four scales, both focusable, and every other switcher rect is non-focusable; without a card neither target exists.
  - layout: Record-tab header has `SwitcherToggleChain` next to `SwitcherToggleMic` (same height, no overlap, inside the switcher width at all four scales); focusable except while `Finalizing`.
  - layout: with `last_saved_path = Some(..)` and status not recording, the Record tab status line has a `SwitcherOpenSavedFolder` rect, right of the saved text, inside the card; absent when `last_saved_path` is None or a recording is active.
  - layout: bar/header for `RecordUiStatus::Saved` has no `PillRecordSavedOpen` and the same targets as `Idle` (extend the round-2 parity test).
  - strings tests already enforce languages/placeholders.
  - dump_png: add cases `switcher_record_chain_on_recording` (row 0 "Dừng", row 1 "Nối", chain + mic lit), `switcher_record_confirm_stop` (card open), `switcher_record_confirm_replace`, `switcher_record_saved_line`, `pill_recording_mic_on_lit`.
- [ ] **Step 2: Run** `cargo test -p ui-hud` — fail.
- [ ] **Step 3: Implement.** Row button label: active row → "Dừng"; other rows → `SWITCHER_RECORD_JOIN` when chain on and recording/paused, else "Quay" (fit "Join" labels in every language at every scale). Confirm card: dim the switcher content behind it, card centred (~420 logical px wide), title (`*_TITLE`), sub-line with the recorded window title (Stop) or the target window title (Replace), elided, then [yes] (danger fill, `*_YES`) and [`RECORD_CONFIRM_CANCEL`] (default button). Header: `[■ Dừng] [🎤 Mic: Bật/Tắt] [⛓ Quay nối]`, toggles lit per Global Constraints. Bar mic: lit on, plain off, no slash. Saved line: "✓ " + `SWITCHER_SAVED_LINE` with the file name (`Path::file_name`) elided to fit, then the Open folder button. Bar `Saved` → Idle layout.
- [ ] **Step 4: Run** `cargo test -p ui-hud`, `cargo test -p ui-hud --features win-integration`, clippy, then dump PNGs (`$env:SHARESTAGE_UI_DUMP = "D:\Code\ShareScreen\docs\kiem-thu\png-dump"; cargo test -p ui-hud --test dump_png dump_png -- --ignored`) and open the new PNGs to check lit/plain clarity, label fit, no clipping.
- [ ] **Step 5: Commit** `feat(ui-hud): Join label, stop confirm card, lit mic and chain toggles, saved line in the record tab`.

### Task 5: App wiring — switch command, recorder events, saved path, confirm expiry (app)

**Files:**
- Modify: `crates/app/src/runtime.rs`

**Interfaces:**
- Consumes: Task 1 event/effect, Task 2 `switch_target` / `TargetSwitched` / `SwitchFailed`, Task 3 `UiCommand::SwitchRecordTarget`, `drop_stale_record_confirm`, `last_saved_path`, Task 4 `NOTICE_RECORD_SWITCH_FAILED`.

- [ ] **Step 1: Failing tests** (pure helpers, like the existing `prepare_start_or_queue_recording` tests):
  - `fn prepare_switch_recording(record_machine: &mut RecordMachine, privacy_engine: &PrivacyRuleEngine, auto_shield_on_title_change: bool, target: RecordTarget) -> Vec<RecordEffect>` — test `switch_is_applied_only_while_recording_or_paused`: Recording → effects contain `SwitchRecorderTarget`; Idle/Finalizing → empty.
  - `fn saved_path_after_event(prev: Option<PathBuf>, ev: &SavedPathEvent) -> Option<PathBuf>` with `enum SavedPathEvent { Finished(PathBuf), Started }` — test `saved_line_shows_last_file_until_next_recording`.
- [ ] **Step 2: Run** `cargo test -p app` — fail.
- [ ] **Step 3: Implement.**
  - `UiCommand::SwitchRecordTarget{hwnd, process_name, title}` → keep the current target as `switch_prev: Option<RecordTarget>` → `prepare_switch_recording` → `execute_record_effects`; `RecordEffect::SwitchRecorderTarget{hwnd}` → `rec.switch_target(hwnd, process_id_of(hwnd))` (use the existing pid lookup used at start); then `sync_hook_filter()`, `sync_ui_record_state()`, tray tooltip, invalidate.
  - `RecorderEvent::TargetSwitched` → clear `switch_prev`. `RecorderEvent::SwitchFailed` → re-apply `SwitchTarget` with `switch_prev` to the record machine (ignore its `SwitchRecorderTarget` effect: the recorder never left the old window), set `status_banner = NOTICE_RECORD_SWITCH_FAILED`, resync UI.
  - Saved path: on `Finished` set `model.last_saved_path = Some(final_path)`; on recording start set None (via `saved_path_after_event`).
  - After every `sync_ui_record_state()` that changed the status: `if self.hud.model_mut().drop_stale_record_confirm() { self.hud.invalidate_all(); }`.
  - `UiCommand::OpenRecordSwitcher` from `PillRecordStop` must open the switcher in Record mode without clearing `record_confirm`.
  - Make sure nothing else closes the switcher on record start/stop (e.g. a runtime-side `CloseSwitcher` after `StartRecording`); if found, keep the switcher open when it was opened in Record mode.
- [ ] **Step 4: Run** full CI: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked`.
- [ ] **Step 5: Commit** `feat(app): chain recording, saved line and stop confirm wired to the recorder`.
