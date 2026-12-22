<div align="center">

<img src="docs/images/logo.png" width="96" alt="ShareStage 로고" />

# ShareStage: 개인정보를 지키는 Windows 화면 공유

**HDMI 프로젝터, Google Meet, Microsoft Teams에 창 하나만 보여 주세요. 화면의 나머지는 비공개로 유지됩니다.**

[English](README.md) · [Tiếng Việt](README.vi.md) · [简体中文](README.zh-CN.md) · [日本語](README.ja.md) · **한국어**

[![최신 릴리스](https://img.shields.io/github/v/release/sinanpha/ShareStage?label=%EB%8B%A4%EC%9A%B4%EB%A1%9C%EB%93%9C&color=4cc2ff)](https://github.com/sinanpha/ShareStage/releases/latest)
[![다운로드 수](https://img.shields.io/github/downloads/sinanpha/ShareStage/total?label=%EB%8B%A4%EC%9A%B4%EB%A1%9C%EB%93%9C%20%EC%88%98&color=4cc2ff)](https://github.com/sinanpha/ShareStage/releases)
[![CI](https://img.shields.io/github/actions/workflow/status/sinanpha/ShareStage/ci.yml?branch=main&label=CI)](https://github.com/sinanpha/ShareStage/actions/workflows/ci.yml)
[![MIT 라이선스](https://img.shields.io/github/license/sinanpha/ShareStage?color=green)](LICENSE)
![Windows 10 | 11](https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4?logo=windows&logoColor=white)
![Rust로 제작](https://img.shields.io/badge/made%20with-Rust-dea584?logo=rust&logoColor=white)

[**Windows용 다운로드**](https://github.com/sinanpha/ShareStage/releases/latest/download/ShareStage-Setup-x64.exe) ·
[포터블 ZIP](https://github.com/sinanpha/ShareStage/releases/latest/download/ShareStage-Portable-x64.zip) ·
[기능](#features) ·
[작동 방식](#how-it-works) ·
[자주 묻는 질문](#faq)

<img src="docs/images/hero.ko.png" alt="Windows 11에서 ShareStage 플로팅 바와 빠른 창 전환기로 Excel 보고서를 HDMI와 Google Meet에 발표하는 모습" width="100%" />

</div>

---

## 왜 ShareStage인가요?

대면과 온라인이 섞인 회의에서 발표해 보셨다면, 아마 이 중 하나를 골라야 했을 겁니다.

- 프로젝터에 **화면 전체를 복제**해서, 채팅·이메일·알림이 모두에게 보인다.
- Google Meet나 Microsoft Teams에서 **전체 화면을 공유**해서, 같은 위험을 안는다.
- **창 하나만 공유**하지만, 다른 앱으로 넘어갈 때마다 공유를 멈추고 다시 선택한다.

**ShareStage**는 이 세 가지를 한 번에 해결합니다. 나만의 **발표 무대**를 만들어 주고, 작은 플로팅 바에서 고른 **그 창만** 보여 줍니다.

- **HDMI 프로젝터나 보조 모니터**에는 전체 화면으로,
- **"ShareStage · 발표"** 창에도 표시합니다. Google Meet, Microsoft Teams, Zoom 등 어떤 회의 앱에서든 이 창을 **한 번만 공유**하면 됩니다.

발표할 창은 몇 번이든 바꿀 수 있습니다. 회의에서 다시 공유할 필요가 없고, 화면의 다른 내용은 절대 캡처되지 않습니다.

<a id="features"></a>

## 기능

### 🎯 창 하나만, 또는 두 창을 나란히
- PowerPoint, Excel, 브라우저 탭, PDF, VS Code 등 어떤 앱이든 **클릭 한 번**이나 **단축키**로 무대에 올립니다.
- **분할 보기**로 두 창을 **50/50, 60/40, 40/60** 비율로 함께 보여 줍니다.
- 원래 비율을 유지하며 여백도 깔끔하게 처리하고, **Windows Graphics Capture**와 **Direct3D 11**로 GPU에서 바로 가져옵니다.

### 🖥️ HDMI 프로젝터와 온라인 회의를 동시에
- **HDMI 출력**은 확장 디스플레이를 테두리 없는 전체 화면으로 채웁니다. 창을 끌어다 놓거나 프로젝터 화면에서 마우스를 찾을 필요가 없습니다.
- **Meet / Teams 창**: 한 번만 공유하고, 그 아래 내용은 자유롭게 바꾸세요.
- 두 출력은 서로 독립적이라, 회의 중에 HDMI 케이블을 뽑아도 온라인 공유는 끊기지 않습니다.

### 🔒 기본으로 갖춘 개인정보 보호
- **시작할 때는 아무것도 보여 주지 않습니다.** 무엇을 보여 줄지는 직접 고릅니다.
- **개인 앱은 무대에 오르지 않습니다**: Zalo, Telegram, WhatsApp, Signal, Viber, 1Password, KeePassXC, Bitwarden, Enpass, Outlook, Thunderbird가 기본으로 차단되며, 목록은 언제든 바꿀 수 있습니다.
- **자동 가림**: 직접 제목 규칙(예: *Gmail*, *인증번호*, *급여*)을 추가하면, 발표 중인 창이 해당 탭으로 바뀌는 순간 다음 프레임 전에 무대를 가립니다.
- **고정**(`Ctrl+Alt+F`): 다른 것을 찾아보는 동안 지금 화면을 그대로 유지합니다.
- **가림**(`Ctrl+Alt+B`): 키 하나로 차분한 "잠시만 기다려 주세요" 화면을 띄웁니다.
- **조작 화면은 캡처되지 않으므로** 시청자는 ShareStage 바를 볼 수 없습니다. 개인 창 위에서는 마우스 포인터도 숨길 수 있습니다.
- **100% 오프라인**: 계정도, 원격 분석도, 네트워크 연결도 없고, 스크린샷을 디스크에 저장하지도 않습니다.

<p align="center">
  <img src="docs/images/floating-bar.ko.png" alt="고정, 가림, 핀, 설정 버튼이 있는 ShareStage 컴팩트 플로팅 바의 다크·라이트 모드" width="70%" />
</p>

### ⚡ 키보드 중심의 빠른 전환
- **빠른 전환기**(`Ctrl+Alt+Space`): 입력하는 즉시 창을 검색하거나, **1–9** 키로 바로 무대에 올립니다.
- 자주 쓰는 창을 맨 위에 **고정**하고 앱별로 정렬합니다.
- **바 위에 마우스를 올리면** 지금 시청자가 보는 화면을 실시간 미리보기로 확인할 수 있습니다.

<p align="center">
  <img src="docs/images/quick-switcher.ko.png" alt="발표할 창, 고정한 창, 차단된 개인 앱을 보여 주는 ShareStage 빠른 전환기" width="85%" />
</p>

### 🪟 Windows 11에 자연스럽게 어울리는 디자인
- 작업 공간을 가리지 않는 컴팩트한 바. ⚙을 누르면 전체 설정 창으로 펼쳐집니다.
- Mica와 Acrylic 재질, 둥근 모서리, 라이트·다크 모드, Windows **강조 색**을 실시간으로 따릅니다.
- 트레이 아이콘, 선택형 **Windows 시작 시 실행**, 100%부터 200% 이상 배율까지 선명한 표시.
- 지원 언어: **한국어, English, Tiếng Việt, 简体中文, 日本語**.

<p align="center">
  <img src="docs/images/control-center.ko.png" alt="실시간 미리보기, 분할 레이아웃, HDMI 프로젝터와 Meet 창 스위치, 개인정보 옵션이 있는 ShareStage 설정 창" width="100%" />
</p>

### 🪶 작고 가벼움
- **3.5 MB 실행 파일 하나**, **Rust**로 작성했습니다. Electron, WebView, .NET 런타임, 드라이버가 필요 없고 **관리자 권한도 필요 없습니다**.
- 움직이는 창을 Google Meet에 발표할 때 실측값은 **CPU 코어 하나의 약 7%, GPU 2%, 메모리 43 MB**입니다. 고정하거나 가렸을 때는 **CPU 1–2%, GPU 0%** 수준입니다.

## 다운로드 및 설치

| 패키지 | 추천 용도 |
| --- | --- |
| [**ShareStage-Setup-x64.exe**](https://github.com/sinanpha/ShareStage/releases/latest/download/ShareStage-Setup-x64.exe) | 대부분의 사용자. 현재 사용자에게만 설치하며(관리자 확인 없음) 시작 메뉴와 제거 항목을 추가합니다. |
| [**ShareStage-Portable-x64.zip**](https://github.com/sinanpha/ShareStage/releases/latest/download/ShareStage-Portable-x64.zip) | USB나 제한된 PC용. 압축을 풀고 `sharestage.exe`를 실행하세요. |

**요구 사항:** Windows 10 버전 2004 이상 또는 Windows 11(64비트). 테두리 없는 캡처와 Mica 배경 같은 Windows 11 기능은 지원되는 환경에서 자동으로 사용됩니다.

> **Windows SmartScreen:** 설치 파일에 아직 코드 서명이 없어서 "Windows의 PC 보호" 창이 뜰 수 있습니다. **추가 정보 → 실행**을 누르세요. 모든 릴리스에는 다운로드 파일을 확인할 수 있는 SHA-256 체크섬이 포함되어 있습니다.

<a id="how-it-works"></a>

## 작동 방식

```mermaid
flowchart LR
    A["선택한 창<br/>(PowerPoint, Excel, 브라우저…)"] -->|Windows Graphics Capture| S(("ShareStage<br/>무대"))
    P["개인 앱<br/>(채팅, 메일, 비밀번호)"] -. 차단 .-x S
    S -->|전체 화면| H["HDMI 프로젝터 /<br/>보조 모니터"]
    S -->|한 번만 공유| M["“ShareStage · 발표” 창<br/>→ Google Meet · Microsoft Teams · Zoom"]
    B["플로팅 바와 전환기<br/>(캡처에서 숨김)"] -->|전환 · 고정 · 가림| S
```

1. **ShareStage를 실행합니다.** 작은 바가 나타나고 트레이 아이콘이 준비됩니다. 아직 아무것도 표시되지 않습니다.
2. 바에서 **창을 고르거나** `Ctrl+Alt+Space`를 누릅니다.
3. **출력을 켭니다.**
   - **HDMI**는 보조 모니터나 프로젝터를 가득 채웁니다.
   - **Meet**은 *ShareStage · 발표* 창을 엽니다. Google Meet나 Microsoft Teams에서 **화면 공유 → 창**을 누르고 이 창을 한 번만 고르세요.
4. **발표합니다.** 창 전환, 분할, 고정, 가림을 언제든 할 수 있습니다. 시청자에게는 무대만 보입니다.

## 단축키

| 동작 | 기본 단축키 |
| --- | --- |
| 창 전환기 열기 | `Ctrl+Alt+Space` |
| 화면 고정 / 재개 | `Ctrl+Alt+F` |
| 가림막 켜기 / 끄기 | `Ctrl+Alt+B` |
| HDMI 프로젝터 켜기 / 끄기 | `Ctrl+Alt+P` |
| Meet 창 열기 / 숨기기 | `Ctrl+Alt+T` |
| 창 하나 ↔ 분할 보기 | `Ctrl+Alt+S` |
| 자동 가림 후 재개 | `Ctrl+Alt+R` |
| 1–9번째 창 발표(전환기에서) | `1` – `9` |

모든 단축키는 **설정 → 단축키**에서 바꿀 수 있습니다. 다른 앱이 이미 쓰는 키라면 ShareStage가 알려 줍니다.

## 구성

설정은 `%APPDATA%\ShareStage\config.toml`에 저장되며, 설정 창에서 바꾸면 바로 적용됩니다. 자동 가림 규칙을 추가하려면 privacy 섹션을 편집하세요.

```toml
[privacy]
blocked_processes = ["zalo.exe", "telegram.exe", "mybank.exe"]

[[privacy.blocked_title_regexes]]
label = "메일과 인증번호"
pattern = "(?i)(gmail|인증번호|급여|대외비)"
```

로그(개인정보 제거됨)는 `%LOCALAPPDATA%\ShareStage\logs`에 보관됩니다.

<details>
<summary><b>스크린샷 더 보기</b></summary>

<p align="center">
  <img src="docs/images/live-preview.ko.png" alt="ShareStage 바에 마우스를 올리면 나타나는 실시간 미리보기" width="60%" /><br/>
  <em>바에 마우스를 올리면 시청자가 지금 보는 화면을 확인할 수 있습니다.</em>
</p>

<p align="center">
  <img src="docs/images/light-and-dark.ko.png" alt="라이트 모드와 다크 모드의 ShareStage 설정 창" width="100%" />
</p>

<p align="center">
  <img src="docs/images/unlock-dialog.ko.png" alt="개인 앱을 잠시 발표할 때 나오는 확인 대화 상자" width="60%" /><br/>
  <em>개인 앱을 발표하려면 명확한 확인이 필요하고, 잠금 해제는 일시적입니다.</em>
</p>

</details>

<a id="faq"></a>

## 자주 묻는 질문

<details>
<summary><b>Google Meet나 Microsoft Teams에서 창을 바꿀 때마다 다시 공유하지 않고 창 하나만 공유하려면?</b></summary>

ShareStage에서 **Meet**을 켜고, 회의에서 *ShareStage · 발표* 창을 **한 번만** 공유하세요. 그다음부터는 ShareStage 바나 `Ctrl+Alt+Space`로 발표 내용을 바꾸면 됩니다. 회의는 계속 같은 창을 공유하므로 공유를 멈췄다가 다시 할 필요가 없습니다.
</details>

<details>
<summary><b>바탕 화면, 알림, 채팅을 보여 주지 않고 프로젝터로 발표하려면?</b></summary>

ShareStage에서 **HDMI**를 켜세요. 케이블은 먼저 꽂아도, 나중에 꽂아도 됩니다. 디스플레이가 연결되면 바로 표시됩니다. Windows가 화면을 복제 중이거나 프로젝터가 꺼져 있으면 ShareStage가 알아서 **확장** 모드로 전환합니다. 프로젝터에는 선택한 창만 전체 화면으로 나오고, 노트북 화면은 온전히 내 것으로 남습니다.
</details>

<details>
<summary><b>Zoom, Webex, Discord, OBS에서도 쓸 수 있나요?</b></summary>

네. 발표 창은 일반 창이라, 창 하나를 공유하거나 캡처할 수 있는 앱이라면 모두 사용할 수 있습니다. 버튼 이름이 *Meet*인 것은 Google Meet와 Microsoft Teams를 가장 많이 쓰기 때문입니다.
</details>

<details>
<summary><b>시청자에게 ShareStage 조작 화면이 보이나요?</b></summary>

아니요. 바, 전환기, 미리보기, 메뉴는 Windows 자체 기능으로 화면 캡처에서 제외되므로 Meet, Teams, 녹화, 스크린샷, 프로젝터 어디에도 나타나지 않습니다.
</details>

<details>
<summary><b>무료인가요? 데이터를 수집하나요?</b></summary>

ShareStage는 MIT 라이선스의 무료 오픈 소스입니다. **네트워크에 전혀 연결하지 않으며** 원격 분석이나 계정도 없습니다. 모든 것이 내 PC 안에 머뭅니다.
</details>

<details>
<summary><b>관리자 권한이 필요한가요?</b></summary>

아니요. 설치 파일은 현재 사용자에게만 설치하고, 포터블 버전은 어느 폴더에서든 실행됩니다.
</details>

## 소스에서 빌드

Windows 10 또는 11에 [Rust](https://rustup.rs/)(stable, MSVC 툴체인)가 필요합니다.

```powershell
git clone https://github.com/sinanpha/ShareStage.git
cd ShareStage
cargo build --release -p app
.\target\release\sharestage.exe
```

테스트 실행: `cargo test --workspace`. 코드 구조와 설치 파일 빌드 방법은 [영어 README](README.md#build-from-source)를 참고하세요.

## 기여하기

버그 신고, 아이디어, 풀 리퀘스트를 환영합니다. 큰 변경은 먼저 [이슈를 열어](https://github.com/sinanpha/ShareStage/issues) 주세요. ShareStage 덕분에 회의에서 난처한 순간을 피했다면, ⭐ 하나가 다른 사람들이 이 프로젝트를 찾는 데 큰 도움이 됩니다.

## 라이선스

[MIT](LICENSE) © 2026 sinanpha

<sub>키워드: 개인정보 보호 화면 공유, 창 하나만 공유, Google Meet 창 공유, Microsoft Teams 화면 공유, HDMI 프로젝터 발표, Windows 11 발표 도구, 발표 중 알림 숨기기, 보조 모니터 발표.</sub>
