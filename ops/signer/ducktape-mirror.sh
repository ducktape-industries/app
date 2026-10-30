#!/usr/bin/env bash
# The signer's ducktape-mirror tool: `ducktape-mirror.sh <inputs> <out>` uploads a ducktape release (core's release-ducktape workflow) to the R2 mirror under ducktape/: the programs and web packs first, then each node binary with its .sha256, release.json last.
# It mirrors only over a release the bucket itself holds as older (a missing release.json is none), stops on any other read, and reads the R2 credentials from the keychain (README.md).
set -euo pipefail
inputs=${1:?the inputs folder the signer hands over}
out=${2:?the folder the signer keeps}
mirror=https://dl.ducktape.industries/ducktape
platforms=(linux-x86_64 linux-aarch64 macos-aarch64)
keychain=()
if [[ -n "${SIGNER_KEYCHAIN:-}" ]]; then keychain=("$SIGNER_KEYCHAIN"); fi
secret() {
  security find-generic-password -s dev.ducktape.signer -a "$1" -w ${keychain[@]+"${keychain[@]}"}
}
staged="$(dirname "$out")/mirrored"
mkdir -p "$staged" "$out"
time=$(python3 - "$inputs" "$staged" "${platforms[@]}" <<'PY'
import hashlib, json, shutil, sys
from pathlib import Path
inputs, staged, platforms = Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3:]
def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()
programs = inputs / "programs"
release = json.loads((programs / "release.json").read_text())
order = []
for packed in ("programs", "web"):
    pack_sha = (inputs / packed / f"{packed}.sha256").read_text().split()[0]
    pack = inputs / packed / f"{packed}-{pack_sha}.tar.zst"
    if not pack.is_file() or sha(pack) != pack_sha:
        sys.exit(f"ducktape-mirror: the {packed} pack handed over is not {packed}-{pack_sha}.tar.zst")
    shutil.copy(pack, staged / pack.name)
    order.append(pack.name)
for platform in platforms:
    name = f"ducktape-{platform}"
    binary = inputs / platform / name
    written = (inputs / platform / f"{name}.sha256").read_text().split()
    if not binary.is_file() or written != [sha(binary), name]:
        sys.exit(f"ducktape-mirror: {name}.sha256 does not name the {name} handed over")
    for file in (name, f"{name}.sha256"):
        shutil.copy(inputs / platform / file, staged / file)
        order.append(file)
shutil.copy(programs / "release.json", staged / "release.json")
order.append("release.json")
(staged / "order").write_text("\n".join(order) + "\n")
print(int(release["time"]))
PY
)
access_key_id=$(secret r2-access-key-id)
secret_access_key=$(secret r2-secret-access-key)
account_id=$(secret r2-account-id)
bucket=$(secret r2-bucket)
r2() {
  AWS_ACCESS_KEY_ID="$access_key_id" AWS_SECRET_ACCESS_KEY="$secret_access_key" AWS_DEFAULT_REGION=auto \
    aws "$@" --endpoint-url "https://$account_id.r2.cloudflarestorage.com"
}
held="$staged/held-release.json"
refusal="$staged/held-release.err"
if r2 s3api get-object --bucket "$bucket" --key ducktape/release.json "$held" >/dev/null 2>"$refusal"; then
  mirrored=$(python3 -c 'import json, sys; print(int(json.load(open(sys.argv[1]))["time"]))' "$held" 2>/dev/null) || {
    echo "ducktape-mirror: the bucket's ducktape/release.json names no time: not mirrored" >&2
    exit 1
  }
elif grep -q NoSuchKey "$refusal"; then
  mirrored=0
else
  echo "ducktape-mirror: the bucket's ducktape/release.json did not read, so nothing is mirrored: $(cat "$refusal")" >&2
  exit 1
fi
if [[ "$mirrored" -ge "$time" ]]; then
  echo "ducktape-mirror: the bucket already holds a release of $mirrored, not older than $time: not mirrored"
  exit 0
fi
while read -r name; do
  case "$name" in
    *.tar.zst) cache="public, max-age=31536000, immutable" ;;
    *) cache="public, max-age=60" ;;
  esac
  r2 s3 cp "$staged/$name" "s3://$bucket/ducktape/$name" --cache-control "$cache"
done < "$staged/order"
echo "ducktape-mirror: $mirror/release.json publishes the release of $time"
