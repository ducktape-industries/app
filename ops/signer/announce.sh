#!/usr/bin/env bash
# The signer's announce tool: `announce.sh <inputs> <out>` asks the signer to post a stable release's notes (inputs/notes/notes.json, ops/release-notes.py) since the release the mirror offered before it (inputs/mirror/offered.json, r2-mirror.sh) under the release its signed channel file names (inputs/publish/<channel>.json) in the room the job's env ROOM names, through announce.py.
((BASH_VERSINFO[0] >= 5)) || { echo "announce: runs under bash 5 or later, as its tests do; this is bash $BASH_VERSION (ops/signer/README.md, Installing)" >&2; exit 1; }
set -euo pipefail
inputs=${1:?the inputs folder the signer hands over}
out=${2:?the folder the signer keeps}
channel=${SIGNER_ENV_CHANNEL:?the job names its channel in env CHANNEL}
room=${SIGNER_ENV_ROOM:?the job names its room in env ROOM}
here=$(dirname "${BASH_SOURCE[0]}")
notes="$inputs/notes/notes.json"
channel_file="$inputs/publish/$channel.json"
offered="$inputs/mirror/offered.json"
[[ -f "$notes" ]] || { echo "announce: the notes job wrote no notes.json: nothing announced" >&2; exit 1; }
[[ -f "$channel_file" ]] || { echo "announce: the publish job wrote no $channel.json: nothing announced" >&2; exit 1; }
[[ -f "$offered" ]] || { echo "announce: the mirror job wrote no offered.json: nothing announced" >&2; exit 1; }
mkdir -p "$out"
python3 "$here/announce.py" "$notes" "$channel_file" "$offered" "$room" "$out/publish.json"
