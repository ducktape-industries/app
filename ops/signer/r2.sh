# Sourced by the signer's tools that write the R2 mirror dl.ducktape.industries serves: `r2_open` reads its credentials from the keychain (README.md) and `r2 <aws words>` runs aws on the bucket;
# `record CLIENT N SEQUENCE FIELDS` writes contract/<N>/<client>.json, the record core's `ducktape roll` waits on before it stamps contract N (core crates/noded/src/published.rs), naming the client, N, the built commit and FIELDS (a JSON object), after <client>.json.sig, the signature over its bytes by the key that signs the release at SEQUENCE (sign-record);
# `spoken PLAN` prints N, the contract the built commit speaks, as its linux job's plan.json names it.
publisher=https://dl.ducktape.industries
r2_keychain=()
if [[ -n "${SIGNER_KEYCHAIN:-}" ]]; then r2_keychain=("$SIGNER_KEYCHAIN"); fi
secret() {
  security find-generic-password -s dev.ducktape.signer -a "$1" -w ${r2_keychain[@]+"${r2_keychain[@]}"}
}
r2_open() {
  r2_access_key_id=$(secret r2-access-key-id)
  r2_secret_access_key=$(secret r2-secret-access-key)
  r2_account_id=$(secret r2-account-id)
  bucket=$(secret r2-bucket)
}
r2() {
  AWS_ACCESS_KEY_ID="$r2_access_key_id" AWS_SECRET_ACCESS_KEY="$r2_secret_access_key" AWS_DEFAULT_REGION=auto \
    aws "$@" --endpoint-url "https://$r2_account_id.r2.cloudflarestorage.com"
}
record_signer() {
  local repo
  repo=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd -P)
  (cd "$repo" && cargo build --locked --release -p ducktape-updater --bin sign-record) >&2
  sign_record="${CARGO_TARGET_DIR:-$repo/target}/release/sign-record"
}
record() {
  local written signature
  [[ -n "${sign_record:-}" ]] || record_signer
  written=$(mktemp "${TMPDIR:-/tmp}/record.XXXXXX")
  python3 - "$1" "$2" "${SIGNER_COMMIT:?the signer names the built commit}" "$4" > "$written" <<'PY'
import json, sys
client, contract, commit, fields = sys.argv[1:]
print(json.dumps({"client": client, "contract": int(contract), "commit": commit, **json.loads(fields)}))
PY
  signature=$(RELEASE_SIGNING_KEY="$(secret release-signing-key)" "$sign_record" "$3" "$written")
  printf '%s\n' "$signature" > "$written.sig"
  r2 s3 cp "$written.sig" "s3://$bucket/contract/$2/$1.json.sig" --cache-control "public, max-age=60" --content-type text/plain
  r2 s3 cp "$written" "s3://$bucket/contract/$2/$1.json" --cache-control "public, max-age=60" --content-type application/json
}
spoken() {
  python3 -c 'import json, sys; print(int(json.load(open(sys.argv[1]))["contract"]))' "$1"
}
