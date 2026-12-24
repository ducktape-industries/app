#!/usr/bin/env bash
# Runs tools/clock-gate.sh in a scratch repository: a clock with its reason passes, a new one, one gone and one
# with no reason fail, and a test's clock is not read. `tools/clock-gate-test.sh`
set -euo pipefail
gate=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd -P)/clock-gate.sh
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
cd "$scratch"
git init -q
mkdir tools src
cp "$gate" tools/clock-gate.sh
printf 'fn wait() {\n    std::thread::sleep(PAUSE);\n}\n\n#[cfg(test)]\nmod tests {\n    fn slow() {\n        std::thread::sleep(PAUSE);\n    }\n}\n' >src/lib.rs
git add -A
failures=0

expect() {
    local want=$1 name=$2 got=pass
    printf '%b' "$3" >tools/clocks.txt
    tools/clock-gate.sh >out 2>&1 || got=fail
    [ "$got" = "$want" ] && return
    printf 'FAIL  %s: wanted %s, got %s\n' "$name" "$want" "$got"
    cat out
    failures=1
}

expect pass 'a clock with its reason' '# why\n1 src/lib.rs Screen: why.\n'
expect fail 'a clock nobody listed' '# why\n'
expect fail 'a clock listed and gone' '1 src/gone.rs Screen: why.\n1 src/lib.rs Screen: why.\n'
expect fail 'one more clock in a listed file' '2 src/lib.rs Screen: why.\n'
expect fail 'a clock with no reason' '1 src/lib.rs\n'

# Each shape an age is compared in is one clock in src/lib.rs or src/page.js; what only looks like one is none.
compares() {
    local want=$1 file=$2
    printf '%b\n' "$3" >"$file"
    git add -A
    local seen
    seen=$(tools/clock-gate.sh --list | grep -c "^$file:" || true)
    [ "$seen" = "$want" ] && return
    printf 'FAIL  wanted %s clocks, saw %s in: %b\n' "$want" "$seen" "$3"
    failures=1
}

compares 1 src/lib.rs 'if now.duration_since(since) >= HOLD {'
compares 1 src/lib.rs 'match now.saturating_duration_since(self.moved) > RESTED {'
compares 1 src/lib.rs 'let old = LIMIT < start.elapsed();'
compares 1 src/lib.rs 'let old = start.elapsed().as_secs() > 5;'
compares 1 src/lib.rs 'let old = now\n    .duration_since(at)\n    .as_secs_f32()\n    > 0.1;'
compares 1 src/lib.rs 'let old = LIMIT\n    < now.duration_since(at);'
compares 1 src/lib.rs 'if Instant::now() >= deadline {'
compares 1 src/lib.rs 'if at.abs_diff(now) > WINDOW {'
compares 1 src/lib.rs 'if clock.due > now {'
compares 1 src/lib.rs 'held.retain(|_, until| *until == 0 || *until > now);'
compares 1 src/lib.rs 'let due = chunker.age(now).is_none_or(|age| age > FRESH);'
compares 1 src/lib.rs 'if now > self.until {'
compares 1 src/lib.rs 'if self.age <= FRESH {'
compares 1 src/page.js 'if (now - this.last < rung.every) return;'
compares 0 src/page.js 'const snowed = 1;'
compares 0 src/lib.rs 'let at = now + LEAD;'
compares 0 src/lib.rs 'let known = pages > 1;'
compares 0 src/lib.rs 'fn read(now: Instant) -> Vec<Age> {'
compares 0 src/lib.rs 'if count > 3 { self.at = Instant::now(); }'
compares 0 src/lib.rs 'let late = error.is_timeout();'
compares 1 src/lib.rs 'let kept = tokio::time::timeout(IDLE, next).await.is_err();'
[ "$failures" = 0 ] && echo 'PASS  tools/clock-gate.sh'
exit "$failures"
