#!/usr/bin/env bash
# The dependency-direction gate (wasm-mobile SPEC §3.4): the host core names
# no shell, OS, or runtime crate other than wasmtime; the phone shell names
# no desktop; no wasmtime on iOS; one publisher; one programs rev; bans and
# licenses; no program's own crate outside tests. Every row prints PASS or FAIL with what it found; a row whose
# command errors (a file it cannot read, a tool that fails) prints FAIL, never
# an empty, passing result, and a FAIL fails the script. Rows whose subject
# does not exist yet (the phone crate) say SKIP.
#
# The gates workflow's first job runs it after tools/dep-gate-test.sh, and the
# TestFlight archive before it builds; by hand, from the repository root:
#   tools/dep-gate.sh
set -uo pipefail
root=$(git rev-parse --show-toplevel) || { printf 'FAIL  git rev-parse --show-toplevel failed: not run inside the repository\n'; exit 1; }
cd "$root"

targets=(x86_64-unknown-linux-gnu aarch64-apple-darwin aarch64-apple-ios wasm32-unknown-unknown)
status=0
pass() { printf 'PASS  %s\n' "$1"; }
fail() { printf 'FAIL  %s\n' "$1"; status=1; }
skip() { printf 'SKIP  %s\n' "$1"; }

hits() {
    "$@"
    local code=$?
    [ "$code" -le 1 ] || return "$code"
}

names_in() {
    local lines=$'\n'$1$'\n' crate
    shift
    for crate in "$@"; do
        case $lines in
            *$'\n'"$crate"$'\n'*) printf '%s ' "$crate" ;;
        esac
    done
}

# `cargo tree -p <crate> -e normal --target <t>`: the crate's normal (not
# dev, not build) dependency graph for one target. Resolution only, no
# compile: a target the toolchain lacks still answers.
# A cargo-tree failure (a crate name that is not one, a stale lock under
# `--locked`) returns 1 with cargo's last line on stderr; every caller turns
# that into a FAIL, never an empty, passing tree. (`tree` runs inside
# `$(...)`, a subshell: a `fail` in it would not reach `status`.)
tree() {
    local out
    if ! out=$(cargo tree --locked -p "$1" -e normal --target "$2" --prefix none ${3:-} 2>&1); then
        printf '      %s\n' "$(printf '%s' "$out" | tail -1)" >&2
        return 1
    fi
    printf '%s\n' "$out" | awk '{print $1}' | sort -u
}

# Row 1: host names no shell, OS or runtime crate. Transitively for the
# crates nothing under gpui pulls; at depth 1 for gpui's own platform
# backends (`gpui_platform_linux`, `gpui_platform_macos`, `gpui_platform_ios`) and its a11y stack's bus
# (`zbus`, under accesskit on Linux), which gpui-kit carries on those
# targets and host must not name itself. Which feature of host brings the
# key crates, and which shells turn it on, its Cargo.toml says.
host_banned=(ducktape-app ducktape-phone ducktape-host-jsc ducktape-updater updater tray-icon keyring commonware-cryptography keystore keyscheme mldsa ducktape-home cef objc2-web-kit)
host_direct_banned=(gpui_platform_linux gpui_platform_macos gpui_platform_ios zbus)
for target in "${targets[@]}"; do
    all=$(tree ducktape-host "$target") || { fail "cargo tree -p ducktape-host --target $target failed"; continue; }
    near=$(tree ducktape-host "$target" "--depth 1") || { fail "cargo tree -p ducktape-host --target $target --depth 1 failed"; continue; }
    found=$(names_in "$all" "${host_banned[@]}")
    direct=$(names_in "$near" "${host_direct_banned[@]}")
    if [ -z "$found$direct" ]; then
        pass "host tree on $target (default features) names no shell, OS or runtime crate"
    else
        fail "host tree on $target names: $found$direct"
    fi
done

# Row 1b: the host knows no feature's program. Among its direct dependencies stand only the contracts
# of the programs it reaches by a role, and of what running a node or founding a network takes. `store`
# may stand there too: it holds the questions every program answers of its links, and names no program.
# Whatever else takes knowing a program, a program of the network does (ARCHITECTURE.md, "No
# program by name").
host_contracts=(identity-contract programs-contract notifications-contract crosspond-contract sessions-contract push-contract harness-contract)
feature_libraries=(mls-view)
for target in "${targets[@]}"; do
    near=$(tree ducktape-host "$target" "--depth 1") || { fail "cargo tree -p ducktape-host --target $target --depth 1 failed"; continue; }
    features=$(names_in "$near" "${feature_libraries[@]}")
    for contract in $(printf '%s\n' "$near" | sed -n '/-contract$/p'); do
        case " ${host_contracts[*]} " in
            *" $contract "*) ;;
            *) features+="$contract " ;;
        esac
    done
    if [ -z "$features" ]; then
        pass "host on $target links no contract of a feature's program"
    else
        fail "host on $target links what only a feature's program needs: $features"
    fi
done

# Row 2: host is OS-blind in source (test modules excluded). Each
# `cfg(...)`, `cfg!(...)` and `cfg_attr(...)` is read whole, to its closing
# parenthesis, so a predicate rustfmt split over lines is read too.
if ! cfgs=$(find crates/host/src -name '*.rs' ! -name tests.rs ! -name '*_tests.rs' ! -path '*/tests/*' -print0 |
    xargs -0 perl -e '
        $/ = undef;
        for my $path (@ARGV) {
            open(my $file, "<", $path) or die "$path: $!\n";
            defined($_ = <$file>) or die "$path: $!\n";
            while (/\b(?:cfg!?|cfg_attr)\s*(\((?:[^()]++|(?1))*\))/g) {
                my ($whole, $at, $args) = ($&, $-[0], $1);
                next unless $args =~ /\b(?:target_os|target_family|target_vendor|unix|windows)\b/;
                my $line = 1 + (substr($_, 0, $at) =~ tr/\n//);
                $whole =~ s/\s+/ /g;
                print "$path:$line: $whole\n";
            }
        }'); then
    fail "host source could not be read for OS cfgs (find or perl failed)"
elif [ -z "$cfgs" ]; then
    pass "host source carries no OS cfg (target_os, target_family, target_vendor, unix, windows) outside test modules"
else
    fail "host source carries an OS cfg:"
    printf '%s\n' "$cfgs" | sed 's/^/      /'
fi

# Row 3: phone shell names no desktop. Row 4: no wasmtime on iOS.
if [ -d crates/phone ]; then
    phone_banned=(ducktape-app ducktape-updater updater tray-icon keyring zbus cef)
    if ! ios=$(tree ducktape-phone aarch64-apple-ios); then
        fail "cargo tree -p ducktape-phone --target aarch64-apple-ios failed"
    else
        found=$(names_in "$ios" "${phone_banned[@]}")
        if [ -z "$found" ]; then
            pass "phone tree on aarch64-apple-ios names no desktop crate"
        else
            fail "phone tree on aarch64-apple-ios names: $found"
        fi
        if [ -n "$(names_in "$ios" wasmtime)" ]; then
            fail "phone tree on aarch64-apple-ios links wasmtime"
        else
            pass "no wasmtime on aarch64-apple-ios"
        fi
    fi
else
    skip "crates/phone does not exist yet (rows 3 and 4)"
fi

# Row 4b: the workspace `describe` entry enables no `host` feature for
# every member; each crate that runs describe modules enables it itself.
if ! describe_host=$(hits grep -E '^describe = .*features = \[.*"host".*\]' Cargo.toml); then
    fail "Cargo.toml could not be read for the workspace describe entry"
elif [ -n "$describe_host" ]; then
    fail "the workspace describe entry enables features = [\"host\"] for every member"
else
    pass "the workspace describe entry enables no host feature"
fi

# Row 5: who publishes is said in publisher.env alone. A copy of an address, the key or the team elsewhere
# would keep naming us in a build another publisher made. What Apple's testers and reviewers are told is
# one publisher's from its first word to its last, and no build reads it.
if ! said=$(hits sed -n 's/^[A-Z_]*=//p' publisher.env) || [ -z "$said" ]; then
    fail "publisher.env could not be read for who publishes"
elif ! copies=$(printf '%s\n' "$said" | hits git grep -lF -f - -- ':!publisher.env' ':!*.md' ':!phone/ios/testflight/external.json' ':!vendor/'); then
    fail "the sources could not be read for copies of publisher.env (git grep failed)"
elif [ -z "$copies" ]; then
    pass "publisher.env alone says who publishes"
else
    fail "a value of publisher.env stands elsewhere too; read it from there: $(printf '%s ' $copies)"
fi

# Row 6: one programs rev in every programs entry.
if ! revs=$(hits grep -E '(github\.com/ducktape-industries|duck://duckpond-725bcad1/forge)/programs"' Cargo.toml crates/*/Cargo.toml | hits grep -oE 'rev = "[0-9a-f]+"' | sort -u); then
    fail "the manifests could not be read for programs revs"
elif ! count=$(printf '%s\n' "$revs" | hits grep -c .); then
    fail "the manifests' programs revs could not be counted"
elif [ "$count" -eq 1 ]; then
    pass "one programs rev across every manifest ($(printf '%s' "$revs" | grep -oE '[0-9a-f]{8}' | head -1))"
else
    fail "$count programs revs across the manifests: $(printf '%s ' $revs)"
fi

# Row 7: bans and licenses.
if command -v cargo-deny >/dev/null; then
    if [ -f deny.toml ]; then
        if cargo deny check bans licenses >/dev/null 2>&1; then
            pass "cargo deny check bans licenses"
        else
            fail "cargo deny check bans licenses (run it for the list)"
        fi
    else
        skip "no deny.toml yet (row 7)"
    fi
else
    skip "cargo-deny is not installed (row 7)"
fi

# Row 8: the app speaks to a program through its contract crate alone. A program's own crate is one
# whose folder holds its program/ and describe/ crates, as founding in the programs repository finds
# it; only tests may link one, so the tree read here leaves dev-dependencies out.
program_crates() {
    local packages home
    packages=$(cargo metadata --locked --all-features --format-version 1 --filter-platform "$1" 2>/dev/null) || return 1
    printf '%s' "$packages" | grep -oE '"manifest_path":"[^"]*"' | sed -E 's/^"manifest_path":"(.*)\/Cargo\.toml"$/\1/' | sort -u |
        while IFS= read -r home; do
            [ -f "$home/program/Cargo.toml" ] && [ -f "$home/describe/Cargo.toml" ] || continue
            sed -nE 's/^name = "(.*)"$/\1/p' "$home/Cargo.toml" | head -1
        done
}
for target in "${targets[@]}"; do
    programs=$(program_crates "$target") || { fail "cargo metadata --filter-platform $target failed, so its program crates are unknown"; continue; }
    [ -n "$programs" ] || { fail "no program's own crate is found on $target, though tests link some: the folders that tell one have moved"; continue; }
    linked=$(cargo tree --locked --workspace --all-features -e no-dev --target "$target" --prefix none 2>/dev/null | awk '{print $1}' | sort -u) || { fail "cargo tree --workspace --target $target failed"; continue; }
    found=$(names_in "$linked" $programs)
    if [ -z "$found" ]; then
        pass "no crate on $target links a program's own crate outside its tests"
    else
        fail "a crate on $target links a program's own crate outside its tests, not its contract crate: $found"
    fi
done

if ! drawn=$(hits git grep -n -E '\.render_frame\(' -- '*.rs' ':!vendor/' | hits grep -vE '^[^:]+:[0-9]+:[[:space:]]*//'); then
    fail "the Rust sources could not be read for render_frame calls (git grep or grep failed)"
elif [ -z "$drawn" ]; then
    pass "no Rust code calls the kit's render_frame: tests draw with render::draw_frame or refresh_and_draw, which keep a frame's cache replay"
else
    fail "the kit's render_frame refreshes before it draws, which hides a cache replay that a real frame takes; use render::draw_frame or refresh_and_draw:"
    printf '%s\n' "$drawn" | sed 's/^/      /'
fi

exit $status
