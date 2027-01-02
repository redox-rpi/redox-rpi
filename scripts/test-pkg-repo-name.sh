#!/usr/bin/env bash
# build-image.sh --pkg-repo takes a repository under /pkg or /pkg/test and no
# other path (#1810). The unknown argument after it stops the script before it
# builds anything, so its message means that the name was accepted.
set -uo pipefail
cd "$(dirname "$0")/.."
fails=0

check() {    # <accepted|refused> <name>
    local out got=other
    out="$(scripts/build-image.sh --pkg-repo "$2" --stop-here 2>&1)"
    case "$out" in
        *"unknown argument: --stop-here"*) got=accepted ;;
        *"--pkg-repo needs the name"*) got=refused ;;
    esac
    if [ "$got" = "$1" ]; then echo "PASS $1: '$2'"; else
        echo "FAIL '$2' should be $1: $out"; fails=$((fails + 1)); fi
}

for name in pi400-min test/ns1230 test/pr-1810; do check accepted "$name"; done
for name in "" test test/ test/.. test/../x test/a..b test/a/b other/x ../x /x \
            test//x "test/a b" "test/a|b"; do check refused "$name"; done
[ "$fails" = 0 ] || { echo "$fails check(s) failed"; exit 1; }
