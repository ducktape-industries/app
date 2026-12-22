#!/usr/bin/env bash
# CEF for a Linux build, `ops/cef-linux.sh <dir>`: the minimal x86_64 distribution Cargo.lock's cef-dll-sys builds against, in <dir>/<version>/cef_linux_x86_64 as download-cef lays it, for CEF_PATH.
# A cut download goes on from where it was while each try brings more of it, and fails once one brings nothing; the archive is checked by the index's sha1, and CEF already in place is kept, so cef-dll-sys's build fetches nothing.
set -euo pipefail
dir=${1:?the folder CEF goes in}
repo=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)
version=$(awk '/^name = "cef-dll-sys"$/{ found=1; next } found && /^version = /{ gsub(/"/, "", $3); sub(/^[^+]*\+/, "", $3); print $3; exit }' "$repo/Cargo.lock")
[[ -n "$version" ]] || { echo "cef-dll-sys missing from Cargo.lock" >&2; exit 1; }
cef="$dir/$version/cef_linux_x86_64"
[[ -f "$cef/archive.json" ]] && exit 0
cdn=${CEF_DOWNLOAD_URL:-https://cef-builds.spotifycdn.com}
got() { stat -c %s "$1" 2>/dev/null || echo 0; }
fetch() {
  local before
  while before=$(got "$2"); ! curl -fsSL -C - -o "$2" "$1"; do
    [[ $(got "$2") -gt $before ]] || { echo "fetching $1 failed" >&2; return 1; }
  done
}
mkdir -p "$dir/$version"
work=$(mktemp -d "$dir/$version/fetch.XXXXXX")
trap 'rm -rf "$work"' EXIT
fetch "$cdn/index.json" "$work/index.json"
read -r name sha < <(python3 - "$work/index.json" "$version" <<'PY'
import json, sys
index = json.load(open(sys.argv[1]))
build = next(v for v in index["linux64"]["versions"] if v["cef_version"].startswith(sys.argv[2] + "+"))
file = next(f for f in build["files"] if f["type"] == "minimal")
print(file["name"], file["sha1"])
PY
)
fetch "$cdn/$name" "$work/$name"
echo "$sha  $work/$name" | sha1sum -c - >&2
tar xjf "$work/$name" -C "$work"
src="$work/${name%.tar.bz2}"
mv "$src/Release" "$work/cef_linux_x86_64"
mv "$src/Resources/"* "$src/CMakeLists.txt" "$src/cmake" "$src/include" "$src/libcef_dll" "$src/CREDITS.html" "$work/cef_linux_x86_64/"
printf '{\n  "type": "minimal",\n  "name": "%s",\n  "sha1": "%s"\n}' "$name" "$sha" > "$work/cef_linux_x86_64/archive.json"
[[ -f "$cef/archive.json" ]] || { rm -rf "$cef"; mv "$work/cef_linux_x86_64" "$cef"; }
