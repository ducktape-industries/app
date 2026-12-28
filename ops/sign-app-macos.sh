#!/usr/bin/env bash
# Sign a staged Ducktape.app inside-out, image it as a DMG that opens to the
# drag-to-Applications window packaging/dmg/settings.py lays out (dmgbuild,
# installed from ops/signer/dmgbuild-requirements.txt for python3), sign the
# DMG and — with all three DUCKTAPE_NOTARY_* set — notarize it and staple the
# DMG and the bundle. bundle-app-macos.sh's local path signs through here, and
# so does the release workflows' macos-sign job, over the build job's bundle:
# nothing is built beside the certificate.
#
#   ops/sign-app-macos.sh <Ducktape.app> <out.dmg>
#
# DUCKTAPE_CODESIGN_IDENTITY: a name or a SHA-1 hash (ad-hoc `-` by default).
# DUCKTAPE_CODESIGN_KEYCHAIN: the keychain holding it, when not the default.
# DUCKTAPE_PROVISIONING_PROFILE: a Developer ID provisioning profile holding
#   the identity's certificate (macos-sign's comes from ops/app-store-connect.swift profile).
#   It is embedded as Contents/embedded.provisionprofile, and the app is signed
#   with packaging/entitlements.plist plus the application identifier, team and
#   keychain access group it authorizes: a Touch ID-locked key lives in the
#   data protection keychain, which macOS opens to an app only with those
#   (TN3137). The group is <team>.dev.ducktape.app, where the device key is
#   kept, whatever the bundle identifier. Before notarizing, the signature is checked against the profile.
#   Without a profile (ad-hoc, local) none of the three is signed: a restricted
#   entitlement no profile authorizes gets the app killed at launch.
# DUCKTAPE_WIDGETS_PROFILE: the same for the widgets' extension (Contents/PlugIns/Widgets.appex),
#   which is a bundle of its own to macOS: given with the app's or not at all. The two share the group
#   <team>.industries.ducktape.mobile.wake (WakeAccessGroup in each one's Info.plist), where the app keeps what the
#   widgets read a network with; the device key's group is the app's alone.
# Every signature, with a profile or not, is launched once (`--version`)
# before the DMG, so AMFI judges it here.
set -euo pipefail
repo=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)
app=${1:?the Ducktape.app to sign}
dmg=${2:?the DMG to write}
identity=${DUCKTAPE_CODESIGN_IDENTITY:--}
profile=${DUCKTAPE_PROVISIONING_PROFILE:-}
widgets_profile=${DUCKTAPE_WIDGETS_PROFILE:-}
notary_count=0
for value in "${DUCKTAPE_NOTARY_KEY:-}" "${DUCKTAPE_NOTARY_KEY_ID:-}" "${DUCKTAPE_NOTARY_ISSUER:-}"; do
  if [[ -n "$value" ]]; then notary_count=$((notary_count + 1)); fi
done
case "$notary_count" in
  0) ;;
  3) [[ "$identity" != - ]] || { echo "notarization requires DUCKTAPE_CODESIGN_IDENTITY" >&2; exit 1; } ;;
  *) echo "set all three DUCKTAPE_NOTARY_* credentials or none" >&2; exit 1 ;;
esac
[[ -z "$profile" || "$identity" != - ]] || { echo "a provisioning profile requires DUCKTAPE_CODESIGN_IDENTITY" >&2; exit 1; }
if [[ -n "$profile" && -z "$widgets_profile" || -z "$profile" && -n "$widgets_profile" ]]; then
  echo "set both DUCKTAPE_PROVISIONING_PROFILE and DUCKTAPE_WIDGETS_PROFILE or neither" >&2
  exit 1
fi
[[ -d "$app/Contents/MacOS" ]] || { echo "$app is not an app bundle" >&2; exit 1; }
widgets="$app/Contents/PlugIns/Widgets.appex"
[[ -d "$widgets" ]] || { echo "$app holds no widgets: $widgets is missing" >&2; exit 1; }
python3 -c 'import dmgbuild' 2> /dev/null \
  || { echo "python3 has no dmgbuild: pip3 install --user --require-hashes -r $repo/ops/signer/dmgbuild-requirements.txt" >&2; exit 1; }
contents="$app/Contents"
work=$(mktemp -d "${TMPDIR:-/tmp}/ducktape-sign.XXXXXX")
trap 'rm -rf "$work"' EXIT
sign=(--force --sign "$identity")
if [[ "$identity" != - ]]; then sign+=(--timestamp --options runtime); fi
cms=(-D)
if [[ -n "${DUCKTAPE_CODESIGN_KEYCHAIN:-}" ]]; then
  sign+=(--keychain "$DUCKTAPE_CODESIGN_KEYCHAIN")
  cms+=(-k "$DUCKTAPE_CODESIGN_KEYCHAIN")
fi
entitlements=${DUCKTAPE_ENTITLEMENTS:-$repo/packaging/entitlements.plist}
helper_entitlements=${DUCKTAPE_HELPER_ENTITLEMENTS:-$repo/packaging/helper-entitlements.plist}
widgets_entitlements=${DUCKTAPE_WIDGETS_ENTITLEMENTS:-$repo/packaging/widgets/entitlements.plist}
device_key_group=dev.ducktape.app
widgets_group=industries.ducktape.mobile.wake
read_plist() { /usr/libexec/PlistBuddy -c "Print :$1" "$2"; }
bundle_id=$(read_plist CFBundleIdentifier "$contents/Info.plist")
widgets_id=$(read_plist CFBundleIdentifier "$widgets/Contents/Info.plist")

# Embeds the profile <2> in the bundle <1> and writes <work>/<3>.plist: the entitlements <4> and the restricted ones the
# profile authorizes, the application identifier, the team and the keychain groups after them.
entitle() {
  local bundle=$1 profile=$2 name=$3 entitlements=$4 place=0 team group
  shift 4
  cp "$profile" "$bundle/Contents/embedded.provisionprofile"
  security cms "${cms[@]}" -i "$profile" > "$work/$name-profile.plist"
  team=$(read_plist TeamIdentifier:0 "$work/$name-profile.plist")
  cp "$entitlements" "$work/$name.plist"
  /usr/libexec/PlistBuddy \
    -c "Add :com.apple.application-identifier string $team.$(read_plist CFBundleIdentifier "$bundle/Contents/Info.plist")" \
    -c "Add :com.apple.developer.team-identifier string $team" \
    -c "Add :keychain-access-groups array" "$work/$name.plist"
  for group in "$@"; do
    /usr/libexec/PlistBuddy -c "Add :keychain-access-groups:$place string $team.$group" "$work/$name.plist"
    place=$((place + 1))
  done
}

# AMFI kills what claims more than its profile authorizes as it starts, and macOS then shows an extension nowhere; the
# hardened runtime's own (com.apple.security.*) need no profile. Caught here, before a notarization.
authorized() {
  local bundle=$1 name=$2 app_id refused
  app_id=$(read_plist com.apple.application-identifier "$work/$name.plist")
  codesign -d --entitlements - --xml "$bundle" > "$work/$name-signed.plist"
  refused=$(jq -rn \
    --argjson signed "$(plutil -convert json -o - "$work/$name-signed.plist")" \
    --argjson allowed "$(plutil -extract Entitlements json -o - "$work/$name-profile.plist")" \
    --arg app_id "$app_id" '
    # does the profile value (.) allow the signed one? A string ending in *
    # allows any string it prefixes; an array, what one of its items allows.
    def allows($value):
      . as $profile
      | if ($value | type) == "array" then all($value[]; . as $item | $profile | allows($item))
        elif type == "array" then any(.[]; allows($value))
        elif type == "string" and endswith("*") then
          ($value | type) == "string" and ($value | startswith($profile | rtrimstr("*")))
        else . == $value end;
    if $signed["com.apple.application-identifier"] == $app_id then empty
    else "com.apple.application-identifier is not \($app_id)" end,
    ($signed | to_entries[] | select(.key | startswith("com.apple.security.") | not)
      | select(.key as $key | .value as $value | $allowed | has($key) and (.[$key] | allows($value)) | not)
      | "\(.key) is not authorized by the profile")')
  [[ -z "$refused" ]] || { printf '%s\n' "$bundle is signed with entitlements its provisioning profile does not authorize:" "$refused" >&2; exit 1; }
}

if [[ -n "$profile" ]]; then
  entitle "$app" "$profile" app "$entitlements" "$device_key_group" "$widgets_group"
  entitle "$widgets" "$widgets_profile" widgets "$widgets_entitlements" "$widgets_group"
  entitlements="$work/app.plist"
  widgets_entitlements="$work/widgets.plist"
fi
frameworks="$contents/Frameworks"
if [[ -d "$frameworks" ]]; then
  framework="$frameworks/Chromium Embedded Framework.framework"
  for library in "$framework"/Libraries/*.dylib; do
    codesign "${sign[@]}" "$library"
  done
  codesign "${sign[@]}" "$framework"
  for helper in "$frameworks"/*Helper*.app; do
    helper_id=$(/usr/libexec/PlistBuddy -c "Print :CFBundleIdentifier" "$helper/Contents/Info.plist")
    codesign "${sign[@]}" --identifier "$helper_id" \
      --entitlements "$helper_entitlements" "$helper"
  done
fi
codesign "${sign[@]}" "$contents/Frameworks/libducktape_shelf.dylib"
codesign "${sign[@]}" --identifier "$widgets_id" --entitlements "$widgets_entitlements" "$widgets"
codesign "${sign[@]}" --identifier "$bundle_id" --entitlements "$entitlements" "$contents/MacOS/ducktape-app"
codesign "${sign[@]}" --entitlements "$entitlements" "$app"
codesign --verify --deep --strict "$app"
if [[ -n "$profile" ]]; then
  authorized "$app" app
  authorized "$widgets" widgets
fi
# Launched as the updater qualifies a release before it flips to it: AMFI
# checks the signature, the entitlements and the embedded profile (that it
# holds the signing certificate too) here, not on a user's Mac.
"$contents/MacOS/ducktape-app" --version > /dev/null \
  || { echo "$app does not launch as signed (AMFI kills a signature its profile does not authorize)" >&2; exit 1; }
python3 -c 'import sys, dmgbuild; dmgbuild.build_dmg(sys.argv[1], "Ducktape", sys.argv[2], defines={"app": sys.argv[3], "background": sys.argv[4]})' \
  "$dmg" "$repo/packaging/dmg/settings.py" "$app" "$repo/packaging/dmg/background.png"
codesign "${sign[@]}" "$dmg"
if [[ "$notary_count" == 3 ]]; then
  xcrun notarytool submit "$dmg" --key "$DUCKTAPE_NOTARY_KEY" \
    --key-id "$DUCKTAPE_NOTARY_KEY_ID" --issuer "$DUCKTAPE_NOTARY_ISSUER" --wait
  xcrun stapler staple "$dmg"
  xcrun stapler staple "$app"
fi
