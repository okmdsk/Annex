# MillerWire v1 プロトコル仕様

Miller は、Windows 11 Pro の拡張ディスプレイ映像を iPad Air 11-inch (M4)（`2360×1640 @ 60Hz`）へ低遅延でストリーミングする独自バイナリプロトコル **MillerWire v1** を使用します。

## 1. トランスポート

すべての通信は **`TCP_NODELAY = true`** の TCP ストリーム上で、ビッグエンディアン（ネットワークバイトオーダー）のフレーム単位で行います。

### Wi-Fi (LAN) モード
- **Windows ホスト**: TCP ポート `9876`（`--port` で変更可）で待機し、1.5 秒ごとに UDP ブロードキャスト `255.255.255.255:9877` へビーコンを送信します。
  - ビーコン形式（UTF-8 1 行）:
    ```text
    MILLER_HOST|v1|<hostname>|<tcp_port>|<width>x<height>@<fps>
    ```
    例: `MILLER_HOST|v1|DESKTOP-WIN11|9876|2360x1640@60`
- **iPad クライアント**: UDP `9877` をリッスンしてホストを自動検出し、選択したホストの `<ip>:<tcp_port>` へ TCP 接続します。

### USB-C (`usbmuxd`) モード
- **iPad クライアント**: Wi-Fi 待機と並行してローカル TCP ポート `9876` で `NWListener` を起動します。
- **Windows ホスト**: Apple Mobile Device Service (`127.0.0.1:27015`) に usbmuxd v1 プロトコル（16 バイト LE ヘッダ + XML plist、`MessageType = 8`）で接続します。
  1. `ListDevices` リクエストで `ConnectionType == USB` のデバイス `DeviceID` を取得します。
  2. 新規 TCP 接続を開き、`Connect` リクエスト（`DeviceID`, `PortNumber`）を送信します。
     - **`PortNumber` はネットワークバイトオーダー（バイトスワップ済み）**で XML `<integer>` に格納します（例: ポート `9876` (`0x2694`) → `37926` (`0x9426`)、ポート `22` → `5632`、ポート `62078` → `32498`）。
  3. レスポンス plist の `Number == 0` を確認後、同じ TCP ソケット上で MillerWire v1 通信を開始します。

---

## 2. パケットヘッダ（固定 20 バイト・ビッグエンディアン）

| オフセット | サイズ | フィールド | 型 | 説明 |
|---:|---:|---|---|---|
| `0..4` | 4 | `magic` | `[u8; 4]` | 固定値 `"MLR1"` (`0x4D, 0x4C, 0x52, 0x31`) |
| `4` | 1 | `msg_type` | `u8` | メッセージ種別（下表参照） |
| `5` | 1 | `flags` | `u8` | メッセージごとのフラグ |
| `6..8` | 2 | `reserved` | `u16` | 予約（常に `0`） |
| `8..16` | 8 | `timestamp_us` | `u64` | 送信側の単調増加タイムスタンプ（マイクロ秒） |
| `16..20` | 4 | `payload_len` | `u32` | ペイロードバイト長（上限 `16 * 1024 * 1024` = 16 MiB） |

`payload_len` が 16 MiB を超える場合、または `magic` が `"MLR1"` と一致しない場合はエラーとして切断します。

---

## 3. メッセージ種別 (`msg_type`)

### `0x01` `Hello`（Client → Host）
クライアントが接続直後に希望する解像度・フレームレート・端末名を通知します。

| フィールド | 型 | 説明 |
|---|---|---|
| `width` | `u16` | 希望幅（例: `2360`） |
| `height` | `u16` | 希望高さ（例: `1640`） |
| `fps` | `u8` | 希望リフレッシュレート（例: `60`） |
| `codec` | `u8` | `0` = H.264 Annex-B |
| `device_name_len` | `u16` | 端末名 UTF-8 バイト長 |
| `device_name` | `[u8; len]` | UTF-8 端末名 |

### `0x02` `StreamConfig`（Host → Client）
ホストが実際に送信するストリーム設定を応答します。

| フィールド | 型 | 説明 |
|---|---|---|
| `width` | `u16` | 出力映像幅 |
| `height` | `u16` | 出力映像高さ |
| `fps` | `u8` | 出力 FPS |
| `codec` | `u8` | `0` = H.264 Annex-B |
| `bitrate_kbps` | `u32` | ターゲットビットレート（kbps） |
| `monitor_index` | `u8` | キャプチャ対象モニター番号 |
| `monitor_name_len` | `u16` | モニター名 UTF-8 バイト長 |
| `monitor_name` | `[u8; len]` | UTF-8 モニター名 |

### `0x03` `VideoFrame`（Host → Client）
H.264 Annex-B アクセスユニット（`00 00 00 01` スタートコード）。キーフレームでは SPS / PPS が先頭に付与されます。

- `flags`:
  - bit 0 (`0x01`): キーフレーム（IDR）
  - bit 1 (`0x02`): SPS / PPS を含む

### `0x04` `InputEvent`（Client → Host）
固定 9 バイトのペイロードです。

| オフセット | サイズ | フィールド | 型 | 説明 |
|---:|---:|---|---|---|
| `0` | 1 | `kind` | `u8` | `1` = Move, `2` = Down, `3` = Up, `4` = Scroll |
| `1..3` | 2 | `x` | `u16` | 映像内の正規化 X 座標 (`0..=65535`) |
| `3..5` | 2 | `y` | `u16` | 映像内の正規化 Y 座標 (`0..=65535`) |
| `5..7` | 2 | `arg1` | `i16` | Down/Up: ボタン (`0`=左, `1`=右, `2`=中) / Scroll: `delta_x` |
| `7..9` | 2 | `arg2` | `i16` | Scroll: `delta_y`（それ以外は `0`） |

#### 座標マッピング
- **iPad 側**: アスペクト比維持（aspect-fit）で描画される映像矩形の左上を `(0, 0)`、右下を `(65535, 65535)` に正規化します。黒帯（レターボックス）領域のタッチは無視します。
- **Windows ホスト側**: キャプチャ対象モニターの仮想デスクトップ矩形 `(left, top, right, bottom)` 上のピクセル座標に変換し、`SM_XVIRTUALSCREEN` / `SM_YVIRTUALSCREEN` / `SM_CXVIRTUALSCREEN` / `SM_CYVIRTUALSCREEN` 基準で `SendInput`（`MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK`）へ渡します。

### `0x05` `Ping`（双方向）
ペイロード空。ヘッダの `timestamp_us` に送信側の単調増加タイムスタンプ（µs）を格納します。

### `0x06` `Pong`（双方向）
ペイロード空。受信した `Ping` の `timestamp_us` をそのままエコーします。

### `0x07` `RequestKeyframe`（Client → Host）
ペイロード空。ホスト側エンコーダへ即時 IDR キーフレームの生成を要求します。
