# emuera-rs v0.2.5 開発ロードマップ

- **目的**: 実験的機能の画像生成を、GPU と ComfyUI がなくても使えるようにする。
- **方針**: ComfyUI は選択肢として残し、既存の設定はそのまま動かす。モデルとエンジンは同梱せず、同意を得てからダウンロードする。

## 実施項目

- [x] CPU エンジン（stable-diffusion.cpp `sd-server` + Anima Turbo）の導入・起動・自動停止
- [x] 画質 3 段階（速い / 標準 / 高画質）と 2 段階生成、タイル分割デコード
- [x] 設定画面、導入の進み具合の表示、5 言語対応
- [x] 自動挿絵の CPU 向け調整（「速い」固定、60 秒の間隔）
- [x] ガイド（[`CPU_IMAGE_GUIDE.md`](CPU_IMAGE_GUIDE.md)）
- [ ] Linux 実機での確認
- [ ] リリース準備

## 見送った項目（後続で検討）

- anima-cpu の修正や AVX-VNNI 対応を含む自前の Windows ビルド
- Vulkan ビルド
- LoRA の変換、SnapRef
- 256×256 での生成（画質が不足するため不採用）
