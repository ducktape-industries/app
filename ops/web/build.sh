#!/bin/sh
# Builds the web page from this tree into $1 (default target/web/page), and $1.sha256 listing every file it holds: the
# shell with the `web` profile for wasm32, wasm-bindgen's page glue (the lock's version, installed when missing), wasm-opt
# -Oz, the page (its index printed by the crate's ducktape-web-page, the design tokens and its words filled in), its service worker, manifest and icon, the artifact origin's loader and worker (artifact/), and a brotli
# and a gzip copy beside each file. commit.txt names the commit it was built from and contract.txt the node contract it speaks. It compiles on a build node; `ops/web/pack.sh` packs it for a network to serve.
set -eu
PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
export PATH
root=$(cd "$(dirname "$0")/../.." && pwd)
out=${1:-$root/target/web/page}
target=${CARGO_TARGET_DIR:-$root/target}
cd "$root"
bindgen=$(sed -n '/^name = "wasm-bindgen"$/{n;s/^version = "\(.*\)"$/\1/p;}' Cargo.lock)
if [ "$(wasm-bindgen --version 2>/dev/null)" != "wasm-bindgen $bindgen" ]; then
  cargo install --locked wasm-bindgen-cli --version "$bindgen"
fi
command -v brotli > /dev/null || { apt-get update && apt-get install -y --no-install-recommends brotli; } > /dev/null
cargo build --locked --profile web --target wasm32-unknown-unknown -p ducktape-web-shell --lib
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
cargo run --locked --quiet -p ducktape-web-shell --bin ducktape-web-page | sed "s#/ducktape_web_shell\.js#/$script#" > "$out/index.html"
grep -q "/$script" "$out/index.html"
cp crates/web-shell/www/sw.js crates/web-shell/www/manifest.json assets/icon.svg "$out/"
mkdir "$out/artifact"
cp crates/web-shell/www/artifact/index.html crates/web-shell/www/artifact/sw.js "$out/artifact/"
grep -q "$wasm" "$out/$script"
git rev-parse HEAD > "$out/commit.txt"
cargo run --locked --quiet -p noded-client --example node-contract > "$out/contract.txt"
grep -qx '[0-9][0-9]*' "$out/contract.txt"
find "$out" -type f ! -name '*.br' ! -name '*.gz' | while read -r file; do
  brotli --best --keep "$file"
  gzip --best --keep "$file"
done
(cd "$out" && find . -type f | sort | xargs sha256sum) > "$out.sha256"
