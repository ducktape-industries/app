#!/usr/bin/env bash
# The Mac's widgets, `ops/widgets-macos.sh <out> <cargo profile> <version>`: <out>/Widgets.appex, the extension that draws them, and <out>/libducktape_shelf.dylib, the app's side of them (packaging/widgets/project.yml), both unsigned.
# The extension's build number is this commit's time, so macOS takes in what a new release's widgets are; `ops/bundle-app-macos.sh` lays both in the bundle.
set -euo pipefail
out=${1:?the folder they go in}
profile=${2:?the cargo profile the app is built with}
version=${3:?the version of the app}
repo=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)
target=${CARGO_TARGET_DIR:-$repo/target}
project="$repo/packaging/widgets"
source "$repo/publisher.env"
# xcodegen names the user from USER, which a compute run does not set.
export USER="${USER:-$(id -un)}"
export PATH="$("$repo/ops/xcodegen-macos.sh" "$target/xcodegen"):$PATH"
mkdir -p "$project/build" "$out"
cd "$repo"
# in a target folder of their own: the app's C dependencies are compiled for no named macOS, and one folder would hold only the last of the two
rust="$target/widgets"
MACOSX_DEPLOYMENT_TARGET=14.0 "${CARGO:-cargo}" rustc --locked --color never --target-dir "$rust" --profile "$profile" -p ducktape-wake-extension --lib \
  --crate-type staticlib -- --print native-static-libs 2> "$project/build/rustc.log" \
  || { cat "$project/build/rustc.log" >&2; exit 1; }
libs=$(sed -n 's/^note: native-static-libs: //p' "$project/build/rustc.log" | tail -1)
[[ -n "$libs" ]] || { echo "widgets-macos: rustc named no native-static-libs in $project/build/rustc.log" >&2; exit 1; }
printf 'RUST_WAKE_LIBS = %s\n' "$libs" > "$project/build/link.xcconfig"
cp "$rust/$profile/libducktape_wake_extension.a" "$project/build/"
cd "$project"
xcodegen generate --quiet
for name in Widgets Shelf; do
  xcodebuild -project MacWidgets.xcodeproj -target "$name" -configuration Release -sdk macosx -quiet build \
    SYMROOT="$project/build/products" OBJROOT="$project/build/objects" \
    CODE_SIGNING_ALLOWED=NO AppIdentifierPrefix="$APPLE_TEAM." MARKETING_VERSION="$version" \
    CURRENT_PROJECT_VERSION="$(git -C "$repo" show -s --format=%ct HEAD)"
done
rm -rf "$out/Widgets.appex"
ditto "$project/build/products/Release/Widgets.appex" "$out/Widgets.appex"
install -m 0755 "$project/build/products/Release/libducktape_shelf.dylib" "$out/libducktape_shelf.dylib"
