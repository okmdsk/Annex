[English](#english) | [日本語](#japanese)

<a id="english"></a>
# Annex — Windows 11 Pro → iPad Air 11-inch (M4) Ultra-Low-Latency Extended Display

An ultra-low-latency extended display system that extends your Windows 11 Pro desktop onto an **iPad Air 11-inch (M4)** for a dual-monitor setup.

<img src="docs/images/hero.jpg" alt="Annex extending a Windows 11 Pro desktop onto an iPad Air 11-inch (M4) via USB-C" width="70%">

> [!IMPORTANT]
> **The iPad app is not available on the App Store.** You will need a Mac with **Xcode** to build and install it onto your iPad yourself (see Section 2 below).

## Architecture

- **`windows-host/` (Rust)**: Captures the extended display via GPU zero-copy DXGI and streams hardware-encoded HEVC (H.265) / H.264 video (automatic H.264 fallback), with asynchronous remote cursor updates.
- **`ipad-client/AnnexCore/` (Swift Package)**: Shared protocol (`AnnexWire v1`), H.264 / HEVC Annex-B parsing, display profiles, and input coordinate mapping.
- **`ipad-client/AnnexDisplay/` (iPadOS App)**: SwiftUI client with VideoToolbox decoding (H.264 / HEVC) and single-pass Metal rendering with remote cursor compositing; forwards touch, Apple Pencil, and trackpad input back to Windows.
- **`scripts/`**: Windows installer (`install.ps1`), uninstaller (`uninstall.ps1`), and Virtual Display Driver setup (`setup-vdd.ps1`).
- **`docs/protocol.md`**: `AnnexWire v1` binary protocol specification.
- **`AGENTS.md` / `docs/ai-build-guide.md`**: Step-by-step build and setup runbook for AI coding agents assisting non-technical users on Windows and macOS (`CLAUDE.md` points to them as well).

### Connection Modes
- **USB-C Wired (Default, Recommended)**: Connects automatically over USB-C via Apple Mobile Device Service (`usbmuxd`). Opens no network ports, offering the lowest latency and highest security.
- **Wi-Fi (LAN, Opt-in)**: Disabled by default; enable it from the system tray menu (or `--mode both` / `--mode wifi`). Connects over your local network via auto-discovery or manual IP, protected by mandatory **6-digit PIN authentication**.

> **Security Notice**
> - By default, `annex-host` uses **USB-C only** and opens no network ports.
> - Wi-Fi mode always requires a **PIN** (auto-generated 6-digit PIN shown in the system tray unless customized).
> - **Wi-Fi video and input streams are not encrypted (plain TCP)**. Keep Wi-Fi OFF on shared or untrusted networks (offices, cafes, hotels) and use **USB-C mode** instead.

---

### AI-Assisted Build & Setup (Recommended if you are not familiar with building apps)

If building from source feels difficult, clone this repository on **both your Windows PC and your Mac**, open the folder in an AI coding agent (Claude Code, Cursor, Antigravity, Codex, etc.), and paste the prompt below. The agent will automatically read [`AGENTS.md`](AGENTS.md) / [`CLAUDE.md`](CLAUDE.md) and [`docs/ai-build-guide.md`](docs/ai-build-guide.md) and guide you one step at a time.

```text
Read docs/ai-build-guide.md and build and set up Annex for this computer (Windows or Mac) from start to finish. Avoid technical jargon and guide me one step at a time whenever my action is required.
```

---

## 1. Windows 11 Pro Setup

### Quick Install (Recommended — One Command)
Open PowerShell on Windows 11 Pro and run:

```powershell
irm https://raw.githubusercontent.com/okmdsk/Annex/main/scripts/install.ps1 | iex
```

The installer automatically elevates to Administrator (accept the UAC prompt) and performs all steps below (safe to re-run anytime to update `annex-host.exe`):
1. Installs **Virtual Display Driver** (IddCx / Secure Boot compatible) if missing
2. Adds iPad Air 11-inch (M4) resolutions (`2360×1640@60`, `1770×1230@60`, `1180×820@60`, `1920×1200@60`) to `vdd_settings.xml` (backing up any existing file) and restarts the VDD device
3. Adds Windows Defender Firewall inbound rules (Private profile only) for TCP `9876` and UDP `9877`
4. Installs **Apple Devices** via `winget` (for USB-C wired mode) if missing and checks `Apple Mobile Device Service` (`127.0.0.1:27015`)
5. Downloads `annex-host.exe` from GitHub Releases (with SHA-256 verification) to `%LOCALAPPDATA%\Annex\annex-host.exe`
6. Creates a **Start Menu** shortcut (`Annex Display Host`, launches with `--tray`)

**Optional flags / environment variables** (when using the one-liner, set env vars before running):

| Parameter (local script) | Env var (one-liner) | Description |
|---|---|---|
| `-AutoStart` | `$env:ANNEX_AUTO_START = "1"` | Also add a Startup shortcut to launch automatically on login |
| `-LocalExe <path>` | `$env:ANNEX_LOCAL_EXE = "<path>"` | Use a local `annex-host.exe` instead of downloading from GitHub Releases |
| `-SkipVdd` | `$env:ANNEX_SKIP_VDD = "1"` | Skip Virtual Display Driver install and XML configuration |
| `-SkipAppleDevices` | `$env:ANNEX_SKIP_APPLE_DEVICES = "1"` | Skip Apple Devices install and service check |
| `-SkipFirewall` | `$env:ANNEX_SKIP_FIREWALL = "1"` | Skip adding Windows Defender Firewall rules |
| `-Lang <en\|ja>` | `$env:ANNEX_LANG = "en"` | Override installer UI language (defaults to Windows UI language) |

**After installation (manual steps):**
1. Open **Settings → System → Display**, select the virtual monitor, and set **Extend these displays**, resolution **2360 × 1640**, scale **150% or 200%**, and arrange its position.
2. Launch **Annex Display Host** from the Start Menu (it stays in the system tray).
3. Connect your iPad via USB-C (tap **Trust This Computer** on first connection) and open the Annex app.

> **Uninstall**: Run the following in PowerShell (set `$env:ANNEX_KEEP_DATA = "1"` or pass `-KeepData` to keep logs and saved settings):
> ```powershell
> irm https://raw.githubusercontent.com/okmdsk/Annex/main/scripts/uninstall.ps1 | iex
> ```
> Virtual Display Driver and Apple Devices are left installed in case other apps depend on them; remove them from **Settings → Apps** if no longer needed.

### Manual / Developer Setup (Build from Source)

#### (1) Install Virtual Display Driver (Create the 2nd Virtual Monitor)
1. Download and install the latest release from [VirtualDrivers/Virtual-Display-Driver Releases](https://github.com/VirtualDrivers/Virtual-Display-Driver/releases) (works with Secure Boot enabled).
2. Confirm that the default folder `C:\VirtualDisplayDriver` has been created.

#### (2) Run the Resolution, Firewall & USB-C Verification Script
Run the following in an elevated (Administrator) PowerShell:

```powershell
Set-ExecutionPolicy -Scope Process Bypass
.\scripts\setup-vdd.ps1
```

This script performs the following steps:
- Backs up `vdd_settings.xml` and adds iPad Air 11-inch (M4) resolutions (`2360×1640@60`, `1770×1230@60`, `1180×820@60`, `1920×1200@60`)
- Restarts the Virtual Display Driver device to apply changes immediately
- Adds inbound rules to Windows Defender Firewall (Private profile only) for TCP `9876` and UDP `9877`
- Checks whether Apple Mobile Device Service (`127.0.0.1:27015`) is running

#### (3) Windows Display Settings
Open **Settings → System → Display**, select the newly added virtual monitor, and configure:
- Multiple displays: **Extend these displays**
- Display resolution: **2360 × 1640**
- Scale: **150% or 200%** (adjust for comfortable text readability)
- Arrangement: Drag it to match your preferred cursor movement direction (e.g., to the right of your primary monitor)

#### (4) Using USB-C Wired Connection
Install **Apple Devices** from the Microsoft Store or the desktop version of **iTunes** on Windows, and ensure `Apple Mobile Device Service` is running. On first connection, tap **Trust This Computer** on your iPad.

#### (5) Build and Run `annex-host.exe`
Install Rust (MSVC toolchain) on Windows and run:

```powershell
cd windows-host
cargo build --release

# List all detected monitors
.\target\release\annex-host.exe --list-monitors

# Start (defaults to USB-C only; safest and fastest)
.\target\release\annex-host.exe

# Also enable Wi-Fi (LAN) (a 6-digit PIN is printed in the startup log)
.\target\release\annex-host.exe --mode both

# Run in system tray mode (hides console window; logs written to file)
.\target\release\annex-host.exe --tray
```

> **Automated Releases**: Pushing a `v*` tag triggers [`.github/workflows/release-windows.yml`](.github/workflows/release-windows.yml) to run tests, build `annex-host.exe` on Windows, and publish it with `annex-host.exe.sha256` to GitHub Releases.

#### System Tray GUI Controls
When `annex-host.exe` runs (even without `--tray`), an icon appears in the notification area. Click it to control the host without restarting or passing CLI flags:
- **Allow Wi-Fi Connections (LAN / PIN Auth)**: Toggle TCP `9876` / UDP `9877` listening ON/OFF (default: OFF)
- **Wi-Fi PIN: xxxxxx (Click to copy)**: Shown while Wi-Fi is ON; click to copy the PIN to the clipboard
- **Regenerate Wi-Fi PIN**: Immediately issue a new random 6-digit PIN
- **Language / 言語**: Switch the tray UI between **English** and **日本語** (persisted automatically; defaults to OS language on first run)
- **Move Windows to Primary Display / Open Log / Open Display Settings / Exit**

#### Main CLI Options

| Option | Default | Description |
|---|---|---|
| `--list-monitors` | — | Print index, resolution, and position of all detected monitors and exit |
| `--monitor <INDEX>` | Auto-select | Explicitly specify the monitor index to stream |
| `--port <PORT>` | `9876` | TCP port for Wi-Fi listening and USB-C tunneling |
| `--fps <FPS>` | `60` | Target frame rate |
| `--bitrate <MBPS>` | `25` | Target HEVC / H.264 bitrate (Mbps) |
| `--codec <auto\|h264\|hevc>` | `auto` | Video codec preference (`auto` uses hardware HEVC if supported, else H.264; falls back to H.264 on error) |
| `--mode <usb\|both\|wifi>` | `usb` | Initial listening transport (Wi-Fi can be toggled ON/OFF later from the tray) |
| `--pin <PIN>` | Auto-generated (6 digits) | Fixed PIN required for Wi-Fi connections (4+ chars; also configurable via `ANNEX_PIN`) |
| `--lang <en\|ja>` | Saved / OS language | System tray UI language (also configurable via `ANNEX_LANG`) |
| `--no-input` | Disabled | Disable forwarding touch/mouse input from the iPad |
| `--tray` | Disabled | Hide the console window and run in the system tray (logs written to file) |

#### Removing Firewall Rules Manually
If you only need to remove the inbound rules added by `setup-vdd.ps1` / `install.ps1`, run the following in an elevated PowerShell:

```powershell
Remove-NetFirewallRule -DisplayName "Annex Display Host (TCP)", "Annex Display Host Discovery (UDP)"
```

---

## 2. Mac / iPad Air 11-inch (M4) Setup

1. Install **Xcode** from the Mac App Store.
2. Open `ipad-client/AnnexDisplay.xcodeproj` in Xcode.
3. In project settings → `AnnexDisplay` target → **Signing & Capabilities**, select your **Team** (change `PRODUCT_BUNDLE_IDENTIFIER` to a unique name if needed).
4. Connect your iPad Air 11-inch (M4) to your Mac, then build and run (`Cmd+R`).
5. On first launch, tap **Allow** for the iPad's **Local Network** permission prompt.
6. **If using Wi-Fi**: Turn on **Allow Wi-Fi Connections (LAN / PIN Auth)** in the Windows system tray menu (or start with `--mode both` / `--mode wifi`), enter the displayed PIN in the **Wi-Fi Connection PIN** field in the iPad app, and then select your host to connect (no PIN is needed for USB-C wired connections).
7. **Language switching**: Tap **EN | 日本語** in the top-right toolbar (or the language pill inside the expanded floating HUD) to switch immediately between English and Japanese (persisted automatically; defaults to the iPad system language on first launch).

> **Tip**: You can run the `AnnexCore` unit tests directly on macOS:
> ```bash
> swift test --package-path ipad-client/AnnexCore
> ```

---

## 3. Controls

| Gesture (on iPad screen) | Windows Action |
|---|---|
| 1-finger tap / drag (including Apple Pencil) | Mouse move / left-click / drag |
| 2-finger tap | Right-click |
| 2-finger drag | Vertical & horizontal wheel scroll |
| Trackpad / Apple Pencil hover | Mouse cursor move |

Tap the small pill button in the top-right corner to open the **HUD**, providing:
- Connection mode badge (`USB-C` / `Wi-Fi`)
- Current resolution, active codec (`HEVC` / `H.264`), FPS, and RTT (round-trip latency in ms)
- Request keyframe (if video becomes corrupted)
- Toggle touch input ON/OFF
- Switch language (`EN` / `日本語`)
- Disconnect

---

## 4. Troubleshooting

### `2360×1640` is not available for the virtual display
- Re-run `scripts\setup-vdd.ps1` as Administrator.
- If the resolution still does not appear, open **Device Manager → Display adapters**, disable **Virtual Display Driver**, and then re-enable it.

### Connecting via USB-C does not automatically show the screen
- On Windows, verify that `Get-Service "Apple Mobile Device Service"` reports `Running`.
- Verify that `Test-NetConnection 127.0.0.1 -Port 27015` returns `TcpTestSucceeded : True`.
- On the iPad, open the Annex app and confirm that the lobby screen shows a green dot with **USB-C Wired Ready (Fastest)**.

### Host is not auto-discovered or cannot connect over Wi-Fi
- Confirm that **Allow Wi-Fi Connections** is ON in the Windows system tray (or that the host was started with `--mode both` / `--mode wifi`), and that the displayed PIN was entered accurately on the iPad.
- Make sure both Windows and the iPad are on the same local network (an SSID that allows device-to-device communication, not guest Wi-Fi).
- Confirm that the Windows network profile is set to **Private**.
- Even if auto-discovery fails, you can connect by entering the Windows PC's IPv4 address (check with `ipconfig`) in the **Manual Connect** field on the iPad.

---

## 5. License & Disclaimer

- This project is released under the **MIT License**. See [LICENSE](LICENSE) for details.
- This is an unofficial personal project and is not affiliated with Microsoft Corporation or Apple Inc.
- `Windows` / `Windows 11`, `iPad` / `iPad Air` / `Apple Pencil` / `Liquid Retina` / `Apple Devices` / `iTunes`, and other product names are trademarks or registered trademarks of their respective owners.
- USB-C connection mode relies on the local communication behavior of Apple Mobile Device Service (`usbmuxd`), which may stop working after future OS or companion app updates.

---

<a id="japanese"></a>
# Annex — Windows 11 Pro → iPad Air 11-inch (M4) 超低遅延拡張ディスプレイ

Windows 11 Pro の画面を **iPad Air 11-inch (M4)** へ拡張して 2 画面で使うための超低遅延ディスプレイ出力システムです。

> [!IMPORTANT]
> **iPad 側アプリは App Store で配布されているアプリではありません。** 利用するには、Mac 上の **Xcode** でご自身でビルドし、iPad へインストールする必要があります（手順は下記「2. Mac / iPad Air 11-inch (M4) 側セットアップ」を参照）。

## 全体構成

- **`windows-host/`（Rust）**: GPU ゼロコピーの DXGI で仮想ディスプレイを取得し、ハードウェアエンコードした HEVC (H.265) / H.264 映像（自動で H.264 フォールバック）および非同期のリモートカーソル情報を配信します。
- **`ipad-client/AnnexCore/`（Swift Package）**: 共通プロトコル（`AnnexWire v1`）、H.264 / HEVC Annex-B 解析、解像度プロファイル、入力座標変換を担当します。
- **`ipad-client/AnnexDisplay/`（iPadOS アプリ）**: SwiftUI + VideoToolbox デコード（H.264 / HEVC）+ 単一パス Metal 描画（リモートカーソル合成対応）のクライアント。タッチ・Apple Pencil・トラックパッド入力を Windows へ転送します。
- **`scripts/`**: Windows インストーラー（`install.ps1`）、アンインストーラー（`uninstall.ps1`）、Virtual Display Driver 設定スクリプト（`setup-vdd.ps1`）。
- **`docs/protocol.md`**: `AnnexWire v1` バイナリプロトコル仕様。
- **`AGENTS.md` / `docs/ai-build-guide.md`**: 技術に詳しくない方向けの Windows / Mac 両対応 AI エージェント向けビルド＆セットアップ手順書（`CLAUDE.md` からも参照されます）。

### 接続方式
- **USB-C 有線（既定・推奨）**: Apple Mobile Device Service（`usbmuxd`）経由で自動接続。ネットワークポートを開かず、最も安全で低遅延です。
- **Wi-Fi (LAN・オプトイン)**: 既定では無効。システムトレイメニュー（または `--mode both` / `--mode wifi`）から有効化でき、同一 LAN 上で自動検出または IP 手動入力により接続します（**6 桁 PIN 認証**必須）。

> **セキュリティ上の注意**
> - 既定では **USB-C のみ待機** し、ネットワークポートを開きません。
> - Wi-Fi 接続時は **PIN 認証が必須** です（未指定時は 6 桁のランダム PIN を自動生成し、システムトレイに表示）。
> - **Wi-Fi 通信の映像・入力データは暗号化されていません（平文 TCP）**。職場・カフェ・ホテルなどの共有／信頼できないネットワークでは Wi-Fi を OFF のままにし、**USB-C 有線モード**を使用してください。

---

### AI エージェントにおまかせビルド（ビルドに詳しくない方向け）

ソースからのビルドや環境構築が難しい場合は、**Windows パソコンと Mac の両方**でこのリポジトリをクローンし、AI コーディングエージェント（Claude Code / Cursor / Antigravity / Codex など）でフォルダを開いて、次の文章をそのまま貼り付けてください。エージェントが [`AGENTS.md`](AGENTS.md) / [`CLAUDE.md`](CLAUDE.md) と [`docs/ai-build-guide.md`](docs/ai-build-guide.md) を読み込み、必要な操作だけを 1 つずつ案内しながら進めてくれます。

```text
docs/ai-build-guide.md を読んで、このパソコン（Windows / Mac）向けに Annex のビルドとセットアップを最初から最後まで進めてください。私が操作する必要がある場面だけ、専門用語を使わずに 1 つずつ案内してください。
```

---

## 1. Windows 11 Pro 側セットアップ

### クイックインストール（推奨・1 コマンド）
Windows 11 Pro で PowerShell を開き、次の 1 行を実行します。

```powershell
irm https://raw.githubusercontent.com/okmdsk/Annex/main/scripts/install.ps1 | iex
```

自動で管理者権限へ昇格（UAC ダイアログを承認）し、以下をまとめて実行します（再実行すれば `annex-host.exe` を最新版へ更新できます）。
1. **Virtual Display Driver**（IddCx / Secure Boot 対応）を自動導入（未導入時のみ）
2. `vdd_settings.xml` をバックアップして iPad Air 11-inch (M4) 用解像度（`2360×1640@60`, `1770×1230@60`, `1180×820@60`, `1920×1200@60`）を追加し、VDD デバイスを再起動
3. Windows Defender Firewall（Private プロファイルのみ）に TCP `9876` / UDP `9877` の受信ルールを追加
4. `winget` で **Apple Devices** を自動導入（USB-C 有線モード用、未導入時のみ）し、`Apple Mobile Device Service` (`127.0.0.1:27015`) を確認
5. GitHub Releases から `annex-host.exe` をダウンロード（SHA-256 検証付き）し、`%LOCALAPPDATA%\Annex\annex-host.exe` へ配置
6. スタートメニューに **Annex Display Host** ショートカット（`--tray` 起動）を作成

**主なオプション / 環境変数**（ワンライナー実行時は事前に環境変数を指定します）:

| 引数（ローカル実行時） | 環境変数（ワンライナー時） | 説明 |
|---|---|---|
| `-AutoStart` | `$env:ANNEX_AUTO_START = "1"` | スタートアップにも登録してログイン時に自動起動 |
| `-LocalExe <path>` | `$env:ANNEX_LOCAL_EXE = "<path>"` | GitHub Releases ではなくローカルの `annex-host.exe` を配置 |
| `-SkipVdd` | `$env:ANNEX_SKIP_VDD = "1"` | Virtual Display Driver の導入・設定をスキップ |
| `-SkipAppleDevices` | `$env:ANNEX_SKIP_APPLE_DEVICES = "1"` | Apple Devices の導入・確認をスキップ |
| `-SkipFirewall` | `$env:ANNEX_SKIP_FIREWALL = "1"` | Firewall ルールの追加をスキップ |
| `-Lang <en\|ja>` | `$env:ANNEX_LANG = "en"` | インストーラーの表示言語を指定（既定は OS 言語） |

**インストール後の手動手順:**
1. Windows の **設定 → システム → ディスプレイ** で仮想モニターを選択し、**表示画面を拡張する**・解像度 **2360 × 1640**・拡大/縮小 **150% または 200%**・画面配置を設定します。
2. スタートメニューから **Annex Display Host** を起動します（システムトレイに常駐します）。
3. iPad を USB-C ケーブルで接続し（初回は「このコンピュータを信頼」をタップ）、iPad の Annex アプリを開きます。

> **アンインストール**: PowerShell で次を実行します（ログ・設定を残す場合は `$env:ANNEX_KEEP_DATA = "1"` または `-KeepData`）。
> ```powershell
> irm https://raw.githubusercontent.com/okmdsk/Annex/main/scripts/uninstall.ps1 | iex
> ```
> 他アプリが利用している可能性があるため、Virtual Display Driver と Apple Devices は残されます。不要な場合は **設定 → アプリ** から削除してください。

### 手動 / 開発者向けセットアップ（ソースからビルド）

#### (1) Virtual Display Driver の導入（2 画面目の仮想モニターを作成）
1. [VirtualDrivers/Virtual-Display-Driver Releases](https://github.com/VirtualDrivers/Virtual-Display-Driver/releases) から最新版をダウンロードしてインストールします（Secure Boot 有効のまま導入できます）。
2. 既定のフォルダ `C:\VirtualDisplayDriver` が作成されたことを確認します。

#### (2) 解像度・ファイアウォール・USB-C 確認スクリプトを実行
管理者権限の PowerShell で次を実行します。

```powershell
Set-ExecutionPolicy -Scope Process Bypass
.\scripts\setup-vdd.ps1
```

これにより以下が行われます。
- `vdd_settings.xml` をバックアップし、iPad Air 11-inch (M4) 用解像度（`2360×1640@60`, `1770×1230@60`, `1180×820@60`, `1920×1200@60`）を追加
- Virtual Display Driver デバイスを再起動して即時反映
- Windows Defender Firewall（Private プロファイルのみ）に TCP `9876` / UDP `9877` の受信ルールを追加
- Apple Mobile Device Service (`127.0.0.1:27015`) の稼働チェック

#### (3) Windows ディスプレイ設定
Windows の **設定 → システム → ディスプレイ** で追加された仮想モニターを選択し、次のように設定します。
- マルチディスプレイ: **表示画面を拡張する**
- 解像度: **2360 × 1640**
- 拡大/縮小: **150% または 200%**（文字の見やすさに応じて調整）
- 配置: 普段のマウス移動方向に合う位置（例: メイン画面の右側）にドラッグ

#### (4) USB-C 有線接続を使う場合
Windows に **Microsoft Store 版「Apple Devices」** または **デスクトップ版 iTunes** をインストールし、`Apple Mobile Device Service` が起動している状態にしてください。初回接続時は iPad 画面で「このコンピュータを信頼」をタップします。

#### (5) `annex-host.exe` のビルドと起動
Windows に Rust（MSVC ツールチェーン）をインストールし、以下を実行します。

```powershell
cd windows-host
cargo build --release

# 認識しているモニター一覧を確認
.\target\release\annex-host.exe --list-monitors

# 起動（既定は USB-C のみ待機。安全・最速）
.\target\release\annex-host.exe

# Wi-Fi (LAN) も使う場合（起動ログに 6 桁 PIN が表示されます）
.\target\release\annex-host.exe --mode both

# システムトレイ常駐モード（コンソール非表示・ダブルクリック運用向け）
.\target\release\annex-host.exe --tray
```

> **自動リリース**: `v*` タグを push すると [`.github/workflows/release-windows.yml`](.github/workflows/release-windows.yml) が Windows 上でテストとビルドを行い、`annex-host.exe` と `annex-host.exe.sha256` を GitHub Releases に公開します。

#### システムトレイ GUI 操作
`annex-host.exe` を起動すると（`--tray` なしでも）通知領域にアイコンが表示されます。アイコンをクリックすると、再起動や CLI 引数なしで以下を操作できます。
- **Wi-Fi 接続を許可 (LAN / PIN 認証)**: TCP `9876` / UDP `9877` の待受を ON / OFF 切替（既定 OFF）
- **Wi-Fi PIN: xxxxxx (クリックでコピー)**: Wi-Fi ON 時に表示。クリックで PIN をクリップボードへコピー
- **Wi-Fi PIN を再生成**: 6 桁のランダム PIN を即時再発行
- **Language / 言語**: トレイ UI の表示言語を **English** / **日本語** で切替（設定は自動保存。初回は OS 言語に従います）
- **ウィンドウをメイン画面に戻す / ログを開く / ディスプレイ設定を開く / 終了**

#### 主な CLI オプション

| オプション | 既定値 | 説明 |
|---|---|---|
| `--list-monitors` | — | 検出された全モニターの番号・解像度・位置を表示して終了 |
| `--monitor <INDEX>` | 自動選択 | 配信するモニター番号を明示指定 |
| `--port <PORT>` | `9876` | Wi-Fi 待機および USB-C トンネルの TCP ポート |
| `--fps <FPS>` | `60` | 目標フレームレート |
| `--bitrate <MBPS>` | `25` | HEVC / H.264 目標ビットレート（Mbps） |
| `--codec <auto\|h264\|hevc>` | `auto` | 映像コーデック優先設定（`auto` はハードウェア HEVC 対応時に使用し、未対応・エラー時は自動で H.264 へフォールバック） |
| `--mode <usb\|both\|wifi>` | `usb` | 起動時の待受トランスポート（トレイから後から Wi-Fi を ON/OFF 可能） |
| `--pin <PIN>` | 自動生成（6桁） | Wi-Fi 接続時に要求する固定 PIN（4文字以上。環境変数 `ANNEX_PIN` でも指定可） |
| `--lang <en\|ja>` | 保存値 / OS 言語 | システムトレイ UI の表示言語（環境変数 `ANNEX_LANG` でも指定可） |
| `--no-input` | 無効 | iPad からのタッチ/マウス入力転送を無効化 |
| `--tray` | 無効 | コンソールウィンドウを非表示にしてシステムトレイ常駐で起動（ログはファイル出力） |

#### ファイアウォールルールのみ手動で削除する場合
`setup-vdd.ps1` / `install.ps1` が追加した受信ルールのみを削除する場合は、管理者権限の PowerShell で次を実行します。

```powershell
Remove-NetFirewallRule -DisplayName "Annex Display Host (TCP)", "Annex Display Host Discovery (UDP)"
```

---

## 2. Mac / iPad Air 11-inch (M4) 側セットアップ

1. Mac に App Store から **Xcode** をインストールします。
2. `ipad-client/AnnexDisplay.xcodeproj` を Xcode で開きます。
3. プロジェクト設定 → `AnnexDisplay` ターゲット → **Signing & Capabilities** でご自身の **Team** を選択します（必要に応じて `PRODUCT_BUNDLE_IDENTIFIER` を固有の名前に変更）。
4. iPad Air 11-inch (M4) を Mac に接続してビルド・実行（Cmd+R）します。
5. 初回起動時は、iPad の **ローカルネットワークアクセス許可** を「許可」してください。
6. **Wi-Fi 接続を使う場合**: Windows 側のシステムトレイメニューで **「Wi-Fi 接続を許可 (LAN / PIN 認証)」** を ON にし（または `--mode both` / `--mode wifi` で起動）、表示された PIN を iPad アプリの **「Wi-Fi 接続用 PIN」** 欄に入力してからホストを選択して接続します（USB-C 有線接続では PIN 不要）。
7. **表示言語の切り替え**: 画面右上のツールバー（または接続中の HUD 内）にある **EN | 日本語** ボタンからいつでも英語・日本語を切り替えられます（設定は自動保存。初回起動時は iPad のシステム言語に従います）。

> **ヒント**: `AnnexCore` の単体テストは Mac 上で直接実行できます。
> ```bash
> swift test --package-path ipad-client/AnnexCore
> ```

---

## 3. 操作方法

| 操作（iPad 画面上） | Windows 側の動作 |
|---|---|
| 1 本指タップ / ドラッグ（Apple Pencil 含む） | マウス移動・左クリック / ドラッグ |
| 2 本指タップ | 右クリック |
| 2 本指ドラッグ | 縦・横ホイールスクロール |
| トラックパッド / Apple Pencil ホバー | マウスカーソル移動 |

画面右上の小さなピル型ボタンをタップすると **HUD** が開き、以下の情報と操作にアクセスできます。
- 接続方式バッジ（`USB-C` / `Wi-Fi`）
- 現在の解像度・使用コーデック（`HEVC` / `H.264`）・FPS・RTT（往復遅延 ms）
- キーフレーム再要求（映像乱れ時）
- タッチ入力の ON/OFF 切替
- 表示言語の切替（`EN` / `日本語`）
- 切断

---

## 4. トラブルシューティング

### 仮想ディスプレイで `2360×1640` が選べない
- `scripts\setup-vdd.ps1` を管理者権限で再実行してください。
- 反映されない場合は **デバイスマネージャー → ディスプレイアダプター** から Virtual Display Driver を一度「デバイスを無効にする」→「デバイスを有効にする」と操作してください。

### USB-C でつないでも自動で画面が出ない
- Windows 側で `Get-Service "Apple Mobile Device Service"` が `Running` か確認してください。
- `Test-NetConnection 127.0.0.1 -Port 27015` が `TcpTestSucceeded : True` になることを確認してください。
- iPad で Annex アプリを開き、接続待機画面に **「USB-C 有線待機中 (最速モード)」** と緑ドットが表示されていることを確認してください。

### Wi-Fi でホストが自動検出されない / 接続できない
- Windows 側のシステムトレイで **「Wi-Fi 接続を許可」** が ON になっていること（または `--mode both` / `--mode wifi` で起動していること）、および表示された PIN を iPad 側へ正確に入力していることを確認してください。
- Windows と iPad が同じローカルネットワーク（ゲスト Wi-Fi でなく端末間通信が許可された SSID）に接続されているか確認してください。
- Windows のネットワークプロファイルが **プライベート** になっていることを確認してください。
- 自動検出されない場合でも、iPad の **手動接続** 欄に Windows の IPv4 アドレス（`ipconfig` で確認）を入力すれば接続できます。

---

## 5. ライセンス・免責事項

- 本プロジェクトは **MIT License** のもとで公開されています。詳細は [LICENSE](LICENSE) をご覧ください。
- 本プロジェクトは非公式の個人開発プロジェクトであり、Microsoft Corporation および Apple Inc. とは一切関係ありません。
- `Windows` / `Windows 11`、`iPad` / `iPad Air` / `Apple Pencil` / `Liquid Retina` / `Apple Devices` / `iTunes` などの名称は各社の商標または登録商標です。
- USB-C 接続モードは Apple Mobile Device Service（`usbmuxd`）のローカル通信仕様に依存しているため、将来の OS や関連アプリの更新により動作しなくなる場合があります。
