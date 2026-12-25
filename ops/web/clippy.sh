#!/bin/sh
# Lints everything a page is built from, for wasm32 and held to clippy.toml beside this file. gates.toml#wasm
# runs it on what lands and compile.toml#wasm on each change's head, so a crate added for the page is named
# here alone. It goes through all of them and names every error before it fails.
set -eu
cd "$(dirname "$0")/../.."
CLIPPY_CONF_DIR=$PWD/ops/web
export CLIPPY_CONF_DIR
failed=0
lint() {
  # shellcheck disable=SC2086
  ${CARGO_CLIPPY:-cargo} clippy --locked --keep-going --target wasm32-unknown-unknown "$@" -- -D warnings || failed=1
}
lint -p ducktape-rt -p noded-client -p view-runner -p ducktape-host-web -p ducktape-push -p ducktape-wake-web
export NODED_FAKE=none
lint -p ducktape-host-web -p ducktape-web-store -p ducktape-rt -p noded-client --tests
unset NODED_FAKE
lint -p ducktape-host --no-default-features --features ui
lint -p ducktape-web-shell --all-targets
exit "$failed"
