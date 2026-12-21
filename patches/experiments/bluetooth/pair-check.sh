#!/usr/bin/env bash
# Pairing of tools/bt on the build host (#54), without Redox: the code btd
# uses (tools/bt/src/pair.rs) against the chip and the device that
# partner/partner.py plays with Bumble.
#
# Usage: BUMBLE=<source folder of google/bumble> patches/experiments/bluetooth/pair-check.sh
#        PAIR_PORT: the check uses the eleven TCP ports after it (default 12500)

set -uo pipefail

DIR="$(cd "$(dirname "$0")" && pwd)"
TOOL="$DIR/../../../tools/bt"
: "${BUMBLE:?the source folder of https://github.com/google/bumble}"
export BUMBLE
port="${PAIR_PORT:-12500}"
(cd "$TOOL" && cargo build --quiet --example pair-host) || exit 1
pair_host="${CARGO_TARGET_DIR:-$TOOL/target}/debug/examples/pair-host"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
failed=0

# run <name> <right|wrong|none> <partner options> <key file> <command...>
# The device is played by a new partner each time, as after a restart.
run() {
    local name=$1 typed=$2 options=$3 keys=$4 partner person
    shift 4
    port=$((port + 1))
    out="$work/$name.out" it="$work/$name.it"
    : > "$out"
    # shellcheck disable=SC2086
    python3 "$DIR/partner/partner.py" --port "$port" --passkey "$work/$name.typed" $options > "$it" 2>&1 &
    partner=$!
    for _ in $(seq 100); do grep -q "^ready" "$it" && break; sleep 0.1; done
    (
        [ "$typed" = none ] && exit
        for _ in $(seq 300); do grep -q "^passkey" "$out" && break; sleep 0.1; done
        key="$(sed -n 's/^passkey //p' "$out")"
        [ -n "$key" ] || exit
        [ "$typed" = wrong ] && key=$(((10#$key + 1) % 1000000))
        echo "$key" > "$work/$name.typed"
    ) &
    person=$!
    timeout 90 "$pair_host" "127.0.0.1:$port" "$work/$keys" "$@" >> "$out" 2>&1
    kill "$partner" "$person" 2>/dev/null
    wait "$partner" "$person" 2>/dev/null
}

# check <what> <file> <text it must have>
check() {
    if grep -qE "$3" "$2"; then
        echo "PASS: $1"
    else
        echo "FAIL: $1"
        sed 's/^/    /' "$2" | tail -5
        failed=1
    fi
}

stored() { [ -e "$work/$1" ] && [ "$(($(wc -l < "$work/$1") - 1))" = "$2" ]; }

check_stored() {
    if stored "$2" "$3"; then echo "PASS: $1"; else echo "FAIL: $1"; failed=1; fi
}

run right right "--keys $work/device" keys pair
check "the keyboard is in the list" "$out" "^device 1 keyboard Test keyboard$"
check "paired with the right passkey" "$out" "^paired$"
check "the device saw a passkey pairing" "$it" ": paired, authenticated True$"
check_stored "its key is stored" keys 1
run again none "--keys $work/device" keys reconnect
check "comes back with the stored key" "$out" "^encrypted$"
if grep -q ": pairing" "$it"; then echo "FAIL: without a new pairing"; failed=1; else echo "PASS: without a new pairing"; fi
run quiet right "--kinds quiet" keys3 pair
check "a keyboard that leaves the asking to us gets a passkey too" "$out" "^passkey [0-9]{6}$"
check "and is paired" "$it" "^quiet: paired, authenticated True$"
run private right "--private --keys $work/device2" keys2 pair
check "paired with a device that changes its address" "$out" "^paired$"
run private_again none "--private --keys $work/device2" keys2 reconnect
check "it comes back with another address" "$out" "^encrypted$"
run lost none "" keys reconnect
check "a device that lost its key is not paired again by itself" "$out" "^error "
if grep -q ": encrypted True" "$it"; then echo "FAIL: and nothing is encrypted"; failed=1; else echo "PASS: and nothing is encrypted"; fi
run wrong wrong "" wrong pair
check "a wrong passkey is refused" "$out" "^error the passkey was wrong$"
run nopasskey none "--kinds nopasskey" nopasskey pair
check "rule 1: a keyboard without a passkey is refused" "$out" "^error a keyboard has to ask for a passkey"
run cancel none "" cancel pair cancel
check "cancelled while the passkey is shown" "$out" "^cancelled$"
check "and the device is told" "$it" "^keyboard: disconnected"
for name in wrong nopasskey cancel; do
    if [ -e "$work/$name" ]; then echo "FAIL: $name: nothing is stored"; failed=1; else echo "PASS: $name: nothing is stored"; fi
done
run gamepad none "--kinds gamepad" gamepad pair
check "a gamepad pairs without a passkey" "$out" "^paired$"
run both none "--kinds both" both pair
check "a gamepad with a keyboard inside pairs" "$out" "^paired$"
for name in gamepad both; do
    if [ "$(sed -n 2p "$work/$name" | cut -d' ' -f5)" = 0 ]; then echo "PASS: rule 2: $name is stored as paired without a passkey"; else echo "FAIL: rule 2: $name is stored as paired without a passkey"; failed=1; fi
done
exit $failed
