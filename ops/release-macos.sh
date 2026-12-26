#!/usr/bin/env bash
# A release's macOS build, `ops/release-macos.sh <out>`: the dist bundle staged unsigned and packed as the unsigned archive, beside this commit's entitlements for the signer's developer-id to sign with
# and the app binary's dSYM (line tables), so a sample, crash report or malloc_history taken from this release names its frames; its paths are neutral (ops/neutral-paths.sh), checked in both executables.
# The release workflows run it as a compute run (stable wants mac-release, development mac-development); nothing here holds a key.
set -euo pipefail
out=${1:?the folder the check keeps}
repo=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)
cd "$repo"
tools=$("$repo/ops/cef-tools-macos.sh" "${CARGO_TARGET_DIR:-$repo/target}/cef-tools")
export PATH="${tools//$'\n'/:}:$PATH"
source "$repo/ops/neutral-paths.sh"
CARGO_PROFILE_DIST_DEBUG=line-tables-only CARGO_PROFILE_DIST_SPLIT_DEBUGINFO=packed \
  DUCKTAPE_CARGO_PROFILE=dist DUCKTAPE_SIGN_VIA=airlock "$repo/ops/bundle-app-macos.sh"
neutral_paths_check "${CARGO_TARGET_DIR:-$repo/target}/dist/ducktape-app" "${CARGO_TARGET_DIR:-$repo/target}/dist/ducktape-web-helper"
mkdir -p "$out"
COPYFILE_DISABLE=1 tar --no-mac-metadata --no-xattrs -czf "$out/ducktape-app-unsigned.app.tar.gz" \
  -C "$repo/target/app-bundle" Ducktape.app
COPYFILE_DISABLE=1 tar --no-mac-metadata --no-xattrs -h -czf "$out/ducktape-app.dSYM.tar.gz" \
  -C "${CARGO_TARGET_DIR:-$repo/target}/dist" ducktape-app.dSYM
cp "$repo/packaging/entitlements.plist" "$repo/packaging/helper-entitlements.plist" "$out/"
