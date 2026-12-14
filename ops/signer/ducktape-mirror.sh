#!/usr/bin/env bash
# The signer's ducktape-mirror tool: `ducktape-mirror.sh <inputs> <out>` uploads a ducktape release to the R2 mirror under ducktape/ or ducktape/development/ for CHANNEL: the programs pack (programs' pack or core's release-ducktape workflows), the web pack with each node, halo and ducktape-found binary and its .sha256 (core's), the download page (download-page.py), and release.json last.
# Stable advances one set of inputs. Development may advance the pack independently of the core and app pair. Read the current release from the bucket and the R2 credentials from the keychain (README.md).
((BASH_VERSINFO[0] >= 5)) || { echo "ducktape-mirror: runs under bash 5 or later, as its tests do; this is bash $BASH_VERSION (ops/signer/README.md, Installing)" >&2; exit 1; }
set -euo pipefail
inputs=${1:?the inputs folder the signer hands over}
out=${2:?the folder the signer keeps}
case "${SIGNER_ENV_CHANNEL:-}" in
  "" | stable) folder=ducktape ;;
  development) folder=ducktape/development ;;
  *) echo "ducktape-mirror: no node release is published on channel $SIGNER_ENV_CHANNEL" >&2; exit 1 ;;
esac
mirror=https://dl.ducktape.industries/$folder
platforms=(linux-x86_64 linux-aarch64 macos-aarch64)
keychain=()
if [[ -n "${SIGNER_KEYCHAIN:-}" ]]; then keychain=("$SIGNER_KEYCHAIN"); fi
secret() {
  security find-generic-password -s dev.ducktape.signer -a "$1" -w ${keychain[@]+"${keychain[@]}"}
}
staged="$(dirname "$out")/mirrored"
mkdir -p "$staged" "$out"
python3 - "$inputs" "$staged" "$mirror" "${platforms[@]}" <<'PY'
import hashlib, json, shutil, sys
from pathlib import Path
inputs, staged, mirror, platforms = Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3], sys.argv[4:]
def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()
def packed(name):
    pack_sha = (inputs / name / f"{name}.sha256").read_text().split()[0]
    pack = inputs / name / f"{name}-{pack_sha}.tar.zst"
    if not pack.is_file() or sha(pack) != pack_sha:
        sys.exit(f"ducktape-mirror: the {name} pack handed over is not {name}-{pack_sha}.tar.zst")
    shutil.copy(pack, staged / pack.name)
    return pack.name
handed = {"record": json.loads((inputs / "programs" / "release.json").read_text()), "pack": [], "binaries": [], "listed": {}}
if (inputs / "programs" / "programs.sha256").is_file():
    pack = packed("programs")
    if pack != handed["record"]["pack"]:
        sys.exit("ducktape-mirror: release.json does not name the programs pack handed over")
    handed["pack"].append(pack)
if (inputs / "web").is_dir():
    app = (inputs / "web" / "app.commit").read_text().strip()
    app_time = int((inputs / "web" / "app.time").read_text())
    if not app:
        sys.exit("ducktape-mirror: the web pack names no app commit")
    handed["record"].update(app=app, app_time=app_time)
    handed["binaries"].append(packed("web"))
    binaries, halos, founds = {}, {}, {}
    for platform in platforms:
        for kind, listed in (("ducktape", binaries), ("halo", halos), ("ducktape-found", founds)):
            name = f"{kind}-{platform}"
            binary = inputs / platform / name
            written = (inputs / platform / f"{name}.sha256").read_text().split()
            if not binary.is_file() or written != [sha(binary), name]:
                sys.exit(f"ducktape-mirror: {name}.sha256 does not name the {name} handed over")
            listed[platform] = {"url": f"{mirror}/{name}", "sha256": written[0], "size": binary.stat().st_size}
            for file in (name, f"{name}.sha256"):
                shutil.copy(inputs / platform / file, staged / file)
                handed["binaries"].append(file)
    handed["listed"] = {"binaries": binaries, "halo": halos, "found": founds}
if not handed["pack"] and not handed["binaries"]:
    sys.exit("ducktape-mirror: neither a programs pack nor the web pack and binaries were handed over")
(staged / "handed.json").write_text(json.dumps(handed))
PY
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
if r2 s3api get-object --bucket "$bucket" --key "$folder/release.json" "$held" >/dev/null 2>"$refusal"; then
  :
elif grep -q NoSuchKey "$refusal"; then
  rm -f "$held"
else
  echo "ducktape-mirror: the bucket's $folder/release.json did not read, so nothing is mirrored: $(cat "$refusal")" >&2
  exit 1
fi
time=$(python3 - "$staged" "$held" "$folder" <<'PY'
import json, sys
from pathlib import Path
staged, held_path, folder = Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3]
handed = json.loads((staged / "handed.json").read_text())
record = handed["record"]
held = {}
if held_path.is_file():
    held = json.loads(held_path.read_text())
    if "programs_time" not in held:
        if "time" not in held:
            sys.exit(f"ducktape-mirror: the bucket's {folder}/release.json names no time: not mirrored")
        held["programs_time"] = held["time"]

def advance(source, stamp):
    commit, date = record[source], int(record[stamp])
    if stamp not in held:
        if source in held:
            sys.exit(f"ducktape-mirror: the bucket names no {stamp} for {source}")
        return 1
    if held.get(source) == commit:
        return 0
    previous = int(held[stamp])
    if date == previous:
        sys.exit(f"ducktape-mirror: different {source} commits share {stamp} {date}: not mirrored")
    return 1 if date > previous else -1

stable = folder == "ducktape"
if stable and not (handed["binaries"] and handed["pack"]):
    sys.exit("ducktape-mirror: stable requires a complete release")
pack = advance("programs", "programs_time") if handed["pack"] else 0
core = advance("commit", "time") if handed["binaries"] else 0
app = advance("app", "app_time") if handed["binaries"] else 0
if stable and min(pack, core, app) < 0:
    if max(pack, core, app) > 0:
        sys.exit("ducktape-mirror: stable cannot advance one input while rolling back another")
    sys.exit(0)
merged = dict(held)
order, times = [], []
if pack > 0:
    merged.update({key: record[key] for key in ("programs", "board", "pack", "programs_time") if key in record})
    order += handed["pack"]
    times.append(int(record["programs_time"]))
if min(core, app) >= 0 and max(core, app) > 0:
    merged.update({key: record[key] for key in ("commit", "time", "app", "app_time")})
    merged.update(handed["listed"])
    order += handed["binaries"]
    times.extend((int(record["time"]), record["app_time"]))
if order:
    (staged / "release.json").write_text(json.dumps(merged) + "\n")
    (staged / "order").write_text("\n".join(order + ["release.json"]) + "\n")
    print(max(times))
PY
)
if [[ -z "$time" ]]; then
  echo "ducktape-mirror: the bucket's $folder/release.json already holds parts not older than these: not mirrored"
  exit 0
fi
while read -r name; do
  case "$name" in
    *.tar.zst) cache="public, max-age=31536000, immutable" ;;
    *) cache="public, max-age=60" ;;
  esac
  r2 s3 cp "$staged/$name" "s3://$bucket/$folder/$name" --cache-control "$cache"
done < <(sed '$d' "$staged/order")
python3 "$(dirname "$0")/download-page.py" "$staged" "$folder/release.json=$staged/release.json"
r2 s3 cp "$staged/index.html" "s3://$bucket/app/index.html" --cache-control "public, max-age=60" --content-type "text/html; charset=utf-8"
r2 s3 cp "$staged/release.json" "s3://$bucket/$folder/release.json" --cache-control "public, max-age=60"
echo "ducktape-mirror: $mirror/release.json publishes the release of $time"
