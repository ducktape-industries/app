#!/usr/bin/env bash
# The signer's testflight tool: `testflight.sh <inputs> <out>` builds nothing: it takes the unsigned App Store archive at inputs/archive, the one the workflow's archive job kept or the held one switch hands over. On the contract job's `live N` (inputs/contract/contract.txt) it signs it through the App Store Connect API key and uploads it to TestFlight, then writes the record a roll onto N waits on (r2.sh); on `held N` it holds it in the mirror with that record, for the switch tool to upload at the roll.
# Either way it asks the signer for the tag testflight/<build> on the commit. It runs from the signer's pinned checkout, never the built commit, and reads its keys from the keychain (ops/signer/README.md).
((BASH_VERSINFO[0] >= 5)) || { echo "testflight: runs under bash 5 or later, as its tests do; this is bash $BASH_VERSION (ops/signer/README.md, Installing)" >&2; exit 1; }
set -euo pipefail
inputs=${1:?the inputs folder the signer hands over}
out=${2:?the folder the signer keeps}
here=$(dirname "${BASH_SOURCE[0]}")
source "$here/r2.sh"
read -r verdict contract _ < "$inputs/contract/contract.txt"
case "$verdict" in
  live | held) ;;
  *) echo "testflight: the contract job says $verdict, not live or held: not uploaded" >&2; exit 1 ;;
esac
packed="$inputs/archive/Ducktape.xcarchive.tar.gz"
[[ -f "$packed" ]] || { echo "testflight: the job was handed no archive at inputs/archive: not uploaded" >&2; exit 1; }
work=$(mktemp -d "${TMPDIR:-/tmp}/testflight.XXXXXX")
trap 'rm -rf "$work"' EXIT
tar xzf "$packed" -C "$work"
archive="$work/Ducktape.xcarchive"
build=$(plutil -extract ApplicationProperties.CFBundleVersion raw -o - "$archive/Info.plist")
[[ "$build" =~ ^[0-9]+$ ]] || { echo "testflight: the archive's build number is $build, not a whole number" >&2; exit 1; }
message="TestFlight build $build of $SIGNER_COMMIT"
if [[ "$verdict" == held ]]; then
  r2_open
  hold phone "$contract" "{\"build\": $build}" "$packed"
  message="$message, held for contract $contract"
else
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
  xcodebuild=$(command -v xcodebuild)
  PATH="/usr/bin:$PATH" "$xcodebuild" -exportArchive -archivePath "$archive" -exportOptionsPlist "$work/options.plist" -exportPath "$work/export" \
    -allowProvisioningUpdates -authenticationKeyPath "$work/key.p8" -authenticationKeyID "$key_id" \
    -authenticationKeyIssuerID "$issuer"
  r2_open
  record phone "$contract" "{\"build\": $build}"
fi
mkdir -p "$out"
printf '{"tag": {"name": "testflight/%s", "message": "%s", "time": %s}}\n' "$build" "$message" "$build" > "$out/publish.json"
