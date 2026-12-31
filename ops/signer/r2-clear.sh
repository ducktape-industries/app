#!/usr/bin/env bash
# The signer's r2-clear tool: `r2-clear.sh <inputs> <out>` deletes from the R2 mirror what no release still needs, once a release is mirrored, and writes how much went in out/cleared.json (README.md says what stays).
# It reads what names the files to keep from the bucket itself, deletes nothing where one of those does not read, and reads the R2 credentials from the keychain (README.md).
((BASH_VERSINFO[0] >= 5)) || { echo "r2-clear: runs under bash 5 or later, as its tests do; this is bash $BASH_VERSION (ops/signer/README.md, Installing)" >&2; exit 1; }
set -euo pipefail
: "${1:?the inputs folder the signer hands over}"
out=${2:?the folder the signer keeps}
source "$(dirname "$0")/r2.sh"
work="$(dirname "$out")/clear"
mkdir -p "$out" "$work/held"
rm -f "$work"/delete-*.json
r2_open
r2 s3api list-objects-v2 --bucket "$bucket" --output json > "$work/listed.json"
python3 - "$work/listed.json" > "$work/named" <<'PY'
import json, re, sys
for item in json.load(open(sys.argv[1])).get("Contents", []):
    if re.fullmatch(r"app/.+\.json|app/releases/[^/]+/[0-9]+\.symbols|ducktape/(?:[^/]+/)?release\.json|source/[^/]+/objects/info/packs", item["Key"]):
        print(item["Key"])
PY
while read -r key; do
  mkdir -p "$work/held/$(dirname "$key")"
  r2 s3api get-object --bucket "$bucket" --key "$key" "$work/held/$key" > /dev/null
done < "$work/named"
python3 - "$work" "$work/cleared.json" <<'PY'
import json, re, sys
from pathlib import Path

CHANNELS = ("stable", "development")
KEPT_RELEASES = 5
KEPT_SYMBOLS = 100
KEPT_PACKS = 5

work = Path(sys.argv[1])
listed = {item["Key"]: item for item in json.loads((work / "listed.json").read_text()).get("Contents", [])}
named = (work / "named").read_text().split()

def held(key):
    return (work / "held" / key).read_text()

def matching(pattern):
    return [key for key in listed if re.fullmatch(pattern, key)]

def newest(keys, count):
    return sorted(keys, key=lambda key: (listed[key]["LastModified"], key), reverse=True)[:count]

def builds_named_by(channel_file):
    manifest = json.loads(json.loads(held(channel_file))["manifest"])
    for field, extension in (("artifacts", "tar.gz"), ("installers", "dmg")):
        for platform, file in manifest.get(field, {}).items():
            url = file.get("url") or f"Ducktape-{file['sha256']}-{platform}.{extension}"
            yield "app/" + url.rsplit("/", 1)[-1]

def old_of_releases():
    for channel in CHANNELS:
        if f"app/{channel}.json" not in listed:
            sys.exit(f"r2-clear: the bucket holds no app/{channel}.json: nothing is deleted")
    recorded = {channel: sorted(matching(rf"app/releases/{channel}/\d+\.json"), key=lambda key: int(Path(key).stem), reverse=True) for channel in CHANNELS}
    short = [f"{channel} has {len(records)}" for channel, records in recorded.items() if len(records) < KEPT_RELEASES]
    if short:
        print(f"r2-clear: no build or symbols are deleted until each channel has {KEPT_RELEASES} releases recorded under app/releases/: {', '.join(short)}")
        return []
    current = [key for key in named if key.startswith("app/") and not key.startswith("app/releases/")]
    last = [key for records in recorded.values() for key in records[:KEPT_RELEASES]]
    kept = {build for channel_file in current + last for build in builds_named_by(channel_file)}
    symbols = matching(r"app/symbols/.+")
    kept.update(newest(symbols, KEPT_SYMBOLS))
    for record in last:
        beside = record.removesuffix(".json") + ".symbols"
        if beside in listed:
            kept.update(held(beside).split())
    past = [key for records in recorded.values() for record in records[KEPT_RELEASES:]
            for key in (record, record.removesuffix(".json") + ".symbols") if key in listed]
    return [key for key in matching(r"app/Ducktape-.+") + symbols if key not in kept] + past

def old_programs_packs():
    for release in (key for key in named if key.startswith("ducktape/")):
        folder = release.rsplit("/", 1)[0]
        packs = matching(rf"{re.escape(folder)}/programs-[0-9a-f]{{64}}\.tar\.zst")
        kept = {f"{folder}/{json.loads(held(release))['pack']}", *newest(packs, KEPT_PACKS)}
        yield from (key for key in packs if key not in kept)

def old_source_packs():
    for index in (key for key in named if key.startswith("source/")):
        folder = index.removesuffix("info/packs") + "pack"
        served = [line.split()[1] for line in held(index).splitlines() if line.startswith("P ")]
        if not served:
            sys.exit(f"r2-clear: {index} lists no pack: nothing is deleted")
        kept = [f"{folder}/{name}" for name in served] + newest(matching(rf"{re.escape(folder)}/[^/]+\.pack"), KEPT_PACKS)
        stems = {key.removesuffix(".pack") for key in kept}
        yield from (key for key in matching(rf"{re.escape(folder)}/[^/]+") if key.rsplit(".", 1)[0] not in stems)

gone = sorted([*old_of_releases(), *old_programs_packs(), *old_source_packs()])
freed = sum(listed[key]["Size"] for key in gone)
left = sum(item["Size"] for item in listed.values()) - freed
for key in gone:
    print(f"r2-clear: deletes {key} ({listed[key]['Size']} bytes)")
print(f"r2-clear: {len(gone)} files go, {freed / 1e9:.1f} GB; {left / 1e9:.1f} GB stay")
for start in range(0, len(gone), 1000):
    batch = {"Objects": [{"Key": key} for key in gone[start:start + 1000]], "Quiet": True}
    (work / f"delete-{start // 1000}.json").write_text(json.dumps(batch))
Path(sys.argv[2]).write_text(json.dumps({"deleted": len(gone), "deleted_bytes": freed, "kept_bytes": left}) + "\n")
PY
for batch in "$work"/delete-*.json; do
  [[ -e "$batch" ]] || continue
  r2 s3api delete-objects --bucket "$bucket" --delete "file://$batch" --output json > "$work/answered"
  python3 - "$work/answered" <<'PY'
import json, sys
answered = open(sys.argv[1]).read().strip()
refused = json.loads(answered).get("Errors") if answered else None
if refused:
    sys.exit(f"r2-clear: R2 did not delete {len(refused)} files, the first {refused[0]}")
PY
done
cp "$work/cleared.json" "$out/cleared.json"
