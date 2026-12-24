# Sourced by the signer's tools that write the R2 mirror `DOWNLOADS` serves (publisher.env, read here): `secret NAME` reads the signer's keychain (README.md), `r2_open` reads the mirror's credentials with it, and `r2 <aws words>` runs aws on the bucket.
source "$(dirname "${BASH_SOURCE[0]}")/../../publisher.env"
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
