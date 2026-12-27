#!/bin/sh
# Draws every icon the app keeps as pixels from assets/icon.svg (48 pixels and larger), icon-small.svg (smaller, and the Linux
# tray) and menu-bar.svg (the Mac's menu bar), with rsvg-convert and ffmpeg. Run it when one of them changes and commit what it writes.
set -eu
cd "$(dirname "$0")/../assets"
ios=../phone/ios

tile() { sed 's/viewBox="0 0 256 256"/viewBox="25.6 25.6 204.8 204.8"/' "$1"; }
offline() { sed 's/<svg /<svg opacity="0.55" /; s/#2a5fff/#808080/'; }
pixels() { rsvg-convert -w 128 -h 128 | ffmpeg -loglevel error -y -i - -f rawvideo -pix_fmt rgba "$1"; }
square() { tile icon.svg | rsvg-convert -w "$1" -h "$1" -b '#111111' | ffmpeg -loglevel error -y -i - -pix_fmt rgb24 "$2"; }

pixels icon.rgba < icon.svg
tile icon-small.svg | pixels tray.rgba
tile icon-small.svg | offline | pixels tray-offline.rgba
pixels menu-bar.rgba < menu-bar.svg
square 1024 "$ios/Assets.xcassets/AppIcon.appiconset/icon.png"
square 72 "$ios/Widgets/Assets.xcassets/Mark.imageset/mark.png"
