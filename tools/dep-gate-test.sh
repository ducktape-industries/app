#!/usr/bin/env bash
# Runs tools/dep-gate.sh in scratch repositories over a stub cargo: a clean tree passes, a banned crate or a program's own crate fails, and a row whose
# command errors (grep failing, the host source missing or a file of it unreadable) fails rather than passing. `tools/dep-gate-test.sh`
set -euo pipefail
gate=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd -P)/dep-gate.sh
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
failures=0

fixture() {
    local repo=$scratch/$1
    mkdir -p "$repo/tools" "$repo/crates/host/src" "$repo/stubs" "$repo/broken"
    cp "$gate" "$repo/tools/dep-gate.sh"
    printf '[workspace]\nmembers = ["crates/host"]\n' >"$repo/Cargo.toml"
    printf '[package]\nname = "ducktape-host"\n\n[dependencies]\nprogram = { git = "https://github.com/ducktape-industries/programs", rev = "0123456789abcdef0123456789abcdef01234567" }\n' >"$repo/crates/host/Cargo.toml"
    printf 'pub fn host() {}\n' >"$repo/crates/host/src/lib.rs"
    printf '# who\nDOWNLOADS=https://downloads.test\nAPPLE_TEAM=TEAM123\n' >"$repo/publisher.env"
    cat >"$repo/stubs/cargo" <<'STUB'
#!/usr/bin/env bash
case $1 in
    tree) printf '%s v0.0.0\n' $DEP_GATE_TEST_TREE ;;
    metadata) printf '{"packages":['; find "$PWD/checkout" -name Cargo.toml -exec printf '{"manifest_path":"%s"},' {} \; ;;
    *) exit 101 ;;
esac
STUB
    mkdir -p "$repo/checkout/identity/program" "$repo/checkout/identity/describe" "$repo/checkout/identity/contract"
    printf '[package]\nname = "identity"\n' >"$repo/checkout/identity/Cargo.toml"
    printf '[package]\nname = "identity-guest"\n' >"$repo/checkout/identity/program/Cargo.toml"
    printf '[package]\nname = "identity-describe"\n' >"$repo/checkout/identity/describe/Cargo.toml"
    printf '[package]\nname = "identity-contract"\n' >"$repo/checkout/identity/contract/Cargo.toml"
    printf '#!/bin/sh\necho "grep: Operation not permitted" >&2\nexit 2\n' >"$repo/broken/grep"
    chmod +x "$repo/tools/dep-gate.sh" "$repo/stubs/cargo" "$repo/broken/grep"
    git -C "$repo" init -q
    git -C "$repo" add -A
}

run_gate() {
    local repo=$scratch/$1 path=$2 tree=$3
    if (cd "$repo" && DEP_GATE_TEST_TREE=$tree PATH=$path tools/dep-gate.sh) </dev/null >"$repo.out" 2>&1; then
        gate_exit=0
    else
        gate_exit=$?
    fi
}

check() {
    local case=$1 what=$2
    shift 2
    if "$@"; then
        printf 'ok      %s: %s\n' "$case" "$what"
    else
        printf 'FAILED  %s: %s; the gate printed:\n' "$case" "$what"
        sed 's/^/        /' "$scratch/$case.out"
        failures=1
    fi
}

printed() { grep -qxF "$2" "$scratch/$1.out"; }

fixture clean
run_gate clean "$scratch/clean/stubs:$PATH" 'ducktape-host serde'
check clean 'the gate exits 0' [ "$gate_exit" -eq 0 ]
check clean 'the host tree row passes' printed clean 'PASS  host tree on x86_64-unknown-linux-gnu (default features) names no shell, OS or runtime crate'

fixture banned
run_gate banned "$scratch/banned/stubs:$PATH" 'ducktape-host tray-icon'
check banned 'the gate exits 1' [ "$gate_exit" -eq 1 ]
check banned 'the host tree row names tray-icon' printed banned 'FAIL  host tree on x86_64-unknown-linux-gnu names: tray-icon '

fixture publisher-copied
printf 'const TEAM: &str = "TEAM123";\n' >"$scratch/publisher-copied/crates/host/src/team.rs"
git -C "$scratch/publisher-copied" add -A
run_gate publisher-copied "$scratch/publisher-copied/stubs:$PATH" 'ducktape-host serde'
check publisher-copied 'the gate exits 1' [ "$gate_exit" -eq 1 ]
check publisher-copied 'the publisher row names the copy' printed publisher-copied 'FAIL  a value of publisher.env stands elsewhere too; read it from there: crates/host/src/team.rs '

fixture publisher-missing
rm "$scratch/publisher-missing/publisher.env"
git -C "$scratch/publisher-missing" add -A
run_gate publisher-missing "$scratch/publisher-missing/stubs:$PATH" 'ducktape-host serde'
check publisher-missing 'the publisher row fails as an error' printed publisher-missing 'FAIL  publisher.env could not be read for who publishes'

fixture contract
run_gate contract "$scratch/contract/stubs:$PATH" 'ducktape-host identity-contract'
check contract 'the gate exits 0' [ "$gate_exit" -eq 0 ]
check contract 'the program crate row passes' printed contract "PASS  no crate on wasm32-unknown-unknown links a program's own crate outside its tests"

fixture feature-linked
run_gate feature-linked "$scratch/feature-linked/stubs:$PATH" 'ducktape-host identity-contract store chat-contract mls-view'
check feature-linked 'the gate exits 1' [ "$gate_exit" -eq 1 ]
check feature-linked 'the feature row names them' printed feature-linked "FAIL  host on wasm32-unknown-unknown links what only a feature's program needs: mls-view chat-contract "

fixture program-linked
run_gate program-linked "$scratch/program-linked/stubs:$PATH" 'ducktape-host identity identity-contract'
check program-linked 'the gate exits 1' [ "$gate_exit" -eq 1 ]
check program-linked 'the program crate row names identity' printed program-linked "FAIL  a crate on wasm32-unknown-unknown links a program's own crate outside its tests, not its contract crate: identity "

fixture metadata-errors
rm -r "$scratch/metadata-errors/checkout"
run_gate metadata-errors "$scratch/metadata-errors/stubs:$PATH" 'ducktape-host serde'
check metadata-errors 'the gate exits 1' [ "$gate_exit" -eq 1 ]
check metadata-errors 'the program crate row fails as an error' printed metadata-errors 'FAIL  cargo metadata --filter-platform wasm32-unknown-unknown failed, so its program crates are unknown'

fixture program-folders-moved
rm -r "$scratch/program-folders-moved/checkout/identity/describe"
run_gate program-folders-moved "$scratch/program-folders-moved/stubs:$PATH" 'ducktape-host identity'
check program-folders-moved 'the gate exits 1' [ "$gate_exit" -eq 1 ]
check program-folders-moved 'the program crate row fails as an error' printed program-folders-moved "FAIL  no program's own crate is found on wasm32-unknown-unknown, though tests link some: the folders that tell one have moved"

fixture grep-errors
run_gate grep-errors "$scratch/grep-errors/broken:$scratch/grep-errors/stubs:$PATH" 'ducktape-host serde'
check grep-errors 'the gate exits 1' [ "$gate_exit" -eq 1 ]
check grep-errors 'the describe row fails as an error' printed grep-errors 'FAIL  Cargo.toml could not be read for the workspace describe entry'
check grep-errors 'the programs rev row fails as an error' printed grep-errors 'FAIL  the manifests could not be read for programs revs'
check grep-errors 'the render_frame row fails as an error' printed grep-errors 'FAIL  the Rust sources could not be read for render_frame calls (git grep or grep failed)'

fixture host-source-missing
rm -r "$scratch/host-source-missing/crates/host/src"
git -C "$scratch/host-source-missing" add -A
run_gate host-source-missing "$scratch/host-source-missing/stubs:$PATH" 'ducktape-host serde'
check host-source-missing 'the gate exits 1' [ "$gate_exit" -eq 1 ]
check host-source-missing 'the OS cfg row fails as an error' printed host-source-missing 'FAIL  host source could not be read for OS cfgs (find or perl failed)'

fixture host-source-unreadable
ln -s gone.rs "$scratch/host-source-unreadable/crates/host/src/unreadable.rs"
git -C "$scratch/host-source-unreadable" add -A
run_gate host-source-unreadable "$scratch/host-source-unreadable/stubs:$PATH" 'ducktape-host serde'
check host-source-unreadable 'the gate exits 1' [ "$gate_exit" -eq 1 ]
check host-source-unreadable 'the OS cfg row fails as an error' printed host-source-unreadable 'FAIL  host source could not be read for OS cfgs (find or perl failed)'

exit $failures
