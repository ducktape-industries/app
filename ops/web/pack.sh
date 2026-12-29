#!/bin/sh
# Packs the page `ops/web/build.sh` built in $1 as $2, the zstd tar a network's validators vote for and its nodes serve (core README, Found a network): each file's brotli copy alone, which a node serves as it is or unpacks for a reader that takes no brotli, and the packed grammars, which a node serves as they are.
# Its files are sorted and dated as this tree's commit, so one page makes one archive.
set -eu
page=${1:?the folder ops/web/build.sh built the page in}
archive=${2:?the archive to write}
dated=$(git -C "$(dirname "$0")" show -s --format=%ct HEAD)
test -s "$page/index.html.br"
(cd "$page" && find . -type f \( -name '*.br' -o -name '*.zst' \) | LC_ALL=C sort) |
  tar --format=gnu --owner=0 --group=0 --numeric-owner --mode=u=rw,go=r --mtime="@$dated" -C "$page" -cf "$archive.tar" -T -
zstd -q -19 --rm "$archive.tar" -o "$archive"
