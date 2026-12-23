#!/usr/bin/env bash
# The LEGO train requests of btd on the build host (#1331), without Redox:
# tools/bt/src/train.rs against the chip and the train hub that
# partner/partner.py plays with Bumble (kind legohub).
#
# Usage: BUMBLE=<source folder of google/bumble> patches/experiments/bluetooth/train-check.sh
#        TRAIN_PORT: the check uses the 5 TCP ports after it (default 12550)

set -uo pipefail

DIR="$(cd "$(dirname "$0")" && pwd)"
TOOL="$DIR/../../../tools/bt"
: "${BUMBLE:?the source folder of https://github.com/google/bumble}"
export BUMBLE
port="${TRAIN_PORT:-12550}"
(cd "$TOOL" && cargo build --quiet --example train-host) || exit 1
train_host="${CARGO_TARGET_DIR:-$TOOL/target}/debug/examples/train-host"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
failed=0

# run <name> <train-host arguments...>: a new partner with a hub and a keyboard.
run() {
    local name=$1 partner
    shift
    port=$((port + 1))
    python3 "$DIR/partner/partner.py" --port "$port" --running --kinds legohub,keyboard --do "$work/$name.do" > "$work/$name.it" 2>&1 &
    partner=$!
    for _ in $(seq 100); do grep -q "^ready" "$work/$name.it" && break; sleep 0.1; done
    if [ "$name" = lost ]; then
        ( for _ in $(seq 300); do grep -q "^ready$" "$work/$name.out" 2>/dev/null && break; sleep 0.1; done
          sleep 0.5; echo "sleep 3" > "$work/$name.do" ) &
    fi
    timeout 60 "$train_host" "127.0.0.1:$port" "$@" > "$work/$name.out" 2>&1
    sleep 0.5
    kill "$partner" 2>/dev/null
    wait "$partner" 2>/dev/null
}

# expect <name> <out|it> <pattern> [count]: the pattern, as a whole line, this often (default: at least once).
expect() {
    local n
    n=$(grep -cxE "$3" "$work/$1.$2")
    if { [ -n "${4:-}" ] && [ "$n" -ne "$4" ]; } || { [ -z "${4:-}" ] && [ "$n" -eq 0 ]; }; then
        echo "FAIL $1: '$3' in $2 $n times${4:+, wanted $4}"
        sed 's/^/    /' "$work/$1.$2"
        failed=1
    else
        echo "ok   $1: $3"
    fi
}

run hubs hubs
expect hubs out "hub 1 train hub rssi -?[0-9]+" 1
expect hubs out "hubs: 1" 1
expect hubs out "done" 1

run drive drive
for line in "hub train hub" "motor on port A" "ready" "speed 50" "speed -30" "stopped" "done"; do
    expect drive out "$line" 1
done
expect drive out "battery 77 %" 2
expect drive it "legohub: port 0 power 50" 1
expect drive it "legohub: port 0 power -30" 1
# One for stop, one when it is let go.
expect drive it "legohub: port 0 brake" 2
expect drive it "legohub: battery asked" 2
expect drive it "legohub: disconnected.*" 1
expect drive it "legohub: unknown.*" 0
expect drive it "keyboard: connected" 0

run lost drive lost
expect lost out "ready" 1
expect lost out "error the hub ended the connection" 1

[ "$failed" = 0 ] && echo "train-check: all passed"
exit "$failed"
