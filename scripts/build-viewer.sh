#!/bin/sh
# Build the viewer into crates/tank-viewer/dist.
set -eu
cd "$(dirname "$0")/.."
V=crates/tank-viewer
OUT=$V/dist
cargo build --release -p tank-viewer --target wasm32-unknown-unknown
rm -rf "$OUT"
mkdir -p "$OUT/pkg" "$OUT/fonts"
wasm-bindgen --target web --no-typescript --out-dir "$OUT/pkg" \
  target/wasm32-unknown-unknown/release/tank_viewer.wasm
if command -v wasm-opt >/dev/null 2>&1; then
  wasm-opt -Oz --enable-bulk-memory --enable-nontrapping-float-to-int --enable-sign-ext \
    --enable-mutable-globals --enable-reference-types \
    "$OUT/pkg/tank_viewer_bg.wasm" -o "$OUT/pkg/tank_viewer_bg.wasm"
fi
cp $V/index.html $V/style.css "$OUT/"
cp $V/assets/fonts/*.ttf $V/assets/fonts/*.txt "$OUT/fonts/"
# Cache-bust JS/WASM/CSS on every build so a normal browser refresh picks up changes.
HASH=$(sha256sum "$OUT/pkg/tank_viewer_bg.wasm" | cut -c1-12)
sed -i \
  -e "s|style.css|style.css?v=$HASH|g" \
  -e "s|./pkg/tank_viewer.js|./pkg/tank_viewer.js?v=$HASH|g" \
  -e "s|init();|init({ module_or_path: \"./pkg/tank_viewer_bg.wasm?v=$HASH\" });|g" \
  "$OUT/index.html"
# Precompressed siblings for `tank serve`: the wasm is ~4x smaller as brotli.
for f in "$OUT"/index.html "$OUT"/style.css "$OUT"/pkg/*.js "$OUT"/pkg/*.wasm "$OUT"/fonts/*.ttf; do
  gzip -9kn "$f"
  if command -v brotli >/dev/null 2>&1; then
    brotli -q 11 -k "$f"
  fi
done
WASM=$(wc -c < "$OUT/pkg/tank_viewer_bg.wasm")
GZ=$(gzip -9c "$OUT/pkg/tank_viewer_bg.wasm" | wc -c)
echo "built $OUT: wasm $WASM bytes ($GZ gzipped)"
