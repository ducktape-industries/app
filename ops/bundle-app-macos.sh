#!/usr/bin/env bash
# Native macOS bundle: stage the executable, then — on the local signing
# path — sign inside-out, image, optionally notarize. No view ships in the
# bundle: every view the app draws comes off the connected node's programs role.
#
# ONE signing path per environment, chosen by DUCKTAPE_SIGN_VIA:
#   unset    local: DUCKTAPE_CODESIGN_IDENTITY (ad-hoc by default) signs the
#            bundle and the DMG here; the three DUCKTAPE_NOTARY_* notarize.
#   airlock  the airlock gateway signs: the bundle is staged UNSIGNED — no
#            codesign, no DMG, no notarization here — for `ducktape release
#            sign-bundle` (make release-app) to send to the enclave. Any of
#            the local identity/notary variables set alongside is refused
#            (`sign_path_conflict`); there is no fallback from one to the other.
#
# Ducktape.app ships ONE executable, `ducktape-app`, signed with the bundle's
# identifier: usernoted names a notification client by its code-signing
# identifier, and a helper left to codesign's default belongs to no app the
# Notification Center knows (UNErrorDomain 1, observed on macOS 27). Its widgets
# are an extension beside it, Contents/PlugIns/Widgets.appex, which macOS runs
# (`ops/widgets-macos.sh`).
set -euo pipefail
repo=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)
# The signing path is settled before anything else: a misconfigured
# environment is refused by name before a build or a host check.
sign_via=${DUCKTAPE_SIGN_VIA:-local}
identity=${DUCKTAPE_CODESIGN_IDENTITY:--}
notary_count=0
for value in "${DUCKTAPE_NOTARY_KEY:-}" "${DUCKTAPE_NOTARY_KEY_ID:-}" "${DUCKTAPE_NOTARY_ISSUER:-}"; do
  if [[ -n "$value" ]]; then notary_count=$((notary_count + 1)); fi
done
case "$sign_via" in
  local)
    case "$notary_count" in
      0) ;;
      3) [[ "$identity" != - ]] || { echo "notarization requires DUCKTAPE_CODESIGN_IDENTITY" >&2; exit 1; } ;;
      *) echo "set all three DUCKTAPE_NOTARY_* credentials or none" >&2; exit 1 ;;
    esac
    ;;
  airlock)
    if [[ -n "${DUCKTAPE_CODESIGN_IDENTITY:-}" || "$notary_count" != 0 ]]; then
      echo "sign_path_conflict: DUCKTAPE_SIGN_VIA=airlock with DUCKTAPE_CODESIGN_IDENTITY or DUCKTAPE_NOTARY_* set; one signing path per environment" >&2
      exit 1
    fi
    ;;
  *) echo "DUCKTAPE_SIGN_VIA=$sign_via is not a signing path (unset = local, airlock = the airlock gateway)" >&2; exit 1 ;;
esac
[[ "$(uname -s)" == Darwin ]] || { echo "macOS bundling requires macOS" >&2; exit 1; }
cd "$repo"
# every account of a Mac opens the app, not only the one that installed it: a compute run's own umask keeps what it writes to itself
umask 022
version=$(awk '/^\[workspace.package\]/{ package=1; next } /^\[/{ package=0 } package && /^version *=/{ gsub(/"/, "", $3); print $3; exit }' Cargo.toml)
[[ -n "$version" ]] || { echo "workspace package version missing" >&2; exit 1; }
mkdir -p "$repo/target/app-bundle"
stage=$(mktemp -d "$repo/target/app-bundle/stage.XXXXXX")
# The widgets build in a target folder of their own, so beside the app; the script ends only once both have.
trap wait EXIT
"$repo/ops/widgets-macos.sh" "$stage/widgets" "$version" &
widgets=$!
# One call for both executables: cargo resolves features for the packages a call names, so a call of the helper's own would compile gpui and the program crates a second time.
"${CARGO:-cargo}" build --locked --release -p ducktape-app -p ducktape-web --features ducktape-app/web,ducktape-web/cef \
  --bin ducktape-app --bin ducktape-web-helper
wait "$widgets"
release_bin="${CARGO_TARGET_DIR:-$repo/target}/release"
app="$stage/Ducktape.app"
contents="$app/Contents"
mkdir -p "$contents/MacOS" "$contents/Resources"
install -m 0755 "$release_bin/ducktape-app" "$contents/MacOS/ducktape-app"
install -m 0644 "$repo/packaging/Info.plist" "$contents/Info.plist"
# its sentences in each language the app speaks: macOS says them in the Mac's own
for language in en ko; do
  mkdir "$contents/Resources/$language.lproj"
  install -m 0644 "$repo/packaging/$language.lproj/InfoPlist.strings" "$contents/Resources/$language.lproj/InfoPlist.strings"
done
# a notice's sound: the notification centre finds it by name in Resources
install -m 0644 "$repo/assets/sounds/quack.wav" "$contents/Resources/quack.wav"
/usr/libexec/PlistBuddy -c "Add :CFBundleShortVersionString string $version" "$contents/Info.plist"
/usr/libexec/PlistBuddy -c "Add :CFBundleVersion string $version" "$contents/Info.plist"
source "$repo/publisher.env"
/usr/libexec/PlistBuddy -c "Add :WakeAccessGroup string $APPLE_TEAM.industries.ducktape.mobile.wake" "$contents/Info.plist"
framework="Chromium Embedded Framework.framework"
mkdir -p "$contents/Frameworks" "$contents/PlugIns"
mv "$stage/widgets/Widgets.appex" "$contents/PlugIns/Widgets.appex"
mv "$stage/widgets/libducktape_shelf.dylib" "$contents/Frameworks/libducktape_shelf.dylib"
ditto "$(cd "$release_bin/$framework" && pwd -P)" "$contents/Frameworks/$framework"
bundle_id=$(/usr/libexec/PlistBuddy -c "Print :CFBundleIdentifier" "$contents/Info.plist")
for variant in "" " (GPU)" " (Renderer)" " (Plugin)" " (Alerts)"; do
  name="ducktape-app Helper$variant"
  suffix=$(printf '%s' "$variant" | tr -dc '[:alpha:]' | tr '[:upper:]' '[:lower:]')
  helper="$contents/Frameworks/$name.app/Contents"
  mkdir -p "$helper/MacOS"
  install -m 0755 "$release_bin/ducktape-web-helper" "$helper/MacOS/$name"
  plist="$helper/Info.plist"
  /usr/libexec/PlistBuddy \
    -c "Add :CFBundleInfoDictionaryVersion string 6.0" \
    -c "Add :CFBundlePackageType string APPL" \
    -c "Add :CFBundleName string $name" \
    -c "Add :CFBundleExecutable string $name" \
    -c "Add :CFBundleIdentifier string $bundle_id.helper${suffix:+.$suffix}" \
    -c "Add :CFBundleShortVersionString string $version" \
    -c "Add :CFBundleVersion string $version" \
    -c "Add :LSMinimumSystemVersion string 11.0" \
    -c "Add :LSUIElement bool true" \
    "$plist"
done
swift -module-cache-path "$stage/swift-module-cache" "$repo/ops/macos-icon.swift" \
  "$repo/assets/icon.svg" "$repo/assets/icon-small.svg" "$contents/Resources/Ducktape.icns"
sign_locally() {
  dmg="$repo/target/app-bundle/Ducktape-$version-$(uname -m).dmg"
  "$repo/ops/sign-app-macos.sh" "$app" "$dmg"
}
dmg=""
case "$sign_via" in
  local) sign_locally ;;
  # Unsigned, un-imaged: the enclave signs the bundle, and the DMG is not
  # part of the release archive.
  airlock) ;;
esac
# Only replace the completed named bundle, never the workspace or build root.
rm -rf "$repo/target/app-bundle/Ducktape.app"
mv "$app" "$repo/target/app-bundle/Ducktape.app"
rm -rf "$stage"
case "$sign_via" in
  local) echo "Built target/app-bundle/Ducktape.app and $dmg" ;;
  airlock) echo "Built target/app-bundle/Ducktape.app UNSIGNED for ducktape release sign-bundle" ;;
esac
