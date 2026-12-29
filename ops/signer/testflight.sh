#!/usr/bin/env bash
# The signer's testflight tool: `testflight.sh <inputs> <out>` builds nothing: it takes the unsigned App Store archive the workflow's archive job kept (inputs/archive), signs it through the App Store Connect API key, uploads it to TestFlight, asks the signer for the tag testflight/<build> on the commit, and leaves uploaded.json, which names the build to the outside-testers job. The upload alone reaches the internal testers (phone/README.md, External testers).
# It runs from the signer's pinned checkout, never the built commit, and reads its keys from the keychain (ops/signer/README.md).
((BASH_VERSINFO[0] >= 5)) || { echo "testflight: runs under bash 5 or later, as its tests do; this is bash $BASH_VERSION (ops/signer/README.md, Installing)" >&2; exit 1; }
set -euo pipefail
inputs=${1:?the inputs folder the signer hands over}
out=${2:?the folder the signer keeps}
here=$(dirname "${BASH_SOURCE[0]}")
source "$here/r2.sh"
packed="$inputs/archive/Ducktape.xcarchive.tar.gz"
[[ -f "$packed" ]] || { echo "testflight: the job was handed no archive at inputs/archive: not uploaded" >&2; exit 1; }
work=$(mktemp -d "${TMPDIR:-/tmp}/testflight.XXXXXX")
trap 'rm -rf "$work"' EXIT
tar xzf "$packed" -C "$work"
archive="$work/Ducktape.xcarchive"
build=$(plutil -extract ApplicationProperties.CFBundleVersion raw -o - "$archive/Info.plist")
[[ "$build" =~ ^[0-9]+$ ]] || { echo "testflight: the archive's build number is $build, not a whole number" >&2; exit 1; }
bundle_id=$(plutil -extract ApplicationProperties.CFBundleIdentifier raw -o - "$archive/Info.plist")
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
  <key>teamID</key><string>$APPLE_TEAM</string>
  <key>signingStyle</key><string>automatic</string>
  <key>manageAppVersionAndBuildNumber</key><false/>
  <key>uploadSymbols</key><true/>
</dict>
</plist>
EOF
xcodebuild=$(command -v xcodebuild)
PATH="/usr/bin:$PATH" "$xcodebuild" -exportArchive -archivePath "$archive" -exportOptionsPlist "$work/options.plist" -exportPath "$work/export" \
  -allowProvisioningUpdates -authenticationKeyPath "$work/key.p8" -authenticationKeyID "$key_id" \
  -authenticationKeyIssuerID "$issuer"
mkdir -p "$out"
printf '{"tag": {"name": "testflight/%s", "message": "TestFlight build %s of %s", "time": %s}}\n' "$build" "$build" "$SIGNER_COMMIT" "$build" > "$out/publish.json"
printf '{"bundle_id": "%s", "build": "%s"}\n' "$bundle_id" "$build" > "$out/uploaded.json"
