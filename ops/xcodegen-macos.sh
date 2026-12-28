#!/usr/bin/env bash
# XcodeGen for the projects a Mac build generates (the iOS archive, the Mac's widgets), `ops/xcodegen-macos.sh <dir>`: 2.49.0's release zip, checked by sha256, fetched only when <dir> doesn't already hold the pinned file.
# Prints its absolute bin folder, for PATH; every other word goes to stderr.
set -euo pipefail
dir=${1:?the folder XcodeGen goes in}
mkdir -p "$dir"
dir=$(cd "$dir" && pwd)
zip="$dir/xcodegen-2.49.0.zip"
sha256=ae5598b33a19ad1e23e775d6648f97375c3529c970905f489358a21055b65e53
if echo "$sha256  $zip" | shasum -a 256 -c - > /dev/null 2>&1; then
  echo "xcodegen: $zip is already the pinned file" >&2
else
  curl -fsSL -o "$zip" https://github.com/yonaskolb/XcodeGen/releases/download/2.49.0/xcodegen.zip
  echo "$sha256  $zip" | shasum -a 256 -c - >&2
fi
unzip -oq "$zip" -d "$dir" >&2
echo "$dir/xcodegen/bin"
