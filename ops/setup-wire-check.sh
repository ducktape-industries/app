#!/usr/bin/env bash
# Fails when this app sends a setup ask the node its channel installs does not read: `DUCKTAPE_CHANNEL=<channel> ops/setup-wire-check.sh` in the rust toolchain, whose `target-used` keeps what its cargo calls used for the job's sweep.
# It prints every ask (crates/noded-client/examples/setup-asks.rs) and decodes each with core's node-client at the commit that channel's node release.json names, fetched alone (ops/setup-wire).
set -euo pipefail
repo=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)
channel=${DUCKTAPE_CHANNEL:?the app channel whose node release the setup asks go to}
release=$(sh "$repo/ops/node-release.sh" "$channel")
work=$(mktemp -d)
target-used cargo run --locked --quiet --manifest-path "$repo/Cargo.toml" -p noded-client --example setup-asks > "$work/asks.txt"
curl -fsSL "$release" -o "$work/release.json"
core=$(python3 -c 'import json, sys; print(json.load(open(sys.argv[1]))["commit"])' "$work/release.json")
echo "$channel node release $release is core $core"
git init --quiet "$work/core"
git -C "$work/core" fetch --quiet --depth 1 duck://duckpond-725bcad1/forge/core "$core"
git -C "$work/core" checkout --quiet --detach FETCH_HEAD
cp -R "$repo/ops/setup-wire" "$work/core/crates/setup-wire-check"
python3 - "$work/core/Cargo.toml" <<'PY'
import sys
path = sys.argv[1]
text = open(path).read()
if "members = [" not in text:
    sys.exit(f"{path} lists no workspace members")
open(path, "w").write(text.replace("members = [", 'members = [\n    "crates/setup-wire-check",', 1))
PY
target-used cargo run --quiet --manifest-path "$work/core/Cargo.toml" -p setup-wire-check -- "$work/asks.txt"
