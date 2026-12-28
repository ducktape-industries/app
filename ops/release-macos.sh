#!/usr/bin/env bash
# A release's macOS build, `ops/release-macos.sh <out>`: the dist bundle staged unsigned and packed as the unsigned archive, beside this commit's entitlements for the signer's developer-id to sign with
# and the app binary's dSYM (line tables), named by the build's UUID as a crash report writes it, for r2-mirror to keep past the next release: a sample, crash report or malloc_history taken from this release names its frames with it. Its paths are neutral (ops/neutral-paths.sh), checked in both executables and in the widgets.
# The release workflows run it as a compute run (stable wants mac-release, development mac-development); nothing here holds a key.
set -euo pipefail
out=${1:?the folder the check keeps}
repo=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)
cd "$repo"
tools=$("$repo/ops/cef-tools-macos.sh" "$repo/target/cef-tools")
export PATH="${tools//$'\n'/:}:$PATH"
source "$repo/ops/neutral-paths.sh"
CARGO_PROFILE_DIST_DEBUG=line-tables-only CARGO_PROFILE_DIST_SPLIT_DEBUGINFO=packed \
  DUCKTAPE_CARGO_PROFILE=dist DUCKTAPE_SIGN_VIA=airlock "$repo/ops/bundle-app-macos.sh"
bundled="$repo/target/app-bundle/Ducktape.app/Contents"
neutral_paths_check "${CARGO_TARGET_DIR:-$repo/target}/dist/ducktape-app" "${CARGO_TARGET_DIR:-$repo/target}/dist/ducktape-web-helper" \
  "$bundled/PlugIns/Widgets.appex/Contents/MacOS/Widgets" "$bundled/Frameworks/libducktape_shelf.dylib"
mkdir -p "$out"
COPYFILE_DISABLE=1 tar --no-mac-metadata --no-xattrs -czf "$out/ducktape-app-unsigned.app.tar.gz" \
  -C "$repo/target/app-bundle" Ducktape.app
built="${CARGO_TARGET_DIR:-$repo/target}/dist"
uuid=$(dwarfdump --uuid "$built/ducktape-app.dSYM" | awk '{ print tolower($2) }')
[[ "$uuid" =~ ^[0-9a-f-]{36}$ ]] || { echo "release-macos: the app's dSYM names no one build: ${uuid:-no UUID}" >&2; exit 1; }
COPYFILE_DISABLE=1 tar --no-mac-metadata --no-xattrs -h -czf "$out/$uuid.dSYM.tar.gz" -C "$built" ducktape-app.dSYM
cp "$repo/packaging/entitlements.plist" "$repo/packaging/helper-entitlements.plist" "$out/"
cp "$repo/packaging/widgets/entitlements.plist" "$out/widgets-entitlements.plist"
