<div align="center">

<img src="docs/images/logo.png" width="96" alt="ShareStage ロゴ" />

# ShareStage：プライバシー重視の Windows 画面共有ツール

**HDMI プロジェクター、Google Meet、Microsoft Teams に見せるのは1つのウィンドウだけ。画面のほかの部分は非公開のままです。**

[English](README.md) · [Tiếng Việt](README.vi.md) · [简体中文](README.zh-CN.md) · **日本語** · [한국어](README.ko.md)

[![最新リリース](https://img.shields.io/github/v/release/sinanpha/ShareStage?label=%E3%83%80%E3%82%A6%E3%83%B3%E3%83%AD%E3%83%BC%E3%83%89&color=4cc2ff)](https://github.com/sinanpha/ShareStage/releases/latest)
[![ダウンロード数](https://img.shields.io/github/downloads/sinanpha/ShareStage/total?label=DL&color=4cc2ff)](https://github.com/sinanpha/ShareStage/releases)
[![CI](https://img.shields.io/github/actions/workflow/status/sinanpha/ShareStage/ci.yml?branch=main&label=CI)](https://github.com/sinanpha/ShareStage/actions/workflows/ci.yml)
[![MIT ライセンス](https://img.shields.io/github/license/sinanpha/ShareStage?color=green)](LICENSE)
![Windows 10 | 11](https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4?logo=windows&logoColor=white)
![Rust 製](https://img.shields.io/badge/made%20with-Rust-dea584?logo=rust&logoColor=white)

[**Windows 版をダウンロード**](https://github.com/sinanpha/ShareStage/releases/latest/download/ShareStage-Setup-x64.exe) ·
[ポータブル版 ZIP](https://github.com/sinanpha/ShareStage/releases/latest/download/ShareStage-Portable-x64.zip) ·
[機能](#features) ·
[しくみ](#how-it-works) ·
[よくある質問](#faq)

<img src="docs/images/hero.ja.png" alt="Windows 11 上の ShareStage のフローティングバーとウィンドウ切り替え画面。Excel のレポートを HDMI と Google Meet に表示中" width="100%" />

</div>

---

## なぜ ShareStage？

対面とオンラインが混ざった会議で発表していると、次のどれかを選ばされた経験があるはずです。

- プロジェクターに**画面全体を複製**して、チャットやメール、通知まで全員に見られてしまう。
- Google Meet や Microsoft Teams で**画面全体を共有**して、同じリスクを抱える。
- **ウィンドウ単位で共有**するものの、別のアプリに切り替えるたびに共有を止めて選び直す。

**ShareStage** はこの3つをまとめて解決します。あなた専用の**プレゼン用ステージ**を用意し、小さなフローティングバーから選んだ**そのウィンドウだけ**を表示します。

- **HDMI プロジェクターやサブディスプレイ**に全画面で表示し、
- **「ShareStage · プレゼン」**ウィンドウにも表示。Google Meet、Microsoft Teams、Zoom などの会議アプリでは、このウィンドウを**一度共有するだけ**です。

表示するウィンドウは何度でも切り替えられます。会議で共有し直す必要はなく、画面上のほかの内容がキャプチャされることもありません。

<a id="features"></a>

## 機能

### 🎯 1つのウィンドウだけ、または2つを並べて表示
- PowerPoint、Excel、ブラウザーのタブ、PDF、VS Code など、どのアプリも**ワンクリック**または**ショートカット**でステージに表示。
- **分割表示**で2つのウィンドウを **50/50、60/40、40/60** で同時に表示。
- 縦横比を保ったまま余白もきれいに表示。映像は **Windows Graphics Capture** と **Direct3D 11** で GPU から直接取得します。

### 🖥️ HDMI プロジェクターとオンライン会議を同時に
- **HDMI 出力**は拡張ディスプレイを枠なしの全画面で表示。ウィンドウを引きずったり、プロジェクター側でマウスを探したりする必要はありません。
- **Meet / Teams ウィンドウ**：一度共有すれば、あとは中身を自由に切り替えられます。
- 2つの出力は独立しているので、会議の途中で HDMI ケーブルを抜いてもオンライン共有は途切れません。

### 🔒 プライバシー保護を標準装備
- **起動直後は何も表示しません。** 何を見せるかはあなたが選びます。
- **プライベートなアプリはステージに出しません**：Zalo、Telegram、WhatsApp、Signal、Viber、1Password、KeePassXC、Bitwarden、Enpass、Outlook、Thunderbird を初期状態でブロック。リストはいつでも編集できます。
- **自動で隠す**：独自のタイトルルール（例：*Gmail*、*ワンタイムパスワード*、*給与*）を追加すると、表示中のウィンドウが該当するタブに切り替わった瞬間、次のフレームより前にステージを隠します。
- **一時停止**（`Ctrl+Alt+F`）：調べものをしている間、今の画面を固定します。
- **隠す**（`Ctrl+Alt+B`）：キー1つで落ち着いた「しばらくお待ちください」画面を表示します。
- **操作パネルはキャプチャに映りません。** 視聴者に ShareStage のバーが見えることはなく、プライベートなウィンドウ上ではマウスポインターも隠せます。
- **完全オフライン**：アカウント不要、テレメトリなし、ネットワーク接続なし、スクリーンショットをディスクに保存することもありません。

<p align="center">
  <img src="docs/images/floating-bar.ja.png" alt="ShareStage のコンパクトなフローティングバー（ダーク／ライト）。一時停止、隠す、ピン留め、設定ボタン付き" width="70%" />
</p>

### ⚡ キーボード中心のすばやい切り替え
- **クイック切り替え**（`Ctrl+Alt+Space`）：入力してウィンドウを検索、または **1～9** キーでそのままステージに表示。
- よく使うウィンドウを上部に**ピン留め**し、アプリごとに並べ替え。
- **バーにマウスを重ねる**と、視聴者が今見ている画面をライブのサムネイルで確認できます。

<p align="center">
  <img src="docs/images/quick-switcher.ja.png" alt="ShareStage のクイック切り替え画面。表示できるウィンドウ、ピン留めしたウィンドウ、ブロック中のプライベートアプリを表示" width="85%" />
</p>

### 🪟 Windows 11 にネイティブに溶け込むデザイン
- 作業の邪魔にならないコンパクトなバー。⚙ を押せばフル機能の設定ウィンドウに広がります。
- Mica と Acrylic、角丸、ライト／ダークモード、Windows の**アクセントカラー**にリアルタイムで追従。
- トレイアイコン、**Windows 起動時に自動実行**（任意）、100% から 200% 以上の拡大率でもくっきり表示。
- 表示言語：**日本語、English、Tiếng Việt、简体中文、한국어**。

<p align="center">
  <img src="docs/images/control-center.ja.png" alt="ShareStage の設定ウィンドウ。ライブプレビュー、分割レイアウト、HDMI プロジェクターと Meet ウィンドウの切り替え、プライバシー設定" width="100%" />
</p>

### 🪶 小さくて軽い
- **3.5 MB の実行ファイル1つだけ**。**Rust** 製で、Electron も WebView も .NET ランタイムもドライバーも不要。**管理者権限もいりません**。
- 動きのあるウィンドウを Google Meet に表示したときの実測値は、**CPU 1コアの約 7%、GPU 約 2%、メモリ 43 MB**。一時停止中や隠しているときは **CPU 1～2%、GPU 0%** 程度です。

## ダウンロードとインストール

| パッケージ | おすすめの用途 |
| --- | --- |
| [**ShareStage-Setup-x64.exe**](https://github.com/sinanpha/ShareStage/releases/latest/download/ShareStage-Setup-x64.exe) | ほとんどの方に。現在のユーザーだけにインストール（管理者の確認なし）し、スタートメニューとアンインストール項目を追加します。 |
| [**ShareStage-Portable-x64.zip**](https://github.com/sinanpha/ShareStage/releases/latest/download/ShareStage-Portable-x64.zip) | USB メモリや制限された PC 向け。展開して `sharestage.exe` を実行するだけです。 |

**動作環境：** Windows 10 バージョン 2004 以降、または Windows 11（64 ビット）。枠なしキャプチャや Mica 背景など Windows 11 の機能は、使える環境で自動的に使われます。

> **Windows SmartScreen について：** インストーラーはまだコード署名されていないため、「Windows によって PC が保護されました」と表示される場合があります。**詳細情報 → 実行** をクリックしてください。各リリースには、ダウンロードを確認するための SHA-256 チェックサムが付いています。

<a id="how-it-works"></a>

## しくみ

```mermaid
flowchart LR
    A["選んだウィンドウ<br/>（PowerPoint、Excel、ブラウザー…）"] -->|Windows Graphics Capture| S(("ShareStage<br/>ステージ"))
    P["プライベートなアプリ<br/>（チャット、メール、パスワード）"] -. ブロック .-x S
    S -->|全画面| H["HDMI プロジェクター /<br/>サブディスプレイ"]
    S -->|一度だけ共有| M["「ShareStage · プレゼン」ウィンドウ<br/>→ Google Meet · Microsoft Teams · Zoom"]
    B["フローティングバーと切り替え画面<br/>（キャプチャに映らない）"] -->|切り替え · 一時停止 · 隠す| S
```

1. **ShareStage を起動します。** 小さなバーが現れ、トレイアイコンの準備が整います。この時点では何も表示されていません。
2. バーから**ウィンドウを選ぶ**か、`Ctrl+Alt+Space` を押します。
3. **出力をオンにします。**
   - **HDMI**：サブディスプレイやプロジェクターを全画面で使います。
   - **Meet**：*ShareStage · プレゼン* ウィンドウを開きます。Google Meet や Microsoft Teams で **画面を共有 → ウィンドウ** を選び、このウィンドウを一度だけ選択します。
4. **発表します。** ウィンドウの切り替え、分割、一時停止、隠すはいつでも可能。視聴者に見えるのはステージだけです。

## キーボードショートカット

| 操作 | 既定のショートカット |
| --- | --- |
| ウィンドウ切り替え画面を開く | `Ctrl+Alt+Space` |
| 画面の一時停止 / 再開 | `Ctrl+Alt+F` |
| カーテンのオン / オフ | `Ctrl+Alt+B` |
| HDMI プロジェクターのオン / オフ | `Ctrl+Alt+P` |
| Meet ウィンドウを開く / 隠す | `Ctrl+Alt+T` |
| 1ウィンドウ ↔ 分割表示 | `Ctrl+Alt+S` |
| 自動で隠した後に再開 | `Ctrl+Alt+R` |
| 1～9 番目のウィンドウを表示（切り替え画面内） | `1` – `9` |

ショートカットはすべて **設定 → ショートカット** で変更できます。ほかのアプリがすでに使っているキーは ShareStage が知らせてくれます。

## 設定ファイル

設定は `%APPDATA%\ShareStage\config.toml` に保存され、設定ウィンドウでの変更はすぐに反映されます。自動で隠すルールを追加するには、privacy セクションを編集します。

```toml
[privacy]
blocked_processes = ["zalo.exe", "telegram.exe", "mybank.exe"]

[[privacy.blocked_title_regexes]]
label = "メールと認証コード"
pattern = "(?i)(gmail|ワンタイム|給与|社外秘)"
```

ログ（個人情報は除去済み）は `%LOCALAPPDATA%\ShareStage\logs` に保存されます。

<details>
<summary><b>そのほかのスクリーンショット</b></summary>

<p align="center">
  <img src="docs/images/live-preview.ja.png" alt="ShareStage のバーにマウスを重ねたときに出るライブプレビュー" width="60%" /><br/>
  <em>バーにマウスを重ねると、視聴者が今見ている画面を確認できます。</em>
</p>

<p align="center">
  <img src="docs/images/light-and-dark.ja.png" alt="ShareStage の設定ウィンドウ（ライトモードとダークモード）" width="100%" />
</p>

<p align="center">
  <img src="docs/images/unlock-dialog.ja.png" alt="プライベートなアプリを一時的に表示するときの確認ダイアログ" width="60%" /><br/>
  <em>プライベートなアプリを表示するには明示的な確認が必要で、解除は一時的です。</em>
</p>

</details>

<a id="faq"></a>

## よくある質問

<details>
<summary><b>Google Meet や Microsoft Teams で、切り替えのたびに共有し直さずに1つのウィンドウだけを共有するには？</b></summary>

ShareStage で **Meet** をオンにし、会議で *ShareStage · プレゼン* ウィンドウを**一度だけ**共有します。その後は ShareStage のバーか `Ctrl+Alt+Space` で表示内容を切り替えるだけ。会議側は同じウィンドウを共有し続けるので、共有をやり直す必要はありません。
</details>

<details>
<summary><b>デスクトップや通知、チャットを見せずにプロジェクターで発表するには？</b></summary>

ShareStage で **HDMI** をオンにします。ケーブルの接続は前でも後でもかまいません。ディスプレイがつながるとすぐに表示を始めます。Windows が画面を複製しているときやプロジェクターがオフのときは、ShareStage が自動で**拡張**モードに切り替えます。プロジェクターには選んだウィンドウだけが全画面で表示され、ノート PC の画面はあなただけのものです。
</details>

<details>
<summary><b>Zoom、Webex、Discord、OBS でも使えますか？</b></summary>

使えます。プレゼン用ウィンドウは普通のウィンドウなので、ウィンドウ単位で共有やキャプチャができるアプリならどれでも使えます。ボタンが *Meet* となっているのは、Google Meet と Microsoft Teams の利用者が多いためです。
</details>

<details>
<summary><b>ShareStage の操作パネルは視聴者に見えますか？</b></summary>

見えません。バー、切り替え画面、プレビュー、メニューは Windows 自体の機能で画面キャプチャから除外されるため、Meet、Teams、録画、スクリーンショット、プロジェクターのどれにも映りません。
</details>

<details>
<summary><b>無料ですか？データは収集されますか？</b></summary>

ShareStage は MIT ライセンスの無料オープンソースソフトウェアです。**ネットワーク接続は一切行わず**、テレメトリもアカウントもありません。すべてがあなたの PC の中で完結します。
</details>

<details>
<summary><b>管理者権限は必要ですか？</b></summary>

不要です。インストーラーは現在のユーザーだけにインストールし、ポータブル版はどのフォルダーからでも実行できます。
</details>

## ソースからビルド

Windows 10 または 11 に [Rust](https://rustup.rs/)（stable、MSVC ツールチェーン）が必要です。

```powershell
git clone https://github.com/sinanpha/ShareStage.git
cd ShareStage
cargo build --release -p app
.\target\release\sharestage.exe
```

テストの実行：`cargo test --workspace`。コード構成とインストーラーのビルド方法は[英語版 README](README.md#build-from-source) を参照してください。

## コントリビュート

バグ報告、アイデア、プルリクエストを歓迎します。大きな変更の場合は、先に [issue を作成](https://github.com/sinanpha/ShareStage/issues)してください。ShareStage が会議での気まずい瞬間を防いでくれたなら、⭐ を付けてもらえるとほかの人にも届きやすくなります。

## ライセンス

[MIT](LICENSE) © 2026 sinanpha

<sub>キーワード：プライバシー重視の画面共有、ウィンドウだけを共有、Google Meet ウィンドウ共有、Microsoft Teams 画面共有、HDMI プロジェクター発表、Windows 11 プレゼンツール、発表中に通知を隠す、サブディスプレイで発表。</sub>
