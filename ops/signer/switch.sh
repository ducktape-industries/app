#!/usr/bin/env bash
# The signer's switch tool: `switch.sh <inputs> <out>`, once the switch workflow's contract job says duckpond answers contract N (`live N`), offers what was held for N on CHANNEL: stable or development copies app/contract/N/<channel>.json over the channel file installed apps read, with the download page, when it is newer, and asks the signer to post the notes announce.sh held for that release (app/contract/N/<channel>-notes/<sequence>.json) in the room env ROOM names; phone uploads the held archive to TestFlight through testflight.sh.
# It reads what the mirror holds over HTTPS, checks the held archive against its record's sha256 first, and reads the R2 credentials from the keychain (ops/signer/README.md).
((BASH_VERSINFO[0] >= 5)) || { echo "switch: runs under bash 5 or later, as its tests do; this is bash $BASH_VERSION (ops/signer/README.md, Installing)" >&2; exit 1; }
set -euo pipefail
inputs=${1:?the inputs folder the signer hands over}
out=${2:?the folder the signer keeps}
channel=${SIGNER_ENV_CHANNEL:?the job names its channel in env CHANNEL}
here=$(cd "$(dirname "$0")" && pwd -P)
source "$here/r2.sh"
read -r verdict contract _ < "$inputs/contract/contract.txt"
if [[ "$verdict" != live ]]; then
  echo "switch: duckpond does not answer contract $contract yet, so nothing held for it is offered" >&2
  exit 1
fi
work=$(mktemp -d "${TMPDIR:-/tmp}/switch.XXXXXX")
trap 'rm -rf "$work"' EXIT
mkdir -p "$out"
sequence() {
  python3 -c 'import json, sys; print(json.loads(json.load(open(sys.argv[1]))["manifest"]).get("sequence", 0))' "$1"
}
case "$channel" in
  stable | development)
    held="$work/$channel.json"
    curl -fsS "$publisher/app/contract/$contract/$channel.json" > "$held" || {
      echo "switch: no $channel release is held for contract $contract" >&2
      exit 1
    }
    offered=0
    if curl -fsS "$publisher/app/$channel.json" > "$work/offered.json" 2>/dev/null; then offered=$(sequence "$work/offered.json"); fi
    if [[ "$offered" -ge "$(sequence "$held")" ]]; then
      echo "switch: $publisher/app/$channel.json already publishes $offered, not older than the release held for contract $contract: not switched"
      exit 0
    fi
    python3 "$here/download-page.py" "$work" "app/$channel.json=$held"
    r2_open
    r2 s3 cp "$work/index.html" "s3://$bucket/app/index.html" --cache-control "public, max-age=60" --content-type "text/html; charset=utf-8"
    r2 s3 cp "$held" "s3://$bucket/app/$channel.json" --cache-control "public, max-age=60"
    echo "switch: $publisher/app/$channel.json publishes the release held for contract $contract"
    if [[ -n "${SIGNER_ENV_ROOM:-}" ]] && curl -fsS "$publisher/app/contract/$contract/$channel-notes/$(sequence "$held").json" > "$work/notes.json" 2>/dev/null; then
      python3 "$here/announce.py" "$work/notes.json" "$held" "$SIGNER_ENV_ROOM" "$out/publish.json"
    fi
    ;;
  phone)
    curl -fsS "$publisher/contract/$contract/phone.json" > "$work/phone.json" || {
      echo "switch: no phone build is held for contract $contract" >&2
      exit 1
    }
    mkdir -p "$work/inputs/archive" "$work/inputs/contract"
    packed="$work/inputs/archive/Ducktape.xcarchive.tar.gz"
    read -r url sha commit < <(python3 -c 'import json, sys; held = json.load(open(sys.argv[1])); kept = held["files"]["Ducktape.xcarchive.tar.gz"]; print(kept["url"], kept["sha256"], held["commit"])' "$work/phone.json")
    curl -fsS "$url" > "$packed"
    python3 -c 'import hashlib, sys; sys.exit(hashlib.sha256(open(sys.argv[1], "rb").read()).hexdigest() != sys.argv[2])' "$packed" "$sha" || {
      echo "switch: $url is not the archive the record for contract $contract names" >&2
      exit 1
    }
    echo "live $contract" > "$work/inputs/contract/contract.txt"
    SIGNER_COMMIT=$commit "$here/testflight.sh" "$work/inputs" "$work/uploaded"
    echo "switch: the phone build of $commit held for contract $contract is uploaded to TestFlight"
    ;;
  *)
    echo "switch: nothing is held on channel $channel" >&2
    exit 1
    ;;
esac
