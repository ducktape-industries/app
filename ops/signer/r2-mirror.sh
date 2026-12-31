#!/usr/bin/env bash
# The signer's r2-mirror tool: `r2-mirror.sh <inputs> <out>` uploads a published release to the R2 mirror once the publish job has recorded CHANNEL's channel file and tagged it: the Mac build's symbols, which a run keeps only until the next release, the archives and installers, under app/releases/ a copy of the channel file and the name of those symbols, by which r2-clear keeps the last releases, and last the channel file, which installed apps and the site's list of builds (landing) read.
# It keeps the sequence the mirror offered as it came (offered.json, for announce.sh), mirrors only over an older one, and reads the R2 credentials from the keychain (ops/signer/README.md).
((BASH_VERSINFO[0] >= 5)) || { echo "r2-mirror: runs under bash 5 or later, as its tests do; this is bash $BASH_VERSION (ops/signer/README.md, Installing)" >&2; exit 1; }
set -euo pipefail
inputs=${1:?the inputs folder the signer hands over}
out=${2:?the folder the signer keeps}
channel=${SIGNER_ENV_CHANNEL:?the job names its channel in env CHANNEL}
source "$(dirname "$0")/r2.sh"
mirror=$DOWNLOADS/app
channel_file=$inputs/publish/$channel.json
[[ -f "$channel_file" ]] || { echo "r2-mirror: the publish job wrote no $channel.json: not mirrored" >&2; exit 1; }
symbols=$(compgen -G "$inputs/macos/*.dSYM.tar.gz") || { echo "r2-mirror: the macos job kept no symbols: not mirrored" >&2; exit 1; }
staged="$(dirname "$out")/mirrored"
mkdir -p "$staged" "$out"
sequence=$(python3 - "$channel_file" "$(dirname "$channel_file")/upload-order" "$staged" \
  artifacts:linux-x86_64="$inputs/linux/ducktape-app-x86_64-unknown-linux-gnu.tar.gz" \
  artifacts:macos-aarch64="$inputs/macos-sign/ducktape-app-aarch64-apple-darwin.app.tar.gz" \
  installers:macos-aarch64="$inputs/macos-sign/ducktape-app-aarch64-apple-darwin.dmg" <<'PY'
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
mirrored=$(curl -fsS "$mirror/$channel.json" 2>/dev/null \
  | python3 -c 'import json, sys; print(json.loads(json.load(sys.stdin)["manifest"]).get("sequence", 0))' 2>/dev/null || true)
mirrored=${mirrored:-0}
printf '{"sequence": %s}\n' "$mirrored" > "$out/offered.json"
if [[ "$mirrored" -ge "$sequence" ]]; then
  echo "r2-mirror: $mirror/$channel.json already publishes $mirrored, not older than $sequence: not mirrored"
  exit 0
fi
r2_open
immutable="public, max-age=31536000, immutable"
r2 s3 cp "$symbols" "s3://$bucket/app/symbols/$(basename "$symbols")" --cache-control "$immutable"
while read -r name; do
  case "$name" in
    *.gz|*.dmg) cache=$immutable ;;
    *) cache="public, max-age=60" ;;
  esac
  r2 s3 cp "$staged/$name" "s3://$bucket/app/$name" --cache-control "$cache"
done < <(sed '$d' "$staged/order")
printf 'app/symbols/%s\n' "$(basename "$symbols")" > "$staged/symbols"
r2 s3 cp "$staged/symbols" "s3://$bucket/app/releases/$channel/$sequence.symbols" --cache-control "public, max-age=60"
r2 s3 cp "$staged/$channel.json" "s3://$bucket/app/releases/$channel/$sequence.json" --cache-control "public, max-age=60"
r2 s3 cp "$staged/$channel.json" "s3://$bucket/app/$channel.json" --cache-control "public, max-age=60"
echo "r2-mirror: $mirror/$channel.json publishes $sequence"
