#!/bin/sh
# Runs every test written for a browser (each crate that holds a wasm_bindgen_test) in headless Chrome: the
# lock's wasm-bindgen test runner over Chrome for Testing's headless shell and its driver, each fetched once
# under $CARGO_HOME's cache at the version and digest named here. noded-client's ask the fake node this
# starts, whose address they are built with ($NODED_FAKE). The system hands it its port: a job's sandbox lets
# it reach no other port of its own machine.
set -eu
root=$(cd "$(dirname "$0")/../.." && pwd)
cd "$root"
bindgen=$(sed -n '/^name = "wasm-bindgen"$/{n;s/^version = "\(.*\)"$/\1/p;}' Cargo.lock)
chrome=159.0.8154.112
kept=${CACHE:-${CARGO_HOME:-$HOME/.cargo}}/web-test/$chrome-$bindgen
fetched() {
  [ -e "$kept/$3" ] && return
  mkdir -p "$kept"
  curl -fsSL --retry 3 -o "$kept/$1.part" "$2"
  echo "$4  $kept/$1.part" | sha256sum -c - > /dev/null
  python3 - "$kept/$1.part" "$kept" << 'PY'
import sys, tarfile, zipfile, os
part, into = sys.argv[1:]
if zipfile.is_zipfile(part):
    with zipfile.ZipFile(part) as packed:
        for entry in packed.infolist():
            path = packed.extract(entry, into)
            if entry.external_attr >> 16 and not entry.is_dir():
                os.chmod(path, entry.external_attr >> 16 & 0o777)
else:
    tarfile.open(part).extractall(into)
PY
  rm "$kept/$1.part"
}
google=https://storage.googleapis.com/chrome-for-testing-public/$chrome/linux64
runner=wasm-bindgen-$bindgen-x86_64-unknown-linux-musl
fetched shell "$google/chrome-headless-shell-linux64.zip" chrome-headless-shell-linux64/chrome-headless-shell \
  698e182d4e1144476a76e1453057a7cd8b4a5532270ff8813942df620b02a802
fetched driver "$google/chromedriver-linux64.zip" chromedriver-linux64/chromedriver \
  98c73c3882ea75f7783d6e746ce5e9d03e81132a28c40394e68a52859acd9fa2
fetched runner "https://github.com/wasm-bindgen/wasm-bindgen/releases/download/$bindgen/$runner.tar.gz" \
  "$runner/wasm-bindgen-test-runner" b51f0208fdff83515a787bd8ab9ac5865ed84dabb66d0c709957bb59793c645f
missing=$(ldd "$kept/chrome-headless-shell-linux64/chrome-headless-shell" | grep 'not found' || true)
[ -z "$missing" ] || { echo "headless Chrome lacks: $missing" >&2; exit 1; }
CHROMEDRIVER=$kept/chromedriver-linux64/chromedriver
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER=$kept/$runner/wasm-bindgen-test-runner
WASM_BINDGEN_TEST_ONLY_WEB=1
WASM_BINDGEN_TEST_TIMEOUT=600
export CHROMEDRIVER CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER WASM_BINDGEN_TEST_ONLY_WEB WASM_BINDGEN_TEST_TIMEOUT
cat > "$kept/webdriver.json" << J
{"goog:chromeOptions": {"binary": "$kept/chrome-headless-shell-linux64/chrome-headless-shell",
 "args": ["--headless", "--no-sandbox", "--disable-dev-shm-usage", "--disable-gpu", "--disable-popup-blocking"]}}
J
said=$(mktemp -d)
mkfifo "$said/node"
python3 crates/noded-client/tests/web_node.py > "$said/node" &
node=$!
trap 'kill "$node" 2> /dev/null || true; rm -rf "$said" crates/*/webdriver.json' EXIT
read -r NODED_FAKE < "$said/node" || { echo "the fake node did not start" >&2; exit 1; }
export NODED_FAKE
echo "fake node at $NODED_FAKE"
packages=
for crate in $(grep -rl --include='*.rs' 'wasm_bindgen_test' crates | cut -d/ -f2 | sort -u); do
  cp "$kept/webdriver.json" "crates/$crate/webdriver.json"
  packages="$packages -p $(sed -n 's/^name = "\(.*\)"$/\1/p' "crates/$crate/Cargo.toml" | head -1)"
done
# shellcheck disable=SC2086
${CARGO_TEST:-cargo} test --locked --target wasm32-unknown-unknown $packages --lib --no-fail-fast "$@"
