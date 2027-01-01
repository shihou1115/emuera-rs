# emuera-rs ComfyUI 画像生成連携 How-To ガイド（実験的機能）

`emuera-rs` には、ローカルまたはリモートの **ComfyUI HTTP API** へ接続し、**AI アシストパネルの「挿絵」タブ**（既存ゲームの改造不要）および **ERB スクリプトの `LLM_IMAGE` 命令**（制作者向け連携）から場面の挿絵を生成してゲーム内・パネル内に表示する機能が組み込まれています。

> [!WARNING]
> **実験的機能（Experimental）としての位置づけ**
> ComfyUI エコシステムはモデル系統・ローダー仕様（`CheckpointLoaderSimple` / `UNETLoader` / `CLIPLoader` / `DualCLIPLoader` / `VAELoader`）・カスタムノード構成の変化が速く、環境ごとの差異が大きい領域です。そのため、`emuera-rs` における ComfyUI 連携は **実験的要素の強い機能** として位置づけています。
>
> - **既定では無効（`comfyui.enabled: false`）** です。有効化しない限り通信・画像生成・ファイル書き出しは一切行われず、既存ゲームの挙動やセーブデータ互換性に影響しません。
> - 生成画像はゲームフォルダ（`sav/` 等）には保存しません。一時保存先は専用フォルダ（`<emuera-rs>/temp_images/<バリアント名>/`）に隔離されます。
> - 今後のアップデートで、モデル自動判定ルール・対応アーキテクチャ・UI 項目・カスタムワークフロー注入仕様の細部が変更される場合があります。

> [!NOTE]
> OpenAI 互換 LLM 自体の設定、AI アシスト機能（解説・ライブ字幕・しおり・選択肢フィルタ・意味検索）、デバッグウィンドウ AI 機能、およびテキスト系 `LLM_*` ERB 命令の全体像については、[`LLM_GUIDE.md`](LLM_GUIDE.md) を参照してください。

---

> [!TIP]
> GPU や ComfyUI がない場合は、CPU だけで生成する方法（[`CPU_IMAGE_GUIDE.md`](CPU_IMAGE_GUIDE.md)）を使えます。

## 目次

1. [概要・前提条件と全体構成](#1-概要前提条件と全体構成)
2. [最短セットアップ手順](#2-最短セットアップ手順)
3. [全設定項目リファレンス](#3-全設定項目リファレンス)
4. [モデル系統別の構成ガイドと自動設定](#4-モデル系統別の構成ガイドと自動設定)
5. [カスタムワークフロー JSON の使い方](#5-カスタムワークフロー-json-の使い方)
6. [プレイヤー向け操作ガイド（挿絵タブ）](#6-プレイヤー向け操作ガイド挿絵タブ)
7. [ゲーム制作者向け ERB スクリプト連携](#7-ゲーム制作者向け-erb-スクリプト連携)
8. [生成画像の保存先とキャッシュ管理](#8-生成画像の保存先とキャッシュ管理)
9. [単一 GPU 運用とセキュリティ・外部送信ポリシー](#9-単一-gpu-運用とセキュリティ外部送信ポリシー)
10. [トラブルシューティング](#10-トラブルシューティング)

---

## 1. 概要・前提条件と全体構成

### できること（2 つの利用経路）

| 利用経路 | 対象 | ゲーム改造 | 特徴 |
|---|---|---|---|
| **AI アシスト「挿絵」タブ** | プレイヤー | **不要** | 既存のどの era ゲームでも、画面の直近ログとキャラクター情報から英語プロンプトを自動作成して画像生成、または手動プロンプトで直接生成してパネル内に表示 |
| **ERB `LLM_IMAGE` / `LLM_IMAGE_READY()`** | ゲーム制作者 | `.ERH` に `#LLM_ENABLE` | スクリプトから非同期で画像を生成し、エンジン内のグラフィックス `G:<gid>`・スプライト `SpriteG` へ直接登録して `HTML_PRINT "<img src='...'>"` 等で本編画面へ埋め込み |

### LLM テキスト接続との独立性

設定ファイル `<app_data_dir>/llm_config.json` において、`comfyui.enabled` と LLM 本体の `enabled` は **互いに独立** しています。

- **ComfyUI のみ有効（LLM 無効）で使える機能**:
  - 挿絵タブの **「このプロンプトで生成」**（英語プロンプト欄への直接入力）
  - ERB スクリプトの `LLM_IMAGE_READY()` および `LLM_IMAGE`（固定タグや ERB で組み立てたプロンプトによる生成）
  - [軽量モード](CPU_IMAGE_GUIDE.md#llm-を使わず場面から描く)での「プロンプト作成」「場面から一発生成」「場面変化で自動挿絵」。画像の送信には ComfyUI の外部送信ポリシーが適用されます。
- **LLM 有効（`enabled: true`）も合わせて必要な機能**:
  - 標準モードでの挿絵タブの **「プロンプト作成」**（内部で LLM の構造化 JSON `generate_scene_prompt` を呼び出して英語タグを生成）
  - ERB 側で `LLM_CHAT` 等に英語タグを書かせて `LLM_IMAGE` へ渡す連携（`examples/llm-demo` の `[112]` など）

### 前提環境と ComfyUI API エンドポイント

あらかじめ PC 上（または接続可能なリモートホスト上）に **ComfyUI** が導入されており、利用したいモデルを ComfyUI 側の所定ディレクトリへ配置してある必要があります。

- `models/checkpoints/` — CLIP / VAE 同梱 Checkpoint（SDXL / Illustrious / Pony / SD1.5 等）または一体型チェックポイント
- `models/diffusion_models/`（または `models/unet/`） — 拡散モデル単体（UNET：Anima / Flux / Z-Image / Qwen-Image / HiDream 等）
- `models/text_encoders/`（または `models/clip/`） — 外部テキストエンコーダ（CLIP）
- `models/vae/` — 外部 VAE

`emuera-rs` の ComfyUI クライアント（`crates/emuera-llm/src/comfyui/`）は標準の ComfyUI HTTP API およびステップ進捗用の読み取り専用 WebSocket（`/ws?clientId=...`、接続不可時は `/history` ポーリングへ自動フォールバック）を使用します（専用カスタム拡張は必須ではありません）。

| エンドポイント | 用途と仕様 |
|---|---|
| `GET /system_stats` | **接続テスト**で ComfyUI バージョン・使用 GPU デバイス名を取得 |
| `GET /object_info/{node}` | `CheckpointLoaderSimple` / `UNETLoader` / `CLIPLoader` / `DualCLIPLoader` / `VAELoader` / `KSampler` / `LoraLoader` の候補一覧を取得（従来形式 `[[...]]` と v2 形式 `["COMBO", {"options": [...]}]` の両対応。未導入・非対応ノードが 404 を返した場合は無視して継続） |
| `GET /ws?clientId=...` | （`http://` のみ、接続タイムアウト 400 ms）`progress` / `progress_state` / `executing` を受信してリアルタイムのステップ進捗を表示。未対応・接続失敗時は無音で `/history` ポーリングのみ継続 |
| `POST /prompt` | 構築した API 形式ワークフロー JSON をキューへ投入（`node_errors` や `error` が返れば即座にエラー停止） |
| `GET /history/{prompt_id}` | 250 ms 間隔でポーリングし、実行エラー・完了状態・生成画像メタデータを監視 |
| `GET /view` | `filename` / `subfolder` / `type` を指定して生成画像を取得（**単一画像の上限 32 MiB**） |
| `POST /interrupt` | ユーザーが **「中断」** を押したとき、またはクライアント側タイムアウト時にベストエフォート（タイムアウト 2 秒）で生成中断を要求 |
| `POST /free` | `free_vram_after: true` の場合、画像取得直後に `{"unload_models": true, "free_memory": true}` をベストエフォート（タイムアウト 3 秒）で送信し VRAM を解放 |

---

## 2. 最短セットアップ手順

初めて接続する場合は、まず次の手順で 1 枚生成できる状態を作ります。

1. **ComfyUI を起動する**  
   通常はローカルで起動し、ブラウザ等で `http://127.0.0.1:8188` が開けることを確認してください。
2. **設定ダイアログを開く**  
   `emuera-rs` のメニュー **`設定(&S)` → `LLM 接続設定(&L)…`** を開き、ダイアログ下部にある折り畳み項目 **「画像生成設定」** をクリックして展開し、**「生成方法」** で **「ComfyUI（別途用意した ComfyUI で生成）」** を選びます。
3. **接続先 URL を確認する**  
   **「ComfyUI URL」** に `http://127.0.0.1:8188`（既定値）が入っていることを確認します。URL 右側のバッジが `LOCAL`（別マシン等を使う場合は `REMOTE`）と表示されます。
4. **ComfyUI からモデル一覧を取得する**  
   **「モデル一覧を取得」** ボタンをクリックします。成功すると、ComfyUI 内に実在する Checkpoint・Diffusion Model（UNET）・外部 CLIP・外部 VAE・サンプラー・スケジューラの全候補が読み込まれ、各入力欄のドロップダウン・補完候補（`datalist`）に反映されます。
5. **使いたいモデルを選ぶ（自動設定）**  
   上部の **「モデル選択（自動設定）」** セレクトボックスを開くと、モデルが **`Checkpoints`** と **`Diffusion Models`** にグループ分けされて並びます。ここでモデルを 1 つ選択します。
   - すぐ下の **「モデル選択時に CLIP / VAE・方式を自動設定」** は既定でオンになっており、選択したモデル名と ComfyUI 内の実在ファイルから、`読込モード`・外部 CLIP 1 / 2・`CLIP タイプ`・外部 VAE・`Latent 形式`・`サンプラー`・`スケジューラ`・`ステップ数`・`CFG スケール` が自動で入力されます。
   - セレクト欄の直下に表示されるステータス領域へ、検出された系統名（例：`Anima`、`Flux Schnell`、`SDXL / Illustrious / Pony（CLIP/VAE 同梱）`）や、不足しているファイルがある場合の警告が出ます。
   - 手入力欄で後からモデル名を変えた場合は **「現在のモデルから自動補完」** ボタンを押すといつでも再判定・補完できます。
6. **単一 GPU の場合は VRAM 解放をオンにする**  
   同じ GPU で LM Studio 等のローカル LLM も使う場合は、**「生成後に ComfyUI の VRAM を解放する (/free)」** にチェックを入れます。
7. **接続テストを実行する**  
   下部の **「ComfyUI 接続テスト」** ボタンを押し、ComfyUI バージョン・GPU 名・利用可能チェックポイント数が緑色で表示されることを確認します。
8. **有効化して保存する**  
   画像生成設定の先頭の **「画像生成を有効にする（LLM_IMAGE_READY() / 挿絵パネル）」** にチェックを入れ、ダイアログ最下部の **「保存」** をクリックします。設定は `<app_data_dir>/llm_config.json` に保存されます。
9. **動作確認（GUI 挿絵タブ / デモバリアント）**  
   - 任意のゲームを開き、**`表示(&V)` → `AI アシストパネル(&A)` → 「挿絵」** タブで英語プロンプト（例：`1girl, cozy cafe, warm sunlight`）を入れて **「このプロンプトで生成」** をクリックします。
   - または同梱のデモ [`examples/llm-demo`](../examples/llm-demo/README.md)（「喫茶ひだまり」）を開き、行動選択から **`[112] 場面の挿絵を描く`** を選ぶと ERB 経由の生成もすぐ確認できます。

> [!TIP]
> 読込モードを「チェックポイント (`CheckpointLoaderSimple`)」にしても「拡散モデル個別読込 (`UNETLoader`)」にしても、「モデル選択（自動設定）」から実在モデルを選べば `読込モード` ごと自動で切り替わります。

---

## 3. 全設定項目リファレンス

設定は `<app_data_dir>/llm_config.json` 内の `"comfyui"` オブジェクトとして保存されます（ゲームフォルダ内には保存されません）。既存の `llm_config.json` に `"comfyui"` や個別キーが無い場合は、以下の既定値が補われます。

### 設定キー一覧（全 28 項目）

生成方法の `engine` と、CPU 用の `cpu.*` は [`CPU_IMAGE_GUIDE.md`](CPU_IMAGE_GUIDE.md) で説明しています。

| JSON キー (`comfyui.*`) | 設定ダイアログ UI ラベル | 既定値 | 検証ルール・詳細仕様 |
|---|---|---|---|
| `enabled` | 画像生成を有効にする（LLM_IMAGE_READY() / 挿絵パネル） | `false` | `true` で挿絵タブ生成およびスクリプト側 `LLM_IMAGE_READY() == 1` が有効化 |
| `base_url` | ComfyUI URL | `"http://127.0.0.1:8188"` | `http://` または `https://` と有効なホスト名が必須。保存・正規化時に前後空白と末尾 `/` を除去 |
| `remote_policy` | ComfyUI 外部送信ポリシー | `"local_only"` | `"local_only"`（推奨・ローカル限定）/ `"confirm_remote"`（送信前に確認）/ `"allow_remote"`（常に許可）。LLM 本体とは独立 |
| `api_key` | ComfyUI API キー / Bearer | `""` | リバースプロキシ等での認証用（ローカル通常時は空欄可）。指定時は全リクエストへ `Authorization: Bearer <key>` を付与（ログ・エラーでは `<redacted>` に置換） |
| `loader_mode` | 読込モード | `"checkpoint"` | `"checkpoint"`（`CheckpointLoaderSimple`）/ `"unet"`（`UNETLoader`） |
| `checkpoint` | チェックポイント名 | `""` | `checkpoint` モード時のファイル名。空欄かつ `workflow_json` も空欄なら `/object_info/CheckpointLoaderSimple` の先頭モデルを自動使用 |
| `unet_name` | 拡散モデル名 (`diffusion_models`) | `""` | `unet` モード時のファイル名。空欄かつ `workflow_json` も空欄なら `/object_info/UNETLoader` の先頭モデルを自動使用 |
| `unet_weight_dtype` | UNET 量子化 (`weight_dtype`) | `"default"` | `"default"` / `"fp8_e4m3fn"` / `"fp8_e4m3fn_fast"` / `"fp8_e5m2"` のみ許可（`UNETLoader` 使用時） |
| `clip_name` | 外部 CLIP 1 (`CLIPLoader`) | `""` | ComfyUI の `text_encoders/` 内ファイル名。**`unet` モードでは必須**。`checkpoint` モードでは空欄なら Checkpoint 同梱 CLIP を使い、指定時は外部 `CLIPLoader` で上書き |
| `clip_name2` | 外部 CLIP 2 (`DualCLIPLoader`) | `""` | 2 つ目のテキストエンコーダ。非空を指定するとノード `"8"` が自動的に `DualCLIPLoader` へ切り替わる（**`clip_name` 空欄で `clip_name2` のみ指定するとエラー**） |
| `clip_type` | CLIP タイプ (`CLIPLoader` / `DualCLIP type`) | `""` | テキストエンコーダの種別文字列。空欄時は単体 `CLIPLoader` で `"stable_diffusion"`、`DualCLIPLoader` で `"flux"` を適用 |
| `vae_name` | 外部 VAE (`VAELoader`) | `""` | ComfyUI の `vae/` 内ファイル名。**`unet` モードでは必須**。`checkpoint` モードでは空欄なら Checkpoint 同梱 VAE を使い、指定時は外部 `VAELoader` で上書き |
| `latent_type` | Latent 形式 | `"standard"` | `"standard"`（`EmptyLatentImage`: 4ch、SD1.5/SDXL/Illustrious/Anima）または `"sd3"`（`EmptySD3LatentImage`: 16ch、Flux/SD3/Z-Image/Qwen） |
| `sampler_name` | サンプラー (`sampler_name`) | `"euler"` | `KSampler` に渡すサンプラー名（空欄時は `"euler"`） |
| `scheduler` | スケジューラ (`scheduler`) | `"normal"` | `KSampler` に渡すスケジューラ名（空欄時は `"normal"`） |
| `width` | 幅 (64〜4096 px) | `768` | 規定の生成画像幅。検証範囲 `64..=4096`（リクエスト上書き時も同範囲にクランプ） |
| `height` | 高さ (64〜4096 px) | `1024` | 規定の生成画像高さ。検証範囲 `64..=4096`（リクエスト上書き時も同範囲にクランプ） |
| `steps` | ステップ数 (1〜150) | `20` | `KSampler` のステップ数。検証範囲 `1..=150` |
| `cfg` | CFG スケール (0〜30) | `7.0` | `KSampler` の CFG 値。有限小数で検証範囲 `0.0..=30.0` |
| `timeout_secs` | タイムアウト（5〜600 秒） | `180` | 1 回の画像生成におけるポーリング・ダウンロード全体の上限秒数（`5..=600`） |
| `style_prefix` | スタイル接頭辞 | `""` | 正プロンプトの先頭へ自動結合する品質・画風タグ（例：`masterpiece, best quality`）。ただし元のプロンプトが既に同じ文字列で始まっている場合は重複付加しない（末尾・先頭空白はトリム） |
| `prompt_style` | プロンプト形式 | `"auto"` | 挿絵タブの自動プロンプトの書き方。`"auto"`（使用モデル名から判定）/ `"tags"`（Danbooru タグ）/ `"mixed"`（タグ＋短文）/ `"natural"`（自然文）。詳細は [6 章「自動プロンプトの精度を上げる」](#自動プロンプトの精度を上げる) |
| `default_negative` | 既定ネガティブ | `"lowres, bad anatomy, bad hands, text, error, watermark, blurry"` | UI や ERB の `LLM_IMAGE` 側でネガティブが空欄・省略された場合に使用する既定文 |
| `free_vram_after` | 生成後に ComfyUI の VRAM を解放する (/free) | `false` | `true` にすると生成完了直後に `POST /free` を呼んで ComfyUI 上のモデル・VRAM を解放 |
| `loras` | 組み込み LoRA（最大 4 件） | `[]` | `[{ name, strength_model, strength_clip, enabled }]`（強度 `-5.0..=5.0`）。標準 txt2img 時に `LoraLoader` を直列接続 |
| `saved_presets` | 名前付き構成プリセット | `[]` | 最大 32 件・名前 1〜64 文字・大文字小文字無視で重複不可。`enabled`・`base_url`・`api_key`・`remote_policy`・`timeout_secs`・`temp_max_*` を除き、モデル・LoRA・生成設定を切替可能 |
| `temp_max_files` | 一時保存ファイル数上限（0=無制限） | `0` | `0..=10000`。`temp_images/<バリアント名>/` 内の古い画像ファイルから自動削除（今回生成分・非画像・シンボリックリンクは保護） |
| `temp_max_mb` | 一時保存容量上限 MB（0=無制限） | `0` | `0..=100000`。`temp_images/<バリアント名>/` 内の合計容量上限（MB） |
| `workflow_json` | カスタムワークフロー JSON | `""` | 空欄時は組み込み txt2img グラフを使用。入力時は JSON オブジェクト形式（ComfyUI API Format）が必須 |

> [!NOTE]
> `checkpoint` モードを選んでいる場合、設定ダイアログでは `拡散モデル名`・`UNET 量子化` 行が隠れ、逆に `unet` モードを選んでいる場合は `チェックポイント名` 行が隠れます（内部データ自体は保持されるためモードを戻しても入力値は消えません）。

### `llm_config.json` 内の記述例（Anima を `unet` モードで使う例）

```json
{
  "comfyui": {
    "enabled": true,
    "base_url": "http://127.0.0.1:8188",
    "remote_policy": "local_only",
    "api_key": "",
    "loader_mode": "unet",
    "checkpoint": "",
    "unet_name": "anima-preview.safetensors",
    "unet_weight_dtype": "default",
    "clip_name": "qwen_3_06b_base.safetensors",
    "clip_name2": "",
    "clip_type": "stable_diffusion",
    "vae_name": "qwen_image_vae.safetensors",
    "latent_type": "standard",
    "sampler_name": "er_sde",
    "scheduler": "simple",
    "width": 896,
    "height": 1152,
    "steps": 30,
    "cfg": 4.0,
    "timeout_secs": 180,
    "style_prefix": "masterpiece, best quality",
    "default_negative": "lowres, bad anatomy, bad hands, text, error, watermark, blurry",
    "free_vram_after": true,
    "workflow_json": ""
  }
}
```

---

## 4. モデル系統別の構成ガイドと自動設定

### 組み込み txt2img グラフの構造

`workflow_json` が空欄のとき、`emuera-rs` は設定に応じて次の ComfyUI API グラフを自動構築します。

```text
["1"] CheckpointLoaderSimple (ckpt_name)
      または UNETLoader (unet_name, weight_dtype)
  ├─ MODEL ────────────────────────────────────────────┐
  ├─ CLIP ───▶ (clip_name 指定時は ["8"] CLIPLoader    │
  │             または DualCLIPLoader で上書き)         │
  │              └─▶ ["2"] CLIPTextEncode (positive) ──┼─▶ ["5"] KSampler ──▶ ["6"] VAEDecode ──▶ ["7"] PreviewImage
  │              └─▶ ["3"] CLIPTextEncode (negative) ──┤        ▲                    ▲
  │                                                    │        │                    │
  │   ["4"] EmptyLatentImage / EmptySD3LatentImage ────┴────────┘                    │
  └─ VAE  ───▶ (vae_name 指定時は ["9"] VAELoader で上書き) ─────────────────────────┘
```

- **両モード共通で外部上書きが可能**: `checkpoint` モードであっても、`clip_name` や `vae_name` を指定すればノード `"8"`（`CLIPLoader` / `DualCLIPLoader`）やノード `"9"`（`VAELoader`）を接続して上書きします。そのため **SDXL ベースに外部 VAE だけを差し替える** 構成や、**Anima 等の一部 Checkpoint 形式に外部 CLIP + VAE を組み合わせる** 構成もカスタム JSON なしで動きます。
- **出力ノード `"7"` は `PreviewImage`**: `SaveImage` ではなく `PreviewImage`（ComfyUI の `temp/` 出力）を使うため、大量に挿絵を生成しても ComfyUI 側の `output/` フォルダに重複ファイルが溜まりません。

### 自動判定されるモデル系統と推奨構成一覧

「モデル選択（自動設定）」または「現在のモデルから自動補完」を実行すると、バックエンドの `suggest_comfy_preset` が ComfyUI の `/object_info` から取得した実在ファイル一覧を走査し、公式 `Comfy-Org/workflow_templates` に準拠した次のパラメータを自動で割り当てます。

| モデル系統（判定キーワード） | 既定の読込モード | 外部 CLIP 探索・`clip_type` | 外部 VAE 探索 | Latent 形式 | サンプラー / スケジューラ | 推奨 Steps / CFG |
|---|---|---|---|---|---|---|
| **SDXL / Illustrious / Pony / NoobAI**<br>(`sdxl` / `sd_xl` / ステム `xl` / `illustrious` / `pony` / `noobai`) | `checkpoint` | 空欄（同梱 CLIP 使用） | 空欄（同梱 VAE 使用） | `standard`<br>(`EmptyLatentImage`) | `euler` / `normal` | `20` / `7.0` |
| **SDXL Turbo**<br>(`turbo` + SDXL 系) | `checkpoint` | 空欄（同梱 CLIP 使用） | 空欄（同梱 VAE 使用） | `standard` | `euler_ancestral` / `normal` | `4` / `1.5` |
| **標準 Checkpoint (SD1.5 等)**<br>(上記以外の `checkpoint` モデル) | `checkpoint` | 空欄（同梱 CLIP 使用） | 空欄（同梱 VAE 使用） | `standard` | `euler` / `normal` | `20` / `7.0` |
| **Anima**<br>(`anima` / `janima`) | `checkpoint` または `unet` | ① モデル名とトークン一致する派生 `*_txt` を最優先<br>② `qwen_3_06b_base` 系<br>③ `anima` + `txt`<br>`clip_type = "stable_diffusion"` | `qwen_image_vae` を含むファイル | `standard` | `er_sde` / `simple` | `30` / `4.0` |
| **Anima Turbo**<br>(`anima` + `turbo`) | 同上 | 同上（`clip_type = "stable_diffusion"`） | `qwen_image_vae` を含むファイル | `standard` | `er_sde` / `simple` | `10` / `2.0` |
| **Flux**<br>(`flux`) | `unet` / `checkpoint` | DualCLIP:<br>`clip_l`（`hidream` 除外）＋ `t5xxl`（`umt5` 除外）<br>`clip_type = "flux"` | `ae.safetensors` または `ae.sft` | `sd3`<br>(`EmptySD3LatentImage`) | `euler` / `simple` | `20` / `1.0` |
| **Flux Schnell**<br>(`flux` + `schnell`) | 同上 | 同上（`clip_type = "flux"`） | `ae.safetensors` または `ae.sft` | `sd3` | `euler` / `simple` | `4` / `1.0` |
| **Z-Image / Lumina2**<br>(`z_image` / `z-image` / `lumina2`) | `unet` / `checkpoint` | `qwen_3_4b` 系または `gemma_2_2b`<br>`clip_type = "lumina2"` | `ae.safetensors` または `ae.sft` | `sd3` | `res_multistep` / `simple` | `25` / `4.0` |
| **Z-Image Turbo**<br>(上記 + `turbo`) | 同上 | 同上（`clip_type = "lumina2"`） | `ae.safetensors` または `ae.sft` | `sd3` | `res_multistep` / `simple` | `8` / `1.0` |
| **Qwen-Image**<br>(`qwen_image` / `qwen-image`) | `unet` / `checkpoint` | `qwen_2.5_vl_7b` / `qwen2.5_vl`<br>`clip_type = "qwen_image"` | `qwen_image_vae` を含むファイル | `sd3` | `euler` / `simple` | `20` / `4.0` |
| **HiDream**<br>(`hidream`) | `unet` / `checkpoint` | DualCLIP:<br>`clip_l_hidream` ＋ `clip_g_hidream`（無ければ汎用 `clip_l`/`clip_g`）<br>`clip_type = "hidream"` | `hidream_vae`（無ければ `ae.safetensors`/`ae.sft`） | `sd3` | `euler` / `simple` | `28` / `5.0` |
| **SD3 / SD3.5**<br>(`sd3`) | `checkpoint` / `unet` | `checkpoint` 時: 空欄（同梱）<br>`unet` 時: DualCLIP `clip_l` ＋ `t5xxl`、`clip_type = "sd3"` | `checkpoint` 時: 空欄<br>`unet` 時: `sd3` + `vae` | `sd3` | `euler` / `sgm_uniform` | `28` / `4.5` |
| **動画生成系モデル**<br>(`wan2.` / `wan_2` / `minimax` / `ltxv` / `cogvideo` / `hunyuan_video` / `mochi`) | — | **自動設定の対象外** | — | — | — | カスタムワークフロー JSON を使用 |

> [!NOTE]
> **Anima 系モデルの構成に関する重要な注意**
> Anima はテキストエンコーダに Qwen 3 0.6B（または `*_txt` 派生）、VAE に `qwen_image_vae.safetensors` を使いますが、公式の ComfyUI テンプレートに準拠しているため、設定値は **`clip_type = "stable_diffusion"`** および **`latent_type = "standard"`（`EmptyLatentImage` 4ch）** が正解です（`qwen_image` や `EmptySD3LatentImage` にすると失敗・破綻の原因になります）。自動設定もこの仕様に合わせて校正されています。

### 実行時自動フォールバック（生成時の安全補完）

ユーザーが設定画面で「モデル選択（自動設定）」を押し忘れたり、`llm_config.json` にモデル名だけ書いたりした場合でも、次の条件に該当するときは **`ComfyUiClient::generate()` が生成開始時に自動で `/object_info` を照会して補完** します。

1. `workflow_json` が空欄である。
2. 次のいずれかに当てはまる：
   - `loader_mode == "unet"` で `clip_name` または `vae_name` が空欄
   - `loader_mode == "checkpoint"` で `clip_name` と `vae_name` の両方が空欄、かつモデル名が外部コンポーネント必須系統（`anima` / `janima` / `flux` / `z_image` / `z-image` / `lumina2` / `qwen_image` / `qwen-image` / `hidream`）に一致

この際も **ユーザーが既に入力済みの項目は上書きせず、空欄の項目だけを補完** します。

### 自動設定を無効にして手動で作り込みたい場合

外部 VAE だけを独自のものに変えたい、あるいは特定のサンプラーやステップ数をモデル切り替え後も維持したい場合は、設定ダイアログの **「モデル選択時に CLIP / VAE・方式を自動設定」** のチェックを外してください。以降はモデル名を変えても外部 CLIP / VAE 等の欄は書き換わらず、必要になったときだけ **「現在のモデルから自動補完」** ボタンで手動適用できます。

---

## 5. カスタムワークフロー JSON の使い方

LoRA の追加、Flux Guidance ノードの挿入、ControlNet、アップスケール（Hires Fix）、独自のカスタムノードなど、組み込みの txt2img グラフでは表現できない処理を行いたい場合は、**「カスタムワークフロー JSON」**（`workflow_json`）を使います。

### Step 1：ComfyUI から「API Format」で JSON を書き出す

> [!IMPORTANT]
> ComfyUI の通常の **「Save」** で保存されるファイルは画面上のノード座標などを含む **UI レイアウト形式** であり、そのままでは API（`POST /prompt`）へ送れません。必ず **API Format** で書き出した JSON を使用してください。

1. ComfyUI の画面右上の設定（歯車アイコン）から **「Enable Dev mode Options」** を有効にします（新しい ComfyUI UI ではメニューの `Workflow → Export (API)` が使えます）。
2. まず ComfyUI 画面上でそのワークフローが正常に 1 枚生成できることを確認します。
3. **「Save (API Format)」**（または **「Export (API)」**）をクリックして `.json` ファイルを書き出します。JSON の最上位が `{"3": {"class_type": "KSampler", ...}, ...}` のようなノード ID をキーとしたオブジェクトになっていることを確認してください。
4. **ヒント（出力ノードは `PreviewImage` 推奨）**: ワークフロー末尾の出力ノードを `SaveImage` から **`PreviewImage`** にしておくと、ComfyUI 側の `output/` フォルダへ重複画像が残らず、`emuera-rs` 側の `temp_images/` のみに整理保存されます（もちろん `SaveImage` のままでも `emuera-rs` は画像を問題なく取得できます）。

### Step 2：2 通りの差し込み方式

書き出した JSON テキストを `画像生成設定` の **「カスタムワークフロー JSON」** 欄へ貼り付けます。差し込みには **モード A（プレースホルダ置換）** と **モード B（自動注入）** の 2 通りがあります。

#### モード A：プレースホルダ置換（推奨・確実）

任意のカスタムノードや複数ノードへ確実に値を流し込みたい場合は、以下のプレースホルダを JSON 内に記述します。

| プレースホルダ | 展開される値 | 記述位置の仕様 |
|---|---|---|
| `{{prompt}}` | `style_prefix` 結合済みの正プロンプト | JSON 文字列リテラル内（`"text": "{{prompt}}"`）。改行や `"` は JSON として自動エスケープ置換 |
| `{{negative}}` | リクエストまたは `default_negative` の負プロンプト | JSON 文字列リテラル内（`"text": "{{negative}}"`）。同上 |
| `{{checkpoint}}` | 設定中のモデル名 | JSON 文字列リテラル内（`"ckpt_name": "{{checkpoint}}"`） |
| `{{seed}}` | シード値（`LLM_IMAGE` での指定値、または自動生成 63bit 整数） | 数値位置（`"seed": {{seed}}`）と文字列位置（`"seed": "{{seed}}"`）の**両方**に対応 |
| `{{width}}` / `{{height}}` | 幅・高さ（`64..=4096` クランプ済み） | 数値位置・文字列位置の両方に対応 |
| `{{steps}}` | ステップ数（`1..=150` クランプ済み） | 数値位置・文字列位置の両方に対応 |
| `{{cfg}}` | CFG スケール（`0.0..=30.0`） | 数値位置・文字列位置の両方に対応 |

**コピペ可能な最小カスタム JSON 例（LoRA 1 段＋プレースホルダ＋`PreviewImage`）**:

```json
{
  "1": {
    "class_type": "CheckpointLoaderSimple",
    "inputs": { "ckpt_name": "{{checkpoint}}" }
  },
  "2": {
    "class_type": "LoraLoader",
    "inputs": {
      "lora_name": "your_style_lora.safetensors",
      "strength_model": 0.8,
      "strength_clip": 0.8,
      "model": ["1", 0],
      "clip": ["1", 1]
    }
  },
  "3": {
    "class_type": "CLIPTextEncode",
    "inputs": { "text": "{{prompt}}", "clip": ["2", 1] }
  },
  "4": {
    "class_type": "CLIPTextEncode",
    "inputs": { "text": "{{negative}}", "clip": ["2", 1] }
  },
  "5": {
    "class_type": "EmptyLatentImage",
    "inputs": { "width": {{width}}, "height": {{height}}, "batch_size": 1 }
  },
  "6": {
    "class_type": "KSampler",
    "inputs": {
      "seed": {{seed}},
      "steps": {{steps}},
      "cfg": {{cfg}},
      "sampler_name": "euler_ancestral",
      "scheduler": "normal",
      "denoise": 1.0,
      "model": ["2", 0],
      "positive": ["3", 0],
      "negative": ["4", 0],
      "latent_image": ["5", 0]
    }
  },
  "7": {
    "class_type": "VAEDecode",
    "inputs": { "samples": ["6", 0], "vae": ["1", 2] }
  },
  "8": {
    "class_type": "PreviewImage",
    "inputs": { "images": ["7", 0] }
  }
}
```

> [!NOTE]
> `{{prompt}}` を含むテンプレート（モード A）で `{{seed}}`・`{{width}}`・`{{height}}` プレースホルダを省略した場合の挙動:
> - **`seed`**: リクエスト側（`LLM_IMAGE` 等）で `seed` を明示指定するとサンプラーの数値 `seed` / `noise_seed` を上書きし、省略した場合はテンプレートに書かれた固定の数値シードを保持します。
> - **`width` / `height`**: リクエスト側で `width` / `height` が明示指定されると、モード B と同じくグラフ内の `EmptyLatentImage` / `EmptySD3LatentImage` ノードの数値を更新します。

#### モード B：未プレースホルダ（raw API JSON）の自動注入

書き出した API JSON をプレースホルダ書き換えなしでそのまま貼った場合（JSON 内に `{{prompt}}` が含まれない場合）、`emuera-rs` は次のルールで自動注入を試みます。

1. グラフ内から `KSampler` / `KSamplerAdvanced` / `SamplerCustom` / `SamplerCustomAdvanced` のいずれかを探します。
2. サンプラーの `positive` / `negative` 接続先リンクを起点に、`conditioning` リンクを **最大 4 ホップ** まで辿り、`text` または `prompt` という文字列入力を持つノード（`CLIPTextEncode` 等）を特定してプロンプトを差し替えます。
   - ネガティブプロンプトが空でない場合のみ負プロンプトノードも差し替えます（正ノードと同一ノードの場合は上書きしません）。
3. `{{seed}}` が無ければ、同じサンプラーの `seed` または `noise_seed` 入力を今回のシード値へ書き換えます（モード B ではリクエスト側で `seed` を省略した場合も毎回新しいシードへ書き換えます）。
4. 生成リクエスト側（ERB の `LLM_IMAGE` 等）で `width` / `height` が明示指定され、対応するプレースホルダが無い場合は、モード A・モード B を問わずグラフ内の全 `EmptyLatentImage` / `EmptySD3LatentImage` ノードの数値 `width` / `height` を更新します。

> [!TIP]
> カスタムサンプラーが特殊なノード名だったり、`FluxGuidance` 等を多段に挟んでいて「`KSampler の positive 接続先からテキストプロンプトノードを見つけられません`」というエラーになった場合は、API JSON 内のプロンプト箇所を直接 `{{prompt}}` / `{{negative}}` に書き換えて **モード A** として使ってください。

---

## 6. プレイヤー向け操作ガイド（挿絵タブ）

ゲーム側のスクリプト改造を一切行わずに、遊んでいる場面の挿絵を好きなタイミングで生成・保存できます。

### パネルの開き方

メニュー **`表示(&V)` → `AI アシストパネル(&A)`** で右側のドロワーを開き、タブから **「挿絵」** を選択します。

### 各ボタンと操作手順

| UI 要素 | 機能と使い方 |
|---|---|
| **キャラ外見タグ** | 場面にいるキャラ（相手・同室者・助手）ごとに、毎回同じ見た目で描くための固定タグを登録します。「場面のキャラを読み込む」で一覧を表示し、タグ欄を編集して「保存」。「LLM で下書き」は LLM が知っているキャラ（東方など）の原作の外見や素質から下書きを作ります（自動保存はしないので、確認してから保存してください）。「Danbooru で検索」は名前で Danbooru のキャラクタータグを探し、選ぶとそのキャラによく描かれる外見タグを辞書に登録します（下の「Danbooru 外見辞書」参照） |
| **場面の補足（任意・日本語可）** | 生成したい雰囲気や構図の補足（例：`夕暮れのカウンター越しに微笑んでいる`、`雨の夜の帰り道`）を自由に入力できます。空欄のままでも動作します |
| **「場面から一発生成」** | **（要：ComfyUI 有効、標準モードでは LLM も有効）** 現在の場面ログ・キャラクター情報・補足から英語プロンプトを自動生成し、そのまま ComfyUI で画像を生成して入力欄とギャラリーへ反映します |
| **「プロンプト作成」** | 軽量モードでは辞書から英語タグを作成します。標準モードでは直近のゲーム表示ログと場面のキャラクター（役割・外見タグ付き）、および入力した「場面の補足」をもとに LLM（`generate_scene_prompt`、`image_prompt` プロファイル優先・未設定時は `structured_json`）が英語プロンプト・ネガティブ・日本語要約を作成し、下の入力欄へ入れます。必要ならタグを手直ししてから「このプロンプトで生成」を押します |
| **生成サイズ / シード / 「ランダム」** | 出力サイズ（既定または `768×1024` / `1024×768` / `1024×1024` / `832×1216` / `1216×832`）と固定シード（空欄＝ランダム）を一時上書きできます |
| **「場面変化で自動挿絵」** | 有効時（既定オフ）、ゲームが安全な入力待ちへ到達し意味ある行が 3 行以上進んで場面が変化したときにクールダウン（既定 15 秒）付きで自動生成します。使用する接続先（軽量では ComfyUI のみ、標準では LLM と ComfyUI）がローカル接続または `allow_remote` のときだけ実行します |
| **英語プロンプト / ネガティブプロンプト欄** | 直接手入力または上記の作成結果を編集できます。設定の `style_prefix`（先頭未一致時）は生成時に付与され、ネガティブ欄が空欄なら設定の `default_negative` が使われます |
| **「このプロンプトで生成」** | **（ComfyUI 有効のみで動作）** 下の英語プロンプト欄・ネガティブ欄・サイズ・シードでそのまま ComfyUI へ生成リクエストを送ります |
| **ステップ進捗バー** | WebSocket（`/ws?clientId=...`）が接続できる環境では `step/max_steps` をリアルタイム表示します（未対応時はステータステキストのみ） |
| **「設定を再利用」** | ギャラリーで選択中の画像の `prompt`・`negative`・`seed`・サイズ（選択肢一致時）を入力欄へ復元します |
| **「拡大表示」 / プレビュークリック** | 選択中の画像をモーダルで大きく表示します（`Esc` または「閉じる」で終了） |
| **「一時保存フォルダを開く」** | 現在のバリアント用 `temp_images/<バリアント名>/`（未ロード時は `temp_images/`）を OS のファイラーで開きます |
| **ヘッダ右上の「中断」** | プロンプト生成中または ComfyUI 生成中に押すとリクエストをキャンセルし、ComfyUI 側へ `POST /interrupt` を送ります |
| **プレビュー・キャプション** | 生成が完了すると画像が表示され、その下にサイズ・所要時間・実際の使用プロンプト・**`保存先: <一時保存先パス>`** が表示されます |
| **生成履歴サムネイル** | そのセッションで生成した過去画像（最大 16 枚 / 64 MiB）がサムネイルで並び、クリックしていつでも表示を切り替えられます |
| **「保存…」** | 現在プレビュー表示中の画像を、ファイル保存ダイアログから任意のフォルダ・ファイル名でエクスポートします（形式は PNG / WebP / JPEG / GIF） |
| **「履歴をクリア」** | パネル上のサムネイル一覧とアプリ内メモリキャッシュを空にします（**ディスク上の `temp_images/` ファイルは削除しません**） |

### 自動プロンプトの精度を上げる

標準モードの「プロンプト作成」では、次の情報をもとに LLM がプロンプトを書きます。

- **描く人物**: 標準・軽量モードとも、相手役を1人だけ描く構図にします。主人公（あなた）の顔・手・体や同室者は画面に出さず、お茶を渡す場面なら相手がカップを持つ姿など、相手側から見える動作や反応で表現します。LLM に渡すキャラクター情報は相手役1人分です。相手役がいない場面は背景と小物を中心にします。手動で編集した最終プロンプトはそのまま使えます。
- **外見タグ**: 次の優先順で使います。相手（`TARGET`）の外見タグは、LLM が書き落としても生成プロンプトへ自動で補われます
  1. 挿絵タブの「キャラ外見タグ」で保存したタグ（`<app_data_dir>/comfy_appearance/<バリアント名>.json` に、キャラの `NAME` ごとに保存）
  2. Danbooru 外見辞書に登録されたタグ（キャラクタータグ＋外見タグ。下記参照）
  3. ゲームが CSTR に `画像タグ` / `外見タグ` / `外見` / `IMAGE_TAGS` / `APPEARANCE` という名前の項目を定義している場合、その値
- **場面の文章**: 画面の直近ログから、ボタンだけの行（コマンド一覧など）・区切り線・ゲージ・空行を除いた新しい文章を最大 24 行渡します
- **服装**: `[冠] [単] [袴]` のような装備欄は、直前の名前やステータス表示から相手役のものと判定できる場合に使います。主人公の欄と持ち主不明の欄は使いません。複数人分のタグが混じった初稿では、衣装・装飾品として認識したタグをいったん外し、相手役の外見タグと装備欄から補います。辞書にない衣装の細部は省略されることがあります。
- **素質（TALENT）**: 体型・種族など見た目に関わるものだけが使われます
- **プロンプト形式**: 設定の `prompt_style` が `auto` なら、使用中のモデル名から判定します

| 形式 | 判定されるモデル（ファイル名に含まれる語） | 書き方 |
|---|---|---|
| Danbooru タグ（`tags`） | 下記以外（SD1.5 / SDXL / Illustrious / Pony / NoobAI など） | 人数 → キャラ名タグ → 外見 → 表情 → ポーズ → 服装 → 構図 → 背景 → 光源 の順のタグ列 |
| タグ＋短文（`mixed`） | `anima` | 上記のタグ列の最後に、動作と構図を表す英文を 1 文 |
| 自然文（`natural`） | `flux` / `qwen_image` / `z_image` / `lumina` / `hidream` / `sd3` / `chroma` など | 2〜4 文の英語の説明文 |

**文字と容姿の自動補正**　LLM・軽量モードの下書きでは、引用された台詞や字幕・吹き出しのタグを取り除きます。タグ形式と Anima の混合形式では、会話を説明する英文も一部省くため、質問と返答が似た絵になることがあります。会話の違いを出すには、顔の向きや表情、手に持つ物を指定してください。ComfyUI 用にネガティブプロンプトも補います。CPU 版の Anima は CFG 1 のため、ネガティブプロンプトは使いません。

主役の外見タグがある場合、1人用に人数タグを整理してから髪色・髪の長さ・目の色・動物の耳と尾について、認識できた矛盾する指定を補正します。外見未登録の人物を自動登録することはありません。手入力した最終プロンプトにはこの補正をかけません。

> [!TIP]
> 品質タグ（`masterpiece, best quality` など）は LLM には書かせず、設定の「スタイル接頭辞」で付けます。モデルの推奨品質タグはスタイル接頭辞に入れてください。

ゲーム制作者は、`CSTR.CSV` に `10,画像タグ` のような項目を定義して値を入れておけば、プレイヤーが登録しなくても外見が固定されます。キャラ CSV ではカンマが区切り文字になるため、複数のタグは ERB で設定してください（文字列変数への `=` は右辺をそのまま文字列として代入します）。

```erb
; 1 は藍のキャラ登録番号
CSTR:1:画像タグ = yakumo ran, blonde hair, short hair, fox ears, nine tails, yellow eyes
```

### Danbooru 外見辞書

LLM は版権キャラの外見を覚えていないことが多く、髪色などを推測で書いてしまいます。Danbooru（イラスト投稿サイト）の公開 API を使うと、キャラの日本語名から **キャラクタータグ**（例: `八雲藍` → `yakumo_ran`）と、そのキャラの投稿によく付いている **外見タグ**（髪・目・耳・尻尾・服装・装飾品）を取得できます。取得結果は手元の辞書に保存され、以後は通信せずに使われます。

- **挿絵タブで 1 人ずつ**: 「キャラ外見タグ」の各キャラの「Danbooru で検索」を押し、検索語（初期値はキャラ名。読みやローマ字でも可）で探して候補（投稿件数つき）から選びます。日本語名で見つからないときは「LLM で英訳して検索」を押すと、LLM が名前をローマ字・英語名・Danbooru タグ候補に直し、そのすべてで検索した結果を一覧にします。選ぶとタグ欄に `yakumo ran, blonde hair, fox tail, …` が入り、辞書に登録されます。保存しなくても次のプロンプトから使われ、タグ欄を編集して「保存」すればそちらが優先されます。「該当なしにする」で一括取得の対象から外せます。「解除」で対応付けを消せます
- **設定からまとめて**: LLM 接続設定の ComfyUI セクションにある「Danbooru 外見辞書」の **「遊んでいるバリアントのキャラを一括取得」** を押すと、読み込み中のゲームのキャラ CSV（`chara*.csv`、番号 0 を除く）の名前を順に検索します。自動では実行されません
  - 「LLM で名前を英訳してから検索する」（既定でオン）の場合、まだ英訳していない名前を 30 人ずつ LLM に渡して、ローマ字・英語名・Danbooru タグ候補・原作（copyright）を答えさせ、辞書に保存します。英訳は 1 人につき 1 回だけで、LLM が使えないときは日本語名だけで検索します
  - 自動で登録するのは次の場合だけです。それ以外の曖昧な名前は「該当なし」として記録し、挿絵タブで手動で選べます
    - 日本語名が Danbooru の日本語別名と完全に一致し、原作が一致する（`ピクシー` はポケモンと女神転生の両方にあるため、原作 `megami_tensei` で絞る）か、原作が分からなくても他の候補より投稿数が十分多い
    - 英訳した名前が Danbooru のタグ名（`_(作品名)` を除いた部分）と一致し、修飾の作品名が原作と一致する（`jack_frost` → `jack_frost_(megami_tensei)`）
    - LLM がキャラごとに原作を答え、そのタグが実在する。原作のないオリジナルキャラに LLM が推測で付けたタグは採用しません
  - 原作は LLM の回答を優先し、空ならタイトルから推定します（`eraTW` → `touhou`、`eraMegaten` → `megami_tensei` など）。小さいモデルが読みを日本語のまま返した場合、かな表記の名前は内部でローマ字に直します
  - 登録済み・該当なしの名前は飛ばします（「『該当なし』になった名前も検索し直す」で再検索）。途中で「中止」でき、通信エラーが 3 回続くと止まります。サーバー負荷を避けるため、リクエストの間隔を 0.7 秒空けます

辞書は `<app_data_dir>/comfy_appearance/danbooru_dict.json` に保存されます。キャラクタータグごとの外見タグは全ゲーム共通、名前とキャラクタータグの対応はバリアントごとです。外見タグは、そのキャラの投稿の 25% 以上に付いているものから表情や一時的な動作を除き、身体の特徴や下着・露出を含む服装などの外見タグを最大 20 個選び、髪色・目の色・髪の長さ・耳と尻尾の種類はそれぞれ最も多いものだけを残します（よく一緒に描かれるキャラのタグが混ざるのを防ぐため）。取得済みの辞書は自動で再抽出されません。挿絵タブの「Danbooru から再取得」で登録済みのキャラクタータグを送信し、辞書を更新できます。手入力したタグは変更せず、保存済みの外見タグがあれば引き続き優先します。

> [!NOTE]
> 英訳にはゲームタイトルとキャラ名を LLM 接続設定の LLM へ送ります（外部送信ポリシーに従い、外部 LLM なら確認が出ます）。名前の知識が必要なため、小さすぎるモデル（4B 程度）では誤りが増えます。12B 程度以上を推奨します。Danbooru へ送るのはキャラ名（検索語）とキャラクタータグだけです。ゲームの文章や設定は送りません。通信は「検索」「候補の選択」「Danbooru から再取得」「一括取得」を押したときだけ行われ、外部送信ポリシーの設定とは別に扱われます。

> [!NOTE]
> ゲームのロード中や終了状態ではない「ゲームが読み込まれている状態」で「プロンプト作成」が有効になります。ゲームを開く前のランチャー表示中は無効化されます。

---

## 7. ゲーム制作者向け ERB スクリプト連携

ERB スクリプト制作者は、会話やイベントの展開に合わせて動的に挿絵を生成し、ゲーム画面の中へ直接表示できます。

### オプトイン宣言（`.ERH` ヘッダ）

既存の era スクリプトへの名前衝突を防ぐため、`.ERH` ヘッダファイルに `#LLM_ENABLE` を宣言したゲームでのみ `LLM_IMAGE` 命令および `LLM_IMAGE_READY()` 関数が有効化されます（テキスト系の `LLM_*` と共通のオプトインです）。

```erb
#LLM_ENABLE
#LLM_EXPOSE CFLAG:好感度, CSTR:気分, CSTR:関係
```

> [!IMPORTANT]
> すべての `LLM_*` 命令と同様、**`LLM_IMAGE` も `#FUNCTION` / `#FUNCTIONS`（式中関数）の中からは呼び出せません**。必ず通常の `@` ラベル関数から呼び出してください。

### 関数・命令リファレンス

#### `LLM_IMAGE_READY()`（式中関数・整数）

```erb
IF LLM_IMAGE_READY()
    ...
ENDIF
```

- ホスト側（GUI の画像生成設定、または `emuera-cli ai-playtest` の設定）で `comfyui.enabled == true` のとき **`1`**、無効または非対応環境（`emuera-cli run` 等）では **`0`** を返します。
- 挿絵生成処理の前には必ず `IF !LLM_IMAGE_READY()` で分岐し、無効環境でもエラーにならずゲームが進むフォールバックを用意してください。

#### `LLM_IMAGE` 命令（非同期）

```erb
LLM_IMAGE prompt, gid[, sprite_name[, negative[, width[, height[, seed]]]]]
```

| 引数 | 型 | 必須 / 省略時 | 動作・詳細 |
|---|---|---|---|
| `prompt` | 文字列 | 必須 | 画像生成に使う英語タグ・説明文。設定の `style_prefix` が非空で先頭一致していなければ先頭へ自動付与 |
| `gid` | 整数 | 必須 | 取得した画像データを読み込む Emuera グラフィックス ID（`G` オブジェクト）。既存の立ち絵等と番号が衝突しないよう注意 |
| `sprite_name` | 文字列 | 任意（`""`） | 空でない名前を指定すると、読み込んだ `G:<gid>` 全体を指す `SpriteG` スプライトを同名で自動登録（同名が既にあれば上書き） |
| `negative` | 文字列 | 任意（`""`） | 省略または空文字時は設定の `default_negative` を使用 |
| `width` | 整数 | 任意（`<=0` で設定値） | 生成幅（px）。`> 0` 指定時は設定の `width` を上書き（64〜4096 にクランプ） |
| `height` | 整数 | 任意（`<=0` で設定値） | 生成高さ（px）。`> 0` 指定時は設定の `height` を上書き（64〜4096 にクランプ） |
| `seed` | 整数 | 任意（`<0` で乱数） | `>= 0` を渡すとシード値を固定。省略または負数の場合は毎回ランダムな 63-bit 正整数を使用 |

**実行後の状態 (`RESULT` / `RESULTS` / `LLM_LAST_ERROR()`)**:

- 実行中は VM が待機状態（`AwaitAsync`）になり、GUI 下部へ **`ComfyUI で画像を生成中…`** と **「中断」** ボタンが表示されます。
- 成功時:
  - `G:<gid>` が生成画像で作成（既存 `gid` は置き換え）され、`sprite_name` が非空なら同名スプライトも登録されます。
  - 同時に `<emuera-rs>/temp_images/<バリアント名>/` へ一時保存されます。
  - `RESULT = 0`（`AsyncLlmStatus::Ok`）
  - `RESULTS` = `sprite_name`（`sprite_name` が空文字のときは ComfyUI 応答のファイル名等、ホスト側が返した文字列）
- 失敗・中断時（`RESULT != 0`）:
  - **`1` (`OfflineOrError`)**: ComfyUI 無効、未設定エラー、HTTP エラー、ノードエラー等
  - **`2` (`Timeout`)**: 設定の `timeout_secs` 超過
  - **`3` (`Cancelled`)**: ユーザーが「中断」ボタンを押した、または進行セッション中断
  - **`5` (`RemoteBlocked`)**: `local_only` で外部送信ブロック、または確認ダイアログでユーザー拒否
  - 詳細メッセージは `LLM_LAST_ERROR()` から取得できます。

### 実例 1：最小限のオフライン互換パターン

```erb
@SHOW_SIMPLE_SCENE
#DIM GID = 10
IF !LLM_IMAGE_READY()
    PRINTL （ComfyUI が無効なため挿絵表示をスキップしました）
    RETURN 0
ENDIF

LLM_IMAGE "1girl, solo, sunset classroom, warm light, anime style", GID, "SCENE_ILLUST"
IF RESULT != 0
    PRINTFORML （挿絵の生成に失敗しました: STATUS={RESULT} / %LLM_LAST_ERROR()%）
    RETURN 0
ENDIF

HTML_PRINT "<img src='SCENE_ILLUST' height='1200'>"
FOR LOCAL, 0, 12
    PRINTL
NEXT
RETURN 1
```

### 実例 2：LLM と連動して場面タグを自動生成する（同梱デモ `examples/llm-demo` の `[112]`）

同梱デモ [`examples/llm-demo`](../examples/llm-demo/README.md) の [`ERB/TALK.ERB`](../examples/llm-demo/ERB/TALK.ERB)（`@場面挿絵生成`）では、**LLM で現在のキャラクター設定・気分・補足文から英語タグを組み立て、ComfyUI で描いて即座にコンソールへ表示する** 実践的な流れを実装しています。

- **処理の流れ**:
  1. `LLM_IMAGE_READY()` が `0` なら設定案内を出して終了。
  2. ユーザーから場面の補足を `INPUTS` で受け取る。
  3. `LLM_READY()` が `1` なら `LLM_CHARA_PROFILE(TARGET, 1200)` を添えて `LLM_CHAT` を呼び、1 行の英語 Danbooru/SDXL タグを得る（LLM 無効または失敗時は、キャラの気分 `CSTR:TARGET:気分` を差し込んだ既定の英語タグへ安全にフォールバック）。
  4. `LLM_IMAGE 英語プロンプト, 10, "DEMO_SCENE"` で画像を生成して `G:10` / スプライト `DEMO_SCENE` へ読み込む。
  5. `HTML_PRINT "<img src='DEMO_SCENE' height='1400'>"` を出力し、画像高さに合わせて `FOR LOCAL, 0, 14` で改行を入れて後続行との重なりを防ぐ。

### スクリプト実装時の注意点

- **行送り（`PRINTL`）を忘れない**: `HTML_PRINT "<img src='...' height='1400'>"` の `height` は 1 行の高さ＝`100` を基準とした百分率（`1400` ≒ 14 行分）です。表示後に `PRINTL` で同じ行数だけ空行を進めないと、次のメッセージと画像が重なります。
- **`gid` の衝突に注意**: 既存の立ち絵システム等と番号が被らない専用の `gid` 帯を予約して使ってください。
- **スプライト名は固定識別子にする**: `sprite_name` にユーザー入力や LLM 出力文字列をそのまま使わず、`"DEMO_SCENE"` のような安全な英数字固定名を指定してください。本文側にプロンプト等を出したい場合は必ず `LLM_ESCAPE_HTML()` を通してから `HTML_PRINT` に渡してください。
- **ERB 文字列補間構文の注意**: ERB の `@"..."` 内では数値変数・数値式を `{VAR}`、文字列変数を `%STRVAR%` で展開します（例：`{DAY}日目`）。数値変数を `%DAY%` と書くと `%%の中の式が文字列式ではありません` エラーになります。

### `emuera-cli` での扱い

- **通常実行モード (`emuera-cli run`)**: 非同期リクエストを処理しないため、`LLM_IMAGE_READY()` は常に **`0`** を返し、ComfyUI とは通信しません。
- **AI プレイテストモード (`emuera-cli ai-playtest`)**: `--llm-config <path>` で渡した設定ファイル内の `comfyui.enabled` が `true` の場合に `LLM_IMAGE_READY() == 1` となり、実際の ComfyUI へリクエストを送れます（外部 URL を使うには `--allow-remote` が必須、`local_only` の場合は `--allow-remote` でも拒否）。モックファイル指定時（`--mock-script`）は実サーバーなしで応答を再生できます。

---

## 8. 生成画像の保存先とキャッシュ管理

ComfyUI 連携で取得した画像は、ゲームの既存フォルダやセーブデータ領域を一切変更せず、専用の保存経路で管理されます。

### 自動一時保存フォルダ（`<emuera-rs>/temp_images/<バリアント名>/`）

AI アシスト「挿絵」タブで生成した画像・ERB の `LLM_IMAGE` で生成した画像の **両方** が、生成成功時に自動でディスクへ一時保存されます。

- **ベースディレクトリの決定順**（`apps/tauri/src-tauri/src/ai.rs` の `resolve_comfy_temp_dir`）:
  1. **開発ビルド**（`target/debug` または `target/release` 配下で親階層に `Cargo.toml` がある実行環境）:  
     **`<リポジトリルート>/temp_images/<バリアント名>/`**（`.gitignore` 登録済み）
  2. **ポータブル配布版**（通常の実行ファイル配置）:  
     **`<実行ファイルのあるフォルダ>/temp_images/<バリアント名>/`**
  3. **書き込み権限がない場合のフォールバック**（`Program Files` 配下への配置など）:  
     **`<app_data_dir>/temp_images/<バリアント名>/`**
- **`<バリアント名>` の決定規則**（`variant_folder_name`）:
  1. 開いているゲームフォルダのディレクトリ名（末尾要素・最大 64 文字）
  2. 取得できない場合は `game_title`（`"Emuera"` を除く）
  3. どちらも空なら `_default`
  - Windows 禁止文字（`<>:"/\|?*`）や制御文字は `_` へ置換され、`CON` / `PRN` / `AUX` / `NUL` / `COM1`〜`COM9` / `LPT1`〜`LPT9` などの予約名は先頭に `_` を付けて安全化されます。
- **ファイル名規則**:
  - 形式: `<YYYYMMDD_HHMMSS_mmm>_<タグ>_seed<シード値>[_<連番>].<png|webp|jpg|gif>`
  - 日時は **UTC** 基準（ミリ秒まで）、`<タグ>` は挿絵タブ経由なら `panel`、ERB 経由なら `script`（`sprite_name` 指定時は `script_<sprite_name>`）になります。
  - `create_new(true)` で新規作成するため、同時刻・同シードが重なっても連番を振って既存ファイルを上書きしません。

> [!IMPORTANT]
> **自動ローテーション（既定は無制限）**: 既定（`temp_max_files = 0`・`temp_max_mb = 0`）では `temp_images/` 配下の画像は自動削除されません。上限を設定すると、生成成功時に同じバリアントフォルダ内の古い画像ファイル（非画像・シンボリックリンク・今回生成分を除く）から順に自動削除されます。「履歴をクリア」ではディスク上のファイルは削除されません。

### アプリ内メモリキャッシュと ComfyUI 側の保存挙動

- **セッション内メモリギャラリー（挿絵タブ用）**:
  - アプリ内メモリに最大 **16 枚** または合計 **64 MiB** まで保持し、WebView2 からはカスタムプロトコル `http://emuera.localhost/comfy/<id>`（`Cache-Control: no-store`）で高速表示します。
  - 上限を超えると古いエントリからメモリ上から追い出されます（ディスク上の `temp_images/` からは消えません）。
- **ComfyUI 側の `output/` を汚さない仕組み**:
  - 組み込みワークフローの最終ノードは `SaveImage` ではなく **`PreviewImage`** を使用しているため、ComfyUI 側の `output/` フォルダにはファイルが溜まりません（ComfyUI 再起動時に整理される `temp/` 領域のみを使用します）。

---

## 9. 単一 GPU 運用とセキュリティ・外部送信ポリシー

### 単一 GPU（VRAM 16GB クラス等）でローカル LLM と併用するコツ

LM Studio などのローカル LLM と ComfyUI を 1 枚の GPU 上で動かす場合、両方のモデルが同時に VRAM へ載ると **VRAM 溢れによる極端な生成速度低下** や **CUDA Out of Memory** が発生します。

1. **`free_vram_after` をオンにする**  
   設定画面の **「生成後に ComfyUI の VRAM を解放する (/free)」** を有効にすると、ComfyUI での画像生成が終わるたびに `POST /free` で ComfyUI 側のモデルと VRAM キャッシュを解放するため、次のローカル LLM 推論（例：次の場面のプロンプト自動生成）へスムーズに VRAM を明け渡せます。
2. **「プロンプト作成」や `[112]` を使う場合の LLM サイズ選定**  
   VRAM をほぼ使い切る大規模なローカル LLM を常駐させたまま ComfyUI を叩くと競合します。画像生成を頻繁に行うプレイでは、LM Studio で軽量・中量級のモデルを選ぶか、使用しない側のモデルをアンロードしてから運用してください。
3. **量子化（`unet_weight_dtype`）と解像度で VRAM を節約する**  
   UNET 系の重量級モデル（Flux / HiDream / Qwen-Image 等）で VRAM が厳しい場合は、量子化版モデルを選び `unet_weight_dtype` に `fp8_e4m3fn` 等を設定するほか、`width` / `height` を抑えると安定します。

### セキュリティ・プライバシー保護と外部送信ポリシー

- **厳密な `LOCAL` / `REMOTE` 判定**:  
  LLM 本体と同じく、`base_url` のホスト部が **`localhost`**（大小文字不問、サブドメイン不可）・**`127.x.x.x`**・**`[::1]`** のいずれかに厳密一致する場合のみ `LOCAL` と判定します。HTTP リダイレクトは全面無効（`Policy::none()`）、`LOCAL` 判定時は環境変数プロキシも無効（`no_proxy()`）にします。
- **独立した 3 段階外部送信ポリシー（`comfyui.remote_policy`）**:
  - `local_only`（推奨・既定）: ループバック以外への送信をすべてブロック
  - `confirm_remote`: 外部ホストへ送るたびに確認モーダル（「外部サービスへの送信確認」）を表示
  - `allow_remote`: 確認モーダル無しで外部ホストへの送信を許可
- **確認モーダルとワンタイムトークン紐付け**:  
  `confirm_remote` で「今回のみ送信する」を承認すると、128-bit 乱数によるワンタイムトークン（有効期限 120 秒）が **送信先 URL・プレビュー・リクエスト ID・プロンプト・サイズ・steps・cfg・seed・モデル構成（`loader_mode` / `checkpoint` / `unet_name` / `clip_name` / `clip_name2` / `vae_name`）・カスタム JSON・API キー** へ厳密にバインドされます。承認後に設定を変えた場合はそのトークンは無効になり再確認が求められます。
- **下書きテスト時の厳しい側ポリシー強制**:  
  設定ダイアログ上で保存前に「モデル一覧を取得」「ComfyUI 接続テスト」を押した場合、**保存済み設定と下書き設定のうち厳しい方** のポリシーが適用されます。リモートサーバーの接続テストをしたい場合は、先に `confirm_remote` 等で一度保存してから実行してください。
- **API キー・パスの伏せ字化**:  
  `api_key` はデバッグ出力・HTTP エラー文・トレースログ内ですべて `<redacted>` に置き換えられ、画面やログへ漏洩しません。

---

## 10. トラブルシューティング

### 症状別の原因と対処

#### 1. `clip input is invalid: None` または `vae input is invalid: None` が出る
- **原因**: Anima / Flux / Z-Image / Qwen-Image など、チェックポイント本体に CLIP や VAE が同梱されていないモデルを `CheckpointLoaderSimple` 単体（外部 CLIP / VAE 空欄）で読み込んだためです（発生時は `emuera-rs` がエラー文末尾へ日本語ヒントを自動付与します）。
- **対処**:
  1. ComfyUI の `models/text_encoders/` と `models/vae/` に必要なファイルが入っているか確認します。
  2. 設定ダイアログで **「モデル一覧を取得」** → **「モデル選択（自動設定）」** からモデルを選び直すか、**「現在のモデルから自動補完」** を押します。
  3. 見つからない場合は、第 4 章の対応表を参考に **「外部 CLIP 1」**（必要なら **「外部 CLIP 2」**）・**「CLIP タイプ」**・**「外部 VAE」** を手動指定して保存します。

#### 2. 「モデルが見つかりません（0 件）」になる
- **原因**: ComfyUI の `models/checkpoints`・`models/diffusion_models`・`models/text_encoders`・`models/vae` にモデルが置かれていない、または ComfyUI 起動後に配置してまだ再読み込みされていない状態です。
- **対処**: ファイルの配置フォルダを確認し、ComfyUI を再起動（または ComfyUI 側のモデルリフレッシュ）してから再度 **「モデル一覧を取得」** を押してください。

#### 3. ComfyUI 接続テストが失敗する（接続拒否 / タイムアウト / ポリシーブロック）
- **原因と対処**:
  - **接続拒否**: ComfyUI が起動していないか、待ち受けポートが `8188` と異なります。ComfyUI の URL と `--port` 引数を確認してください。
  - **外部送信ポリシーによるブロック**: LAN 内の別 PC（例：`http://192.168.1.50:8188`）を指定している場合、ループバック以外は `REMOTE` 扱いのため初期設定の `local_only` では接続できません。`ComfyUI 外部送信ポリシー` を `confirm_remote` または `allow_remote` に変更し **一度「保存」してから** テストしてください。
  - **認証エラー (401/403)**: リバースプロキシ等で認証をかけている場合は `ComfyUI API キー / Bearer` を入力してください。

#### 4. 自動設定したのに画像が真っ黒になる／激しく崩れる
- **原因**: `CLIP タイプ`（`clip_type`）や `Latent 形式`（`latent_type`）、または `CFG` / `Steps` / VAE がモデルのアーキテクチャと噛み合っていません（例：Anima に `qwen_image` や `EmptySD3LatentImage` を設定した、Flux に `cfg: 7.0` や `standard` 4ch Latent を使った、SDXL に別アーキテクチャの VAE を指定した等）。
- **対処**: [第 4 章のモデル系統別一覧表](#4-モデル系統別の構成ガイドと自動設定) と照らし合わせ、以下を確認してください。
  - **Anima 系**: `clip_type = "stable_diffusion"`、`latent_type = "standard"`、`vae = qwen_image_vae*`、`steps = 30` / `cfg = 4.0`（Turbo は `10` / `2.0`）
  - **Flux / Z-Image / Qwen 系**: `latent_type = "sd3"`、`vae = ae.safetensors`（Qwen は `qwen_image_vae*`）、Flux/Z-Image-Turbo は `cfg = 1.0` 前後
  - **SDXL / Illustrious / Pony 系**: 基本は外部 CLIP / VAE を **空欄** にして同梱のものを使用、`latent_type = "standard"`

#### 5. 生成が極端に遅い／VRAM 不足（OOM）／タイムアウトする
- **対処**:
  - **「生成後に ComfyUI の VRAM を解放する (/free)」** をオンにし、他のローカル LLM 等と VRAM を分け合うようにしてください。
  - 解像度（`width` / `height`）や `steps` を少し下げる、あるいは `UNET 量子化` に `fp8_e4m3fn` 等を試してください。
  - 重量級モデルで初回ロードや高解像度生成が 180 秒を超える場合は、`タイムアウト`（最大 `600` 秒）を延長してください。

#### 6. カスタムワークフロー JSON で「`KSampler` ノードが見つかりません」や解析エラーが出る
- **原因**: ComfyUI の通常 **「Save」**（UI レイアウト用 JSON）を貼っている、または独自サンプラーノード構成で自動探索が辿れない状態です。
- **対処**:
  - ComfyUI で **「Save (API Format)」 / 「Export (API)」** から書き出し直してください。
  - [第 5 章のモード A](#モード-aプレースホルダ置換推奨確実) に従い、書き出した JSON 内のプロンプト文字欄へ `{{prompt}}` / `{{negative}}`（および必要に応じて `{{seed}}`・`{{width}}`・`{{height}}`・`{{steps}}`・`{{cfg}}`）を直接記述してください。

#### 7. 「動画生成系モデルのため標準 txt2img の自動設定対象外です」と出た
- **原因**: `wan2.*` / `minimax` / `ltxv` / `cogvideo` / `hunyuan_video` / `mochi` といった動画生成モデルは、標準の静止画 txt2img パイプラインとノード構成が異なります。
- **対処**: `emuera-rs` の標準機能は静止画（PNG / WebP / JPEG / GIF）前提のため、静止画系モデルを選ぶか、どうしても別グラフを使いたい場合は末尾が静止画出力（`PreviewImage` / `SaveImage`）になる API 形式カスタムワークフロー JSON を用意してください。

#### 8. `temp_images/` のファイルが増えてディスクを圧迫している
- **仕様と対処**: 一時保存された画像は自動で削除されない仕様です（挿絵タブの「履歴をクリア」もメモリ上のサムネイルだけを消去します）。不要になったタイミングで `<emuera-rs>/temp_images/`（または中のバリアント別フォルダ）を手動で削除・整理してください。
