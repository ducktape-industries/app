#!/usr/bin/env bash
# The clock gate: no state or logic reacts to time (ARCHITECTURE.md, Time), so
# every wait, timeout and age compared in this repository's own code stands in
# tools/clocks.txt with why. Fails on a clock not listed, on one listed and gone,
# and on a file whose count moved. Tests, examples and vendor/ are not read.
#
# It reads text, not types. An age is seen where a comparison holds the clock
# itself (now, age, elapsed, duration_since and their kin); one kept under another
# name and compared elsewhere (`gone >= SAMPLE`) is not seen: a review looks for it.
#
#   tools/clock-gate.sh          the check
#   tools/clock-gate.sh --list   the clocks, each by file and line
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

clocks() {
    git ls-files -z -- '*.rs' '*.kt' '*.swift' '*.js' '*.ts' '*.sh' ':!vendor' ':!tests' ':!*/tests/*' ':!*/testdata/*' ':!*/examples/*' \
        ':!*tests.rs' ':!*test.rs' ':!*test.sh' ':!*.test.*' ':!tools/clock-gate*' |
        xargs -0 awk '
            BEGIN {
                call = "(duration_since\\(|elapsed\\(|elapsedRealtime|uptimeMillis|currentTimeMillis|date \\+%s)"
                word = "(now|age)"
                against = "([<>]=?|-[gl][te])"
                clock_first = "(" call "[^;{},&]*|(^|[^a-z_])" word "([^a-z_;{},&][^;{},&]*)?) " against "( |$)"
                clock_last = " " against " ([^;{},&]*" call "|([^;{},&]*[^a-z_])?" word "([^a-z_]|$))"
            }
            FNR == 1 { test = 0; chain = "" }
            /^#\[cfg\(((all|any)\()?test/ { test = 1; next }
            test == 1 && /^(pub(\([a-z]+\))? )?mod .*\{$/ { test = 2; next }
            test == 1 && !/^#\[/ { test = 0 }
            test == 2 && /^}/ { test = 0; next }
            test == 2 { next }
            /^[ \t]*(\/\/|\*|#[^\[])/ { next }
            { sub(/\.is_timeout\(\)/, "") }
            /fn [a-z_]*(sleep|timeout|interval)[a-z_]*\(/ { next }
            {
                line = $0
                sub(/^[ \t]+/, "", line)
                goes_on = line ~ /^(\.|[<>]=? )/
                chain = goes_on ? chain " " line : line
            }
            /\.timer\(|[^a-z_](sleep|sleep_until)\(|[a-z_]*timeout\(|[^_]interval\(|_interval\(Duration|^[ \t]*sleep |; sleep |setTimeout|setInterval|postDelayed|asyncAfter|scheduledTimer/ {
                print FILENAME ":" FNR ": " $0
                next
            }
            line ~ /(^| )([<>]=?|-[gl][te])( |$)/ && (chain ~ clock_first || chain ~ clock_last) {
                print FILENAME ":" FNR ": " $0
            }'
}

if [ "${1:-}" = --list ]; then clocks; exit; fi
found=$(clocks | cut -d: -f1 | sort | uniq -c | awk '{ print $1 " " $2 }')
listed=$(awk '!/^(#|$)/ { print $1 " " $2; if (NF < 3) { print "tools/clocks.txt gives no reason for " $2 > "/dev/stderr"; bad = 1 } } END { exit bad }' tools/clocks.txt | sort -k2)
if ! moved=$(diff <(sort -k2 <<<"$listed") <(sort -k2 <<<"$found")); then
    printf '%s\n' "$moved"
    echo 'FAIL  a clock came or went (<: listed, >: found). Wait on the event instead; if only time can say it, list it in tools/clocks.txt with why.'
    exit 1
fi
echo "PASS  every clock stands in tools/clocks.txt with why"
