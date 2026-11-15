#!/usr/bin/env bash
# ops/ui-shots.sh <out>: real-app shots of the screens this commit's diff against dev touches, walked by qa's walk.py
# through ops/shots/*.json (chosen by ops/shots/paths.tsv) in the app built here, signed in with TEST_MAC_KEY.
set -euo pipefail
out=${1:?the folder the check keeps}
key=${TEST_MAC_KEY:?the test-mac device key the mac-gui runner holds}
repo=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)
cd "$repo"
qa_commit=d79ecf8a39c4eb4d50f8ba6c98731c5fbb07aa31
node=https://duckpond.ducktape.industries

git fetch --quiet origin dev
base=$(git merge-base HEAD FETCH_HEAD)
scenarios=()
while IFS=$'\t' read -r prefix scenario; do
  [[ -n "$prefix" && "$prefix" != \#* ]] || continue
  [[ -n "$(git diff --name-only "$base" HEAD -- "$prefix")" ]] || continue
  [[ " ${scenarios[*]-} " == *" ops/shots/$scenario "* ]] || scenarios+=("ops/shots/$scenario")
done < ops/shots/paths.tsv
if [[ ${#scenarios[@]} -eq 0 ]]; then
  echo "no screen to shoot: nothing in ops/shots/paths.tsv changed since dev's $base"
  exit 0
fi
echo "shooting ${scenarios[*]} for the diff since dev's $base"
caffeinate -d -u -w $$ &

target=${CARGO_TARGET_DIR:-$repo/target}
tools=$("$repo/ops/cef-tools-macos.sh" "$target/cef-tools")
export PATH="${tools//$'\n'/:}:$PATH"
cargo build --locked -p ducktape-app --features ax-door,ducktape-host/test-support
qa="$repo/target/ui-shots/qa"
if [[ ! -d "$qa/.git" ]]; then
  git clone --quiet duck://duckpond-725bcad1/forge/qa "$qa"
fi
git -C "$qa" fetch --quiet origin "$qa_commit"
git -C "$qa" checkout --quiet --detach "$qa_commit"

walked=0
python3 "$qa/walk.py" "${scenarios[@]}" --out "$repo/target/ui-shots/walk" --keep-going \
  --param app="$target/debug/ducktape-app" --param node="$node" --param key="$key" || walked=$?
run=$(ls -d "$repo"/target/ui-shots/walk/run-* | tail -n 1)
mkdir -p "$out"
cp "$run"/transcript.jsonl "$run"/result.json "$out"/
if [[ -d "$run/shots" ]]; then
  cp "$run"/shots/*.png "$out"/
fi
if compgen -G "$run/failing-*" > /dev/null; then
  mkdir -p "$out/failing"
  cp "$run"/failing-* "$out/failing/"
fi
logs="$repo/target/ui-shots/walk/rig/logs"
if compgen -G "$logs/*.log" > /dev/null; then
  mkdir -p "$out/logs"
  cp "$logs"/*.log "$out/logs/"
fi
exit "$walked"
