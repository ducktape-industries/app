#!/bin/sh
# Packages the page ops/web/build.sh made from commit $1 (its directory $2, checked file by file against $2.sha256)
# with that commit's ops/web into the web image, tagged $3 (default ducktape-web:<commit>); nothing compiles here.
# Extra podman words go in PODMAN_BUILD.
set -eu
cd "$(git rev-parse --show-toplevel)"
commit=$(git rev-parse --verify "$1^{commit}")
page=$(cd "$2" && pwd)
tag=${3:-ducktape-web:$(printf '%.12s' "$commit")}
(cd "$page" && sha256sum --check --quiet --strict "$page.sha256")
listed=$(sed 's/^[0-9a-f]\{64\}  //' "$page.sha256" | sort)
held=$(cd "$page" && find . -type f | sort)
[ "$listed" = "$held" ] || { echo "$page.sha256 does not list each file $page holds exactly once" >&2; exit 1; }
context=$(mktemp -d)
trap 'rm -rf "$context"' EXIT
git archive --format=tar "$commit" ops/web | tar -x -C "$context"
cp -R "$page" "$context/page"
podman build ${PODMAN_BUILD:-} --file "$context/ops/web/Containerfile" --label "org.opencontainers.image.revision=$commit" \
  --tag "$tag" "$context"
echo "$tag"
