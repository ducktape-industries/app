#!/bin/sh
# The ducktape node release an app build of a channel installs to found a network on its computer, as its release.json: `ops/node-release.sh <channel>`.
# build.rs stamps it into a build made with DUCKTAPE_CHANNEL, and ops/setup-wire-check.sh checks the app's setup asks against it.
set -eu
case "${1:?an app channel: stable, nightly or development}" in
  stable) echo "https://dl.ducktape.industries/ducktape/release.json" ;;
  nightly | development) echo "https://dl.ducktape.industries/ducktape/$1/release.json" ;;
  *) echo "$1 is no app channel: stable, nightly or development" >&2; exit 1 ;;
esac
