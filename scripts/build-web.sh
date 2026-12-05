#!/usr/bin/env bash
# WebAssembly 版をビルドして dist/ に静的サイトを生成する。
#   Rust / wasm32 ターゲット / wasm-bindgen-cli が無ければ自動で導入する
#   (Cloudflare Workers Builds などクリーンなビルド環境でもそのまま動く)。
#   任意: wasm-opt (binaryen) があればサイズ最適化する
set -euo pipefail
cd "$(dirname "$0")/.."

OUT=dist
PROFILE=${PROFILE:-release}

TOOLS="$PWD/.tools"
mkdir -p "$TOOLS/bin"
export PATH="$TOOLS/bin:$HOME/.cargo/bin:$PATH"

# ---- Rust ツールチェーン (Cloudflare 等のビルド環境には無いので自動で入れる) ----
if ! command -v rustup >/dev/null; then
  echo "==> Rust が見つからないため rustup で導入します"
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs \
    | sh -s -- -y --profile minimal --default-toolchain stable --no-modify-path
  export PATH="$HOME/.cargo/bin:$PATH"
fi
if command -v rustup >/dev/null && ! rustup target list --installed | grep -qx wasm32-unknown-unknown; then
  rustup target add wasm32-unknown-unknown
fi

# ---- wasm-bindgen-cli (Cargo.lock の wasm-bindgen と同じ版が必要) ----
WB_VER=$(awk '/^name = "wasm-bindgen"$/{getline; gsub(/version = |"/,""); print; exit}' Cargo.lock)
wb_ok() { command -v wasm-bindgen >/dev/null && [[ "$(wasm-bindgen --version | awk '{print $2}')" == "$WB_VER" ]]; }
if ! wb_ok; then
  echo "==> wasm-bindgen-cli $WB_VER を導入します"
  case "$(uname -s)-$(uname -m)" in
    Linux-x86_64)  WB_TRIPLE=x86_64-unknown-linux-musl ;;
    Linux-aarch64) WB_TRIPLE=aarch64-unknown-linux-gnu ;;
    Darwin-x86_64) WB_TRIPLE=x86_64-apple-darwin ;;
    Darwin-arm64)  WB_TRIPLE=aarch64-apple-darwin ;;
    *)             WB_TRIPLE= ;;
  esac
  WB_URL="https://github.com/wasm-bindgen/wasm-bindgen/releases/download/$WB_VER/wasm-bindgen-$WB_VER-$WB_TRIPLE.tar.gz"
  if [[ -n "$WB_TRIPLE" ]] && curl -sSfL "$WB_URL" | tar xz -C "$TOOLS" \
      && cp "$TOOLS/wasm-bindgen-$WB_VER-$WB_TRIPLE/wasm-bindgen" "$TOOLS/bin/"; then
    :
  else
    echo "==> ビルド済みバイナリを取得できないためソースからビルドします"
    cargo install wasm-bindgen-cli --version "$WB_VER" --locked --root "$TOOLS"
  fi
  wb_ok || { echo "wasm-bindgen-cli $WB_VER を用意できませんでした" >&2; exit 1; }
fi

cargo build -p docscan-web --profile "$PROFILE" --target wasm32-unknown-unknown

rm -rf "$OUT"
mkdir -p "$OUT/pkg"
wasm-bindgen --target web --no-typescript --out-dir "$OUT/pkg" \
  "target/wasm32-unknown-unknown/$PROFILE/docscan_web.wasm"

if command -v wasm-opt >/dev/null; then
  wasm-opt -O3 --enable-bulk-memory --enable-nontrapping-float-to-int --enable-sign-ext \
    "$OUT/pkg/docscan_web_bg.wasm" -o "$OUT/pkg/docscan_web_bg.wasm"
fi

cp web/index.html web/main.js web/style.css web/sw.js web/manifest.webmanifest web/_headers "$OUT/"
# アプリアイコン (SVG が元データ。PNG は Android / iOS のホーム画面用)
cp web/icon*.svg web/icon*.png web/apple-touch-icon.png web/favicon-32.png "$OUT/"

BUILD_ID=$( (git rev-parse --short HEAD 2>/dev/null || echo dev) )-$(date +%s)
sed -i.bak "s/__BUILD_ID__/$BUILD_ID/g" "$OUT/index.html" "$OUT/main.js" "$OUT/sw.js"

rm -f "$OUT"/*.bak

echo "built $OUT/ (build id: $BUILD_ID)"
ls -la "$OUT" "$OUT/pkg"
