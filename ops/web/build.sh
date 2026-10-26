#!/bin/sh
# Builds the web page from this tree into $1 (default target/web/page): the shell with the `web` profile for wasm32,
# wasm-bindgen's page glue, wasm-opt -Oz, the page, gpui-kit's icons, and a brotli and a gzip copy beside each file.
set -eu
root=$(cd "$(dirname "$0")/../.." && pwd)
out=${1:-$root/target/web/page}
target=${CARGO_TARGET_DIR:-$root/target}
cd "$root"
cargo build --locked --profile web --target wasm32-unknown-unknown -p ducktape-web-shell
rm -rf "$out"
mkdir -p "$out"
wasm-bindgen --target web --no-typescript --out-dir "$out" \
  "$target/wasm32-unknown-unknown/web/ducktape_web_shell.wasm"
wasm-opt -Oz \
  --enable-bulk-memory --enable-mutable-globals --enable-nontrapping-float-to-int \
  --enable-sign-ext --enable-multivalue --enable-reference-types \
  "$out/ducktape_web_shell_bg.wasm" -o "$out/ducktape_web_shell_bg.wasm"
wasm=ducktape_web_shell_bg.$(sha256sum "$out/ducktape_web_shell_bg.wasm" | cut -c1-16).wasm
mv "$out/ducktape_web_shell_bg.wasm" "$out/$wasm"
sed -i "s#ducktape_web_shell_bg\.wasm#$wasm#g" "$out/ducktape_web_shell.js"
script=ducktape_web_shell.$(sha256sum "$out/ducktape_web_shell.js" | cut -c1-16).js
mv "$out/ducktape_web_shell.js" "$out/$script"
sed "s#/ducktape_web_shell\.js#/$script#" crates/web-shell/www/index.html > "$out/index.html"
grep -q "/$script" "$out/index.html"
grep -q "$wasm" "$out/$script"
icons=$(cargo metadata --locked --format-version 1 | grep -o '"manifest_path":"[^"]*/gpui-kit-assets-[^"/]*/Cargo.toml"' | head -n 1 | sed 's#^"manifest_path":"##; s#/Cargo.toml"$##')
mkdir -p "$out/ducktape_web_shell/assets"
cp -R "$icons/assets/icons" "$out/ducktape_web_shell/assets/icons"
find "$out" -type f ! -name '*.br' ! -name '*.gz' | while read -r file; do
  brotli --best --keep "$file"
  gzip --best --keep "$file"
done
