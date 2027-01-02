#!/usr/bin/env bash
# TestFlight's archive, `ops/testflight-archive.sh <out>`: the phone's App Store archive at this commit's build number (its committer time), unsigned, gated, packed for the signer's testflight tool.
# Its paths are neutral (ops/neutral-paths.sh), checked in the app binary; release-phone's `archive` job runs it on the Mac release slot, and nothing here holds a key.
set -euo pipefail
out=${1:?the folder the check keeps}
repo=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)
cd "$repo"
# xcodegen names the user from USER, which a compute run does not set.
export USER="${USER:-$(id -un)}"
export PATH="$(ops/xcodegen-macos.sh "${CARGO_TARGET_DIR:-target}/xcodegen"):$PATH"
build=$(git show -s --format=%ct HEAD)
if (( build > $(date +%s) + 600 )); then
  echo "testflight: $(git rev-parse HEAD) is dated $build, in the future: not built" >&2
  exit 1
fi
tools/dep-gate.sh
source "$repo/ops/neutral-paths.sh"
make -C phone ios-store-test ios-wake-test ios-pages-test ios-asks-test
make -C phone ios-archive BUILD="$build"
app=phone/ios/build/Ducktape.xcarchive/Products/Applications/Ducktape.app
otool -L "$app/Ducktape" | grep '/WebKit.framework/' > /dev/null \
  || { echo "testflight: $app/Ducktape does not link WebKit.framework" >&2; exit 1; }
neutral_paths_check "$app/Ducktape"
phone/ios/privacy-scan.sh "$app"
mkdir -p "$out"
COPYFILE_DISABLE=1 tar --no-mac-metadata --no-xattrs -czf "$out/Ducktape.xcarchive.tar.gz" \
  -C phone/ios/build Ducktape.xcarchive
