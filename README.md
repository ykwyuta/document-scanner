# document-scanner — Document Scanner

スマートフォンのカメラで **ホワイトボード・書類・本・雑誌** を撮影し、四隅を検出して
**台形 (射影) 補正** した画像を **JPG** (1 枚撮影) または **PDF** (連続撮影) にします。

- **Pure Rust** 実装 (矩形検出・射影補正・画質補正・JPEG/PDF 生成・UI ロジックすべて Rust)
- [qrcode-enhanced](https://github.com/ykwyuta/qrcode-enhanced) (QR File Transfer) と同じ技術スタック:
  コアはプラットフォーム非依存のクレート、スマートフォン向けは **WebAssembly** (wasm-bindgen + web-sys)、
  Cloudflare Workers に静的サイトとしてデプロイ、PWA / オフライン対応
- **四隅は人が調整できる**: 自動検出した四隅を、拡大鏡を見ながらドラッグで微調整 (辺ごとの移動も可)。
  連続撮影のページも後から開いて四隅・補正・回転をやり直せる
- 画像は端末の外に送信されません (すべて端末内の WebAssembly で処理)
- **Android ネイティブアプリ** — 同じ Rust コアを JNI で呼ぶ Kotlin (Jetpack Compose + CameraX) 版
- **Linux 向け CLI** — 撮影済みの画像ファイルを補正して JPG / PDF に

## 使い方 (スマートフォン)

| モード | 流れ | 出力 |
|---|---|---|
| **1 枚撮影** | 撮影 → 四隅を調整 → 補正 (フィルタ・回転) | **JPG** (PDF でも保存可) |
| **連続撮影** | 撮影するたびにページを追加 → ページ一覧で確認・並べ替え・再調整 | **PDF** (全ページを 1 ファイル) |

1. 「1 枚撮影」か「連続撮影」を選んで「カメラで撮影」。プレビュー中も書類をリアルタイムに検出し、**緑の枠**で表示します。
2. シャッターを押すと高解像度で撮影し、その画像で四隅を検出し直して精密化します。
3. 四隅の調整画面で **● をドラッグ**。指で隠れる部分は拡大鏡 (3 倍) に表示されます。
   辺の中央の ● は辺を平行移動します。「自動検出」で検出結果に戻し、「画像全体」で画像の四隅にします。
4. 「補正する」で長方形に補正。フィルタを選び、必要なら回転して保存 / 共有します。

- 連続撮影では既定で四隅の確認を省略し、撮影したらすぐ次のページを撮れます (設定で 1 枚ごとの確認に変更可)。
  ページはサムネイルの一覧から開いて、四隅の再調整・フィルタ変更・回転・削除・並べ替えができます。
- 「自動」を ON にすると、書類が 1.2 秒静止したときに自動でシャッターを切ります。一度撮ると書類が動く
  (ページをめくる) までは次を撮らないので、本をめくりながらの連続撮影に使えます。
- 「画像を読み込む」で撮影済みの写真も補正できます (複数選ぶと連続撮影のページとして追加)。
- ライト (対応端末)、画面スリープ抑止 (Wake Lock)、共有シート (Web Share API / iOS では写真に保存)、
  保存前にページを閉じようとしたときの確認に対応。

### フィルタ

| フィルタ | 内容 |
|---|---|
| **くっきり** (既定) | 紙・ホワイトボードの地の色を推定して割り算し、照明ムラ・影・色かぶりを除去。地を白く、文字やマーカーを濃く・鮮やかに |
| 元の色 | 補正なし |
| グレー | 照明ムラを除いたグレースケール |
| 白黒 | 照明ムラを除いてから Sauvola 法で局所二値化。PDF には 1 bit/画素 (Deflate) で埋め込むので小さい |

画質は 標準 (長辺 2000px) / 高画質 (3200px) / 小さめ (1400px) から選べます。
PDF の用紙は「画像に合わせる」(長辺 = A4 の長辺) / A4 / レター (画像の向きに合わせて縦横)。

## 仕組み

```
カメラ ─┬─ プレビュー (長辺 360px に縮小) ─ 検出 ─ 平滑化 ─ 緑の枠 / 自動シャッター
        └─ シャッター: 静止画 (ImageCapture) または動画フレーム
              └─ 検出 (縮小画像) ─ 精密化 (元解像度) ─ 四隅の調整 (人) ─ 射影補正 ─ 回転 ─ フィルタ ─ JPEG / PDF
```

### 矩形検出 (`docscan_core::detect`)

1. 長辺 400px に平均縮小し、ガウスぼかし
2. **RGB の各チャンネルで Sobel 勾配**を求め、最も強いチャンネルを採用 (白い紙と白っぽい机のように、明るさが近くても色の違いで輪郭を拾う)
3. 非極大抑制 + ヒステリシスしきい値 (Canny)。しきい値は平坦部のノイズ (勾配の中央値) を基準にし、文字の多いページでも背景との差が小さい輪郭を落とさない
4. **勾配方向つき Hough 変換**で直線候補を抽出 (各エッジ画素は自分の法線方向 ±2° にだけ投票)
5. 「ほぼ向かい合う 2 本 × 2 組」から凸四角形を作り、各辺に沿ったエッジの連続性で採点。
   **勾配の向きと極性 (内側が明るい/暗い) が辺全体で揃っている**エッジだけを数えるので、文字の行 (極性が交互) では高得点にならない
6. 十分なスコアの候補のうち最も外側 (面積最大) を選ぶ (内側の文字のブロックや枠線を避ける)
7. 辺の近くのエッジ画素に直線を当てはめ直し、角を交点としてサブピクセル精度で求める

### 精密化 (`docscan_core::refine`)

縮小画像で求めた四隅を元画像の解像度で補正します。各辺に垂直な方向に明るさの断面を 48 か所で取り、
最も急な段差 (極性が辺全体で揃うもの) の位置を放物線補間で求め、外れ値を除きながら直線を当てはめます。

### 射影補正 (`docscan_core::warp`)

- **縦横比の推定**: Zhang & He の方法 (*Whiteboard scanning and image enhancement*) で、画像中心を主点として
  四隅から焦点距離を求め、元の長方形の縦横比を復元します。向かい合う辺が画像上で平行で焦点距離が求まらない場合は、
  スマートフォンの標準的な画角を仮定します
- 出力サイズは元画像での辺の長さに合わせ (拡大しすぎない)、長辺を画質設定の上限に収めます
- 4 点対応のホモグラフィ (8 元連立方程式) で逆写像し、双一次補間 (大きく縮小するときは 2×2 / 3×3 点の平均) でサンプリング

### 画質補正 (`docscan_core::enhance`)

画像をブロック (長辺の 1/40) に分け、チャンネルごとに明るい側の分位点 (90%) を地の色とします。
写真やベタ塗りで地が見えないブロック (周囲より暗い) は周囲から補間し、滑らかにつないでから各画素を割ります。

### PDF (`docscan_core::pdf`)

依存クレートなしの最小限の PDF 1.4 ライタです。カラー・グレーは JPEG をそのまま (`DCTDecode`)、
白黒は 1 bit/画素を `FlateDecode` で埋め込み、1 ページ 1 画像。タイトル (UTF-16) を文書情報に入れます。

## ディレクトリ構成

```
crates/
  docscan-core/   コア (検出・精密化・射影補正・フィルタ・JPEG/PDF)  ※ プラットフォーム非依存
  docscan-web/    WebAssembly フロントエンド (wasm-bindgen, web-sys)
  docscan-cli/    コマンドライン版 (clap)
  docscan-android/ Android 版の JNI ブリッジ (jni)
android/          Android ネイティブアプリ (Kotlin, Jetpack Compose, CameraX)
web/              静的サイトの HTML/CSS 骨組み・PWA マニフェスト・Service Worker
scripts/          ビルドスクリプト
wrangler.jsonc    Cloudflare (Workers 静的アセット) 設定
```

使用している主なクレート (すべて Pure Rust): `image` (JPEG エンコード、CLI では画像の読み込み), `miniz_oxide` (Deflate),
`wasm-bindgen`, `web-sys`, `clap`, `jni`。検出・補正・フィルタ・PDF は自前実装です。

## WebAssembly 版

### ビルド

```bash
npm run build        # = scripts/build-web.sh → dist/
```

Rust (rustup)・`wasm32-unknown-unknown` ターゲット・`wasm-bindgen-cli` (Cargo.lock と同じ版) が
無い場合はスクリプトが自動で導入します (`wasm-bindgen` はビルド済みバイナリを `.tools/` に取得)。
`wasm-opt` (binaryen) がインストールされていれば自動でサイズ最適化します。

### Cloudflare へのデプロイ (wrangler)

qrcode-enhanced と同じく、Cloudflare Workers の静的アセット配信 (`wrangler.jsonc` の `assets.directory = ./dist`) で公開します。
Worker のスクリプトは無く、`dist/` の HTML / CSS / JS / wasm / アイコンをそのまま配信します。

**手元から公開する場合**

```bash
npm install
npx wrangler login
npm run deploy       # ビルド後 wrangler deploy (dist/ を静的アセットとして公開)
```

**Git 連携 (Workers Builds) で自動公開する場合**

1. Cloudflare ダッシュボード → Workers & Pages → 作成 → 「Git リポジトリをインポート」で `document-scanner` を選ぶ
2. ビルドコマンド `npm run build`、デプロイコマンド `npx wrangler deploy` を設定 (Worker 名は `wrangler.jsonc` の `document-scanner`)
3. 本番ブランチ (`master`) に push するたびにビルド・公開されます

ビルド環境に Rust が無くても `scripts/build-web.sh` が rustup・wasm32 ターゲット・wasm-bindgen-cli を自動で導入します。

ローカル確認は `npm run dev` (wrangler dev)。カメラは HTTPS か `localhost` でのみ動作します。
`web/_headers` でキャッシュ・CSP・`Permissions-Policy: camera=(self)` を設定しています。

### アプリアイコン

`web/icon.svg` が元データです (斜めに写った書類と、補正のための四隅のハンドル)。

| ファイル | 用途 |
|---|---|
| `icon.svg` / `icon-192.png` / `icon-512.png` | PWA (ホーム画面に追加) の通常アイコン・ファビコン |
| `icon-maskable.svg` / `icon-maskable-512.png` | Android のアダプティブアイコン (背景を全面に塗り、絵柄を中央 80% の安全領域に収めたもの) |
| `apple-touch-icon.png` (180×180) | iOS の「ホーム画面に追加」(iOS は SVG を使えないため PNG) |
| `favicon-32.png` | SVG ファビコン非対応ブラウザ向け |

PNG は SVG から書き出したものです (SVG を変えたら PNG も作り直してください)。

### 撮影の解像度

- `ImageCapture` (静止画撮影 API) がある端末 (Android の Chrome など) では、プレビューは 1920×1080 で動かし、
  シャッターで静止画 (カメラの最大解像度) を撮ります。設定の「高解像度の静止画で撮影する」で OFF にできます
- 無い端末 (iOS の Safari など) では、プレビューを最大 3840×2160 で要求し、そのフレームを使います
- 読み込む画像は長辺 4000px までに縮小してから処理します (メモリ節約)

## Android ネイティブアプリ版

`android/` は、画面・カメラ・保存を Kotlin (Jetpack Compose + CameraX) で作り、画像処理を `docscan-core` にそのまま任せる
ネイティブアプリです (WebView は使っていません)。画面の流れ・フィルタ・画質・自動シャッターの規則は Web 版と同じです。

```
Kotlin (android/)  ─ JNI ─  docscan-android (crates/)  ─  docscan-core (Web 版・CLI 版と共通)
```

Web 版との違い:

- シャッターは常に静止画で撮影します (既定はカメラの最大解像度、設定で約 1920×1440 に変更可)
- JPG は「写真」(`Pictures/DocumentScanner`)、PDF は「ダウンロード」(`Download/DocumentScanner`) に保存し、共有シートにも送れます
- 連続撮影のページはアプリ専用領域に保存されるので、アプリを閉じても続きから使えます (「すべて削除」で消えます)
- 必要な権限はカメラだけです。通信 (`INTERNET`) の権限は持っていません

対応: Android 10 (API 29) 以上、arm64-v8a / x86_64。

### ビルド

JDK 17 以上、Android SDK (Platform 36)、NDK 28.2.13676358、Rust が必要です。Rust のライブラリは Gradle が `cargo` を呼んでビルドします。

```bash
rustup target add aarch64-linux-android x86_64-linux-android
cd android
./gradlew installDebug        # ビルドして、つないだ端末にインストール
./gradlew assembleRelease     # 配布用 (未署名。apksigner などで署名してください)
./gradlew testDebugUnitTest lintDebug
```

APK は `android/app/build/outputs/apk/` にできます。GitHub Actions も debug 版の APK をビルドします (成果物 `docscan-android-debug`)。
アイコンは `web/icon-maskable.svg` と同じ絵柄の Vector Drawable です。

## CLI 版

```bash
cargo build -p docscan-cli --release      # target/release/docscan

docscan detect photo.jpg --overlay check.jpg           # 四隅を検出して表示 (確認用画像も出力)
docscan scan photo.jpg -o page.jpg                      # 1 枚を補正して JPG に
docscan scan p1.jpg p2.jpg p3.jpg -o book.pdf -f bw     # 複数枚を白黒で 1 つの PDF に
docscan scan board.jpg -o board.jpg --corners 531,630,3567,386,3662,2502,386,2698   # 四隅を手で指定
```

主なオプション: `-f/--filter color|original|gray|bw`, `--page fit|a4|letter`, `--max-side 2400`, `-q/--quality 85`, `--rotate 90`。
`detect` が出力する `corners=` の値を調整して `--corners` に渡せば、手動で四隅をチューニングできます。

GitHub Actions が x86_64 / aarch64 の静的バイナリ (musl) をビルドします (`v*` タグで Releases に添付)。

## テスト

```bash
cargo test -p docscan-core --release
cargo test -p docscan-android                                          # Android 版のブリッジ (JNI 以外の処理)
cargo test -p docscan-core --release stress -- --ignored --nocapture   # ランダムな合成シーンでの検出率と誤差
```

合成シーン (照明ムラ・ノイズ・木目の背景・文字のような模様の紙を射影したもの) で、検出・精密化の角の誤差、
射影したカメラ画像からの縦横比の復元、補正後の色、フィルタ、PDF の構造 (xref のオフセット) を検証しています。

## ライセンス

[GNU General Public License v3.0 or later](LICENSE) (GPL-3.0-or-later)

Copyright (C) 2026 document-scanner contributors

このプログラムはフリーソフトウェアです。GNU 一般公衆利用許諾書 (バージョン 3、または任意で以降のバージョン) の
条件の下で再配布・改変できます。このプログラムは有用であることを願って配布されますが、**一切の保証はありません**。
詳しくは [LICENSE](LICENSE) を参照してください。

依存クレートはそれぞれのライセンス (MIT / Apache-2.0 など、GPLv3 と両立するもの) に従います。
