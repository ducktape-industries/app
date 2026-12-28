#!/usr/bin/env bash
# The signer's ducktape-mirror tool: `ducktape-mirror.sh <inputs> <out>` uploads a ducktape release to the R2 mirror under ducktape/: what core's release-ducktape-stable workflow builds (the programs pack, ducktape-sealed, and the web pack with each node, halo, ducktape-found and git-remote-duck binary, each binary with its .sha256), the download page (download-page.py), release.signed.json (release.json's text under the release key, which nodes and foundings take a release from) and release.json last. Before any of it goes the release's source, under source/ (ops/signer/README.md).
# The pack advances with what it was made from, the programs, the anchors and, when core's release.json names them, the released codes and the page's app, and the commands built of programs go with it; the binaries advance with core and app. The web archive goes with the half that names it: the pack that holds its page, or else the binaries, built to fetch it. Each part goes forward or stays: a release older in any of them is not mirrored, nor in part. Read the current release from the bucket and the R2 credentials from the keychain (README.md).
((BASH_VERSINFO[0] >= 5)) || { echo "ducktape-mirror: runs under bash 5 or later, as its tests do; this is bash $BASH_VERSION (ops/signer/README.md, Installing)" >&2; exit 1; }
set -euo pipefail
inputs=${1:?the inputs folder the signer hands over}
out=${2:?the folder the signer keeps}
case "${SIGNER_ENV_CHANNEL:-}" in
  "" | stable) ;;
  *) echo "ducktape-mirror: no node release is published on channel $SIGNER_ENV_CHANNEL" >&2; exit 1 ;;
esac
folder=ducktape
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd -P)
source "$here/r2.sh"
mirror=$DOWNLOADS/$folder
platforms=(linux-x86_64 linux-aarch64 macos-aarch64)
staged="$(dirname "$out")/mirrored"
mkdir -p "$staged" "$out"
python3 - "$inputs" "$staged" "$mirror" "${SIGNER_ENV_SOURCE:-}" "${platforms[@]}" <<'PY'
import hashlib, json, shutil, sys
from pathlib import Path
inputs, staged, mirror, repository, platforms = Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3], sys.argv[4], sys.argv[5:]
def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()
def kept_as(binary):
    body = binary.read_bytes()
    return hashlib.sha256(b"core %d\0" % len(body) + body).hexdigest()
def packed(name):
    pack_sha = (inputs / name / f"{name}.sha256").read_text().split()[0]
    pack = inputs / name / f"{name}-{pack_sha}.tar.zst"
    if not pack.is_file() or sha(pack) != pack_sha:
        sys.exit(f"ducktape-mirror: the {name} pack handed over is not {name}-{pack_sha}.tar.zst")
    shutil.copy(pack, staged / pack.name)
    return pack.name
def named(kind, platform, part):
    name = f"{kind}-{platform}"
    binary = inputs / platform / name
    written = (inputs / platform / f"{name}.sha256").read_text().split()
    if not binary.is_file() or written != [sha(binary), name]:
        sys.exit(f"ducktape-mirror: {name}.sha256 does not name the {name} handed over")
    for file in (name, f"{name}.sha256"):
        shutil.copy(inputs / platform / file, staged / file)
        handed[part].append(file)
    return {"url": f"{mirror}/{name}", "sha256": written[0], "size": binary.stat().st_size}
handed = {"record": json.loads((inputs / "programs" / "release.json").read_text()), "pack": [], "binaries": [], "listed": {}}
pack = packed("programs")
if pack != handed["record"]["pack"]:
    sys.exit("ducktape-mirror: release.json does not name the programs pack handed over")
handed["pack"].append(pack)
handed["pack" if "page" in handed["record"] else "binaries"].append(packed("web"))
app = (inputs / "web" / "app.commit").read_text().strip()
app_time = int((inputs / "web" / "app.time").read_text())
if not app:
    sys.exit("ducktape-mirror: the web pack names no app commit")
handed["record"].update(app=app, app_time=app_time)
binaries, halos, founds, gits = {}, {}, {}, {}
for platform in platforms:
    for kind, listed in (("ducktape", binaries), ("halo", halos), ("ducktape-found", founds), ("git-remote-duck", gits)):
        listed[platform] = named(kind, platform, "binaries")
        if kind in ("ducktape", "halo"):
            listed[platform]["blob"] = kept_as(inputs / platform / f"{kind}-{platform}")
handed["record"]["commands"] = {command: {platform: named(command, platform, "pack") for platform in platforms} for command in ("ducktape-sealed",)}
handed["listed"] = {"binaries": binaries, "halo": halos, "found": founds, "git": gits}
built = {platform: inputs / platform / "source.json" for platform in platforms}
built = {platform: json.loads(path.read_text()) for platform, path in built.items() if path.is_file()}
if built or repository:
    if not repository or len(built) < len(platforms):
        sys.exit("ducktape-mirror: the core's repository (SOURCE) and every platform's source.json come together or not at all")
    source = {"repository": repository, "inputs": {}, "executes": built[platforms[0]]["executes"]}
    for platform, made in built.items():
        apart = [name for name, value in made["inputs"].items() if source["inputs"].setdefault(name, value) != value]
        if apart or made["executes"] != source["executes"]:
            sys.exit(f"ducktape-mirror: {platform} was built of other {', '.join(apart) or 'rules'} than the platforms before it")
    handed["listed"]["source"] = source
(staged / "handed.json").write_text(json.dumps(handed))
source = inputs / "source"
served = []
for name, commit in (("core", handed["record"]["commit"]), ("programs", handed["record"]["programs"]), ("app", app)):
    if not source.is_dir():
        break
    copy = source / name
    if (copy / "info" / "refs").read_text().split() != [commit, "refs/heads/main"]:
        sys.exit(f"ducktape-mirror: the source handed over is not {name}'s at {commit}")
    packs = sorted(f"{name}/objects/pack/{pack.name}" for pack in (copy / "objects" / "pack").iterdir())
    served += [*packs, f"{name}/objects/info/packs", f"{name}/HEAD", f"{name}/info/refs"]
(staged / "source-order").write_text("".join(f"{path}\n" for path in served))
PY
repo=$(cd "$here/../.." && pwd -P)
(cd "$repo" && cargo build --locked --release -p ducktape-updater --bin sign-node-release) >&2
sign_node_release="${CARGO_TARGET_DIR:-$repo/target}/release/sign-node-release"
r2_open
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
sequence=$(python3 - "$staged" "$held" "$folder" <<'PY'
import json, sys
from pathlib import Path
staged, held_path, folder = Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3]
handed = json.loads((staged / "handed.json").read_text())
record = handed["record"]
MADE_FROM = {made: f"{made}_time" for made in ("programs", "anchors", "codes", "page")}
PACK = ("pack", "commands", *MADE_FROM, *MADE_FROM.values())
NODE = ("commit", "time", "app", "app_time", "binaries", "halo", "found", "git", "source")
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

made_from = {made: stamp for made, stamp in MADE_FROM.items() if made in record or made in ("programs", "anchors")}
pack = [advance(source, stamp) for source, stamp in made_from.items()]
node = [advance("commit", "time"), advance("app", "app_time")]
if min(pack + node) < 0:
    if max(pack + node) > 0:
        sys.exit("ducktape-mirror: a release cannot advance one input while rolling back another")
    sys.exit(0)
packed, noded = ({key: held[key] for key in part if key in held} for part in (PACK, NODE))
order = []
if max(pack) > 0:
    packed = {key: record[key] for key in ("pack", "commands", *made_from, *made_from.values())}
    order += handed["pack"]
if max(node) > 0:
    noded = {**{key: record[key] for key in ("commit", "time", "app", "app_time")}, **handed["listed"]}
    order += handed["binaries"]
merged = {**packed, **noded}
if order:
    (staged / "release.json").write_text(json.dumps(merged) + "\n")
    (staged / "order").write_text("\n".join(order + ["release.json"]) + "\n")
    print(max(int(merged[date]) for date in ("time", "app_time", *MADE_FROM.values()) if date in merged))
PY
)
if [[ -z "$sequence" ]]; then
  echo "ducktape-mirror: the bucket's $folder/release.json already holds parts not older than these: not mirrored"
  exit 0
fi
RELEASE_SIGNING_KEY="$(secret release-signing-key)" "$sign_node_release" "$sequence" "$staged/release.json" > "$staged/release.signed.json"
python3 "$here/download-page.py" "$staged" "$folder/release.json=$staged/release.json"
while read -r name; do
  case "$name" in
    */objects/pack/*) cache="public, max-age=31536000, immutable" ;;
    *) cache="no-cache" ;;
  esac
  r2 s3 cp "$inputs/source/$name" "s3://$bucket/source/$name" --cache-control "$cache"
done < "$staged/source-order"
while read -r name; do
  case "$name" in
    *.tar.zst) cache="public, max-age=31536000, immutable" ;;
    *) cache="public, max-age=60" ;;
  esac
  r2 s3 cp "$staged/$name" "s3://$bucket/$folder/$name" --cache-control "$cache"
done < <(sed '$d' "$staged/order")
r2 s3 cp "$staged/index.html" "s3://$bucket/app/index.html" --cache-control "public, max-age=60" --content-type "text/html; charset=utf-8"
r2 s3 cp "$staged/release.signed.json" "s3://$bucket/$folder/release.signed.json" --cache-control "public, max-age=60"
r2 s3 cp "$staged/release.json" "s3://$bucket/$folder/release.json" --cache-control "public, max-age=60"
echo "ducktape-mirror: $mirror/release.json publishes the release of $sequence"
