#!/usr/bin/env bash
# Pairing of tools/bt on the build host (#54), without Redox: the code btd
# uses (tools/bt/src/pair.rs) against the chip and the device that
# partner/partner.py plays with Bumble.
#
# Usage: BUMBLE=<source folder of google/bumble> patches/experiments/bluetooth/pair-check.sh
#        PAIR_PORT: the check uses the 20 TCP ports after it (default 12500)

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
    python3 "$DIR/partner/partner.py" --port "$port" --running --passkey "$work/$name.typed" $options > "$it" 2>&1 &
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
check "the log says what the keyboard offers" "$out" "^pairing: the device offers io=keyboard, secure-connections=yes, mitm=yes, bonding=yes, key-size=16$"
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
run old right "--kinds old --keys $work/deviceold" old pair
check "a keyboard with only the older pairing gets a passkey too" "$out" "^passkey [0-9]{6}$"
check "and is paired" "$it" "^old: paired, authenticated True$"
if [ "$(grep -nE "^(note|passkey)" "$out" | cut -d: -f2 | cut -d' ' -f1 | tr '\n' ' ')" = "note passkey " ]; then echo "PASS: the user is told what that means, before the passkey"; else echo "FAIL: the user is told what that means, before the passkey"; failed=1; fi
check "the log has what it offers" "$out" "^pairing: the device offers io=keyboard, secure-connections=no, "
if [ "$(sed -n 2p "$work/old" | cut -d' ' -f5)" = 1 ] && [ "$(sed -n 2p "$work/old" | cut -d' ' -f8 | wc -c)" = 21 ]; then echo "PASS: it is stored with EDIV and Rand"; else echo "FAIL: it is stored with EDIV and Rand"; failed=1; fi
run old_again none "--kinds old --keys $work/deviceold" old reconnect
check "it comes back with the stored key" "$out" "^encrypted$"
cp "$work/old" "$work/oldwrong"; sed -i '2s/ [0-9a-f]*$/ ffff0000000000000000/' "$work/oldwrong"; chmod 600 "$work/oldwrong"
run old_wrong none "--kinds old --keys $work/deviceold" oldwrong reconnect
check "with other values it finds no key: this check is not blind" "$it" "no key for these EDIV and Rand"
run old_lost none "--kinds old" old reconnect
check "one that lost its key is not paired again by itself" "$out" "^error "
if grep -q ": encrypted True" "$it"; then echo "FAIL: and nothing is encrypted there"; failed=1; else echo "PASS: and nothing is encrypted there"; fi
run oldtyped wrong "--kinds old" oldtyped pair
check "a wrong passkey is refused in the older pairing" "$out" "^error the passkey was wrong$"
run oldnokey none "--kinds oldnokey" oldnokey pair
check "rule 1 in the older pairing" "$out" "^error a keyboard has to ask for a passkey"
run oldmouse none "--kinds oldmouse --keys $work/devicemouse" oldmouse pair
check "a mouse with the older pairing needs no passkey" "$out" "^paired$"
if grep -q "^note " "$out" && [ "$(sed -n 2p "$work/oldmouse" | cut -d' ' -f5)" = 0 ]; then echo "PASS: the user is told, and it is stored as paired without a passkey"; else echo "FAIL: the user is told, and it is stored as paired without a passkey"; failed=1; fi
if grep -q "^note " "$work/right.out"; then echo "FAIL: no such note with Secure Connections"; failed=1; else echo "PASS: no such note with Secure Connections"; fi
run steps right "" steps pair verbose
check "bt pair -v: the scan, without name and address" "$out" "^step device 1: random address, appearance 0x03c1, services 1812, "
check "what we ask for" "$out" "^step we: pairing request: io=display, secure-connections=yes, "
check "what the device answers" "$out" "^step device: pairing response: io=keyboard, secure-connections=yes, "
check "the end of a good pairing" "$out" "^step encrypted, with a passkey$"
key="$(sed -n 's/^passkey //p' "$out")"
if grep -E "^(step|pair:)" "$out" | grep -qiE "$key|Test keyboard|F0:F1|f0f1"; then echo "FAIL: no step has the passkey, the name or the address"; failed=1; else echo "PASS: no step has the passkey, the name or the address"; fi
run refuses none "--kinds refuses" refuses pair
check "a device that refuses is named as the one that did" "$out" "^error the device refused to pair: "
check "and in the log too" "$out" "^pairing: .*ended by the device, reason 0x"
run classic none "--kinds classic" classic pair
check "a keyboard with only classic Bluetooth is noticed" "$out" "^error a device nearby has only classic Bluetooth"
run nobody none "--kinds nobody" nobody pair
check "no device at all" "$out" "^error no keyboard, mouse or game controller with Bluetooth LE found"
run cancel none "" cancel pair cancel
check "cancelled while the passkey is shown" "$out" "^cancelled$"
check "and the device is told" "$it" "^keyboard: disconnected"
for name in wrong nopasskey oldtyped oldnokey refuses classic cancel; do
    if [ -e "$work/$name" ]; then echo "FAIL: $name: nothing is stored"; failed=1; else echo "PASS: $name: nothing is stored"; fi
done
run gamepad none "--kinds gamepad" gamepad pair
check "a gamepad pairs without a passkey" "$out" "^paired$"
run both none "--kinds both --keys $work/deviceboth" both pair
check "a gamepad with a keyboard inside pairs" "$out" "^paired$"
for name in gamepad both; do
    if [ "$(sed -n 2p "$work/$name" | cut -d' ' -f5)" = 0 ]; then echo "PASS: rule 2: $name is stored as paired without a passkey"; else echo "FAIL: rule 2: $name is stored as paired without a passkey"; failed=1; fi
done

# The lasting session: `watch <name> <what the partner does> <partner options>`
# runs it with the keys of the first pairing (or the key file KEYS) and gives
# the partner commands.
watch() {
    local name=$1 act=$2 options=$3 partner host
    port=$((port + 1))
    out="$work/$name.out" it="$work/$name.it"
    # shellcheck disable=SC2086
    python3 "$DIR/partner/partner.py" --port "$port" --running --keys "$work/device" --do "$work/do" $options > "$it" 2>&1 &
    partner=$!
    for _ in $(seq 100); do grep -q "^ready" "$it" && break; sleep 0.1; done
    timeout 60 "$pair_host" "127.0.0.1:$port" "$work/${KEYS:-keys}" watch ${HOST:-} > "$out" 2>&1 &
    host=$!
    for _ in $(seq 150); do grep -q "^device 1 connected" "$out" && break; sleep 0.1; done
    sleep 1
    echo "$act" > "$work/do.new" && mv "$work/do.new" "$work/do"
    sleep "${WATCH:-10}"
    kill "$host" "$partner" 2>/dev/null
    wait "$host" "$partner" 2>/dev/null
}
# count <what> <file> <text> <how often>
count() {
    local n; n="$(grep -cE "$3" "$2")"
    if [ "$n" = "$4" ]; then echo "PASS: $1"; else echo "FAIL: $1 ($n times, not $4)"; tail -12 "$2" | sed 's/^/    /'; failed=1; fi
}
watch sleeps "sleep 3" ""
count "a device that slept is connected again" "$out" "^device 1 connected$" 2
count "both times encrypted with the stored key" "$it" "^keyboard: encrypted True$" 2
count "and not paired again" "$it" "^keyboard: pair" 0
watch asks "sleep 3" "--ask 50"
count "a device that asks for the encryption first is connected" "$out" "^device 1 connected$" 2
count "without a failed try" "$out" "not connected" 0
watch asks_late "sleep 3" "--ask 700"
count "one that asks while ours has started fails at first (TrouBLE issue 689)" "$out" "^device 1 not connected: the stored key" 1
count "is connected at the second try, and at the first one after it slept" "$out" "^device 1 connected$" 2
count "it asked both times" "$it" "asks for encryption" 3
watch chip_reset "reset" ""
count "the session ends when the chip is reset" "$out" "^error the chip was reset" 1
# A second device in the same list: TrouBLE then tells the chip about both at
# once, with another command.
cp "$work/keys" "$work/two"
run second none "--kinds quiet,both --keys $work/device" two pair
check_stored "a second device is stored" two 2
KEYS=two watch both_come "sleep 3" "--kinds keyboard,both"
count "two paired devices are both connected" "$out" "^connected 2$" 2

# The keys of a connected keyboard.
keys() { sed -n 's/^key //p' "$out" | tr '\n' ' '; }
same() { if [ "$2" = "$3" ]; then echo "PASS: $1"; else echo "FAIL: $1 ($2, not $3)"; failed=1; fi; }
KEYS=old WATCH=4 watch old_typing "type old aB" "--kinds old --keys $work/deviceold"
count "a keyboard with the older pairing types after it came back" "$out" "^key (04|05|e1) (down|up)$" 6
KEYS=oldmouse WATCH=4 watch old_mouse "move oldmouse 5 -2 1 1
move oldmouse 0 0 0 0" "--kinds oldmouse --keys $work/devicemouse"
same "a mouse without a passkey moves, turns its wheel and clicks" "$(sed -n 's/^mouse //p' "$out" | tr '\n' ' ')" "Moved { x: 5, y: -2 } Wheel(1) Buttons([true, false, false]) Buttons([false, false, false]) "
count "the log says once that it is used" "$out" "^device 1 is used as a mouse$" 1
count "and it types nothing" "$out" "^key " 0
run remote none "--kinds remote --keys $work/deviceremote" remote pair
check "a remote that says it is a keyboard pairs without a passkey, for its mouse" "$out" "^paired$"
if [ "$(grep -E "^(note|paired)" "$out" | cut -c1-32 | tr '\n' '|')" = "note This device gave no passkey|paired|" ]; then echo "PASS: the user is told that it cannot type, before it is paired"; else echo "FAIL: the user is told that it cannot type, before it is paired"; failed=1; fi
if [ "$(sed -n 2p "$work/remote" | cut -d' ' -f5)" = 0 ]; then echo "PASS: and that is stored"; else echo "FAIL: and that is stored"; failed=1; fi
uses="type remote ls
volume remote
move remote 5 -2 0 0"
KEYS=remote WATCH=9 watch remote_used "$uses
sleep 2
$uses" "--kinds remote --keys $work/deviceremote"
count "its mouse works, also after it came back" "$out" "^mouse Moved" 2
count "its keys and volume keys do not, also after it came back" "$out" "^key" 0
KEYS=remote WATCH=4 watch remote_restart "$uses" "--kinds remote --keys $work/deviceremote"
count "nor after a restart of both" "$out" "^key" 0
KEYS=remote WATCH=4 watch remote_changed "type remote ls" "--changed --kinds remote --keys $work/deviceremote"
count "nor when it says now that it is only a keyboard" "$out" "^key" 0
count "which it did type on" "$out" "^device 1 sends keys, but it was paired without a passkey: ignored$" 1
run remote_changed_pair none "--changed --kinds remote" remotechanged pair
check "one that is only a keyboard is refused without a passkey" "$out" "^error a keyboard has to ask for a passkey"
# The same address, now with a passkey.
run remote_again right "--keys $work/deviceremote2" remote pair
if stored remote 1 && [ "$(sed -n 2p "$work/remote" | cut -d' ' -f5)" = 1 ]; then echo "PASS: pairing it again with a passkey lifts that"; else echo "FAIL: pairing it again with a passkey lifts that"; failed=1; fi
KEYS=remote WATCH=4 watch remote_types "type keyboard aB" "--keys $work/deviceremote2"
count "and then it types" "$out" "^key (04|05|e1) (down|up)$" 6
WATCH=4 watch typing "type keyboard aB" ""
same "keys and shift arrive in their order" "$(keys)" "04 down 04 up e1 down 05 down e1 up 05 up "
text="The quick brown fox jumps over the lazy dog. 0123456789"
WATCH=8 watch fast "type keyboard $text$text" ""
count "fast typing loses nothing" "$out" "^key ([0-9a-d].) down" "$((2 * ${#text}))"
count "and no key stays down" "$out" "^key ([0-9a-d].) up" "$((2 * ${#text}))"
HOST=slow WATCH=12 watch busy "type keyboard $text" ""
count "nor does it when the computer is busy" "$out" "^key ([0-9a-d].) down" "${#text}"
count "and then no key stays down either" "$out" "^key ([0-9a-d].) up" "${#text}"
WATCH=5 watch held "hold keyboard x 2" ""
n="$(grep -c "^key 1b down" "$out")"
if [ "$n" -ge 35 ] && [ "$n" -le 48 ]; then echo "PASS: a held key repeats ($n times in 2 s)"; else echo "FAIL: a held key repeats ($n times in 2 s)"; failed=1; fi
same "until it is let go" "$(keys | grep -o "1b up $")" "1b up "
WATCH=10 watch gone $'down keyboard X\nsleep 3\ntype keyboard x' ""
same "a disconnect lets go of all keys" "$(keys)" "e1 down 1b down 1b up e1 up 1b down 1b up "
WATCH=4 watch reset_held $'down keyboard X\nreset' ""
same "a reset of the chip too" "$(keys)" "e1 down 1b down 1b up e1 up "
KEYS=both WATCH=8 watch rule2 $'type both ls\nsleep 2\ntype both ls' "--kinds both --keys $work/deviceboth"
count "rule 2: keys of a device without a passkey are ignored" "$out" "^key" 0
count "rule 2: and logged once per connection" "$out" "^device 1 sends keys, but it was paired without a passkey: ignored$" 2
WATCH=8 watch timing $'type keyboard a\nsleep 2\ntype keyboard a' "--wish 50"
count "a device gets the timing it asks for" "$it" "^keyboard: timing agreed$" 2
same "and types with it" "$(keys)" "04 down 04 up 04 down 04 up "
run pair_timing right "--wish 50" keys4 pair
check "also while it is being paired" "$it" "^keyboard: timing agreed$"
check "and the pairing succeeds" "$out" "^paired$"
exit $failed
