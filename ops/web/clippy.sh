#!/bin/sh
# Lints everything a page is built from, for wasm32 and held to clippy.toml beside this file (lint.toml#wasm): each
# crate build.sh packs, built apart as there, with every crate of this repository it holds, then the browser tests.
# It goes through all of them and names every error before it fails.
set -eu
cd "$(dirname "$0")/../.."
CLIPPY_CONF_DIR=$PWD/ops/web
export CLIPPY_CONF_DIR
failed=0
lint() {
  # shellcheck disable=SC2086
  ${CARGO_CLIPPY:-cargo} clippy --locked --keep-going --target wasm32-unknown-unknown "$@" -- -D warnings || failed=1
}
lint -p ducktape-web-shell --all-targets
lint -p ducktape-wake-web
export NODED_FAKE=none
lint -p ducktape-host-web -p ducktape-web-store -p ducktape-rt -p noded-client -p ducktape-a11y-web --tests
exit "$failed"
