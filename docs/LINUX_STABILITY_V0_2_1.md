# emuera-rs v0.2.1 Linux 安定性検証記録

2026-12-16 に Debian GNU/Linux 13 x86_64（WSL2、WSLg の X11、Python 3.13.5）で公式配布版 `v0.2.1`（`emuera-rs-v0.2.1-linux-x64.tar.gz`）を実行しました。独立した Linux PC、Wayland ネイティブ、物理モニターの着脱、長時間の連続プレイは未確認です。

## 1. 公式配布物の完全性確認

`SHA256SUMS.txt` との照合と展開後の実行権限を確認しました。

| 対象 | SHA-256 | 備考 |
|---|---|---|
| `emuera-rs-v0.2.1-linux-x64.tar.gz` | `9E5FA8FB9A8ADD51D7F470D8BBD2B156DF8CE86033544DD48A5E978C218C81B9` | ファイル数 26・アーカイブ総エントリ数 31・サイズ 16,522,900 B |
| `emuera-rs` | `4A14B03A8D82FC07967B4EA9B150221EEA9500757E3D631A69F35774161F8DC7` | 実行権限あり（GUI） |
| `emuera-cli` | `3F3B5F6464A2287DCFB946D94808B54357DC137194506ECC08D869DAF6680406` | 実行権限あり（CLI） |

## 2. `v0.2.0 → v0.2.1` 更新検出と手動更新（隔離 HOME / XDG）

### 更新前（`v0.2.0`）

- 実行バイナリ `emuera-rs` SHA-256: `147F53D531E960224D6805C3E71CD7946F00AC956DAD46C7D3246D0CA93B3F22`
- 初回言語選択で英語（`en`）を選択し、同梱デモ「喫茶ひだまり」を 2 日目まで進めて（11 入力）`examples/llm-demo/save05.sav`（SHA-256 `D06A2B6FCA5C1EFBCFF15C0328B691961684A3A9A6E40CABA0EA4F551BC4C676`）へ保存。
- `check_for_updates` 応答:
  - `current_version`: `0.2.0`
  - `latest_version`: `0.2.1`（`tag_name`: `v0.2.1`）
  - `update_available`: `true`
  - `asset_name`: `emuera-rs-v0.2.1-linux-x64.tar.gz`（16,522,900 B）
  - `expected_sha256`: `9e5fa8fb9a8add51d7f470d8bbd2b156df8ce86033544dd48a5e978c218c81b9`
  - `can_self_update`: `false`
  - `release_url`: `https://github.com/shihou1115/emuera-rs/releases/tag/v0.2.1`

### 手動更新後（`v0.2.1`）

公式 `v0.2.1` の `.tar.gz` を同じ配置先へ手動上書き展開し（セーブデータと隔離プロファイルを保持）、再起動して確認しました。

- `emuera-rs` SHA-256: `4A14B03A8D82FC07967B4EA9B150221EEA9500757E3D631A69F35774161F8DC7`（公式配布物と一致）
- UI 言語: 言語選択ダイアログを出さず `en` を保持
- 診断レポート: `version: 0.2.1`、`os: linux / x86_64`、`warnings: 0`、`last error: none`、`latest crash log: none`
- スロット 5 を読み込んで 3 日目へ進行（5 入力、診断 0 件、`save05.sav` の SHA-256 不変）

## 3. CLI ベンチマーク（`emuera-cli bench`）

配布版 `emuera-cli` で同梱デモ `examples/llm-demo` を計測しました（`--runs 3 --steps 50 --json`）。

| 指標 | 値 |
|---|---|
| ターン数 / VM ステップ数 | 各 50 ターン / 1,067 ステップ |
| 警告件数 | 0 件 |
| `total_ms` 中央値（範囲） | 7.589 ms（7.525〜10.245 ms） |
| ピークメモリ | 27,552 KiB |

## 4. `v0.2.1` 機能スモークテスト（合成ゲーム）

Linux 固有経路を含む `v0.2.1` 機能を検証用の最小合成ゲームで実行し、`emuera-cli check`・`run` ともに異常がないことを確認しました。

- 検証対象:
  - `GCREATE`・`GSETFONT("Noto Sans CJK JP")`・`GDRAWTEXT` 日本語描画・`SPRITECREATE`
  - `XML_DOCUMENT` / `XML_GET`（述語内 `concat()`・`descendant::` 軸）
  - `HTML_PRINT_ISLAND` / `HTML_PRINT_ISLAND_CLEAR`（レイヤー指定）
  - `ZipSaveData` 有効時の `SAVEDATA 0` / `CHKDATA(0)`
- 結果:
  - `emuera-cli check`: `error_count: 0`, `warning_count: 0`
  - `emuera-cli run`: `outcome: Quit`, `steps: 18`
  - 出力行: `OK|GW=200|SPR=1|FONT=Noto Sans CJK JP|XML=a:two|SAV=0`

## 5. GUI 同梱デモ（`gui_steps.py --launcher-demo`）

展開直後の公式 `emuera-rs` を WSLg 上で `tauri-driver` + `hidamari-offline.json` シナリオで再生しました。

- 結果: `status: passed`、`steps: 14`、`inputs: 16`、`diagnostics: []`、`unexpected_diagnostics: []`、`seconds: 17.8`

## 6. スクリプト単体テスト（Linux WSL）

- `python3 -B -m unittest discover -s scripts -p "test_*.py"`: 24 件実行中 23 件成功、1 件スキップ（WSL 内に `node` 未導入のため正規表現検証テストをスキップ; `tests` 失敗・エラー 0）。
