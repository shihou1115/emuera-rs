# ブランチ監査レポート（v0.1.8）

> **重要注記**: 恒久ブランチの削除には必ず **mao の明示的承認** が必要です。本監査時点では、ローカル・リモートを問わずブランチ削除を一切実行していません。
>
> **恒久ブランチと一時 worktree ブランチの分離について**: `master` や `feat/v0.1.8` などの恒久リポジトリブランチと、Wave 1 作業用の一時 worktree ブランチ（`swarm-*` および `t3/*`）は性質が異なります。一時 worktree ブランチが古い（stale）放置ブランチと誤認されないよう、本表では明確に分離して記載しています。

---

## Category 1: `master` にマージ済み（mao 承認後に削除候補）

### ローカルブランチ（`master` を除く全 10 件）

| ブランチ名 | 短縮 SHA | 日付 | コミットメッセージ（件名） |
|---|---|---|---|
| `feat/comfyui-image-generation` | `dc43442` | 2026-12-04 | chore: release v0.1.5 |
| `feat/english-ui-image-tab` | `b9d9dc9` | 2026-12-06 | test(tauri): skip the real-game smoke test when the local game is missing (CI) |
| `feat/image-prompt-fidelity` | `0be2473` | 2026-12-06 | refactor(cli,runtime): drop needless borrows in ci_join calls |
| `feat/llm-brushup` | `5e2a924` | 2026-12-01 | chore: release v0.1.1 |
| `feat/llm-profile-and-demo` | `933035f` | 2026-12-02 | chore: release v0.1.3 |
| `fix/english-ui-polish` | `4f170c1` | 2026-12-06 | fix(ui): English UI polish: textarea placeholders, roles, macro groups, tab and model row layout |
| `fix/llm-model-picker` | `d89a759` | 2026-12-05 | refactor(core,data,runtime): restore exec_ops exhaustiveness and tighten audit items |
| `perf/long-play-speed-and-toint` | `e8969e9` | 2026-12-02 | chore: release v0.1.2 |
| `perf/memory-and-speed-v2` | `d89a759` | 2026-12-05 | refactor(core,data,runtime): restore exec_ops exhaustiveness and tighten audit items |
| `perf/reduce-memory-usage` | `c1e3161` | 2026-12-04 | chore: release v0.1.4 |

### リモートブランチ（`origin/master` を除く全 11 件）

| ブランチ名 | 短縮 SHA | 日付 | コミットメッセージ（件名） |
|---|---|---|---|
| `origin/chore/v0.1.7-release-exe-rename` | `221476d` | 2026-12-07 | chore(release): rename packaged GUI binary to emuera-rs and update v0.1.7 notes |
| `origin/feat/comfyui-image-generation` | `dc43442` | 2026-12-04 | chore: release v0.1.5 |
| `origin/feat/diag-analysis` | `4d6fbf6` | 2026-12-07 | feat(tauri,llm): Damerau-Levenshtein candidates, FINDELEMENT array type hint, and structured max_tokens floors |
| `origin/feat/english-ui-image-tab` | `b9d9dc9` | 2026-12-06 | test(tauri): skip the real-game smoke test when the local game is missing (CI) |
| `origin/feat/image-prompt-fidelity` | `0be2473` | 2026-12-06 | refactor(cli,runtime): drop needless borrows in ci_join calls |
| `origin/feat/llm-brushup` | `5e2a924` | 2026-12-01 | chore: release v0.1.1 |
| `origin/feat/llm-profile-and-demo` | `933035f` | 2026-12-02 | chore: release v0.1.3 |
| `origin/fix/english-ui-polish` | `4f170c1` | 2026-12-06 | fix(ui): English UI polish: textarea placeholders, roles, macro groups, tab and model row layout |
| `origin/fix/wide-char-width-and-default-window` | `ba8cb52` | 2026-12-07 | fix(console,demo): measure wide characters as two cells and widen the demo window |
| `origin/perf/long-play-speed-and-toint` | `e8969e9` | 2026-12-02 | chore: release v0.1.2 |
| `origin/perf/reduce-memory-usage` | `c1e3161` | 2026-12-04 | chore: release v0.1.4 |

- **参照エイリアス**: `origin/HEAD -> origin/master`（削除対象外のリモートデフォルトブランチ参照）

---

## Category 2: 未マージ（保持・要確認）

### 恒久ブランチ（ローカル・1 件）

| ブランチ名 | 短縮 SHA | 日付 | コミットメッセージ（件名） | 備考 |
|---|---|---|---|---|
| `feat/v0.1.8` | `9fafac7` | 2026-12-07 | docs: add v0.1.8 development roadmap | 稼働中の v0.1.8 統合ブランチ（保持） |

### Wave 1 一時作業用 worktree ブランチ（`swarm-*` / `t3/*`・全 6 件）

> これらは進行中または試行された Wave 1 ワーカー用の一時 worktree ブランチであり、古い恒久ブランチ（stale）ではありません（統合完了後に順次整理）。

| ブランチ名 | 区分・状態 |
|---|---|
| `swarm-claude-contracts-39f9f21e` | empty initial attempt refs on `9fafac7`（初回試行時の空参照） |
| `swarm-claude-refactor-aae37b2a` | empty initial attempt refs on `9fafac7`（初回試行時の空参照） |
| `swarm-claude-contracts-80eaddd0` | active `/swarm` Wave 1 worktrees（稼働中） |
| `swarm-claude-refactor-fbdd8fcd` | active `/swarm` Wave 1 worktrees（稼働中） |
| `t3/large-benchmark-baseline` | Codex Wave 1 worktrees（統合対象） |
| `t3/split-erb-loader-modules` | Codex Wave 1 worktrees（統合対象） |

### リモート未マージブランチ（`git branch -r --no-merged master`）

- 該当なし（0 件）

---

## Category 3: 稼働中（`master` / `feat/v0.1.8`）

| ブランチ名 | 位置づけ | 短縮 SHA | 日付 | コミットメッセージ（件名） |
|---|---|---|---|---|
| `master` | アクティブなベースブランチ | `067a39a` | 2026-12-07 | Merge pull request #29 from shihou1115/chore/v0.1.7-release-exe-rename |
| `origin/master` | リモート追跡ベースブランチ | `067a39a` | 2026-12-07 | Merge pull request #29 from shihou1115/chore/v0.1.7-release-exe-rename |
| `feat/v0.1.8` | 稼働中の v0.1.8 統合ブランチ | `9fafac7` | 2026-12-07 | docs: add v0.1.8 development roadmap |
