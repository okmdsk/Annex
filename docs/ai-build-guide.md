# Annex AI エージェント向けビルド＆セットアップガイド

このドキュメントは、プログラミングやビルドに詳しくない方が、**GitHub からクローンした Annex を AI コーディングエージェントにおまかせして Windows / Mac 両方でビルド・セットアップする**ための手順書（Runbook）です。

> [!IMPORTANT]
> **Annex は Windows と Mac の両方でそれぞれのアプリをビルド・導入する必要があります。**
> - **Windows 11 Pro パソコン**: 画面を送信するホストアプリ `windows-host`（`annex-host.exe`）をビルド・インストールします。
> - **Mac**: 画面を受信する iPad アプリ `ipad-client`（`AnnexDisplay.app`）をビルドし、接続した iPad へインストールします（iPad アプリは App Store で配布されていません）。

---

## Quick Start for Users（ユーザー向け：AI エージェントへの頼み方）

### 日本語
1. GitHub からこのリポジトリ（`Annex`）を **Windows パソコン** と **Mac** のそれぞれにクローン（または ZIP ダウンロード＆展開）します。
2. AI コーディングエージェント（Claude Code / Cursor / Antigravity / Codex など）で `Annex` フォルダを開きます。
3. 次の文章をそのままコピーしてエージェントに送信してください。

```text
docs/ai-build-guide.md を読んで、このパソコン（Windows / Mac）向けに Annex のビルドとセットアップを最初から最後まで進めてください。私が操作する必要がある場面だけ、専門用語を使わずに 1 つずつ案内してください。
```

### English
1. Clone (or download & unzip) this repository (`Annex`) on both your **Windows PC** and your **Mac**.
2. Open the `Annex` folder in an AI coding agent (Claude Code, Cursor, Antigravity, Codex, etc.).
3. Copy and paste the prompt below into the chat:

```text
Read docs/ai-build-guide.md and build and set up Annex for this computer (Windows or Mac) from start to finish. Avoid technical jargon and guide me one step at a time whenever my action is required.
```

> **Note**: 対応する AI エージェントはリポジトリ直下の `AGENTS.md`（Claude Code では `CLAUDE.md`）を自動で読み込み、この手順書に従って作業します。

---

## 0. Rules for AI Agents（エージェントの行動原則）

以下のルールを厳守してユーザーを支援してください。

1. **最初に実行中の OS を確認する**
   - Windows 上では **Section 1（`windows-host`）** のみ、macOS 上では **Section 2（`ipad-client`）** のみを実施します。
   - **macOS で Windows 用バイナリをクロスビルドしようとしたり、Windows で iPad アプリをビルドしようとしたりしないでください。** ユーザーが別の OS 向けの作業を求めた場合は、「Windows 用は Windows パソコンで、iPad 用は Mac で実行する必要がある」ことを平易な言葉で案内してください。
2. **ユーザーの言語に合わせ、専門用語を避ける**
   - ユーザーが日本語なら日本語、英語なら英語で返答します。
   - 「ツールチェーン」「プロビジョニング」「デベロッパ署名」「Elevation」などの専門用語は使わず、「ビルドに必要な部品」「Windows の許可画面」「Apple アカウントの確認」「iPad を信頼する操作」のように日常語で説明します。
3. **ユーザーへの手動操作のお願いは「1 回に 1 つだけ」にする**
   - 複数の操作を一度に列挙せず、1 つの操作（例: UAC で「はい」を押す、iPad をケーブルでつなぐ、ディスプレイ設定を変更する）が完了してから次を案内します。
4. **リポジトリ内の Xcode プロジェクト設定を書き換えない**
   - macOS の CLI ビルドでは、`ipad-client/AnnexDisplay.xcodeproj/project.pbxproj` にユーザー個人の `DEVELOPMENT_TEAM` や `PRODUCT_BUNDLE_IDENTIFIER` を直接書き込まず、**必ず `xcodebuild` のコマンドライン引数として上書き渡し**してください（`git status` をクリーンに保つため）。
5. **Wi-Fi モードを自動で有効にしない**
   - Windows の既定モードは **USB-C 有線のみ（`--mode usb`）** です。ユーザーから明示的に要望がない限り、Wi-Fi モード（`--mode both` / `--mode wifi`）は有効にしないでください（Wi-Fi は平文 TCP で動作するため）。
6. **管理者権限やシステムソフトの導入前にひとこと説明する**
   - Windows の管理者権限確認（UAC）や macOS の `sudo`、大容量ツールのインストール（Visual Studio Build Tools / Xcode など）を行う前には、**何のために入れるか・どのくらい時間がかかるか**を簡潔に伝えて了承を取ってから実行します。

---

## 1. Windows 11 Pro — Build & Setup (`windows-host`)

### Step W1: Environment Check（環境確認）

PowerShell で現在の OS・アーキテクチャ・必要ツールの有無を確認します。

```powershell
[Environment]::Is64BitOperatingSystem
$env:PROCESSOR_ARCHITECTURE
Get-Command winget -ErrorAction SilentlyContinue
cargo --version
rustc --version
& "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
```

- **ARM64 の場合の注意**: `$env:PROCESSOR_ARCHITECTURE` が `ARM64` の場合、`scripts/install.ps1` の Virtual Display Driver 自動取得は `arm64` アセットを除外する仕様になっています。ユーザーにその旨を伝え、必要に応じて手動導入を案内してください。
- `vswhere.exe` が見つからない、または出力が空の場合は Visual Studio C++ Build Tools が未導入です。

### Step W2: Install Missing Prerequisites（不足ツールの導入）

不足している項目のみ、ユーザーに簡潔な説明（数分かかること・Windows の許可画面が出ること）をしてから導入します。

#### (a) Visual Studio C++ Build Tools がない場合
```powershell
winget install --id Microsoft.VisualStudio.2022.BuildTools -e --override "--quiet --wait --norestart --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended" --accept-package-agreements --accept-source-agreements
```
- 導入に失敗する場合や `winget` がない場合は、ユーザーに次のページから **Build Tools for Visual Studio 2022** をダウンロードし、「**C++ によるデスクトップ開発**」にチェックを入れてインストールするよう案内します:
  https://visualstudio.microsoft.com/downloads/#build-tools-for-visual-studio-2022

#### (b) Rust (`cargo` / `rustc`) がない場合
```powershell
winget install --id Rustlang.Rustup -e --accept-package-agreements --accept-source-agreements
```
インストール後、現在の PowerShell セッションに `PATH` を反映し、MSVC ツールチェーンを既定に設定して確認します。
```powershell
$env:Path = [Environment]::GetEnvironmentVariable("Path","Machine") + ";" + [Environment]::GetEnvironmentVariable("Path","User")
if (-not (Get-Command cargo -ErrorAction SilentlyContinue) -and (Test-Path "$env:USERPROFILE\.cargo\bin\cargo.exe")) {
    $env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
}
rustup default stable-x86_64-pc-windows-msvc
cargo --version
```
- `winget` が使えない場合は、https://rustup.rs/ から `rustup-init.exe` をダウンロードして実行するよう案内します。

### Step W3: Test & Release Build（テストとリリースビルド）

リポジトリルートでユニットテストとリリースビルドを実行します。

```powershell
cargo test --manifest-path windows-host/Cargo.toml
cargo build --release --manifest-path windows-host/Cargo.toml
```

ビルド成果物が生成されたことを確認します。

```powershell
Test-Path .\windows-host\target\release\annex-host.exe
```

### Step W4: Install Binary + Virtual Display Driver + Firewall + Apple Devices

実行前にユーザーへ次の 2 点を確認・案内してください。
1. **Windows 起動時に Annex を自動起動するか**（希望する場合のみ `-AutoStart` を付けます）。
2. **「このあと Windows の管理者許可画面（UAC）が出るので、『はい』を押してください」**と事前案内します。

リポジトリ付属のインストーラーを、ローカルでビルドした実行ファイル付きで実行します。

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\install.ps1 -LocalExe .\windows-host\target\release\annex-host.exe
```
（自動起動を希望された場合は末尾に `-AutoStart` を追加します。）

> [!WARNING]
> **重要な注意点（別ウィンドウでの停止）**
> 通常の（管理者権限ではない）シェルから `scripts/install.ps1` を実行すると、スクリプトは**新しい管理者用 PowerShell ウィンドウ**を自動で開いて（`-ElevatedChild`）処理を進めます。そして最後に **`Press Enter to exit`（Enter キーを押して終了）** で一時停止します。
> エージェントがコマンド終了を待ったまま固まって見える場合があるため、ユーザーへ次の内容を伝えてください:
> - 「新しく開いた青い/黒いウィンドウで処理が終わって『Installation Complete / インストール完了』と表示されたら、そのウィンドウで **Enter キー** を押して閉じてください。」

`scripts/install.ps1` が自動で行う内容:
1. Virtual Display Driver（IddCx / Secure Boot 対応）の導入（未導入時）
2. `vdd_settings.xml` への iPad Air 11-inch (M4) 解像度追加（`2360×1640@60`, `1770×1230@60`, `1180×820@60`, `1920×1200@60`）と VDD デバイス再起動
3. Windows Defender Firewall（Private プロファイルのみ）の受信ルール追加（TCP `9876` / UDP `9877`）
4. `winget` での **Apple Devices** 導入（未導入時）と `Apple Mobile Device Service` (`127.0.0.1:27015`) 応答チェック
5. ビルド済み `annex-host.exe` を `%LOCALAPPDATA%\Annex\annex-host.exe` へ配置
6. スタートメニューへの **Annex Display Host** ショートカット登録（`--tray` 起動、`-AutoStart` 指定時はスタートアップにも登録）

### Step W5: Verification & Display Configuration（動作確認と画面設定）

インストール完了後、仮想ディスプレイが認識されているか確認します。

```powershell
& "$env:LOCALAPPDATA\Annex\annex-host.exe" --list-monitors
```

次に、Windows のディスプレイ設定画面を直接開きます。

```powershell
Start-Process ms-settings:display
```

ユーザーに次の設定を平易な言葉で **1 つずつ** 案内します:
1. 追加された仮想モニター（iPad 用の画面）を選び、マルチディスプレイを **「表示画面を拡張する」（Extend these displays）** にする
2. 解像度を **2360 × 1640**、拡大/縮小を **150% または 200%**（文字の見やすい方）にする
3. 画面配置を好みの方向（例: メイン画面の右側）にドラッグして合わせる
4. スタートメニューから **Annex Display Host** を起動する（右下の通知領域にアイコンが出ます）
5. Mac 側の作業が終わったら、iPad と Windows を USB-C ケーブルでつなぎ（初回は iPad 画面で **「このコンピュータを信頼」** をタップ）、iPad の **Annex** アプリを開く

---

## 2. macOS — Build & Install iPad App (`ipad-client`)

作業を始める前に、次の 2 点をユーザーへわかりやすく伝えてください。
- iPad アプリは App Store にないため、この Mac でビルドして iPad に直接入れます。
- **無料の Apple アカウント**でもインストールできますが、無料アカウントで入れたアプリは **7 日間で期限が切れます**（期限が切れたら、iPad を Mac につないでまた AI エージェントに「入れ直して」と頼めば約 1 分で更新できます）。

### Step M1: Environment Check（環境確認）

```bash
xcode-select -p
xcodebuild -version
xcodebuild -showsdks
```

状態に応じて以下の復旧を行います（`sudo` を使う前にユーザーへ理由を説明すること）:
- **`xcode-select -p` が `/Library/Developer/CommandLineTools` になっている**（かつ `/Applications/Xcode.app` が存在する）:
  ```bash
  sudo xcode-select -s /Applications/Xcode.app/Contents/Developer
  ```
- **`/Applications/Xcode.app` が存在しない**:
  App Store から **Xcode** をインストールして 1 回起動し、初期設定（iOS サポートのダウンロードを含む）を済ませるようユーザーに案内します。完了までここで待機します。
- **Xcode のライセンス未同意エラーが出る**:
  ```bash
  sudo xcodebuild -license accept
  ```
- **`xcodebuild -showsdks` に `iphoneos*` が含まれない**:
  ```bash
  xcodebuild -downloadPlatform iOS
  ```
  （失敗する場合は、ユーザーに Xcode の **Settings → Components → iOS** から iOS プラットフォームを追加するよう案内します。）

### Step M2: Core Package Sanity Check（共通部品の動作確認）

Swift 環境と共通プロトコル部分のテストを実行します。

```bash
swift test --package-path ipad-client/AnnexCore
```

### Step M3: Connect & Prepare iPad（iPad の接続と準備）

ユーザーに **1 つずつ** 案内します:
1. iPad を **USB-C ケーブルで Mac に接続**し、**iPad のロックを解除**してください。
2. iPad 画面に「**このコンピュータを信頼しますか？**」と出たら **「信頼」** をタップし、パスコードを入力してください。
3. iPad の **設定 → プライバシーとセキュリティ → デベロッパモード** をオンにし、画面の案内に従って iPad を再起動してください。
   - ※「デベロッパモード」の項目が見当たらない場合は、iPad をつないだ状態で Xcode を一度開く（`open -a Xcode`）と表示されます。

接続できたら、iPad の **ハードウェア UDID** を検出します。

```bash
xcrun devicectl list devices --json-output -
xcrun xctrace list devices
```

> [!WARNING]
> **重要な注意点（UUID とハードウェア UDID の混同）**
> `devicectl` の既定出力や JSON の `identifier` にある **36 文字の CoreDevice UUID** を `xcodebuild -destination "id=..."` に渡すと失敗する場合があります。
> - `xcodebuild -destination "id=<IPAD_UDID>"` には、**ハードウェア UDID**（`devicectl --json-output -` の `hardwareProperties.udid`、または `xcrun xctrace list devices` の括弧内の ID）を使用してください。
> - `xcrun devicectl device install app --device "<IPAD_UDID>"` も同じハードウェア UDID を受け付けます。

### Step M4: Signing Setup（署名用チーム ID と固有 ID の準備）

すでに Mac に Apple Development 証明書 / アカウントが設定されているか確認します。

```bash
security find-identity -v -p codesigning
defaults read com.apple.dt.Xcode IDEProvisioningTeams 2>/dev/null
defaults read com.apple.dt.Xcode IDEProvisioningTeamByIdentifier 2>/dev/null
```

- `Apple Development: ... (<TEAM_ID>)` や `IDEProvisioningTeams` から **10 文字の Team ID** を取得します。
- 見つからない場合は、Xcode を開いてユーザーに案内します:
  ```bash
  open -a Xcode
  ```
  - 「Xcode の左上のメニューバーから **Xcode → 設定（Settings）→ アカウント（Accounts）** を開き、左下の **＋** ボタン → **Apple Account** を選んで、ご自身の Apple ID でサインインしてください。」
- **`PRODUCT_BUNDLE_IDENTIFIER` を一意な値に決める**:
  既定値 `com.annex.display` は他の Apple アカウントと衝突して登録に失敗することがあります。**必ず固有の名前**（例: `com.annex.display.<小文字のteam_id>`）を決めてください。
- **重要**: `ipad-client/AnnexDisplay.xcodeproj/project.pbxproj` は直接編集しないでください。次のコマンドライン引数で渡します。

### Step M5: Build & Install onto iPad（ビルド＆インストール）

#### Route A（推奨・コマンドラインでの自動ビルド＆インストール）

`ipad-client/build` は `.gitignore` 済みのため、リポジトリを汚さずにビルドできます。

```bash
xcodebuild \
  -project ipad-client/AnnexDisplay.xcodeproj \
  -scheme AnnexDisplay \
  -configuration Release \
  -destination "id=<IPAD_UDID>" \
  -derivedDataPath ipad-client/build \
  -allowProvisioningUpdates \
  DEVELOPMENT_TEAM="<TEAM_ID>" \
  PRODUCT_BUNDLE_IDENTIFIER="<UNIQUE_BUNDLE_ID>" \
  build
```

成功したら、iPad へインストールします。

```bash
xcrun devicectl device install app \
  --device "<IPAD_UDID>" \
  ipad-client/build/Build/Products/Release-iphoneos/AnnexDisplay.app
```

（任意）起動を試みます。無料アカウントの初回インストール直後は「デベロッパの信頼」前のため失敗することがありますが、異常ではありません。

```bash
xcrun devicectl device process launch \
  --device "<IPAD_UDID>" \
  "<UNIQUE_BUNDLE_ID>"
```

#### Route B（Xcode 画面からのフォールバック）

`-allowProvisioningUpdates` が Xcode のセッション認証や無料アカウントのプロファイル作成で失敗する場合は、無理に再試行せず Xcode GUI へ切り替えます。

```bash
open ipad-client/AnnexDisplay.xcodeproj
```

ユーザーに次の 4 ステップを **1 つずつ** 案内します:
1. 左上の一覧で青いアイコンの **`AnnexDisplay`** をクリック → 中央の **`AnnexDisplay`** ターゲット → **Signing & Capabilities** タブを開く。
2. **Team** で自分の Apple Account を選び、**Bundle Identifier** の `com.annex.display` を固有の名前（例: `com.annex.display.<自分の名前>`）に変更する。
3. 上部バーの実行先メニューで、接続中の **iPad** を選ぶ。
4. 左上の **▶︎（Run）ボタン** を押す（または `Cmd + R`）。

> **補足**: Route B では Xcode が `ipad-client/AnnexDisplay.xcodeproj/project.pbxproj` を自動更新します。ユーザーへその旨を簡潔に伝えてください。今後 Xcode 画面から再ビルドしない場合のみ、`git checkout -- ipad-client/AnnexDisplay.xcodeproj/project.pbxproj` で元に戻す選択肢を提示します。

### Step M6: First-Time iPad Permissions & Re-signing Note（初回許可と再更新の案内）

ユーザーに **1 つずつ** 案内します:
1. **初回のみ（「信頼されていないデベロッパ」と出た場合 / 無料アカウント）**:
   iPad の **設定 → 一般 → VPN とデバイス管理** を開き、自分の Apple Account をタップ → **「信頼」** をタップします。
2. **ローカルネットワークの許可**:
   iPad で **Annex** アプリを開いたときに「ローカルネットワーク上のデバイスを検索…」の画面が出たら **「許可」** をタップします。
3. **7 日間期限の案内**:
   無料の Apple アカウントで入れた場合は 7 日ごとに期限が切れます。開けなくなったら、iPad を Mac につないで同じように AI エージェントへ「Annex を iPad に入れ直して」と頼めば復旧できます。

---

## 3. Troubleshooting Reference for AI Agents（よくあるエラーと対処法）

### Windows

| 症状 / エラー | 原因 | 対処法 |
|---|---|---|
| `linker 'link.exe' not found` | Visual Studio C++ Build Tools 未導入 | Step W2 (a) を実行し、完了後にビルドをやり直す |
| インストール後に `cargo` が見つからない | 現在の PowerShell に `PATH` が未反映 | `$env:Path = [Environment]::GetEnvironmentVariable("Path","Machine") + ";" + [Environment]::GetEnvironmentVariable("Path","User")` を実行（必要に応じて `$env:USERPROFILE\.cargo\bin` も先頭に追加） |
| `running scripts is disabled on this system` | PowerShell 実行ポリシー | `powershell -ExecutionPolicy Bypass -File .\scripts\install.ps1 ...` のように `-ExecutionPolicy Bypass` 付きで実行する |
| `install.ps1` が終わらず止まって見える | 別ウィンドウの昇格プロンプトが `Press Enter to exit` で待機中 | 別ウィンドウに「Installation Complete / インストール完了」が出ているかユーザーに確認してもらい、Enter キーを押してもらう |
| ディスプレイ設定に `2360×1640` がない | VDD 設定未反映 | 管理者 PowerShell で `.\scripts\setup-vdd.ps1` を再実行。反映されなければ **デバイスマネージャー → ディスプレイアダプター** で Virtual Display Driver を無効化→有効化 |
| `127.0.0.1:27015` に応答がない | Apple Devices / `Apple Mobile Device Service` 未起動 | Microsoft Store の **Apple Devices** を 1 回起動するか、`Get-Service "Apple Mobile Device Service"` の状態を確認（停止していれば `Start-Service "Apple Mobile Device Service"`） |

### macOS / iPad

| 症状 / エラー | 原因 | 対処法 |
|---|---|---|
| `tool 'xcodebuild' requires Xcode` / `xcode-select` が CommandLineTools | 参照先が Xcode 本体でない | `/Applications/Xcode.app` があることを確認し、`sudo xcode-select -s /Applications/Xcode.app/Contents/Developer` |
| `Failed to register bundle identifier` | `com.annex.display` 等が既に他アカウントで使用中 | `PRODUCT_BUNDLE_IDENTIFIER` を別の一意な名前（例: `com.annex.display.<lowercase-team-id>-1`）に変更 |
| `No Account for Team` / 認証切れ | Xcode に Apple Account が未登録または期限切れ | `open -a Xcode` で **Xcode → 設定 → アカウント** からサインインし直す。CLI で通らない場合は Route B を使う |
| `Developer Mode disabled` | iPad のデベロッパモードがオフ | iPad の **設定 → プライバシーとセキュリティ → デベロッパモード** をオンにして再起動 |
| インストール時にロックエラー | iPad の画面がロック中 | ユーザーに iPad の画面ロックを解除してもらい、再インストール |
| `maximum number of apps for free development profiles` | 無料 Apple アカウントの上限（同時 3 アプリまで） | iPad 上の使っていない自作/テストアプリを 1 つ削除してから再インストール |
| アプリ起動時に「信頼されていないデベロッパ」 | 無料アカウント署名の初回未承認 | iPad の **設定 → 一般 → VPN とデバイス管理** からアカウントを「信頼」する |
