# Miller — Windows 11 Pro → iPad Air 11-inch (M4) 超低遅延拡張ディスプレイ

Windows 11 Pro の画面を **iPad Air 11-inch (M4)**（`2360×1640 @ 60Hz`, 264 ppi）へ拡張して 2 画面で使うための超低遅延ディスプレイ出力システムです。

## 全体構成

- **`windows-host/`（Rust）**: DXGI Desktop Duplication で拡張モニターを取得し、ハードウェアカーソル合成・BT.709 NV12 変換・Windows Media Foundation ハードウェア H.264 エンコード（NVENC / QuickSync / AMF、フォールバックは `CMSH264EncoderMFT`）を行って送信します。
- **`ipad-client/MillerCore/`（Swift Package）**: 共通バイナリプロトコル `MillerWire v1`、H.264 Annex-B → AVCC パーサ、iPad Air 11-inch (M4) 解像度プロファイル、タッチ座標マッピング、UDP ディスカバリー解析。
- **`ipad-client/MillerDisplay/`（ネイティブ iPadOS アプリ）**: SwiftUI + **VideoToolbox** ハードウェアデコード + **Metal** ゼロコピー描画。タッチ・Apple Pencil・2本指操作・トラックパッドホバーを Windows へ転送します。
- **`scripts/`**: Virtual Display Driver（IddCx / Secure Boot 対応）に `2360×1640 @ 60Hz` を追加し、ファイアウォールと USB-C 環境を確認する PowerShell スクリプト。
- **`docs/protocol.md`**: `MillerWire v1` バイナリプロトコル仕様。

### 接続方式（両対応）
- **USB-C 有線（最速・推奨）**: Apple Mobile Device Service (`127.0.0.1:27015`, usbmuxd v1) 経由で自動接続。電波干渉ゼロで安定・超低遅延です。
- **Wi-Fi (LAN)**: 同じローカルネットワーク上で自動検出（UDP `9877`）または IP 手動入力で接続（TCP `9876`）。

---

## 1. Windows 11 Pro 側セットアップ

### (1) Virtual Display Driver の導入（2 画面目の仮想モニターを作成）
1. [VirtualDrivers/Virtual-Display-Driver Releases](https://github.com/VirtualDrivers/Virtual-Display-Driver/releases) から最新版をダウンロードしてインストールします（Secure Boot 有効のまま導入できます）。
2. 既定のフォルダ `C:\VirtualDisplayDriver` が作成されたことを確認します。

### (2) 解像度・ファイアウォール・USB-C 確認スクリプトを実行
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

### (3) Windows ディスプレイ設定
Windows の **設定 → システム → ディスプレイ** で追加された仮想モニターを選択し、次のように設定します。
- マルチディスプレイ: **表示画面を拡張する**
- 解像度: **2360 × 1640**
- 拡大/縮小: **150% または 200%**（文字の見やすさに応じて調整）
- 配置: 普段のマウス移動方向に合う位置（例: メイン画面の右側）にドラッグ

### (4) USB-C 有線接続を使う場合
Windows に **Microsoft Store 版「Apple Devices」** または **デスクトップ版 iTunes** をインストールし、`Apple Mobile Device Service` が起動している状態にしてください。初回接続時は iPad 画面で「このコンピュータを信頼」をタップします。

### (5) `miller-host.exe` のビルドと起動
Windows に Rust（MSVC ツールチェーン）をインストールし、以下を実行します。

```powershell
cd windows-host
cargo build --release

# 認識しているモニター一覧を確認
.\target\release\miller-host.exe --list-monitors

# 起動（既定で拡張された iPad 解像度モニターを自動選択・USB-C / Wi-Fi 両待機）
.\target\release\miller-host.exe
```

#### 主な CLI オプション

| オプション | 既定値 | 説明 |
|---|---|---|
| `--list-monitors` | — | 検出された全モニターの番号・解像度・位置を表示して終了 |
| `--monitor <INDEX>` | 自動選択 | 配信するモニター番号を明示指定 |
| `--port <PORT>` | `9876` | Wi-Fi 待機および USB-C トンネルの TCP ポート |
| `--fps <FPS>` | `60` | 目標フレームレート |
| `--bitrate <MBPS>` | `25` | H.264 目標ビットレート（Mbps） |
| `--mode <both\|usb\|wifi>` | `both` | 待機トランスポートの制限 |
| `--no-input` | 無効 | iPad からのタッチ/マウス入力転送を無効化 |

---

## 2. Mac / iPad Air 11-inch (M4) 側セットアップ

1. Mac に App Store から **Xcode** をインストールします。
2. `ipad-client/MillerDisplay.xcodeproj` を Xcode で開きます。
3. プロジェクト設定 → `MillerDisplay` ターゲット → **Signing & Capabilities** でご自身の **Team** を選択します（必要に応じて `PRODUCT_BUNDLE_IDENTIFIER` を固有の名前に変更）。
4. iPad Air 11-inch (M4) を Mac に接続してビルド・実行（Cmd+R）します。
5. 初回起動時は、iPad の **ローカルネットワークアクセス許可** を「許可」してください。

> **ヒント**: `MillerCore` の単体テストは Mac 上で直接実行できます。
> ```bash
> swift test --package-path ipad-client/MillerCore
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
- 現在の解像度・FPS・RTT（往復遅延 ms）
- キーフレーム再要求（映像乱れ時）
- タッチ入力の ON/OFF 切替
- 切断

---

## 4. トラブルシューティング

### 仮想ディスプレイで `2360×1640` が選べない
- `scripts\setup-vdd.ps1` を管理者権限で再実行してください。
- 反映されない場合は **デバイスマネージャー → ディスプレイアダプター** から Virtual Display Driver を一度「デバイスを無効にする」→「デバイスを有効にする」と操作してください。

### USB-C でつないでも自動で画面が出ない
- Windows 側で `Get-Service "Apple Mobile Device Service"` が `Running` か確認してください。
- `Test-NetConnection 127.0.0.1 -Port 27015` が `TcpTestSucceeded : True` になることを確認してください。
- iPad で Miller アプリを開き、接続待機画面に **「USB-C 有線待機中 (最速モード)」** と緑ドットが表示されていることを確認してください。

### Wi-Fi でホストが自動検出されない
- Windows と iPad が同じローカルネットワーク（ゲスト Wi-Fi でなく端末間通信が許可された SSID）に接続されているか確認してください。
- Windows のネットワークプロファイルが **プライベート** になっていることを確認してください。
- 自動検出されない場合でも、iPad の **手動接続** 欄に Windows の IPv4 アドレス（`ipconfig` で確認）を入力すれば接続できます。

---

## 5. ローカル検証状況

この開発環境（macOS Command Line Tools）で以下を検証済みです。
- `MillerCore` の Swift ビルドおよび単体テスト（8 件全件合格）
- `project.pbxproj` / `Info.plist` / `vdd_settings.ipad-air-11.xml` / `Cargo.toml` / `Assets.xcassets` の構文検証

以下は実環境でのビルドが必要です（本環境には full Xcode.app および Rust/Windows ツールチェーンが未導入のため）。
- Windows 11 Pro での `cargo build --release` と実機ストリーミング動作確認
- Xcode（iPadOS SDK）での `MillerDisplay.xcodeproj` ビルドと iPad Air 11-inch (M4) 実機インストール
