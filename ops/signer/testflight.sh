#!/usr/bin/env bash
# The signer's testflight tool: `testflight.sh <inputs> <out>` signs the archive job's unsigned App Store archive with a cloud-managed distribution certificate through the App Store Connect API key, uploads it to TestFlight and asks the signer for the tag testflight/<build> on the commit.
# It runs from the signer's pinned checkout, never the built commit, and reads its key from the keychain (ops/signer/README.md).
set -euo pipefail
inputs=${1:?the inputs folder the signer hands over}
out=${2:?the folder the signer keeps}
keychain=()
if [[ -n "${SIGNER_KEYCHAIN:-}" ]]; then keychain=("$SIGNER_KEYCHAIN"); fi
secret() {
  security find-generic-password -s dev.ducktape.signer -a "$1" -w ${keychain[@]+"${keychain[@]}"}
}
work=$(mktemp -d "${TMPDIR:-/tmp}/testflight.XXXXXX")
trap 'rm -rf "$work"' EXIT
tar xzf "$inputs/archive/Ducktape.xcarchive.tar.gz" -C "$work"
archive="$work/Ducktape.xcarchive"
build=$(plutil -extract ApplicationProperties.CFBundleVersion raw -o - "$archive/Info.plist")
[[ "$build" =~ ^[0-9]+$ ]] || { echo "testflight: the archive's build number is $build, not a whole number" >&2; exit 1; }
(umask 077 && secret notary-key | base64 --decode > "$work/key.p8")
key_id=$(secret notary-key-id)
issuer=$(secret notary-issuer)
cat > "$work/options.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>method</key><string>app-store-connect</string>
  <key>destination</key><string>upload</string>
  <key>teamID</key><string>8464KRUNQG</string>
  <key>signingStyle</key><string>automatic</string>
  <key>manageAppVersionAndBuildNumber</key><false/>
  <key>uploadSymbols</key><true/>
</dict>
</plist>
EOF
xcodebuild -exportArchive -archivePath "$archive" -exportOptionsPlist "$work/options.plist" -exportPath "$work/export" \
  -allowProvisioningUpdates -authenticationKeyPath "$work/key.p8" -authenticationKeyID "$key_id" \
  -authenticationKeyIssuerID "$issuer"
mkdir -p "$out"
printf '{"tag": {"name": "testflight/%s", "message": "TestFlight build %s of %s", "time": %s}}\n' \
  "$build" "$build" "$SIGNER_COMMIT" "$build" > "$out/publish.json"
