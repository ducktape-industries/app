#!/usr/bin/env bash
# The signer's outside-testers tool: `outside-testers.sh <inputs> <out>` gives the build the testflight job uploaded (inputs/testflight/uploaded.json) to the external testers and sends it to Apple's beta review, and leaves what became of it in outside.json (phone/README.md, External testers).
# It runs from the signer's pinned checkout, never the built commit, and reads its keys from the keychain (ops/signer/README.md).
((BASH_VERSINFO[0] >= 5)) || { echo "outside-testers: runs under bash 5 or later, as its tests do; this is bash $BASH_VERSION (ops/signer/README.md, Installing)" >&2; exit 1; }
set -euo pipefail
inputs=${1:?the inputs folder the signer hands over}
out=${2:?the folder the signer keeps}
here=$(dirname "${BASH_SOURCE[0]}")
repo=$(cd "$here/../.." && pwd -P)
source "$here/r2.sh"
uploaded="$inputs/testflight/uploaded.json"
[[ -f "$uploaded" ]] || { echo "outside-testers: the testflight job wrote no uploaded.json: nothing given to anyone" >&2; exit 1; }
bundle_id=$(python3 -c 'import json, sys; print(json.load(open(sys.argv[1]))["bundle_id"])' "$uploaded")
build=$(python3 -c 'import json, sys; print(json.load(open(sys.argv[1]))["build"])' "$uploaded")
work=$(mktemp -d "${TMPDIR:-/tmp}/outside-testers.XXXXXX")
trap 'rm -rf "$work"' EXIT
(umask 077 && secret notary-key | base64 --decode > "$work/key.p8")
key_id=$(secret notary-key-id)
issuer=$(secret notary-issuer)
mkdir -p "$out"
DUCKTAPE_NOTARY_KEY="$work/key.p8" DUCKTAPE_NOTARY_KEY_ID="$key_id" DUCKTAPE_NOTARY_ISSUER="$issuer" \
  swift "$repo/ops/app-store-connect.swift" beta "$bundle_id" "$build" "$repo/phone/ios/testflight/external.json" > "$out/outside.json"
