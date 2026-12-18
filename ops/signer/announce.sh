#!/usr/bin/env bash
# The signer's announce tool: `announce.sh <inputs> <out>` asks the signer to post a stable release's notes (inputs/notes/notes.json, ops/release-notes.py) under the release its signed channel file names (inputs/publish/<channel>.json) in the room the job's env ROOM names, once the contract job says `live N`, through announce.py.
# On `held N` it posts nothing: it puts the notes at app/contract/N/<channel>-notes/<sequence>.json in the mirror, and switch.sh announces the ones of the release it offers at the roll.
((BASH_VERSINFO[0] >= 5)) || { echo "announce: runs under bash 5 or later, as its tests do; this is bash $BASH_VERSION (ops/signer/README.md, Installing)" >&2; exit 1; }
set -euo pipefail
inputs=${1:?the inputs folder the signer hands over}
out=${2:?the folder the signer keeps}
channel=${SIGNER_ENV_CHANNEL:?the job names its channel in env CHANNEL}
room=${SIGNER_ENV_ROOM:?the job names its room in env ROOM}
here=$(dirname "${BASH_SOURCE[0]}")
source "$here/r2.sh"
notes="$inputs/notes/notes.json"
channel_file="$inputs/publish/$channel.json"
[[ -f "$notes" ]] || { echo "announce: the notes job wrote no notes.json: nothing announced" >&2; exit 1; }
[[ -f "$channel_file" ]] || { echo "announce: the publish job wrote no $channel.json: nothing announced" >&2; exit 1; }
read -r verdict contract _ < "$inputs/contract/contract.txt"
mkdir -p "$out"
case "$verdict" in
  live) python3 "$here/announce.py" "$notes" "$channel_file" "$room" "$out/publish.json" ;;
  held)
    sequence=$(python3 -c 'import json, sys; print(json.loads(json.load(open(sys.argv[1]))["manifest"])["sequence"])' "$channel_file")
    r2_open
    r2 s3 cp "$notes" "s3://$bucket/app/contract/$contract/$channel-notes/$sequence.json" --cache-control "public, max-age=60" --content-type application/json
    echo "announce: the notes wait at $publisher/app/contract/$contract/$channel-notes/$sequence.json for the switch to contract $contract"
    ;;
  *) echo "announce: the contract job says $verdict, not live or held: nothing announced" >&2; exit 1 ;;
esac
