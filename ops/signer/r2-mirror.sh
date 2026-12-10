#!/usr/bin/env bash
# The signer's r2-mirror tool: `r2-mirror.sh <inputs> <out>` uploads a published release to the R2 mirror once the needed job that wrote CHANNEL's channel file has recorded and tagged it: the archives and installers, the phone's App Store archive among them when the archive job ran, then on the contract job's `live N` (inputs/contract/contract.txt) the download page (download-page.py) and the channel file installed apps read after them.
# On `held N` the channel file goes to app/contract/N/ instead, for the switch tool to offer at the roll; either way the record a roll onto N waits on (r2.sh) follows it. It mirrors only over an older sequence at the same place, writes only the record over the same one, and reads the R2 credentials from the keychain (ops/signer/README.md).
((BASH_VERSINFO[0] >= 5)) || { echo "r2-mirror: runs under bash 5 or later, as its tests do; this is bash $BASH_VERSION (ops/signer/README.md, Installing)" >&2; exit 1; }
set -euo pipefail
inputs=${1:?the inputs folder the signer hands over}
out=${2:?the folder the signer keeps}
channel=${SIGNER_ENV_CHANNEL:?the job names its channel in env CHANNEL}
source "$(dirname "$0")/r2.sh"
read -r verdict contract _ < "$inputs/contract/contract.txt"
case "$verdict" in
  live) target=$channel.json ;;
  held) target=contract/$contract/$channel.json ;;
  *) echo "r2-mirror: the contract job says $verdict, not live or held: not mirrored" >&2; exit 1 ;;
esac
mirror=$publisher/app
published=("$inputs"/*/"$channel.json")
[[ ${#published[@]} -eq 1 && -f "${published[0]}" ]] || { echo "r2-mirror: no one needed job wrote $channel.json: not mirrored" >&2; exit 1; }
channel_file=${published[0]}
phone=()
if [[ -d "$inputs/archive" ]]; then phone=(installers:ios-aarch64="$inputs/archive/Ducktape.xcarchive.tar.gz"); fi
staged="$(dirname "$out")/mirrored"
mkdir -p "$staged" "$out"
sequence=$(python3 - "$channel_file" "$(dirname "$channel_file")/upload-order" "$staged" \
  artifacts:linux-x86_64="$inputs/linux/ducktape-app-x86_64-unknown-linux-gnu.tar.gz" \
  artifacts:macos-aarch64="$inputs/macos-sign/ducktape-app-aarch64-apple-darwin.app.tar.gz" \
  installers:macos-aarch64="$inputs/macos-sign/ducktape-app-aarch64-apple-darwin.dmg" ${phone[@]+"${phone[@]}"} <<'PY'
import hashlib, json, shutil, sys
from pathlib import Path
channel_file, order, staged = Path(sys.argv[1]), Path(sys.argv[2]), Path(sys.argv[3])
manifest = json.loads(json.loads(channel_file.read_text())["manifest"])
handed = {"artifacts": {}, "installers": {}}
kinds = {"artifacts": "archive", "installers": "installer"}
for given in sys.argv[4:]:
    field, rest = given.split(":", 1)
    platform, path = rest.split("=", 1)
    handed[field][platform] = path
by_sha = {}
for field, files in handed.items():
    signed = manifest.get(field, {})
    if set(files) != set(signed):
        sys.exit(f"r2-mirror: the channel file's {field} name {sorted(signed)}, not the files handed over, {sorted(files)}")
    for platform, path in files.items():
        sha = hashlib.sha256(Path(path).read_bytes()).hexdigest()
        if signed[platform]["sha256"] != sha:
            sys.exit(f"r2-mirror: the channel file's {platform} {kinds[field]} is not the one handed over ({sha})")
        by_sha[sha] = path
*names, last = order.read_text().split()
if last != channel_file.name:
    sys.exit(f"r2-mirror: publish-release's upload order ends with {last}, not the channel file {channel_file.name}")
for name in names:
    named = [sha for sha in by_sha if sha in name]
    if len(named) != 1:
        sys.exit(f"r2-mirror: the upload order's {name} names no one file handed over")
    shutil.copy(by_sha.pop(named[0]), staged / name)
if by_sha:
    sys.exit(f"r2-mirror: the upload order names no file of sha256 {', '.join(sorted(by_sha))}")
shutil.copy(channel_file, staged / channel_file.name)
shutil.copy(order, staged / "order")
print(manifest["sequence"])
PY
)
mirrored=$(curl -fsS "$mirror/$target" 2>/dev/null \
  | python3 -c 'import json, sys; print(json.loads(json.load(sys.stdin)["manifest"]).get("sequence", 0))' 2>/dev/null || true)
mirrored=${mirrored:-0}
if [[ "$mirrored" -gt "$sequence" ]]; then
  echo "r2-mirror: $mirror/$target already publishes $mirrored, newer than $sequence: not mirrored"
  exit 0
fi
channel_name=$(basename "$channel_file")
if [[ "$mirrored" -lt "$sequence" && "$verdict" == live ]]; then
  python3 "$(dirname "$0")/download-page.py" "$staged" "app/$channel_name=$staged/$channel_name"
fi
r2_open
if [[ "$mirrored" -lt "$sequence" ]]; then
  while read -r name; do
    case "$name" in
      *.gz|*.dmg) cache="public, max-age=31536000, immutable" ;;
      *) cache="public, max-age=60" ;;
    esac
    r2 s3 cp "$staged/$name" "s3://$bucket/app/$name" --cache-control "$cache"
  done < <(sed '$d' "$staged/order")
  if [[ "$verdict" == live ]]; then
    r2 s3 cp "$staged/index.html" "s3://$bucket/app/index.html" --cache-control "public, max-age=60" --content-type "text/html; charset=utf-8"
  fi
  r2 s3 cp "$staged/$channel_name" "s3://$bucket/app/$target" --cache-control "public, max-age=60"
fi
record "desktop-$channel" "$contract" "{\"channel_file\": \"$mirror/$target\", \"sequence\": $sequence}"
echo "r2-mirror: $mirror/$target publishes $sequence, recorded at $publisher/contract/$contract/desktop-$channel.json"
