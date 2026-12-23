#!/bin/sh
# The folder of the ducktape node release an app build of a channel founds a network with: `ops/node-release.sh <channel>`. Its release.signed.json is release.json's text under the release key.
# build.rs stamps it into a build made with DUCKTAPE_CHANNEL, which founds from the signed file.
set -eu
case "${1:?an app channel: stable or development}" in
  stable) echo "https://dl.ducktape.industries/ducktape" ;;
  development) echo "https://dl.ducktape.industries/ducktape/$1" ;;
  *) echo "$1 is no app channel: stable or development" >&2; exit 1 ;;
esac
