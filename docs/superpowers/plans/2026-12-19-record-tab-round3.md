# Record Tab Round 3 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** In the Record tab the switcher stays open on Record/Stop, stopping asks for a second click, a "chain" mode switches a running recording to another window in the same file, the mic/chain toggles light up when on, and the "Saved" notice lives inside the Record tab instead of on the bar.

**Architecture:** core-domain gets a `SwitchTarget` record event and a `chain_mode` config flag; record-mf's recording thread learns to swap its WGC source and app-audio loopback for another window mid-recording (frames reuse the existing resize/fit path); ui-hud's model owns a two-click confirm state with a 4 s expiry driven by the runtime's existing tick; the app wires the new UI command to the record machine and recorder.

**Tech Stack:** Rust workspace (core-domain, record-mf, ui-hud, app), WGC, Media Foundation, WASAPI, tiny-skia/DirectWrite.

**Spec:** docs/superpowers/specs/2026-12-19-record-tab-round3-design.md

## Global Constraints

- In the Record tab, Record / Join (chain) / Stop — row buttons, header Stop, Enter, digits 1–9 — never close the switcher. Present tab unchanged.
- Stop needs two clicks: first click arms a confirm on that same control, second click (same control, while armed) stops. The confirm expires after 4 s (`RECORD_CONFIRM_TIMEOUT = Duration::from_secs(4)`), on any other activation, on Esc/close of the switcher. Applies to the active row's Stop, header Stop, bar/header `PillRecordStop`, and (chain off, recording) a Record click on another row ("save and start new"). Global hotkeys stop immediately. Auto-finish (target closed) never asks.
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
4. Confirm state leaking: arm Stop, then click a different row's Join or switch tab or press Esc — nothing stops later by surprise; second click on a *different* control does not count as confirmation.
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

### Task 3: Model — stay open, two-click confirm, chain mode, saved path (ui-hud model)

**Files:**
- Modify: `crates/ui-hud/src/model.rs`

**Interfaces:**
- Consumes: `RecordingConfig::chain_mode` (Task 1).
- Produces:
  - `UiCommand::SwitchRecordTarget { hwnd: WindowId, process_name: String, title: String }`
  - `Target::SwitcherToggleChain`, `Target::SwitcherOpenSavedFolder`
  - `pub enum RecordConfirm { Stop, Replace(WindowId) }` and field `pub record_confirm: Option<(RecordConfirm, Target, std::time::Instant)>` (the armed control's `Target` is stored so only a second click on the same control confirms)
  - `pub const RECORD_CONFIRM_TIMEOUT: Duration = Duration::from_secs(4);`
  - `pub fn expire_record_confirm(&mut self, now: Instant) -> bool` (true if it cleared something → repaint)
  - field `pub last_saved_path: Option<PathBuf>` (set/cleared by the app in Task 5)
  - `fn toggle_chain_mode(&mut self) -> Vec<UiCommand>` (flips `config.recording.chain_mode`, returns `[SaveConfig]`; empty while `Finalizing`)

- [ ] **Step 1: Failing tests** in model.rs:
  - `record_tab_record_and_stop_keep_the_switcher_open`: Record tab, idle, click `SwitcherRecordSafe(0)` → commands contain `StartRecording` and **no** `CloseSwitcher`-type command (whatever `close_switcher` pushes); switcher still open.
  - `stop_needs_a_second_click_on_the_same_control`: recording row 0; click `SwitcherRecordSafe(0)` → no `StopRecording`, `record_confirm == Some((Stop, SwitcherRecordSafe(0), _))`; click again → `[StopRecording]`, confirm cleared. Same for `SwitcherHeaderStopRecord` and `PillRecordStop`.
  - `confirm_does_not_carry_to_another_control`: arm on `SwitcherHeaderStopRecord`, then click `PillRecordStop` → no stop, confirm now armed on `PillRecordStop`.
  - `confirm_expires_after_four_seconds`: arm at `t0`; `expire_record_confirm(t0 + 3s)` → false, still armed; `expire_record_confirm(t0 + 4s)` → true, cleared; clicking again only re-arms.
  - `esc_or_tab_switch_clears_confirm`.
  - `chain_on_join_switches_without_confirm`: chain on, recording row 0, click `SwitcherRecordSafe(1)` → commands are the record grant cmds for row 1 followed by `SwitchRecordTarget{hwnd of row 1, ..}`; no `StopRecording`, no `StartRecording`.
  - `chain_off_record_on_other_row_asks_then_replaces`: chain off, recording row 0, first click row 1 → nothing but confirm `Replace(hwnd1)`; second click → grant cmds + `StartRecording{row 1}`.
  - `enter_and_digits_follow_the_row_button_rules`: digit `2` while recording row 0 with chain on → `SwitchRecordTarget`; digit `1` → arms Stop.
  - `chain_toggle_saves_and_is_blocked_while_finalizing`.
  - `open_saved_folder_from_the_tab`: `last_saved_path = Some(..)`, click `SwitcherOpenSavedFolder` → `[OpenSavedRecordingFolder]`.
  - Update `switcher_record_tab_toggles_and_starts_or_stops_recording`, `record_tab_keys_press_the_record_button`, `mic_toggles_any_time_except_while_saving` and any test asserting the switcher closes on Record/Stop or that `PillRecordStop` stops on one click.
- [ ] **Step 2: Run** `cargo test -p ui-hud --lib` — fail.
- [ ] **Step 3: Implement.** Remove `close_switcher` from the Record-tab start/stop paths. Route every stop-intent through one `fn confirm_or_arm(&mut self, kind: RecordConfirm, target: Target) -> bool` (returns true when this click confirms). Clear `record_confirm` at the top of every other activation, on Esc, on `close_switcher`, on tab change. `record_confirm` uses `Instant::now()` when arming in production; tests set the field directly or arm then call `expire_record_confirm` with constructed instants. Add `SwitcherToggleChain` / `SwitcherOpenSavedFolder` / record-confirm targets to `clickable_while_busy` where the record controls already are.
- [ ] **Step 4: Run** `cargo test -p ui-hud --lib` — pass (layout/paint may still compile with the new targets unused; add `_ => {}`-free exhaustive handling where matches require it).
- [ ] **Step 5: Commit** `feat(ui-hud): record tab stays open, two-click stop, chain mode`.

### Task 4: Layout, paint, strings — Join/confirm labels, lit toggles, saved line, bar without saved chip (ui-hud)

**Files:**
- Modify: `crates/ui-hud/src/layout.rs`, `crates/ui-hud/src/paint.rs`, `crates/ui-hud/src/strings.rs`, `crates/ui-hud/tests/dump_png.rs`, `crates/ui-hud/tests/stress_layout.rs`

**Interfaces:**
- Consumes: Task 3 targets/fields.
- Produces: strings, exactly:
  - `RECORD_CONFIRM_STOP = "Bấm lại để dừng" | "Click again to stop" | "再次点击以停止" | "もう一度押して停止" | "다시 눌러 중지";`
  - `RECORD_CONFIRM_REPLACE = "Bấm lại để quay mới" | "Click again for new file" | "再次点击以新建录制" | "もう一度押して新規録画" | "다시 눌러 새로 녹화";`
  - `SWITCHER_RECORD_JOIN = "Nối" | "Join" | "接续" | "続けて録画" | "이어서";`
  - `SWITCHER_CHAIN_TOGGLE = "Quay nối" | "Chain" | "接续录制" | "連続録画" | "이어 녹화";`
  - `TIP_CHAIN_TOGGLE = "Bật: bấm Nối ở cửa sổ khác để quay tiếp vào cùng file" | "On: press Join on another window to keep recording into the same file" | "开启：在其他窗口点“接续”可继续录到同一文件" | "オン: 別のウィンドウで「続けて録画」を押すと同じファイルに録画を続けます" | "켜짐: 다른 창에서 이어서를 누르면 같은 파일에 계속 녹화합니다";`
  - `SWITCHER_SAVED_LINE = "Đã lưu · {name}" | "Saved · {name}" | "已保存 · {name}" | "保存しました · {name}" | "저장됨 · {name}";`
  - `NOTICE_RECORD_SWITCH_FAILED = "Không chuyển được sang cửa sổ này" | "Could not switch to this window" | "无法切换到此窗口" | "このウィンドウに切り替えられません" | "이 창으로 전환할 수 없습니다";`
  - Reuse `PILL_RECORD_SAVED_OPEN` ("Mở thư mục") for the tab's Open folder button and `SWITCHER_MIC_ON/OFF` for the header mic label.

- [ ] **Step 1: Failing tests.**
  - layout: Record-tab header has `SwitcherToggleChain` next to `SwitcherToggleMic` (same height, no overlap, inside the switcher width at all four scales); focusable except while `Finalizing`.
  - layout: with `last_saved_path = Some(..)` and status not recording, the Record tab status line has a `SwitcherOpenSavedFolder` rect, right of the saved text, inside the card; absent when `last_saved_path` is None or a recording is active.
  - layout: bar/header for `RecordUiStatus::Saved` has no `PillRecordSavedOpen` and the same targets as `Idle` (extend the round-2 parity test).
  - strings tests already enforce languages/placeholders.
  - dump_png: add cases `switcher_record_chain_on_recording` (row 0 "Dừng", row 1 "Nối", chain + mic lit), `switcher_record_confirm_stop` (row 0 armed), `switcher_record_saved_line`, `pill_recording_mic_on_lit`, `pill_recording_stop_armed`.
- [ ] **Step 2: Run** `cargo test -p ui-hud` — fail.
- [ ] **Step 3: Implement.** Row button label: active row → `PILL_RECORD_STOP`-style "Dừng", or `RECORD_CONFIRM_STOP` when armed on it; other rows → `SWITCHER_RECORD_JOIN` when chain on and recording/paused, `RECORD_CONFIRM_REPLACE` when armed `Replace(that hwnd)`, else "Quay". Widen the row button if needed so the longest confirm label fits in every language at every scale (stress test catches overflow). Armed look: stronger red fill with accent outline. Header: `[■ Dừng | armed label] [🎤 Mic: Bật/Tắt] [⛓ Quay nối]`, toggles lit per Global Constraints. Bar mic: lit on, plain off, no slash. Bar stop armed: armed look + tooltip `RECORD_CONFIRM_STOP`. Saved line: "✓ " + `SWITCHER_SAVED_LINE` with the file name (`Path::file_name`) elided to fit, then the Open folder button. Bar `Saved` → Idle layout.
- [ ] **Step 4: Run** `cargo test -p ui-hud`, `cargo test -p ui-hud --features win-integration`, clippy, then dump PNGs (`$env:SHARESTAGE_UI_DUMP = "D:\Code\ShareScreen\docs\kiem-thu\png-dump"; cargo test -p ui-hud --test dump_png dump_png -- --ignored`) and open the new PNGs to check lit/plain clarity, label fit, no clipping.
- [ ] **Step 5: Commit** `feat(ui-hud): Join and confirm labels, lit mic and chain toggles, saved line in the record tab`.

### Task 5: App wiring — switch command, recorder events, saved path, confirm expiry (app)

**Files:**
- Modify: `crates/app/src/runtime.rs`

**Interfaces:**
- Consumes: Task 1 event/effect, Task 2 `switch_target` / `TargetSwitched` / `SwitchFailed`, Task 3 `UiCommand::SwitchRecordTarget`, `expire_record_confirm`, `last_saved_path`, Task 4 `NOTICE_RECORD_SWITCH_FAILED`.

- [ ] **Step 1: Failing tests** (pure helpers, like the existing `prepare_start_or_queue_recording` tests):
  - `fn prepare_switch_recording(record_machine: &mut RecordMachine, privacy_engine: &PrivacyRuleEngine, auto_shield_on_title_change: bool, target: RecordTarget) -> Vec<RecordEffect>` — test `switch_is_applied_only_while_recording_or_paused`: Recording → effects contain `SwitchRecorderTarget`; Idle/Finalizing → empty.
  - `fn saved_path_after_event(prev: Option<PathBuf>, ev: &SavedPathEvent) -> Option<PathBuf>` with `enum SavedPathEvent { Finished(PathBuf), Started }` — test `saved_line_shows_last_file_until_next_recording`.
- [ ] **Step 2: Run** `cargo test -p app` — fail.
- [ ] **Step 3: Implement.**
  - `UiCommand::SwitchRecordTarget{hwnd, process_name, title}` → keep the current target as `switch_prev: Option<RecordTarget>` → `prepare_switch_recording` → `execute_record_effects`; `RecordEffect::SwitchRecorderTarget{hwnd}` → `rec.switch_target(hwnd, process_id_of(hwnd))` (use the existing pid lookup used at start); then `sync_hook_filter()`, `sync_ui_record_state()`, tray tooltip, invalidate.
  - `RecorderEvent::TargetSwitched` → clear `switch_prev`. `RecorderEvent::SwitchFailed` → re-apply `SwitchTarget` with `switch_prev` to the record machine (ignore its `SwitchRecorderTarget` effect: the recorder never left the old window), set `status_banner = NOTICE_RECORD_SWITCH_FAILED`, resync UI.
  - Saved path: on `Finished` set `model.last_saved_path = Some(final_path)`; on recording start set None (via `saved_path_after_event`).
  - In `tick_recording(now)`: `if self.hud.model_mut().expire_record_confirm(now) { self.hud.invalidate_all(); }`.
  - Make sure nothing else closes the switcher on record start/stop (e.g. a runtime-side `CloseSwitcher` after `StartRecording`); if found, keep the switcher open when it was opened in Record mode.
- [ ] **Step 4: Run** full CI: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked`.
- [ ] **Step 5: Commit** `feat(app): chain recording, saved line and confirm expiry wired to the recorder`.
