<div align="center">

<img src="docs/images/logo.png" width="96" alt="ShareStage logo" />

# ShareStage: privacy-first screen sharing for Windows

**Present one window to an HDMI projector, Google Meet or Microsoft Teams, and keep the rest of your screen private.**

**English** · [Tiếng Việt](README.vi.md) · [简体中文](README.zh-CN.md) · [日本語](README.ja.md) · [한국어](README.ko.md)

[![Latest release](https://img.shields.io/github/v/release/sinanpha/ShareStage?label=download&color=4cc2ff)](https://github.com/sinanpha/ShareStage/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/sinanpha/ShareStage/total?color=4cc2ff)](https://github.com/sinanpha/ShareStage/releases)
[![CI](https://img.shields.io/github/actions/workflow/status/sinanpha/ShareStage/ci.yml?branch=main&label=CI)](https://github.com/sinanpha/ShareStage/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/github/license/sinanpha/ShareStage?color=green)](LICENSE)
![Windows 10 | 11](https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4?logo=windows&logoColor=white)
![Made with Rust](https://img.shields.io/badge/made%20with-Rust-dea584?logo=rust&logoColor=white)

[**Download for Windows**](https://github.com/sinanpha/ShareStage/releases/latest/download/ShareStage-Setup-x64.exe) ·
[Portable ZIP](https://github.com/sinanpha/ShareStage/releases/latest/download/ShareStage-Portable-x64.zip) ·
[Features](#features) ·
[How it works](#how-it-works) ·
[FAQ](#faq)

<img src="docs/images/hero.png" alt="ShareStage floating control bar and quick window switcher on Windows 11, presenting an Excel report to HDMI and Google Meet" width="100%" />

</div>

---

## Why ShareStage?

If you present in hybrid meetings, you have probably had to pick one of these:

- **Mirror your whole screen** to the projector, and everyone sees your chats, emails and notifications.
- **Share your entire screen** in Google Meet or Microsoft Teams, with the same risk.
- **Share a single window**, then stop and re-share every time you switch to another app.

**ShareStage** fixes all three. It gives you one **presentation stage**. You pick which window goes on it from a small floating bar, and it shows **only that window**:

- full screen on your **HDMI projector or second display**, and
- in one **"ShareStage · Presenting"** window that you share **once** in Google Meet, Microsoft Teams, Zoom or any other meeting app.

Switch the presented window as often as you like. The meeting never needs re-sharing, and nothing else on your screen is ever captured.

## Features

### 🎯 Present exactly one window, or two side by side
- Put any app on stage (PowerPoint, Excel, a browser tab, a PDF, VS Code) in **one click** or with a **keyboard shortcut**.
- **Split view** shows two windows at once at **50/50, 60/40 or 40/60**.
- The picture keeps its aspect ratio with clean letterboxing, and is captured straight from the GPU with **Windows Graphics Capture** and **Direct3D 11**.

### 🖥️ HDMI projector and online meetings at the same time
- **HDMI output** fills your extended display, borderless, with no window dragging and no mouse hunting on the projector screen.
- **Meet / Teams window**: share it once and switch content freely underneath.
- The two outputs are independent: unplugging the HDMI cable mid-meeting does not drop your online share.

### 🔒 Privacy built in
- **Nothing is shown at startup.** You choose what to present.
- **Private apps are kept off stage:** Zalo, Telegram, WhatsApp, Signal, Viber, 1Password, KeePassXC, Bitwarden, Enpass, Outlook and Thunderbird are blocked by default. Edit the list any time.
- **Auto-cover:** add your own title rules (for example *Gmail*, *OTP*, *Payroll*). If the presented window switches to a matching tab, the stage covers itself before the next frame.
- **Freeze** (`Ctrl+Alt+F`) holds the current picture while you look something up.
- **Cover** (`Ctrl+Alt+B`) shows a calm "be right back" curtain in one keystroke.
- **The controls are invisible to captures**, so viewers never see the ShareStage bar. The mouse pointer can be hidden over private windows too.
- **100% offline:** no account, no telemetry, no network connections, and no screenshots saved to disk.

<p align="center">
  <img src="docs/images/floating-bar.png" alt="ShareStage compact floating control bar in dark and light mode with freeze, cover, pin and settings buttons" width="70%" />
</p>

### ⚡ Fast, keyboard-first switching
- **Quick Switcher** (`Ctrl+Alt+Space`): search windows as you type, or press **1–9** to put one on stage.
- **Pin** your go-to windows to the top, sorted by app.
- **Hover the bar** for a live thumbnail of what the audience sees right now.

<p align="center">
  <img src="docs/images/quick-switcher.png" alt="ShareStage quick switcher listing windows to present, pinned windows and private apps kept off stage" width="85%" />
</p>

### 🪟 Feels native on Windows 11
- A compact floating bar that stays out of your way, and expands into a full settings window when you need it.
- Mica and Acrylic materials, rounded corners, light and dark mode, and your Windows **accent color**, all updated live.
- Tray icon, optional **start with Windows**, and sharp at every DPI scale from 100% to 200% and above.
- Available in **English, Tiếng Việt, 简体中文, 日本語 and 한국어**.

<p align="center">
  <img src="docs/images/control-center.png" alt="ShareStage settings window: live preview, split layouts, HDMI projector and Meet window toggles, and privacy options" width="100%" />
</p>

### 🪶 Tiny and light
- **One 3.5 MB executable**, written in **Rust**. No Electron, no WebView, no .NET runtime, no driver, and **no administrator rights**.
- Measured while presenting a moving window to Google Meet: about **7% of one CPU core, 2% GPU and 43 MB of memory**. Frozen or covered, it uses about **1–2% CPU and 0% GPU**.

## Download and install

| Package | Best for |
| --- | --- |
| [**ShareStage-Setup-x64.exe**](https://github.com/sinanpha/ShareStage/releases/latest/download/ShareStage-Setup-x64.exe) | Most people. Installs for your user only (no admin prompt) and adds Start menu and uninstall entries. |
| [**ShareStage-Portable-x64.zip**](https://github.com/sinanpha/ShareStage/releases/latest/download/ShareStage-Portable-x64.zip) | USB sticks and locked-down PCs. Unzip and run `sharestage.exe`. |

**Requirements:** Windows 10 version 2004 or later, or Windows 11 (64-bit). Some Windows 11 extras, such as the borderless capture and Mica backdrop, are used when available.

> **Windows SmartScreen:** the installer is not code-signed yet, so Windows may show *"Windows protected your PC"*. Click **More info → Run anyway**. Every release lists SHA-256 checksums so you can verify the download.

## How it works

```mermaid
flowchart LR
    A["Window you pick<br/>(PowerPoint, Excel, browser…)"] -->|Windows Graphics Capture| S(("ShareStage<br/>stage"))
    P["Private apps<br/>(chat, mail, passwords)"] -. blocked .-x S
    S -->|full screen| H["HDMI projector /<br/>second display"]
    S -->|share once| M["“ShareStage · Presenting” window<br/>→ Google Meet · Microsoft Teams · Zoom"]
    B["Floating bar &amp; switcher<br/>(hidden from capture)"] -->|switch · freeze · cover| S
```

1. **Start ShareStage.** A small bar appears and the tray icon is ready. Nothing is shown yet.
2. **Pick a window** from the bar, or press `Ctrl+Alt+Space`.
3. **Turn on an output:**
   - **HDMI** fills your second display or projector.
   - **Meet** opens the *ShareStage · Presenting* window. In Google Meet or Microsoft Teams, click **Share screen → Window** and pick it once.
4. **Present.** Switch windows, split, freeze or cover at any time. Your audience only ever sees the stage.

## Keyboard shortcuts

| Action | Default shortcut |
| --- | --- |
| Open the window switcher | `Ctrl+Alt+Space` |
| Freeze / resume the picture | `Ctrl+Alt+F` |
| Privacy curtain on / off | `Ctrl+Alt+B` |
| HDMI projector on / off | `Ctrl+Alt+P` |
| Meet window open / hide | `Ctrl+Alt+T` |
| Single window ↔ split view | `Ctrl+Alt+S` |
| Resume after an automatic cover | `Ctrl+Alt+R` |
| Present window 1–9 (in the switcher) | `1` – `9` |

You can change any shortcut in **Settings → Shortcuts**. ShareStage tells you when another app already uses a key.

## Configuration

Settings are stored in `%APPDATA%\ShareStage\config.toml` and change live from the settings window. To add your own auto-cover rules, edit the privacy section:

```toml
[privacy]
blocked_processes = ["zalo.exe", "telegram.exe", "mybank.exe"]

[[privacy.blocked_title_regexes]]
label = "Webmail and codes"
pattern = "(?i)\\b(gmail|otp|payroll|confidential)\\b"
```

Logs (with personal data redacted) are kept in `%LOCALAPPDATA%\ShareStage\logs`.

<details>
<summary><b>More screenshots</b></summary>

<p align="center">
  <img src="docs/images/live-preview.png" alt="Live preview thumbnail shown when hovering the ShareStage bar" width="60%" /><br/>
  <em>Hover the bar to see exactly what the audience sees.</em>
</p>

<p align="center">
  <img src="docs/images/light-and-dark.png" alt="ShareStage settings window in light and dark mode" width="100%" /><br/>
  <em>Follows the Windows light or dark theme and your accent color.</em>
</p>

<p align="center">
  <img src="docs/images/unlock-dialog.png" alt="Confirmation dialog for temporarily presenting a private app" width="60%" /><br/>
  <em>Presenting a private app needs an explicit, temporary unlock.</em>
</p>

</details>

## FAQ

<details>
<summary><b>How do I share only one window in Google Meet or Microsoft Teams without re-sharing every time?</b></summary>

Turn on **Meet** in ShareStage and share the *ShareStage · Presenting* window in your meeting **once**. From then on, change what is presented from the ShareStage bar or with `Ctrl+Alt+Space`. The meeting keeps sharing the same window, so you never stop and re-share.
</details>

<details>
<summary><b>How do I present on a projector without showing my desktop, notifications or chats?</b></summary>

Turn on **HDMI** in ShareStage, before or after plugging in the cable: it starts as soon as the display is there. If Windows mirrors your screen or leaves the projector off, ShareStage switches it to **Extend** for you. The projector shows only the window you picked, full screen. Your laptop screen stays yours.
</details>

<details>
<summary><b>Does it work with Zoom, Webex, Discord or OBS?</b></summary>

Yes. The presenting window is a normal window, so any app that can share or capture a single window can use it. The labels say *Meet* because Google Meet and Microsoft Teams are the most common.
</details>

<details>
<summary><b>Will the audience see the ShareStage controls?</b></summary>

No. The bar, switcher, previews and menus are excluded from screen capture by Windows itself, so they do not appear in Meet, Teams, recordings, screenshots or on the projector.
</details>

<details>
<summary><b>Is it free? Does it collect any data?</b></summary>

ShareStage is free and open source under the MIT license. It makes **no network connections** and has no telemetry or account. Everything stays on your PC.
</details>

<details>
<summary><b>Does it need administrator rights?</b></summary>

No. The installer installs for your user only, and the portable build runs from any folder.
</details>

## Build from source

You need [Rust](https://rustup.rs/) (stable, MSVC toolchain) on Windows 10 or 11.

```powershell
git clone https://github.com/sinanpha/ShareStage.git
cd ShareStage
cargo build --release -p app
.\target\release\sharestage.exe
```

To run the tests:

```powershell
cargo test --workspace
```

The workspace is split into small crates:

| Crate | Role |
| --- | --- |
| `core-domain` | Stage state machine, privacy rules, configuration |
| `capture-wgc` | Window capture with Windows Graphics Capture |
| `render-d3d11` | GPU compositing for the HDMI and Meet outputs |
| `ui-hud` | Floating bar, switcher and settings, drawn with tiny-skia and DirectWrite |
| `win-platform` | Hotkeys, monitors, tray, window watching |
| `app` | Wires everything together into `sharestage.exe` |

To build the installer, install [Inno Setup 6](https://jrsoftware.org/isinfo.php) and run `iscc installer\sharestage.iss`. Pushing a `v*` tag builds both packages and publishes a GitHub release automatically.

## Contributing

Bug reports, ideas and pull requests are welcome. Please [open an issue](https://github.com/sinanpha/ShareStage/issues) first for larger changes. If ShareStage saved you from an awkward moment in a meeting, a ⭐ helps other people find it.

## License

[MIT](LICENSE) © 2026 sinanpha

<sub>Keywords: privacy screen sharing, share single window, Google Meet share window, Microsoft Teams screen share, HDMI projector presentation, presenter tool for Windows 11, hide notifications while presenting, second screen presentation, Rust Windows app.</sub>
