#!/usr/bin/env bash
# CEF's build tools for a macOS build, `ops/cef-tools-macos.sh <dir>`: cmake and ninja at pinned versions from our mirror, unpacked in <dir>. Their archives are checked by sha256 and kept in the build cache (CARGO_TARGET_DIR, else <dir>), so one is fetched only where the cache doesn't hold the pinned file.
# CMake writes ninja's path into the build cache, so <dir> is the same folder for every build that uses one cache.
# Prints each tool's absolute bin folder on a line of its own, for PATH; every other word goes to stderr.
set -euo pipefail
dir=${1:?the folder the tools go in}
kept=${CARGO_TARGET_DIR:-$dir}/cef-archives
source "$(dirname "${BASH_SOURCE[0]}")/../publisher.env"
mirror=$DOWNLOADS/tools
mkdir -p "$dir/ninja" "$kept"
dir=$(cd "$dir" && pwd)
fetch_pinned() {
  local name=$1 sha256=$2
  if echo "$sha256  $kept/$name" | shasum -a 256 -c - > /dev/null 2>&1; then
    echo "cef-tools: $name is already the pinned file" >&2
    return
  fi
  curl -fsSL -o "$kept/$name" "$mirror/$name"
  echo "$sha256  $kept/$name" | shasum -a 256 -c - >&2
}
fetch_pinned cmake-3.31.6-macos-universal.tar.gz 330b9514f5112e5ed4fb08b8b05803b776fd9b539a6ae12927d14dcc0ee2ba8d
tar xzf "$kept/cmake-3.31.6-macos-universal.tar.gz" -C "$dir"
fetch_pinned ninja-1.12.1-mac.zip 89a287444b5b3e98f88a945afa50ce937b8ffd1dcc59c555ad9b1baf855298c9
unzip -oq "$kept/ninja-1.12.1-mac.zip" -d "$dir/ninja" >&2
echo "$dir/cmake-3.31.6-macos-universal/CMake.app/Contents/bin"
echo "$dir/ninja"
