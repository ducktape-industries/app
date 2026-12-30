#!/bin/sh
# Builds the web page from this tree into $1 (default target/web/page), and $1.sha256 listing every file it holds: the
# shell and, built apart so it stays small, what the push worker reads a push with (crates/wake-web), each with the `web`
# profile for wasm32, wasm-bindgen's glue (the lock's version, installed when missing), wasm-opt -Oz, the page (its index
# printed by the crate's ducktape-web-page, the design tokens and its words filled in, and here the module's name and size), its service workers, manifest and
# icons, the artifact origin's loader, worker and policy (artifact/, the last two printed the same way; the node sends the
# policy with every answer of that origin), the sentences a network may word (sentences.json), and a brotli and a gzip copy beside each file. grammars/ holds the packed
# grammars the page fetches one by one (assets/grammars), with no smaller copy to make. commit.txt names the commit it
# was built from. It compiles on a build node; `ops/web/pack.sh` packs it for a network to serve.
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
rm -rf "$out"
mkdir -p "$out"

# packed <crate> <lib> <wasm-bindgen target>: leaves its script, its wasm and the folder of files its script imports in $out, each
# named by its content in $script, $wasm and $snippets
packed() {
  cargo build --locked --profile web --target wasm32-unknown-unknown -p "$1" --lib
  wasm-bindgen --target "$3" --no-typescript --out-dir "$out" "$target/wasm32-unknown-unknown/web/$2.wasm"
  wasm-opt -Oz \
    --enable-bulk-memory --enable-mutable-globals --enable-nontrapping-float-to-int \
    --enable-sign-ext --enable-multivalue --enable-reference-types \
    "$out/$2_bg.wasm" -o "$out/$2_bg.wasm"
  wasm=$2_bg.$(sha256sum "$out/$2_bg.wasm" | cut -c1-16).wasm
  mv "$out/$2_bg.wasm" "$out/$wasm"
  sed -i "s#$2_bg\.wasm#$wasm#g" "$out/$2.js"
  if [ -d "$out/snippets" ]; then
    snippets=snippets.$( (cd "$out/snippets" && find . -type f | sort | xargs sha256sum) | sha256sum | cut -c1-16)
    mv "$out/snippets" "$out/$snippets"
    sed -i "s#\./snippets/#./$snippets/#g" "$out/$2.js"
  fi
  script=$2.$(sha256sum "$out/$2.js" | cut -c1-16).js
  mv "$out/$2.js" "$out/$script"
}

packed ducktape-web-shell ducktape_web_shell web
grep -q "$wasm" "$out/$script"
grep -q "\./$snippets/" "$out/$script"
written() { cargo run --locked --quiet -p ducktape-web-shell --bin ducktape-web-page "$1"; }
whole="const whole = $(wc -c < "$out/$wasm");"
written index.html | sed "s#/ducktape_web_shell\.js#/$script#; s#/ducktape_web_shell_bg\.wasm#/$wasm#; s#const whole = 0;#$whole#" > "$out/index.html"
for named in "/$script" "/$wasm" "$whole"; do grep -qF "$named" "$out/index.html"; done
packed ducktape-wake-web ducktape_wake_web no-modules
sed "s#ducktape_wake_web\.js#$script#; s#ducktape_wake_web_bg\.wasm#$wasm#" crates/web-shell/www/push.js > "$out/push.js"
grep -q "\"$script\"" "$out/push.js"
grep -q "\"$wasm\"" "$out/push.js"
cp crates/web-shell/www/sw.js crates/web-shell/www/manifest.json assets/icon.svg assets/tab.svg "$out/"
mkdir "$out/artifact"
cp crates/web-shell/www/artifact/index.html "$out/artifact/"
written artifact/sw.js > "$out/artifact/sw.js"
written artifact/policy > "$out/artifact/policy"
written sentences.json > "$out/sentences.json"
mkdir "$out/grammars"
cp assets/grammars/* "$out/grammars/"
git rev-parse HEAD > "$out/commit.txt"
find "$out" -type f ! -name '*.br' ! -name '*.gz' ! -name '*.zst' | while read -r file; do
  brotli --best --keep "$file"
  gzip --best --keep "$file"
done
(cd "$out" && find . -type f | sort | xargs sha256sum) > "$out.sha256"
