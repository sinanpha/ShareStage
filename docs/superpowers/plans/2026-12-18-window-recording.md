# Window Video Recording Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add independent, native-quality single-window MP4 video recording (H.264 High Profile + per-app WASAPI Process Loopback audio + optional mic AAC) with a dedicated Quick Switcher Record tab, floating-bar controls, and fail-closed privacy auto-pause/resume.

**Architecture:** Isolate the entire capture/encode pipeline in a new `crates/record-mf` crate running on its own MTA COM + Media Foundation worker thread with an independent `ID3D11Device`, WGC session, `ID3D11VideoProcessor` (BGRA→NV12 BT.709), `IMFSinkWriter`, and WASAPI audio threads, so recording never contends with or depends on `StageMachine` / `GpuPipeline`. Model recording state and fail-closed privacy transitions in a pure `core_domain::RecordMachine`, wire OS hooks/PID/folder-picker helpers in `win-platform`, expose Quick Switcher `Present`/`Record` tabs and floating-bar recording/saved chips in `ui-hud`, and orchestrate everything cleanly in `app::runtime`.

**Tech Stack:** Rust (workspace, edition 2021), `windows 0.62` (WGC, D3D11, `ID3D11VideoProcessor`, Media Foundation `IMFSinkWriter`/`IMFSourceReader`, WASAPI Process Loopback & Capture, `IFileOpenDialog`), `core-domain`, `win-platform`, `ui-hud`, `tiny-skia`, `DirectWrite`, `crossbeam-channel`, `parking_lot`.

**Spec:** [docs/superpowers/specs/2026-12-18-window-recording-design.md](../specs/2026-12-18-window-recording-design.md)

## Global Constraints

- **No new external crates or external binaries:** Use only crates already in `Cargo.lock` (`windows 0.62`, `crossbeam-channel`, `parking_lot`, `thiserror`, `tracing`, `directories`, etc.). No FFmpeg. Release binary (`target\release\sharestage.exe`) must remain `< 8 MB`.
- **Windows 10 2004+ / Windows 11 (x64), PerMonitorV2 DPI, no admin required:** Graceful degradation on Windows 10 builds `< 20348` where WASAPI Process Loopback is unavailable (warn cleanly, keep recording video/mic).
- **100% independent of Presenting (`StageMachine` / `GpuPipeline`):** Recording works with Stage in Standby or Live; Stage actions never disrupt recording; recording errors never disrupt Stage.
- **Privacy fail-closed:** Blocked apps stay locked until unlocked; `privacy.auto_shield_on_title_change` pauses recording synchronously via atomic `RecordGate`; recording ALWAYS auto-resumes after `privacy.auto_resume_delay_ms` (ignoring `privacy.auto_resume_after_shield`); cursor visibility follows `stage.show_cursor_when_live` + `stage.smart_cursor_privacy` dynamically on the recorder thread.
- **UI standards (`D:\Obsidian\Nam\SKILL-ui-windows-11.md`):** All 5 languages (`vi`, `en`, `zh`, `ja`, `ko`), **zero `!` or `！`** in `strings.rs`, Light/Dark + system accent, DPI `1.0x–3.0x`, `pill_row` parity between compact bar and expanded header, `#![windows_subsystem = "windows"]`, PII-safe logging only.
- **Environment:** Windows PowerShell 5.1 (use `;` and check `$LASTEXITCODE`, never `&&`/`||`). Run `cargo`/`rustc` with `BypassSandbox: true` (`RUSTUP_HOME` / `CARGO_HOME` on `D:\Dev\Rust`); keep `git` verification sandboxed (use `BypassSandbox: true` only for `git add`/`git commit` if `.git/index.lock` is blocked by sandbox).

## Review Focus

1. **Non-monotonic timestamps across rapid privacy pause/resume:** Repeated pause/resume cycles (including 0 ms pauses or pauses before frame 0) must never produce decreasing/duplicate timestamps in `RecordGate` or break H.264/AAC sync → tested in Task 3 & Task 5.
2. **Zero-frame / elevated-window abort safety:** Starting recording on an elevated window (`E_ACCESSDENIED`) or stopping before frame 0 must remove `.recording.mp4` and leave zero corrupt MP4s → tested in Task 5.
3. **Mid-recording resize & minimize resilience:** Resizing a recorded window must letterbox onto the locked even canvas without breaking `IMFSinkWriter`; minimizing must hold the last safe frame (~4 fps heartbeat while audio runs) and resume live frames on restore → tested in Task 4 & Task 5.
4. **Filename sanitization & same-minute collisions:** Unicode/Vietnamese/CJK process names, Windows-forbidden chars (`\ / : * ? " < > |`), reserved DOS names (`CON`, `NUL`), and multiple recordings within the same minute must always produce valid unique paths (` (2)`, ` (3)`) → tested in Task 3.
5. **Combined `AutoShielded` + active `Recording` / `Saved` HUD layout at 1.0x–3.0x DPI across 5 languages:** No overlapping rects, no text overflow/clipping glitches, and `pill_row` parity preserved → tested in Task 7 (`layout.rs`, `stress_layout.rs`, `dump_png.rs`).

---

## File Structure Overview

- **Create:**
  - `crates/core-domain/src/record_state.rs` — Pure `RecordMachine` state machine (`Idle`, `Recording`, `AutoPausedPrivacy`, `Finalizing`) and temporary grants.
  - `crates/win-platform/src/folder_dialog.rs` — Native Windows `IFileOpenDialog` (`FOS_PICKFOLDERS`) folder picker.
  - `crates/record-mf/Cargo.toml` — New workspace crate using `windows 0.62` Media Foundation, WASAPI, WGC, D3D11.
  - `crates/record-mf/src/lib.rs` — Public crate exports & `RecordError`.
  - `crates/record-mf/src/geometry.rs` — Even-dimension 1:1 canvas lock (min 64, max 4K), aspect-fit rect, bitrate ladder.
  - `crates/record-mf/src/naming.rs` — Default `Videos\ShareStage` resolution, filename sanitization, collision avoidance, `.recording.mp4` temp path pairing.
  - `crates/record-mf/src/gate.rs` — Atomic `RecordGate` for fail-closed privacy pause + compressed monotonic 100 ns timestamps.
  - `crates/record-mf/src/mixer.rs` — Lock-free/bounded PCM ring buffer and soft-clipped stereo `f32 -> i16` mixer.
  - `crates/record-mf/src/video_proc.rs` — GPU `ID3D11VideoProcessor` (BGRA→NV12 BT.709 with aspect-fit) + CPU BT.709 BGRA→NV12 fallback.
  - `crates/record-mf/src/encoder.rs` — `MfEncoder` wrapping `IMFSinkWriter` (`H.264 High Profile` + `AAC 192 kbps`, GPU hardware preferred with automatic software fallback).
  - `crates/record-mf/src/audio.rs` — WASAPI Process Loopback (`VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK`) + default Mic capture threads.
  - `crates/record-mf/src/wgc_source.rs` — Independent WGC capture session bound to the recorder's own `ID3D11Device` with dynamic cursor visibility.
  - `crates/record-mf/src/recorder.rs` — `ActiveRecorder` handle and `sharestage-recorder` worker thread orchestrating WGC, audio mixer, privacy gate, minimize heartbeat, and safe `Finalize` + rename.
- **Modify:**
  - `Cargo.toml` — Add `"crates/record-mf"` to workspace members.
  - `crates/core-domain/src/config.rs`, `crates/core-domain/src/lib.rs` — `RecordingConfig`, `HotkeysConfig::toggle_record`, re-exports.
  - `crates/win-platform/Cargo.toml`, `crates/win-platform/src/hooks.rs`, `crates/win-platform/src/windows_enum.rs`, `crates/win-platform/src/lib.rs` — 3rd slot in `TrackedHwndFilter`, `get_window_pid` (with UWP child `CoreWindow`), `pick_folder_dialog`.
  - `crates/ui-hud/src/strings.rs`, `hotkeys.rs`, `menu.rs`, `model.rs`, `layout.rs`, `paint.rs`, `window.rs`, `lib.rs`, `tests/dump_png.rs`, `tests/stress_layout.rs` — 5-language strings, `Ctrl+Alt+V`, Quick Switcher `Present`/`Record` tabs, floating bar & header recording/saved chips, Settings recording folder card, tray menu items.
  - `crates/app/Cargo.toml`, `crates/app/src/runtime.rs` — Wire `RecordMachine`, `ActiveRecorder`, privacy hooks/watchdog, `pending_record_start`, 8 s saved banner expiry, Explorer `/select`, graceful shutdown finalize.

---

### Task 1: `core-domain` — `RecordingConfig`, `HotkeysConfig::toggle_record`, and `RecordMachine`

**Files:**
- Modify: `crates/core-domain/src/config.rs`
- Create: `crates/core-domain/src/record_state.rs`
- Modify: `crates/core-domain/src/lib.rs`

**Interfaces:**
- Consumes: `core_domain::privacy::{PrivacyDecision, PrivacyRuleEngine, RuleId, TemporaryGrant}`, `core_domain::types::WindowId`.
- Produces:
  - `pub struct RecordingConfig { pub output_dir: String, pub capture_app_audio: bool, pub capture_mic: bool, pub fps: u32 }` (`Default`: `""`, `true`, `false`, `60`; `pub fn effective_fps(&self) -> u32` clamping `15..=60`).
  - `AppConfig::recording: RecordingConfig` (with `#[serde(default)]`).
  - `HotkeysConfig::toggle_record: String` (default `"Ctrl+Alt+V"`, with `#[serde(default)]`).
  - `pub struct RecordTarget { pub hwnd: WindowId, pub process_name: String, pub title: String }`.
  - `pub enum RecordState { Idle, Recording { target: RecordTarget, output_path: PathBuf }, AutoPausedPrivacy { target: RecordTarget, rule_id: RuleId, rule_label: String, output_path: PathBuf }, Finalizing { output_path: PathBuf } }`.
  - `pub enum RecordEvent { Start { hwnd: WindowId, process_name: String, title: String, output_path: PathBuf }, Stop, Finalized, WindowClosed(WindowId), HideWindow(WindowId), TitleChanged { hwnd: WindowId, new_title: String }, SafeTitleResumed, GrantTemporaryUnlock { hwnd: WindowId, rule_id: RuleId }, PrivacyRulesUpdated }`.
  - `pub enum RecordEffect { StartRecorder { hwnd: WindowId, output_path: PathBuf }, StopRecorder, SetRecorderGate { accepting: bool }, PromptUnlockConfirm { hwnd: WindowId, rule_id: RuleId, label: String } }`.
  - `pub struct RecordMachine` with `new() -> Self`, `state(&self) -> &RecordState`, `grants(&self) -> &[TemporaryGrant]`, `clear_grants(&mut self)`, `active_hwnd(&self) -> Option<WindowId>`, `handle(&mut self, event: RecordEvent, engine: &PrivacyRuleEngine, auto_shield_on_title_change: bool) -> Vec<RecordEffect>`.

- [ ] **Step 1: Write failing config & `RecordMachine` tests**

In `crates/core-domain/src/config.rs` tests, add:
- `legacy_config_without_recording_section_loads_defaults`: parses a v3 TOML lacking `[recording]` and `hotkeys.toggle_record`, asserts `warn.is_none()`, `cfg.recording == RecordingConfig::default()`, `cfg.hotkeys.toggle_record == "Ctrl+Alt+V"`, `cfg.recording.effective_fps() == 60`, and clamping `fps = 5 -> 15`, `fps = 144 -> 60`.

In `crates/core-domain/src/record_state.rs` tests, add:
- `start_blocked_app_prompts_unlock_and_stays_idle`
- `granted_start_records_and_stop_finalizes_to_idle`
- `title_change_pauses_when_auto_shield_enabled_and_always_resumes_on_safe_title` (verifies `auto_shield_on_title_change = false` does NOT pause; `true` emits `SetRecorderGate { accepting: false }` -> `AutoPausedPrivacy`; a second `TitleChanged` to a different blocked regex updates `rule_id`/`rule_label` and stays paused; `SafeTitleResumed` emits `SetRecorderGate { accepting: true }` -> `Recording`).
- `window_closed_and_hide_window_stop_recorder_and_revoke_grants`
- `start_while_finalizing_is_ignored_without_clobbering_state`
- `privacy_rules_updated_clears_grants_and_pauses_newly_blocked_recording`

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p core-domain`
Expected: FAIL (missing `RecordingConfig`, `toggle_record`, `record_state` module).

- [ ] **Step 3: Implement `RecordingConfig`, `HotkeysConfig::toggle_record`, `RecordMachine`, and re-exports**

Implement in `crates/core-domain/src/config.rs`, `crates/core-domain/src/record_state.rs`, and re-export all new types from `crates/core-domain/src/lib.rs`.
Note: `RecordMachine::handle` for `Start` must ONLY transition from `RecordState::Idle`; if already `Recording`/`AutoPausedPrivacy`/`Finalizing`, return `Vec::new()` (runtime handles A→B switching via `pending_record_start`). `SafeTitleResumed` re-evaluates `engine.evaluate` on the stored `target` before reopening the gate so a stale tick cannot resume a still-blocked window.

- [ ] **Step 4: Run tests and clippy to verify pass**

Run: `cargo test -p core-domain; cargo clippy -p core-domain --all-targets -- -D warnings`
Expected: PASS, 0 warnings.

- [ ] **Step 5: Commit**

```powershell
git add crates/core-domain/src/config.rs crates/core-domain/src/record_state.rs crates/core-domain/src/lib.rs
git commit -m "feat(core-domain): add RecordingConfig, toggle_record hotkey, and RecordMachine"
```

---

### Task 2: `win-platform` — `TrackedHwndFilter` record slot, `get_window_pid` (with UWP support), and `pick_folder_dialog`

**Files:**
- Modify: `crates/win-platform/Cargo.toml`
- Modify: `crates/win-platform/src/hooks.rs`
- Modify: `crates/win-platform/src/windows_enum.rs`
- Create: `crates/win-platform/src/folder_dialog.rs`
- Modify: `crates/win-platform/src/lib.rs`

**Interfaces:**
- Consumes: `core_domain::WindowId`.
- Produces:
  - `TrackedHwndFilter::set_record_slot(&self, record: Option<WindowId>)` (independent 3rd atomic slot; `set_slots(a, b)` leaves slot 2 untouched; `contains(hwnd)` checks all 3 slots).
  - `pub fn get_window_pid(id: WindowId) -> Option<u32>` in `win_platform`.
  - `pub fn pick_folder_dialog(owner: isize, initial: Option<&Path>) -> Option<PathBuf>` in `win_platform`.

- [ ] **Step 1: Write failing tests**

In `crates/win-platform/src/hooks.rs`, add unit test:
- `tracked_hwnd_filter_tracks_record_slot_independently_of_stage_slots`: sets stage `(101, 202)` and record `Some(303)`, asserts `contains` for all 3; clears stage `(None, None)` and asserts `contains(303)` is still `true`; clears record `None` and asserts `contains(303)` is `false`.

In `crates/win-platform/src/windows_enum.rs`, add unit test + `win-integration` test:
- `get_window_pid_returns_none_for_null_window` (`WindowId(0) -> None`).
- `#[cfg(feature = "win-integration")] get_window_pid_resolves_current_process_for_synthetic_window`: creates synthetic HWND, asserts `get_window_pid(id) == Some(std::process::id())`.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p win-platform`
Expected: FAIL (`set_record_slot` and `get_window_pid` not found).

- [ ] **Step 3: Implement the three helpers**

- `crates/win-platform/Cargo.toml`: add `"Win32_System_Com"` and `"Win32_UI_Shell_Common"` (if needed for `SHCreateItemFromParsingName` / `IShellItem` / `SIGDN_FILESYSPATH`) to `windows` features.
- `crates/win-platform/src/hooks.rs`: change `TrackedHwndFilter.slots` to `Arc<[AtomicU64; 3]>`, add `set_record_slot`, update `contains` to check slots `0`, `1`, `2`.
- `crates/win-platform/src/windows_enum.rs`: implement `get_window_pid(id)`: calls `GetWindowThreadProcessId(hwnd, Some(&mut pid))`. If `read_window_class(hwnd) == "ApplicationFrameWindow"`, use `EnumChildWindows` to find a child window whose class is `"Windows.UI.Core.CoreWindow"` (or whose PID differs from `pid`) and return that child PID; otherwise return `Some(pid)` (when `pid != 0`).
- `crates/win-platform/src/folder_dialog.rs`: implement `pick_folder_dialog(owner, initial)` using `CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)` → `IFileOpenDialog`, set `FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM`, optionally `SetFolder` via `SHCreateItemFromParsingName`, call `Show(owner_hwnd)`, read `GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)` (freeing with `CoTaskMemFree`). Return `None` on cancel (`ERROR_CANCELLED`) or error.
- Re-export `get_window_pid` and `pick_folder_dialog` in `crates/win-platform/src/lib.rs`.

- [ ] **Step 4: Run tests (including win-integration) and clippy**

Run: `cargo test -p win-platform --features win-integration; cargo clippy -p win-platform --all-targets -- -D warnings`
Expected: PASS, 0 warnings.

- [ ] **Step 5: Commit**

```powershell
git add crates/win-platform/Cargo.toml crates/win-platform/src/hooks.rs crates/win-platform/src/windows_enum.rs crates/win-platform/src/folder_dialog.rs crates/win-platform/src/lib.rs
git commit -m "feat(win-platform): add record hook slot, UWP-aware get_window_pid, and folder picker"
```

---

### Task 3: `crates/record-mf` (Pure Core) — Crate scaffold, geometry/bitrate, safe naming, `RecordGate`, and PCM mixer

**Files:**
- Modify: `Cargo.toml`
- Create: `crates/record-mf/Cargo.toml`
- Create: `crates/record-mf/src/lib.rs`
- Create: `crates/record-mf/src/geometry.rs`
- Create: `crates/record-mf/src/naming.rs`
- Create: `crates/record-mf/src/gate.rs`
- Create: `crates/record-mf/src/mixer.rs`

**Interfaces:**
- Consumes: `core_domain::{compute_aspect_fit, RectF, WindowId}`, `directories::UserDirs`, `parking_lot::Mutex`, `thiserror::Error`.
- Produces:
  - `pub enum RecordError { UnsupportedOs, AccessDeniedElevated, DeviceInit(String), CaptureInit(String), EncoderInit(String), EncodeFailed(String), FinalizeFailed(String), ZeroFrames }`
  - `pub fn compute_record_canvas(src_w: u32, src_h: u32) -> (u32, u32)` (rounds down to even `>= 64`, caps to `3840×2160` preserving aspect ratio, even output).
  - `pub fn select_video_bitrate(width: u32, height: u32) -> u32` (`<= 1280*720 => 12_000_000`, `<= 1920*1080 => 20_000_000`, `<= 2560*1440 => 32_000_000`, else `45_000_000`).
  - `pub fn fit_frame_in_canvas(src_w: u32, src_h: u32, dst_w: u32, dst_h: u32) -> (u32, u32, u32, u32)` (integer `(x, y, w, h)` aspect-fit destination rect strictly inside `dst_w × dst_h`).
  - `pub struct RecordingPaths { pub temp_path: PathBuf, pub final_path: PathBuf }`
  - `pub fn resolve_output_dir(configured: &str) -> PathBuf` (uses trimmed `configured` if non-empty, else `UserDirs::video_dir()/ShareStage` or `%USERPROFILE%\Videos\ShareStage`).
  - `pub fn sanitize_app_label(process_name: &str) -> String` (strips `.exe`, replaces forbidden chars `\ / : * ? " < > |` and control chars, trims dots/spaces, avoids DOS reserved names `CON`/`PRN`/`AUX`/`NUL`/`COM1..9`/`LPT1..9`, truncates safely at char boundaries to ≤ 40 chars, fallback `"Window"`).
  - `pub fn allocate_recording_paths(dir: &Path, process_name: &str, local_ymdh_m: (i32, u32, u32, u32, u32)) -> RecordingPaths` (formats `YYYY-MM-DD HH-MM <App>.mp4` + `<stem>.recording.mp4`; if either `final_path` or `temp_path` exists, tries ` (2)`, ` (3)`, ...).
  - `pub struct RecordGate` with `new_accepting() -> Self`, `is_accepting(&self) -> bool`, `set_accepting(&self, accepting: bool, now_100ns: i64)`, `begin_clock(&self, first_frame_100ns: i64)`, `map_timestamp_100ns(&self, now_100ns: i64) -> Option<i64>`, `active_elapsed_ms(&self, now_100ns: i64) -> u64`.
  - `pub struct AudioRingBuffer` (`new(capacity_samples: usize)`, `push(&self, samples: &[f32])`, `pop_into(&self, dst: &mut [f32]) -> usize`) and `pub fn mix_stereo_i16(app: &[f32], mic: &[f32], out: &mut [i16])`.

- [ ] **Step 1: Scaffold `crates/record-mf` and write failing unit tests for all 4 pure modules**

Create `crates/record-mf/Cargo.toml` (add `"crates/record-mf"` to workspace `Cargo.toml`) enabling `windows 0.62` features:
`Foundation`, `Foundation_Metadata`, `Graphics`, `Graphics_Capture`, `Graphics_DirectX`, `Graphics_DirectX_Direct3D11`, `Win32_Foundation`, `Win32_Graphics_Direct3D`, `Win32_Graphics_Direct3D11`, `Win32_Graphics_Dxgi`, `Win32_Graphics_Dxgi_Common`, `Win32_Media_Audio`, `Win32_Media_MediaFoundation`, `Win32_System_Com`, `Win32_System_Com_StructuredStorage`, `Win32_System_Performance`, `Win32_System_Threading`, `Win32_System_WinRT`, `Win32_System_WinRT_Direct3D11`, `Win32_System_WinRT_Graphics_Capture`, `Win32_UI_WindowsAndMessaging`.
Add `core-domain`, `win-platform`, `directories = "6"`, `parking_lot = "0.12"`, `crossbeam-channel = "0.5"`, `thiserror = "2"`, `tracing = "0.1"`. Add `[features] win-integration = []`.

Write unit tests covering:
- `geometry`: odd inputs (`1919×1079 -> 1918×1078`), tiny inputs (`10×10 -> 64×64`), 5K (`5120×2880 -> 3840×2160`), ultrawide (`5120×1440 -> 3840×1080`), portrait (`1440×2560 -> 1214×2160` even), bitrate tiers (`720p -> 12M`, `1080p -> 20M`, `1440p -> 32M`, `4K -> 45M`), `fit_frame_in_canvas` exact 1:1 & letterbox bounds.
- `naming` *(Review Focus #4)*: strips `.exe`, handles Unicode/Vietnamese/CJK, strips `<>:"/\|?*`, trailing dots/spaces, DOS reserved names (`CON.exe`, `nul`), caps length ≤ 40 chars, same-minute collisions append ` (2)`, ` (3)` without overwriting existing `.mp4` or `.recording.mp4`.
- `gate` *(Review Focus #1)*: pause before clock starts, single pause, rapid repeated 0-duration and multi-second pause/resume cycles, strictly monotonic timestamps (`ts[i] >= ts[i-1]`), `map_timestamp_100ns` returns `None` while paused or before `begin_clock`, `active_elapsed_ms` freezes during pause and resumes cleanly.
- `mixer`: empty silence outputs zeros, single-source passthrough, two-source sum with soft-clamp `[-1.0, 1.0]` -> `i16::MIN..=i16::MAX` (no wraparound), `AudioRingBuffer` drops oldest cleanly on overflow.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p record-mf`
Expected: FAIL (unimplemented functions).

- [ ] **Step 3: Implement `geometry.rs`, `naming.rs`, `gate.rs`, `mixer.rs`, and `lib.rs`**

Ensure `RecordGate` holds an `AtomicBool` for lock-free fast-path `is_accepting()` plus a tiny `Mutex<GateClock>` (`start_100ns: Option<i64>`, `pause_started_100ns: Option<i64>`, `accumulated_paused_100ns: i64`, `last_emitted_100ns: i64`) so `map_timestamp_100ns` guarantees strict monotonicity across all threads.

- [ ] **Step 4: Run tests and clippy**

Run: `cargo test -p record-mf; cargo clippy -p record-mf --all-targets -- -D warnings`
Expected: PASS, 0 warnings.

- [ ] **Step 5: Commit**

```powershell
git add Cargo.toml crates/record-mf
git commit -m "feat(record-mf): add crate scaffold, geometry, naming, RecordGate, and PCM mixer"
```

---

### Task 4: `crates/record-mf` (Video Pipeline) — `ID3D11VideoProcessor` (BGRA→NV12 BT.709) + `IMFSinkWriter` H.264/AAC

**Files:**
- Create: `crates/record-mf/src/video_proc.rs`
- Create: `crates/record-mf/src/encoder.rs`
- Modify: `crates/record-mf/src/lib.rs`

**Interfaces:**
- Consumes: `crate::geometry::fit_frame_in_canvas`, `crate::RecordError`.
- Produces:
  - `pub struct VideoEncoderConfig { pub width: u32, pub height: u32, pub fps: u32, pub bitrate: u32, pub has_audio: bool }`
  - `pub(crate) fn bgra_to_nv12_bt709_cpu(bgra: &[u8], src_w: u32, src_h: u32, src_stride: usize, dst_w: u32, dst_h: u32, out_nv12: &mut [u8])` (aspect-fit letterbox on black Y=16/UV=128 + BT.709 studio 16..235 / 16..240 conversion).
  - `pub(crate) struct GpuVideoProcessor` (`new(device: &ID3D11Device, dst_w: u32, dst_h: u32) -> Result<Self, RecordError>`, `convert_bgra_to_nv12(&mut self, src_tex: &ID3D11Texture2D, content_size: (u32, u32)) -> Result<ID3D11Texture2D, RecordError>`).
  - `pub struct MfEncoder` (`create(temp_path: &Path, d3d_device: &ID3D11Device, cfg: VideoEncoderConfig) -> Result<Self, RecordError>`, `write_bgra_texture(&mut self, ctx: &ID3D11DeviceContext, tex: &ID3D11Texture2D, content_size: (u32, u32), timestamp_100ns: i64, duration_100ns: i64) -> Result<(), RecordError>`, `write_audio_pcm_i16(&mut self, samples: &[i16], timestamp_100ns: i64) -> Result<(), RecordError>`, `video_frame_count(&self) -> u64`, `finalize(self) -> Result<u64, RecordError>`).

- [ ] **Step 1: Write failing unit & `win-integration` tests**

In `crates/record-mf/src/video_proc.rs` tests, add:
- `cpu_bgra_to_nv12_bt709_matches_reference_colors_and_letterboxes_resize` *(Review Focus #3)*: verifies pure black -> `(Y=16, U=128, V=128)`, pure white -> `(Y=235, U=128, V=128)`, pure red/blue within ±2 of BT.709 studio formulas, and letterboxing a `100×50` source into `128×128` keeps black pillar/letterbox bars `(Y=16, U=128, V=128)` outside the centered rect.

In `crates/record-mf/src/encoder.rs` (`#[cfg(all(test, feature = "win-integration"))]`), add:
- `mf_encoder_writes_valid_h264_aac_mp4_readable_by_source_reader_across_resize` *(Review Focus #3)*: initializes COM MTA + `MFStartup`, creates `ID3D11Device`, creates `MfEncoder` at `320×180`, 60 fps, `has_audio = true`, writes 10 BGRA frames of size `320×180` + 5 resized BGRA frames of size `200×180` (verifying mid-recording resize!) + matching 20 ms silence PCM chunks, calls `finalize()`, opens resulting `.mp4` with `MFCreateSourceReaderFromURL`, asserts video media type is `MFVideoFormat_H264` with `320×180`, audio stream exists, `video_frame_count == 15`, and file size > 0.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p record-mf --features win-integration`
Expected: FAIL (missing `video_proc` and `encoder`).

- [ ] **Step 3: Implement `video_proc.rs` and `encoder.rs`**

Key implementation rules:
- `GpuVideoProcessor`: uses `ID3D11VideoDevice::CreateVideoProcessorEnumerator` + `CreateVideoProcessor`, sets `VideoProcessorSetStreamColorSpace` (`RGB_Range = 0` full range) and `VideoProcessorSetOutputColorSpace` (`YCbCr_Matrix = 1` BT.709, `Nominal_Range = 1` studio 16–235), sets `VideoProcessorSetOutputBackgroundColor` black, sets `VideoProcessorSetStreamSourceRect` to `(0, 0, content_size.0, content_size.1)` and `VideoProcessorSetStreamDestRect` to `fit_frame_in_canvas(...)`, allocates a fresh or pooled `DXGI_FORMAT_NV12` texture (`D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE`, `Usage = DEFAULT`) and calls `VideoProcessorBlt`.
- `MfEncoder::create`: tries GPU path first (`MFCreateDXGIDeviceManager` + `ResetDevice(d3d_device, token)` + `MF_SINK_WRITER_D3D_MANAGER` + `MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS = 1` + `MF_LOW_LATENCY = 0` + `MF_TRANSCODE_CONTAINERTYPE = MFTranscodeContainerType_MPEG4` + `GpuVideoProcessor`); if any step fails, logs warning and falls back to CPU `IMFSinkWriter` (`MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS = 0`) + staging texture copy + `bgra_to_nv12_bt709_cpu` into `MFCreateMemoryBuffer`.
- Set BT.709 color attributes on both output (`MFVideoFormat_H264`, `eAVEncH264VProfile_High`, `MF_MT_AVG_BITRATE = cfg.bitrate`, `MF_MT_FRAME_RATE = (cfg.fps, 1)`, `MF_MT_INTERLACE_MODE = MFVideoInterlace_Progressive`, `MF_MT_PIXEL_ASPECT_RATIO = (1, 1)`) and input (`MFVideoFormat_NV12`) media types (`MF_MT_YUV_MATRIX = MFVideoTransferMatrix_BT709`, `MF_MT_VIDEO_PRIMARIES = MFVideoPrimaries_BT709`, `MF_MT_TRANSFER_FUNCTION = MFVideoTransFunc_709`, `MF_MT_VIDEO_NOMINAL_RANGE = MFNominalRange_16_235`).
- Audio output (`MFAudioFormat_AAC`, `48_000 Hz`, `2 ch`, `MF_MT_AUDIO_BITS_PER_SAMPLE = 16`, `MF_MT_AUDIO_AVG_BYTES_PER_SECOND = 24_000`) and input (`MFAudioFormat_PCM`, `48_000 Hz`, `2 ch`, `16-bit`, `block_align = 4`, `avg_bytes = 192_000`).
- Call `BeginWriting()` after configuring all streams; guard `finalize()` cleanly when `video_frame_count == 0` (returns `Ok(0)` without calling `Finalize` if `BeginWriting` had no samples, or cleanly shuts down).

- [ ] **Step 4: Run tests (including win-integration) and clippy**

Run: `cargo test -p record-mf --features win-integration; cargo clippy -p record-mf --all-targets -- -D warnings`
Expected: PASS, 0 warnings.

- [ ] **Step 5: Commit**

```powershell
git add crates/record-mf/src/video_proc.rs crates/record-mf/src/encoder.rs crates/record-mf/src/lib.rs
git commit -m "feat(record-mf): add GPU/CPU BT.709 NV12 processor and IMFSinkWriter H.264/AAC encoder"
```

---

### Task 5: `crates/record-mf` (Audio + WGC + Worker) — WASAPI Process Loopback/Mic, WGC source, and `ActiveRecorder`

**Files:**
- Create: `crates/record-mf/src/audio.rs`
- Create: `crates/record-mf/src/wgc_source.rs`
- Create: `crates/record-mf/src/recorder.rs`
- Modify: `crates/record-mf/src/lib.rs`

**Interfaces:**
- Consumes: `crate::{geometry, naming, gate, mixer, encoder}`, `win_platform::{SmartCursorGuard, is_window_minimized}`.
- Produces:
  - `pub struct RecorderOptions { pub hwnd: WindowId, pub target_pid: Option<u32>, pub output_paths: RecordingPaths, pub fps: u32, pub capture_app_audio: bool, pub capture_mic: bool, pub show_cursor: bool, pub smart_cursor_privacy: bool, pub notify_hwnd: isize, pub notify_msg: u32 }`
  - `pub enum RecorderEvent { Started, AudioWarning(String), Finished { final_path: PathBuf, duration_ms: u64, frame_count: u64 }, Failed(String), TargetClosed }`
  - `pub struct ActiveRecorder`:
    - `pub fn start(opts: RecorderOptions, gate: Arc<RecordGate>) -> Result<Self, RecordError>`
    - `pub fn update_cursor_policy(&self, show_cursor: bool, smart_cursor_privacy: bool)`
    - `pub fn request_stop(&self)`
    - `pub fn stop_and_join(self, timeout: Duration)`
    - `pub fn try_recv_event(&self) -> Option<RecorderEvent>`
    - `pub fn active_elapsed_ms(&self) -> u64`
  - `pub fn query_qpc_100ns() -> i64` (shared monotonic 100 ns QPC clock used by both `RecordGate` calls on Main Thread and recorder thread!).

- [ ] **Step 1: Write failing `win-integration` tests**

In `crates/record-mf/src/recorder.rs` (`#[cfg(all(test, feature = "win-integration"))]`), add:
- `active_recorder_records_window_through_privacy_pause_and_saves_playable_mp4` *(Review Focus #1)*: creates a visible synthetic Win32 window, starts `ActiveRecorder` with `capture_app_audio: true, capture_mic: false`, pumps/invalidates it for ~400 ms, pauses `gate.set_accepting(false, query_qpc_100ns())` for 200 ms, resumes `gate.set_accepting(true, query_qpc_100ns())` for ~400 ms, calls `stop_and_join(Duration::from_secs(3))`, verifies `RecorderEvent::Finished` with `frame_count > 0`, `final_path.exists()`, `!temp_path.exists()`, and `MFCreateSourceReaderFromURL(&final_path)` reads valid H.264 stream.
- `active_recorder_cleans_up_temp_file_when_stopped_with_zero_frames_or_invalid_hwnd` *(Review Focus #2)*: attempts recording an invalid/null HWND (or stops immediately before frame 0), asserts error/clean stop and that neither `temp_path` nor a 0-byte `final_path` remains on disk.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p record-mf --features win-integration`
Expected: FAIL (missing `audio`, `wgc_source`, `recorder`).

- [ ] **Step 3: Implement `audio.rs`, `wgc_source.rs`, `recorder.rs`, and exports in `lib.rs`**

Key implementation details:
- **`audio.rs`:**
  - `#[windows::core::implement(IActivateAudioInterfaceCompletionHandler, IAgileObject)]` completion handler signaling a Win32 event/condvar to receive `IAudioClient` from `ActivateAudioInterfaceAsync(VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, &IAudioClient::IID, Some(&propvariant), handler)`. Construct `PROPVARIANT` with `VT_BLOB` pointing to `AUDIOCLIENT_ACTIVATION_PARAMS { ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK, Anonymous: { ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS { TargetProcessId: pid, ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE } } }` (`PROPVARIANT` kept alive across the async call until `ActivateCompleted`!).
  - Initialize loopback `IAudioClient` with `AUDCLNT_SHAREMODE_SHARED`, `AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY`, requesting `48_000 Hz, 2ch, IEEE_FLOAT` (`WAVEFORMATEXTENSIBLE`). If initialization fails (e.g., Windows 10 < 20348), return `Err(reason)` so the recorder logs + posts `RecorderEvent::AudioWarning` and proceeds without app audio.
  - Mic thread opens default `eCapture`/`eConsole` endpoint with `AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY` (48 kHz, 2ch float), pushes to its `AudioRingBuffer`.
  - Both capture threads exit cleanly on `Arc<AtomicBool>` stop flag, respecting `AUDCLNT_BUFFERFLAGS_SILENT` by pushing zeros.
- **`wgc_source.rs`:**
  - Creates independent `GraphicsCaptureItem` (`CreateForWindow`), `Direct3D11CaptureFramePool::CreateFreeThreaded` on recorder's own `IDirect3DDevice`, `GraphicsCaptureSession` (`SetIsBorderRequired(false)` when supported, initial `SetIsCursorCaptureEnabled`), delivers latest `ID3D11Texture2D` + `ContentSize` + QPC timestamp into a channel/slot and signals `TargetClosed` on `item.Closed`.
  - Remember `E_ACCESSDENIED` maps cleanly to `RecordError::AccessDeniedElevated`.
- **`recorder.rs`:**
  - Single worker thread `sharestage-recorder` (COM MTA + `MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET)` + RAII shutdown guard):
    - Creates independent `ID3D11Device` (`BGRA_SUPPORT | VIDEO_SUPPORT`, `SetMultithreadProtected(true)`), starts WGC on `opts.hwnd`.
    - Waits for first accepted WGC frame (while polling stop / closed signals every 10 ms) to lock `compute_record_canvas(w, h)` and initialize `MfEncoder` + audio capture threads + `gate.begin_clock(first_qpc)`.
    - Main loop (10 ms tick):
      - Polls cursor policy (`SmartCursorGuard` every 33 ms against `[opts.hwnd]`) and calls `wgc.set_cursor_enabled(vis)`.
      - Drains incoming WGC frame: if `gate.is_accepting()`, maps timestamp via `gate.map_timestamp_100ns(qpc)`, keeps a `CopyResource` copy of the last safe texture (`last_safe_tex`) for minimize heartbeat, and calls `encoder.write_bgra_texture(...)`. If `!gate.is_accepting()`, drops frame immediately and clears any queued audio buffers.
      - If window is minimized (`is_window_minimized(opts.hwnd)`) and `gate.is_accepting()` and `last_safe_tex` exists and `>= 250 ms` elapsed since last written video frame, re-encodes `last_safe_tex` with current mapped timestamp (~4 fps heartbeat).
      - While `gate.is_accepting()` and `has_audio`, emits fixed 20 ms (`960` stereo frames) mixed PCM chunks whenever the audio timeline is behind the current mapped timestamp (never running ahead of video).
    - Shutdown: stops WGC & audio threads, calls `encoder.finalize()`. If `frame_count == 0`, removes `temp_path` and sends `RecorderEvent::Failed`; else renames `temp_path` → `final_path` and sends `RecorderEvent::Finished`, posting `PostMessageW(notify_hwnd, notify_msg, 0, 0)`.

- [ ] **Step 4: Run tests (including win-integration) and clippy**

Run: `cargo test -p record-mf --features win-integration; cargo clippy -p record-mf --all-targets -- -D warnings`
Expected: PASS, 0 warnings.

- [ ] **Step 5: Commit**

```powershell
git add crates/record-mf/src/audio.rs crates/record-mf/src/wgc_source.rs crates/record-mf/src/recorder.rs crates/record-mf/src/lib.rs
git commit -m "feat(record-mf): add WASAPI process-loopback/mic capture, WGC source, and ActiveRecorder"
```

---

### Task 6: `crates/ui-hud` (Model Layer) — 5-language strings, `ToggleRecord` hotkey, tray actions, `SwitcherMode`, and recording `UiModel` state

**Files:**
- Modify: `crates/ui-hud/src/strings.rs`
- Modify: `crates/ui-hud/src/hotkeys.rs`
- Modify: `crates/ui-hud/src/menu.rs`
- Modify: `crates/ui-hud/src/model.rs`
- Modify: `crates/ui-hud/src/lib.rs`

**Interfaces:**
- Consumes: `core_domain::{AppConfig, HotkeysConfig, RecordingConfig, RuleId, WindowId}`.
- Produces:
  - 5-language `strings::*` constants & helpers (`menu_stop_record(elapsed: &str)`, `switcher_record_shortcut(chord: &str)`, `format_elapsed_hms(ms: u64) -> String` producing `MM:SS` or `H:MM:SS`).
  - `HotkeyAction::ToggleRecord` (`as_id() => "toggle_record"`), `HOTKEY_ACTION_IDS: [&str; 8]`.
  - `MenuAction::{ OpenRecordSwitcher, StopRecording }`.
  - `pub enum SwitcherMode { Present, Record }`.
  - `pub enum RecordUiStatus { Idle, Recording { hwnd: WindowId, title: String, elapsed_ms: u64 }, AutoPausedPrivacy { hwnd: WindowId, title: String, elapsed_ms: u64, rule_label: String }, Finalizing, Saved { path: PathBuf } }`.
  - `UiModel` fields: `pub switcher_mode: SwitcherMode`, `pub record_status: RecordUiStatus`.
  - `Target` variants: `SwitcherOpenRecord`, `SwitcherBackToPresent`, `SwitcherToggleMic`, `SwitcherHeaderStopRecord`, `SwitcherRecordSafe(usize)`, `PillRecordChip`, `PillRecordStop`, `PillRecordSavedOpen`, `SettingsChangeRecordDir`, `SettingsOpenRecordDir`.
  - `UiCommand` variants: `OpenRecordSwitcher`, `StartRecording { hwnd: WindowId, process_name: String, title: String }`, `StopRecording`, `GrantRecordUnlock { hwnd: WindowId, rule_id: RuleId }`, `OpenSavedRecordingFolder`, `PickRecordOutputDir`, `OpenRecordOutputDir`.

- [ ] **Step 1: Write failing unit tests**

- In `crates/ui-hud/src/strings.rs`: extend `dynamic_string_helpers_format_cleanly_without_exclamation_marks` with `menu_stop_record("03:25")`, `switcher_record_shortcut("Ctrl+Alt+V")`, `format_elapsed_hms(205_000) == "03:25"`, `format_elapsed_hms(3_665_000) == "1:01:05"`. Existing 5-language & zero-`!` tests automatically validate every new string!
- In `crates/ui-hud/src/hotkeys.rs`: update `parses_default_hotkey_chords_and_rejects_invalid_strings` to include `cfg.toggle_record` (`"Ctrl+Alt+V"`).
- In `crates/ui-hud/src/model.rs`: add tests:
  - `switcher_record_tab_toggles_and_starts_or_stops_recording`: clicking `SwitcherOpenRecord` switches `switcher_mode` to `Record` without closing; clicking `SwitcherBackToPresent` returns to `Present`; clicking `SwitcherToggleMic` while Idle toggles `config.recording.capture_mic` and emits `SaveConfig`, while Recording does nothing; clicking `SwitcherSelectSafe(0)` or `SwitcherRecordSafe(0)` in `Record` mode emits `StartRecording` + `CloseSwitcher`; clicking the already-recording row emits `StopRecording` + `CloseSwitcher`.
  - `record_mode_unlocked_blocked_app_emits_grant_record_unlock_before_start`
  - `record_mode_change_shortcut_targets_toggle_record`
  - `pill_record_targets_emit_expected_commands_and_tooltips`

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p ui-hud --lib`
Expected: FAIL (missing variants/fields/strings).

- [ ] **Step 3: Implement `strings.rs`, `hotkeys.rs`, `menu.rs`, `model.rs`, and re-exports in `lib.rs`**

Ensure:
- In `UiModel::activate_target`, `SwitcherSelectSafe(idx)` checks `self.switcher_mode`: in `Present` mode behaves identically to today; in `Record` mode delegates to the same handler as `SwitcherRecordSafe(idx)` (so clicking a row, pressing `Enter`, or pressing `1–9` in Record mode immediately starts/stops recording!).
- `DialogState::UnlockConfirm` adds a boolean or enum `for_recording: bool` (or `UnlockTarget::{ Stage, Record }`) so if `RecordMachine` ever prompts unlock, confirming unlocks cleanly without starting Stage.
- `UiModel::pill_tooltip()` provides localized tooltips for `PillRecordChip`, `PillRecordStop`, `PillRecordSavedOpen`.

- [ ] **Step 4: Run tests and clippy**

Run: `cargo test -p ui-hud --lib; cargo clippy -p ui-hud --all-targets -- -D warnings`
Expected: PASS, 0 warnings.

- [ ] **Step 5: Commit**

```powershell
git add crates/ui-hud/src/strings.rs crates/ui-hud/src/hotkeys.rs crates/ui-hud/src/menu.rs crates/ui-hud/src/model.rs crates/ui-hud/src/lib.rs
git commit -m "feat(ui-hud): add 5-language strings, ToggleRecord hotkey, and recording UiModel state"
```

---

### Task 7: `crates/ui-hud` (Layout, Paint, Window) — Quick Switcher Record tab, Floating Bar recording/saved chips, Settings card, and visual/stress tests

**Files:**
- Modify: `crates/ui-hud/src/layout.rs`
- Modify: `crates/ui-hud/src/paint.rs`
- Modify: `crates/ui-hud/src/window.rs`
- Modify: `crates/ui-hud/tests/dump_png.rs`
- Modify: `crates/ui-hud/tests/stress_layout.rs`

**Interfaces:**
- Consumes: Task 6 `SwitcherMode`, `RecordUiStatus`, `Target::*`, `UiCommand::*`, `MenuAction::*`, `strings::*`.
- Produces:
  - `HudWindowSet::open_switcher_in_mode(&mut self, mode: SwitcherMode)`
  - Complete layout & paint for:
    - Quick Switcher `Present` header (`[HDMI] [Meet] [● Quay]`) and `Record` tab (`[← Trình chiếu]` + title/active status + `[🎤 Mic: Tắt/Bật]` + optional `[Dừng]` + row `[● Quay]`/`[Dừng]` buttons + `Phím quay` footer).
    - Floating Bar & Control Center Header recording cluster (`[● MM:SS]` + `[■]` when active; `[✓ 📁]` / `[✓ Mở thư mục]` in the exact same `pill_row` slot when `Saved`; zero change when `Idle`).
    - Settings tab `"Thư mục lưu video"` card (`SettingsChangeRecordDir` + `SettingsOpenRecordDir`).

- [ ] **Step 1: Write failing layout & stress tests**

In `crates/ui-hud/src/layout.rs`, add tests:
- `switcher_record_tab_has_no_overlaps_when_idle_or_recording_across_dpis` (`1.0, 1.25, 1.5, 2.0`).
- `pill_and_header_keep_exact_parity_across_recording_paused_finalizing_and_saved_states` (verifies `order(&bar) == order(&cc_header)` for `Idle`, `Recording`, `AutoPausedPrivacy`, `Finalizing`, and `Saved`, and verifies `Idle` bar width is unchanged!).

In `crates/ui-hud/tests/stress_layout.rs` *(Review Focus #5)*, add test:
- `recording_switcher_and_combined_autoshielded_recording_bar_have_no_overlaps_at_all_dpis_and_languages`: iterates all 5 `Lang::ALL`, `SCALES = [1.0, 1.25, 1.75, 3.0]`, tests `SwitcherMode::Record` (with 0, 10, 80 odd windows) and combined `StageState::AutoShielded` + `RecordUiStatus::Recording` / `AutoPausedPrivacy` / `Saved` on both pill and expanded Control Center, asserting zero overlaps and all rects within bounds!

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p ui-hud --test stress_layout; cargo test -p ui-hud --lib layout`
Expected: FAIL (new targets not laid out yet).

- [ ] **Step 3: Implement `layout.rs`, `paint.rs`, `window.rs`, and update `dump_png.rs`**

Key layout/paint details:
- `pill_row`: right before `divider_gap`:
  - `RecordUiStatus::Idle` → nothing added (0 px delta!).
  - `Recording` / `AutoPausedPrivacy` / `Finalizing` → `PillRecordChip` (`compact: 62.0`, `full: 76.0`) + `gap` + `PillRecordStop` (`compact: 28.0`, `full: 32.0`) + `gap`.
  - `Saved { .. }` → `PillRecordSavedOpen` (`compact: 56.0`, `full: 110.0`) + `gap`.
- `compute_switcher_layout`:
  - `Present`: top row right has `[HDMI]` (`68.0`), `[Meet]` (`68.0`), `[● Quay]` (`84.0`) with `6.0` gaps.
  - `Record`: top row left has `[← Trình chiếu]` (`108.0`), right has `[🎤 Mic: ...]` (`96.0`) and when actively recording also `[Dừng]` (`68.0`) to its left. Safe rows replace `SwitcherSplitSafe` (`48.0`) with `SwitcherRecordSafe` (`72.0`), narrowing `row_w` accordingly.
- `Settings` tab: insert `"Thư mục lưu video"` card (`CARD_HEIGHT_DESC`) between Language and Open `config.toml`, with `[Đổi]` (`84.0`) + `8.0` gap + `[Mở]` (`84.0`) right-aligned; update `compute_control_center_max_scroll` by `+ CARD_HEIGHT_DESC + GROUP_GAP`.
- `window.rs`:
  - `open_switcher()` sets `switcher_mode = SwitcherMode::Present`; `open_switcher_in_mode(mode)` sets `switcher_mode = mode` and calls `open_switcher_window`.
  - `close_switcher_window` resets `switcher_mode = SwitcherMode::Present`.
  - `drain_queued_menu_actions` handles `MenuAction::OpenRecordSwitcher` (`post.open_record_switcher = true`) and `MenuAction::StopRecording` (`UiCommand::StopRecording`).
  - `PostActions` handles `open_record_switcher` and triggers `sync_switcher_size` when `switcher_mode` toggles inside an already-open switcher!
- `dump_png.rs`: add dumps for `switcher_record`, `switcher_record_active`, `pill_recording`, `pill_record_paused`, `pill_record_saved` in Dark & Light, `1x` & `2x`.

- [ ] **Step 4: Run all `ui-hud` tests (including `win-integration` & `stress_layout`) and clippy**

Run: `cargo test -p ui-hud --features win-integration; cargo test -p ui-hud --test stress_layout; cargo clippy -p ui-hud --all-targets -- -D warnings`
Expected: PASS, 0 warnings.

- [ ] **Step 5: Commit**

```powershell
git add crates/ui-hud/src/layout.rs crates/ui-hud/src/paint.rs crates/ui-hud/src/window.rs crates/ui-hud/tests/dump_png.rs crates/ui-hud/tests/stress_layout.rs
git commit -m "feat(ui-hud): add Quick Switcher Record tab, floating-bar recording/saved chips, and Settings folder card"
```

---

### Task 8: `crates/app` — Full Runtime Wiring (independent recorder, privacy watchdog, tray, hotkeys, Explorer `/select`, graceful exit)

**Files:**
- Modify: `crates/app/Cargo.toml`
- Modify: `crates/app/src/runtime.rs`

**Interfaces:**
- Consumes: Task 1 (`RecordMachine`, `RecordEvent`, `RecordEffect`, `RecordState`, `RecordingConfig`), Task 2 (`TrackedHwndFilter::set_record_slot`, `get_window_pid`, `pick_folder_dialog`), Task 3–5 (`record_mf::{ActiveRecorder, RecordGate, RecorderEvent, RecorderOptions, allocate_recording_paths, query_qpc_100ns, resolve_output_dir}`), Task 6–7 (`ui_hud::{SwitcherMode, RecordUiStatus, MenuAction::*, HotkeyAction::ToggleRecord, UiCommand::*}`).
- Produces: Fully operational end-to-end window video recording in `sharestage.exe`.

- [ ] **Step 1: Write failing runtime unit tests**

In `crates/app/src/runtime.rs` tests, add pure helper tests:
- `toggle_record_action_opens_record_switcher_when_idle_and_stops_when_recording`
- `switching_record_target_queues_pending_start_until_previous_finalizes`
- `hiding_recorded_app_stops_recording_without_affecting_unrelated_stage`
- `recording_alone_with_standby_stage_keeps_idle_250ms_timer` (verifies `live_needs_fast_ticks` stays `false` when recording while Stage is Standby).
- `saved_recording_banner_expires_after_8_seconds`

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p app`
Expected: FAIL (missing runtime recording helpers / dependency).

- [ ] **Step 3: Wire `record-mf` and `RecordMachine` into `crates/app/Cargo.toml` and `crates/app/src/runtime.rs`**

Implementation checklist:
- Add `record-mf = { path = "../record-mf" }` to `crates/app/Cargo.toml`.
- Add `const WM_APP_RECORD_EVENT: u32 = WM_APP + 27;` and route it in `ShareStageRuntime::run()` to `self.handle_record_events()`.
- Add fields to `ShareStageRuntime`: `record_machine: RecordMachine`, `active_recorder: Option<ActiveRecorder>`, `record_gate: Option<Arc<RecordGate>>`, `record_auto_resume_safe_since: Option<Instant>`, `pending_record_start: Option<RecordTarget>`, `saved_banner_expires_at: Option<Instant>`, `last_saved_recording: Option<PathBuf>`.
- Wire `UiCommand` variants:
  - `OpenRecordSwitcher` → `hud.open_switcher_in_mode(SwitcherMode::Record)` + `request_window_list_refresh()`.
  - `GrantRecordUnlock { hwnd, rule_id }` → `record_machine.handle(RecordEvent::GrantTemporaryUnlock { hwnd, rule_id }, ...)`.
  - `StartRecording { hwnd, process_name, title }`:
    - If `record_machine.state()` is `Recording`/`AutoPausedPrivacy`/`Finalizing`: store `pending_record_start = Some(RecordTarget { hwnd, process_name, title })` and call `stop_recording()` (if not already `Finalizing`).
    - If `Idle`: resolve `dir = resolve_output_dir(&config.recording.output_dir)`, `create_dir_all(&dir)`, compute `paths = allocate_recording_paths(&dir, &process_name, current_local_ymdh_m())`, call `record_machine.handle(RecordEvent::Start { ... })`. On `StartRecorder`: if `is_window_minimized(hwnd)` call `restore_window(hwnd)`; resolve `pid = get_window_pid(hwnd)`; create `gate = Arc::new(RecordGate::new_accepting())`; start `ActiveRecorder::start(opts, Arc::clone(&gate))`; on `AccessDeniedElevated` show `ERR_ELEVATED_WINDOW` and roll back `RecordMachine`; sync `hook_filter.set_record_slot(Some(hwnd))`.
  - `StopRecording` → clear `pending_record_start`, run `RecordEvent::Stop` → `active_recorder.request_stop()`.
  - `Stage(StageEvent::HideWindow(hwnd))` → ALSO deliver `RecordEvent::HideWindow(hwnd)` to `record_machine` so hiding an app in Quick Switcher immediately stops recording that app too!
  - `OpenSavedRecordingFolder` → if `last_saved_recording` exists, call `ShellExecuteW("open", "explorer.exe", format!("/select,\"{}\"", path.display()))`, clear `Saved` chip immediately; else open output dir.
  - `PickRecordOutputDir` → call `win_platform::pick_folder_dialog(hud.main_hwnd().0 as isize, Some(&resolve_output_dir(...)))`; if `Some(dir)`, save `config.recording.output_dir = dir.to_string_lossy().into_owned()` via `dispatch_save_config`.
  - `OpenRecordOutputDir` → `create_dir_all` + `shell_open`.
- Privacy & lifecycle integration:
  - `sync_hook_filter`: calls both `set_slots(a, b)` AND `set_record_slot(self.record_machine.active_hwnd())`.
  - `handle_win_hooks`: route `NameChanged(hwnd)` and `Destroyed(hwnd)` to the recorded HWND as well (using `record_gate.set_accepting(false, query_qpc_100ns())` synchronously inside `TitleWatchdog::check_window_now` when `config.privacy.auto_shield_on_title_change` is true!).
  - `handle_timer_tick`:
    - Poll `TitleWatchdog` fallback for recorded HWND (independent of Stage!).
    - Check dead recorded HWND (`!is_window_alive(hwnd)` → `RecordEvent::WindowClosed(hwnd)`).
    - Run `check_record_auto_resume(now)`: if `RecordState::AutoPausedPrivacy { target, .. }` and current title evaluates `Allowed` for `config.privacy.auto_resume_delay_ms` (ALWAYS, ignoring `auto_resume_after_shield`!), call `RecordEvent::SafeTitleResumed` -> `record_gate.set_accepting(true, query_qpc_100ns())`.
    - Update `UiModel::record_status` elapsed time (`active_recorder.active_elapsed_ms()`) and expire `Saved` chip after 8 seconds.
  - `handle_record_events`: drain `active_recorder.try_recv_event()`:
    - `AudioWarning(msg)` → log warning (PII-safe) + set non-blocking `status_banner = Some(NOTICE_RECORD_AUDIO_UNAVAILABLE)`.
    - `TargetClosed` → `RecordEvent::WindowClosed(hwnd)`.
    - `Finished { final_path, duration_ms, frame_count }` → log stats (no raw title/PII!), drop `active_recorder`/`record_gate`, run `RecordEvent::Finalized`, clear record hook slot; if `pending_record_start.take()` is `Some(next)` start it immediately, else set `last_saved_recording = Some(final_path.clone())`, `record_status = RecordUiStatus::Saved { path: final_path }`, `saved_banner_expires_at = Some(Instant::now() + Duration::from_secs(8))`.
    - `Failed(err)` → log error, drop recorder, run `RecordEvent::Finalized`, show `NOTICE_RECORD_FAILED` (or `ERR_ELEVATED_WINDOW`), clear `pending_record_start`.
  - `apply_config_update`: propagate `show_cursor_when_live`/`smart_cursor_privacy` to `active_recorder.update_cursor_policy(...)`; handle `"toggle_record"` in `rebind_hotkey`; re-evaluate `RecordMachine` on `privacy_rules_changed`.
  - `build_tray_menu_items`: include `MenuAction::StopRecording` (with formatted `MM:SS`) when recording/paused, or `MenuAction::OpenRecordSwitcher` when idle/saved.
  - `ExitApp` / `WM_ENDSESSION` / `Drop`: call `if let Some(rec) = self.active_recorder.take() { rec.stop_and_join(Duration::from_secs(3)); }` BEFORE `drop(self.win_hooks)` / `drop(self.hud)` so the MP4 is always finalized cleanly!

- [ ] **Step 4: Run tests and clippy**

Run: `cargo test -p app; cargo clippy --workspace --all-targets -- -D warnings`
Expected: PASS, 0 warnings.

- [ ] **Step 5: Commit**

```powershell
git add crates/app/Cargo.toml crates/app/src/runtime.rs
git commit -m "feat(app): wire independent window video recording into ShareStageRuntime"
```

---

### Task 9: Full Verification, Visual PNG Inspection, and Release Binary Check

**Files:**
- Verify only (fix any issues discovered and commit cleanly).

- [ ] **Step 1: Run formatting, lint, unit tests, and all `win-integration` suites**

Run (with `BypassSandbox: true`):
```powershell
cargo fmt --all -- --check;
if ($LASTEXITCODE -eq 0) { cargo clippy --workspace --all-targets -- -D warnings };
if ($LASTEXITCODE -eq 0) { cargo test --workspace };
if ($LASTEXITCODE -eq 0) { cargo test -p record-mf --features win-integration };
if ($LASTEXITCODE -eq 0) { cargo test -p render-d3d11 --features win-integration };
if ($LASTEXITCODE -eq 0) { cargo test -p ui-hud --features win-integration };
if ($LASTEXITCODE -eq 0) { cargo test -p win-platform --features win-integration }
```
Expected: All suites PASS with 0 warnings and 0 failures.

- [ ] **Step 2: Generate and visually inspect PNG UI dumps (Vietnamese & English, Light & Dark, 1x & 2x)**

Run (with `BypassSandbox: true`):
```powershell
$env:SHARESTAGE_UI_DUMP="C:\Users\N5\.gemini\antigravity\brain\2d90a2b6-0d42-44d0-ac0a-0287769005a9\scratch\ui_dump_vi"; $env:SHARESTAGE_UI_LANG="vi"; cargo test -p ui-hud --test dump_png -- --ignored --nocapture;
$env:SHARESTAGE_UI_DUMP="C:\Users\N5\.gemini\antigravity\brain\2d90a2b6-0d42-44d0-ac0a-0287769005a9\scratch\ui_dump_en"; $env:SHARESTAGE_UI_LANG="en"; cargo test -p ui-hud --test dump_png -- --ignored --nocapture
```
Inspect key generated PNGs (`switcher-dark-2x.png`, `switcher_record-dark-2x.png`, `switcher_record_active-dark-2x.png`, `pill_recording-dark-2x.png`, `pill_record_paused-light-2x.png`, `pill_record_saved-dark-2x.png`, `settings-dark-2x.png`) via `read_file` to verify alignment, contrast, no unwanted `CUT:` truncations, and Windows 11 visual polish.

- [ ] **Step 3: Build release binary and verify size constraint**

Run (with `BypassSandbox: true`):
```powershell
cargo build --release -p app; (Get-Item target\release\sharestage.exe).Length
```
Expected: Builds cleanly and binary size is `< 8_388_608` bytes (target ~3.5–4.5 MB).
