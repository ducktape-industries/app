#!/usr/bin/env bash
# Runs tools/programs-gate.py in a scratch repository: a program named with its reason passes; one nobody listed, one
# listed and gone, one with no reason and a role's crate nobody uses fail; and tests are not read. `tools/programs-gate-test.sh`
set -euo pipefail
gate=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd -P)/programs-gate.py
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
cd "$scratch"
git init -q
mkdir -p tools crates/host/src
cp "$gate" tools/programs-gate.py
printf '[workspace]\nmembers = ["crates/host"]\n\n[workspace.dependencies]\nidentity = { git = "x", package = "identity-role" }\nidentity-contract = { git = "x", package = "identity-contract" }\nchat = { git = "x", package = "chat-contract" }\n' >Cargo.toml
failures=0

expect() {
    local want=$1 name=$2 got=pass
    printf '[package]\nname = "host"\n\n%b' "$3" >crates/host/Cargo.toml
    printf '%b\n' "$4" >crates/host/src/lib.rs
    printf '%b' "$5" >tools/known-programs.txt
    git add -A
    python3 tools/programs-gate.py >out 2>&1 || got=fail
    if grep -q '^Traceback' out; then got=broken; fi
    [ "$got" = "$want" ] && return
    printf 'FAIL  %s: wanted %s, got %s\n' "$name" "$want" "$got"
    cat out
    failures=1
}

links='[dependencies]\nidentity.workspace = true\n'
tests_link='[dev-dependencies]\nchat.workspace = true\n'
uses='use identity::Op;'
known='identity crates/host/src/lib.rs Whose key it is.\n'

expect pass 'a program with its reason' "$links" "$uses" "$known"
expect pass 'a folder with its reason' "$links" "$uses" 'identity crates/host/ Whose key it is.\n'
expect fail 'a program nobody listed' "$links" "$uses" ''
expect fail 'a program listed for another file' "$links" "$uses" 'identity crates/host/src/other.rs Whose key it is.\n'
expect fail 'a program with no reason' "$links" "$uses" 'identity crates/host/src/lib.rs\n'
expect fail 'a program listed and gone' '' 'fn none() {}' "$known"
expect fail 'a crate nobody uses' "$links" 'fn none() {}' ''
own_link='[dependencies]\nidentity-contract.workspace = true\n'
own_use='use identity_contract::Op;'
expect fail 'a contract listed as its role' "$own_link" "$own_use" "$known"
expect pass 'a contract with its own reason' "$own_link" "$own_use" 'identity-contract crates/host/src/lib.rs What only it keeps.\n'
expect fail 'a second program in a listed file' "$links" "$uses\nfn ask() { roles.bound(abi::role::HALO); }" "$known"
expect fail 'a role asked for by a literal' '' 'fn ask() { roles.bound("profile"); }' ''
expect fail 'a role asked for beside a roster' '' 'fn ask() { view_in(roster, rail, "profile"); }' ''
expect fail 'a role asked for of the roles' '' 'fn ask() { view_at(rows, roles, "profile"); }' ''
expect fail 'roles met in a group' '' 'use abi::role::{HALO, IDENTITY};\nfn ask() { roles.bound(HALO); }' ''
expect fail 'every role at once' '' 'use abi::role::*;' ''
expect fail 'a program held against a bare id' '' 'fn is(link: &Link) -> bool { link.program == "chat" }' ''
expect fail 'a bare id held against a program' '' 'fn is(link: &Link) -> bool { "chat" != link.program.as_str() }' ''
expect fail 'a match on a program' '' 'fn is(program: &str) -> u8 { match program { "chat" | "pages" => 1, _ => 0 } }' ''
expect fail 'a match with a brace in a string' '' 'fn is(program: &str) -> &str { match program { "x" => "}", "chat" => "", _ => "" } }' 'x crates/host/src/lib.rs A reason.\n'
expect fail 'a program that may be none' '' 'fn is(program: Option<&str>) -> bool { program == Some("chat") }' ''
expect fail 'a program given a bare id' '' 'fn link() -> Link { Link { program: "chat".into() } }' ''
expect fail 'a constant that holds a bare id' '' 'const PROGRAM: &str = "chat";' ''
expect fail 'a program among a few' '' 'fn is(program: &str) -> bool { matches!(program, "chat" | "pages") }' ''
expect fail 'a program in a few' '' 'fn is(program: &str) -> bool { ["chat", "pages"].contains(&program) }' ''
expect pass 'a module met inside an import' "" 'use crate::backend::{self, identity::Holds};' ''
expect fail 'a role in a constant' '' 'const SIDEBAR_ROLE: &str = "sidebar";' ''
expect fail 'a role of core in a constant' '' "const HALO: &'static str = \"halo\";" ''
expect fail 'a namespaced program' '' 'const CHAT: &str = "@ducktape-industries/chat";' ''
expect pass 'a word that names no program' '' 'const TAB: &str = "profile";' ''
expect pass 'a module of the same name' "" 'mod identity;\nuse identity::seat;' ''
expect fail 'a role beside a module of the same name' "$links" 'use crate::identity::told;\nuse identity::Op;' ''
expect pass 'a comment' '' '// roles.bound("profile")\nfn none() {}' ''
expect pass 'a test' "$tests_link" '#[cfg(test)]\nmod tests {\n    use chat::Op;\n    const CHAT: &str = "ducktape-industries/chat";\n}' ''
expect pass 'the kind of a blob' '' 'const PROGRAM: &str = "program";' ''
expect pass 'a word in a match that has no program' '' 'fn is(tab: &str) -> bool { match tab { "chat" => true, _ => false } }' ''
expect fail 'code after a string that speaks of tests' '' 'const T: &str = "#[cfg(test)]";\nconst HALO: &str = "halo";' ''
expect fail 'code after tests that hold a brace' '' "#[cfg(test)]\nmod tests {\n    const C: char = '{';\n}\nconst HALO: &str = \"halo\";" ''
expect fail 'what a feature ships beside its tests' '' '#[cfg(any(test, feature = "web"))]\nconst HALO: &str = "halo";' ''
expect fail 'what a system ships beside its tests' '' '#[cfg(any(test, target_os = "macos"))]\nconst HALO: &str = "halo";' ''

exit $failures
