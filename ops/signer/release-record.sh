# Sourced by the signer's tools that read a published release: `release_record <from> <commit> <sequence> <dir>` fetches app's one record tag release/<from>/<sequence> into <dir>/tags, the sequence being <commit>'s committer time, which the workflow's contract job writes to inputs/contract/sequence, and writes its message, a release record, to <dir>/<from>-record.json.
# It fails, naming the tool, when <from> published no record there or one of another commit; the record is trusted only once the tool's updater binary verifies it under the pinned key.
release_record() {
  local from=$1 commit=$2 sequence=$3 dir=$4
  local tool tag="refs/tags/release/$from/$sequence"
  tool=$(basename "$0" .sh)
  git init --quiet "$dir/tags"
  git -C "$dir/tags" fetch --quiet duck://duckpond-725bcad1/forge/app "$tag:$tag" || {
    echo "$tool: $from has no release/$from/$sequence: $from has not published it" >&2
    return 1
  }
  git -C "$dir/tags" for-each-ref --format='%(contents)' "$tag" > "$dir/$from-record.json"
  python3 - "$dir/$from-record.json" "$commit" "$tool" "$from" <<'PY'
import json, sys
path, commit, tool, source = sys.argv[1:5]
try:
    named = json.load(open(path)).get("source", {}).get("commit")
except ValueError:
    named = None
if named != commit:
    sys.exit(f"{tool}: {source}'s record at this sequence is of {named}, not {commit}: {source} has not published it")
PY
}
