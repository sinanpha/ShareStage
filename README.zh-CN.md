<div align="center">

<img src="docs/images/logo.png" width="96" alt="ShareStage 图标" />

# ShareStage：隐私优先的 Windows 屏幕共享工具

**只把一个窗口投到 HDMI 投影仪、Google Meet 或 Microsoft Teams，屏幕上的其余内容始终保持私密。**

[English](README.md) · [Tiếng Việt](README.vi.md) · **简体中文** · [日本語](README.ja.md) · [한국어](README.ko.md)

[![最新版本](https://img.shields.io/github/v/release/sinanpha/ShareStage?label=%E4%B8%8B%E8%BD%BD&color=4cc2ff)](https://github.com/sinanpha/ShareStage/releases/latest)
[![下载量](https://img.shields.io/github/downloads/sinanpha/ShareStage/total?label=%E4%B8%8B%E8%BD%BD%E9%87%8F&color=4cc2ff)](https://github.com/sinanpha/ShareStage/releases)
[![CI](https://img.shields.io/github/actions/workflow/status/sinanpha/ShareStage/ci.yml?branch=main&label=CI)](https://github.com/sinanpha/ShareStage/actions/workflows/ci.yml)
[![MIT 许可证](https://img.shields.io/github/license/sinanpha/ShareStage?color=green)](LICENSE)
![Windows 10 | 11](https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4?logo=windows&logoColor=white)
![使用 Rust 编写](https://img.shields.io/badge/%E4%BD%BF%E7%94%A8-Rust-dea584?logo=rust&logoColor=white)

[**下载 Windows 安装包**](https://github.com/sinanpha/ShareStage/releases/latest/download/ShareStage-Setup-x64.exe) ·
[便携版 ZIP](https://github.com/sinanpha/ShareStage/releases/latest/download/ShareStage-Portable-x64.zip) ·
[功能](#features) ·
[工作原理](#how-it-works) ·
[常见问题](#faq)

<img src="docs/images/hero.zh.png" alt="Windows 11 上的 ShareStage 悬浮控制条和快速窗口切换器，正在把 Excel 报表演示到 HDMI 和 Google Meet" width="100%" />

</div>

---

## 为什么需要 ShareStage？

如果你经常在线上线下混合会议中做演示，大概率遇到过这样的两难：

- **把整个屏幕复制**到投影仪，所有人都能看到你的聊天、邮件和通知。
- 在 Google Meet 或 Microsoft Teams 里**共享整个屏幕**，风险一样。
- **只共享一个窗口**，但每次切换到别的应用都要停止共享、重新选择。

**ShareStage** 一次解决这三个问题。它为你提供一个**演示舞台**。你在一个小巧的悬浮条上选择要上台的窗口，它**只显示这个窗口**：

- 全屏显示在 **HDMI 投影仪或第二块屏幕**上；
- 同时显示在一个 **"ShareStage · 演示"** 窗口中，你只需在 Google Meet、Microsoft Teams、Zoom 或任何会议软件里**共享一次**。

演示内容想换多少次都行，会议无需重新共享，屏幕上的其他内容也永远不会被捕获。

<a id="features"></a>

## 功能

### 🎯 只演示一个窗口，或两个窗口并排
- **一键**或用**快捷键**把任意应用（PowerPoint、Excel、浏览器标签页、PDF、VS Code）送上舞台。
- **分屏**同时展示两个窗口，比例可选 **50/50、60/40、40/60**。
- 画面保持原始比例、留边整洁，并通过 **Windows Graphics Capture** 和 **Direct3D 11** 直接从 GPU 获取。

### 🖥️ HDMI 投影与线上会议同时进行
- **HDMI 输出**铺满扩展屏，无边框；不用拖动窗口，也不用在投影屏上找鼠标。
- **Meet / Teams 窗口**：共享一次，之后随意切换下面的内容。
- 两路输出互不影响：会议中途拔掉 HDMI 线，线上共享也不会中断。

### 🔒 内置隐私保护
- **启动时什么都不显示**，演示内容由你决定。
- **私密应用不会上台**：默认屏蔽 Zalo、Telegram、WhatsApp、Signal、Viber、1Password、KeePassXC、Bitwarden、Enpass、Outlook 和 Thunderbird，列表可随时修改。
- **自动遮挡**：添加你自己的标题规则（例如 *Gmail*、*验证码*、*工资*）。一旦正在演示的窗口切换到匹配的标签页，舞台会在下一帧之前自动遮挡。
- **冻结**（`Ctrl+Alt+F`）：在你查资料时保持当前画面不变。
- **遮挡**（`Ctrl+Alt+B`）：一键显示柔和的"稍候"幕布。
- **控制界面不会被捕获**，观众永远看不到 ShareStage 的控制条；鼠标指针在私密窗口上方时也可以隐藏。
- **100% 离线**：无需账号、无遥测、无任何网络连接，也不会把截图保存到磁盘。

<p align="center">
  <img src="docs/images/floating-bar.zh.png" alt="ShareStage 紧凑悬浮控制条的深色和浅色模式，带冻结、遮挡、固定和设置按钮" width="70%" />
</p>

### ⚡ 快速切换，键盘优先
- **快速切换器**（`Ctrl+Alt+Space`）：输入即可搜索窗口，或按 **1–9** 直接上台。
- 把常用窗口**固定**在顶部，并按应用排序。
- **鼠标悬停在悬浮条上**，即可看到观众此刻所见画面的实时缩略图。

<p align="center">
  <img src="docs/images/quick-switcher.zh.png" alt="ShareStage 快速切换器，列出可演示的窗口、已固定的窗口和被屏蔽的私密应用" width="85%" />
</p>

### 🪟 原生 Windows 11 体验
- 紧凑的悬浮条不占工作空间，点击 ⚙ 即可展开为完整的设置窗口。
- Mica 与 Acrylic 材质、圆角、浅色和深色模式，以及 Windows **强调色**，全部实时同步。
- 托盘图标、可选**开机自启**，在 100% 到 200% 及更高缩放下都清晰锐利。
- 界面语言：**简体中文、English、Tiếng Việt、日本語、한국어**。

<p align="center">
  <img src="docs/images/control-center.zh.png" alt="ShareStage 设置窗口：实时预览、分屏布局、HDMI 投影仪与 Meet 窗口开关以及隐私选项" width="100%" />
</p>

### 🪶 小巧轻量
- **单个 3.5 MB 可执行文件**，使用 **Rust** 编写。无 Electron、无 WebView、无需 .NET 运行时、无驱动，**也无需管理员权限**。
- 实测在向 Google Meet 演示一个动态窗口时：约占**单核 CPU 的 7%、GPU 2%、内存 43 MB**；冻结或遮挡时约 **1–2% CPU、0% GPU**。

## 下载与安装

| 安装包 | 适合 |
| --- | --- |
| [**ShareStage-Setup-x64.exe**](https://github.com/sinanpha/ShareStage/releases/latest/download/ShareStage-Setup-x64.exe) | 大多数用户。仅为当前用户安装（不弹管理员提示），并添加开始菜单和卸载项。 |
| [**ShareStage-Portable-x64.zip**](https://github.com/sinanpha/ShareStage/releases/latest/download/ShareStage-Portable-x64.zip) | U 盘或受限电脑。解压后运行 `sharestage.exe`。 |

**系统要求：** Windows 10 2004 及以上版本，或 Windows 11（64 位）。在支持的系统上会使用 Windows 11 的无边框捕获和 Mica 背景等特性。

> **Windows SmartScreen：** 安装包尚未进行代码签名，Windows 可能提示"Windows 已保护你的电脑"。请点击 **更多信息 → 仍要运行**。每个版本都附有 SHA-256 校验值，可用于验证下载文件。

<a id="how-it-works"></a>

## 工作原理

```mermaid
flowchart LR
    A["你选择的窗口<br/>（PowerPoint、Excel、浏览器…）"] -->|Windows Graphics Capture| S(("ShareStage<br/>舞台"))
    P["私密应用<br/>（聊天、邮件、密码）"] -. 已屏蔽 .-x S
    S -->|全屏| H["HDMI 投影仪 /<br/>第二屏幕"]
    S -->|共享一次| M["“ShareStage · 演示”窗口<br/>→ Google Meet · Microsoft Teams · Zoom"]
    B["悬浮条和切换器<br/>（不被捕获）"] -->|切换 · 冻结 · 遮挡| S
```

1. **启动 ShareStage。** 小巧的悬浮条出现，托盘图标就绪，此时还没有任何内容被显示。
2. 在悬浮条上**选择窗口**，或按 `Ctrl+Alt+Space`。
3. **打开输出：**
   - **HDMI** 铺满第二屏或投影仪。
   - **Meet** 打开 *ShareStage · 演示* 窗口。在 Google Meet 或 Microsoft Teams 中点击 **共享屏幕 → 窗口**，选择它一次即可。
4. **开始演示。** 随时切换窗口、分屏、冻结或遮挡，观众只会看到舞台。

## 快捷键

| 操作 | 默认快捷键 |
| --- | --- |
| 打开窗口切换器 | `Ctrl+Alt+Space` |
| 冻结 / 恢复画面 | `Ctrl+Alt+F` |
| 打开 / 关闭隐私幕布 | `Ctrl+Alt+B` |
| 打开 / 关闭 HDMI 投影 | `Ctrl+Alt+P` |
| 打开 / 隐藏 Meet 窗口 | `Ctrl+Alt+T` |
| 单窗口 ↔ 分屏 | `Ctrl+Alt+S` |
| 自动遮挡后恢复 | `Ctrl+Alt+R` |
| 演示第 1–9 个窗口（在切换器中） | `1` – `9` |

所有快捷键都可以在 **设置 → 快捷键** 中修改；如果按键已被其他应用占用，ShareStage 会提示你。

## 配置

设置保存在 `%APPDATA%\ShareStage\config.toml`，在设置窗口中修改会立即生效。要添加自动遮挡规则，请编辑 privacy 部分：

```toml
[privacy]
blocked_processes = ["zalo.exe", "telegram.exe", "mybank.exe"]

[[privacy.blocked_title_regexes]]
label = "邮件与验证码"
pattern = "(?i)(gmail|验证码|工资|机密)"
```

日志（已去除个人信息）保存在 `%LOCALAPPDATA%\ShareStage\logs`。

<details>
<summary><b>更多截图</b></summary>

<p align="center">
  <img src="docs/images/live-preview.zh.png" alt="鼠标悬停在 ShareStage 悬浮条上时显示的实时预览" width="60%" /><br/>
  <em>悬停在悬浮条上，就能看到观众此刻看到的画面。</em>
</p>

<p align="center">
  <img src="docs/images/light-and-dark.zh.png" alt="ShareStage 设置窗口的浅色和深色模式" width="100%" />
</p>

<p align="center">
  <img src="docs/images/unlock-dialog.zh.png" alt="临时演示私密应用时的确认对话框" width="60%" /><br/>
  <em>演示私密应用需要明确确认，并且只是临时解锁。</em>
</p>

</details>

<a id="faq"></a>

## 常见问题

<details>
<summary><b>如何在 Google Meet 或 Microsoft Teams 中只共享一个窗口，而且切换时不用重新共享？</b></summary>

在 ShareStage 中打开 **Meet**，然后在会议中**共享一次** *ShareStage · 演示* 窗口。之后通过 ShareStage 悬浮条或 `Ctrl+Alt+Space` 切换演示内容即可，会议始终共享同一个窗口，无需停止再重新共享。
</details>

<details>
<summary><b>如何在投影仪上演示而不暴露桌面、通知或聊天？</b></summary>

在 ShareStage 中打开 **HDMI**。接线前后打开都可以，屏幕一接上就开始投屏。如果 Windows 正在复制屏幕或关闭了投影仪，ShareStage 会自动切换到**扩展**模式。投影仪只会全屏显示你选择的窗口，笔记本屏幕仍然只属于你。
</details>

<details>
<summary><b>能和 Zoom、腾讯会议、钉钉、Webex 或 OBS 一起用吗？</b></summary>

可以。演示窗口是一个普通窗口，任何能共享或捕获单个窗口的软件都能使用它。按钮写着 *Meet* 只是因为 Google Meet 和 Microsoft Teams 最常用。
</details>

<details>
<summary><b>观众会看到 ShareStage 的控制界面吗？</b></summary>

不会。悬浮条、切换器、预览和菜单都由 Windows 本身排除在屏幕捕获之外，因此不会出现在 Meet、Teams、录屏、截图或投影仪上。
</details>

<details>
<summary><b>是免费的吗？会收集数据吗？</b></summary>

ShareStage 免费开源，采用 MIT 许可证。它**不建立任何网络连接**，没有遥测，也不需要账号，所有数据都留在你的电脑上。
</details>

<details>
<summary><b>需要管理员权限吗？</b></summary>

不需要。安装包只为当前用户安装，便携版可以在任意文件夹运行。
</details>

## 从源码构建

需要在 Windows 10 或 11 上安装 [Rust](https://rustup.rs/)（stable，MSVC 工具链）。

```powershell
git clone https://github.com/sinanpha/ShareStage.git
cd ShareStage
cargo build --release -p app
.\target\release\sharestage.exe
```

运行测试：`cargo test --workspace`。代码结构和安装包构建方式见[英文 README](README.md#build-from-source)。

## 参与贡献

欢迎提交问题反馈、建议和 Pull Request。较大的改动请先[创建 issue](https://github.com/sinanpha/ShareStage/issues)。如果 ShareStage 曾帮你避免会议中的尴尬时刻，点一个 ⭐ 能让更多人发现它。

## 许可证

[MIT](LICENSE) © 2026 sinanpha

<sub>关键词：隐私屏幕共享、只共享一个窗口、Google Meet 共享窗口、Microsoft Teams 屏幕共享、HDMI 投影演示、Windows 11 演示工具、演示时隐藏通知、副屏演示、投屏软件。</sub>
