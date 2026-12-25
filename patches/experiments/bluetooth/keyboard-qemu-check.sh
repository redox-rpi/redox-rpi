#!/usr/bin/env bash
# QEMU check of typing on a Bluetooth keyboard (#54): a keyboard and a game
# controller with a keyboard inside, played by partner/partner.py, are paired
# over the serial console. Then the keyboard logs in on the screen console and
# types commands; what they wrote is read over the serial console. The same
# card boots a second time.
#
# Usage: BUMBLE=<source folder of google/bumble> patches/experiments/bluetooth/keyboard-qemu-check.sh [image]

set -uo pipefail

ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
image="${1:-$ROOT/upstream/redox/build/aarch64/minimal/harddrive.img}"
port="${QEMU_BT_PORT:-12399}"
: "${BUMBLE:?the source folder of https://github.com/google/bumble}"
export BUMBLE
mkdir -p "$ROOT/images"
work="$(mktemp -d)"
it="$ROOT/images/bt-keyboard.log"
qemu_log="$ROOT/images/qemu-test.log"
rm -f "$qemu_log" "$it"
python3 "$(dirname "$0")/partner/partner.py" --port "$port" --kinds both,keyboard --do "$work/do" --wish 500 \
    --passkey "$work/typed" --keys "$work/keys" > "$it" 2>&1 &
partner=$!
shown() { tr -d '\r' 2> /dev/null < "$qemu_log"; }
# The person who types the passkey, once.
(
    until key="$(shown | sed -n 's/.*Type \([0-9]\{6\}\) on the keyboard.*/\1/p' | head -1)" && [ -n "$key" ]; do sleep 0.1; done
    echo "$key" > "$work/typed.new" && mv "$work/typed.new" "$work/typed"
) &
person=$!
# login drops what is typed while it writes its prompt, so there are pauses.
login='type keyboard \n
wait 3
type keyboard root\n
wait 3
type keyboard password\n
wait 5'
# What is typed after each marker on the serial console.
(
    act() {
        until shown | grep -q "^$1\$"; do sleep 0.1; done
        echo "$2" > "$work/do.new" && mv "$work/do.new" "$work/do"
    }
    act K1 "$login
type keyboard echo \"Hello_World {1+2}\" > /home/root/typed\n"
    act K2 'type keyboard echo "
hold keyboard x 2
type keyboard " > /home/root/held\n'
    # It is gone with shift and y down, and comes back.
    act K3 'type keyboard echo "
down keyboard Y
wait 1
sleep 8
type keyboard z" > /home/root/gone\n'
    act K4 'type both touch /home/root/bad\n
type keyboard touch /home/root/good\n'
    act K6 "$login
type both touch /home/root/bad2\n
type keyboard echo \"again\" > /home/root/again\n"
) &
hands=$!
trap 'kill $partner $person $hands 2>/dev/null; rm -rf "$work"' EXIT
for _ in $(seq 600); do grep -q "^ready" "$it" && break; sleep 0.1; done

"$ROOT/scripts/qemu-raspi3b.sh" --image "$image" --timeout 600 \
    --mini-uart "tcp:127.0.0.1:$port" \
    --run "echo 2 | bt pair" \
    --run "echo 1 | bt pair" \
    --run "bt list; sleep 5; echo K1" \
    --run "sleep 25; cat /home/root/typed; echo K2" \
    --run "sleep 12; cat /home/root/held; echo K3" \
    --run "sleep 30; cat /home/root/gone; echo K4" \
    --run "sleep 12; ls /home/root; echo K5; grep lost /scheme/btuart/status; echo K5b" > /dev/null 2>&1
status=$?
[ -s "$qemu_log" ] || { echo "FAIL: QEMU did not start ($status)"; exit 1; }
# Without all the steps the checks below would say nothing.
stopped() {
    echo "FAIL: the $1 QEMU run ended early ($2)"
    tr -d '\r' < "$qemu_log" | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g' | tail -15 | cut -c1-200 | sed 's/^/    /'
    tail -8 "$it" | sed 's/^/    devices: /'
    exit 1
}
[ $status -eq 0 ] || stopped first $status
cp "$qemu_log" "$work/first.log"
mv "$ROOT/images/run.img" "$work/second.img"
"$ROOT/scripts/qemu-raspi3b.sh" --image "$work/second.img" --timeout 400 \
    --mini-uart "tcp:127.0.0.1:$port" \
    --run "sleep 25; echo K6" \
    --run "sleep 30; cat /home/root/again; ls /home/root; echo K7" > /dev/null 2>&1
second=$?
[ $second -eq 0 ] || stopped second $second
log="$(cat "$work/first.log" "$qemu_log" | tr -d '\r' | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g')"
failed=0
pass() { echo "PASS: $1"; }
fail() { echo "FAIL: $1"; failed=1; }
part() { sed -n "/^$1\$/,/^$2\$/p" <<< "$log"; }
check() { if grep -qE "$4" <<< "$(part "$2" "$3")"; then pass "$1"; else fail "$1"; part "$2" "$3" | tail -8 | sed 's/^/    /'; fi; }
# How often the letter $3 stands in the only line of that letter.
often() { part "$1" "$2" | grep -E "^$3+z?\$" | head -1 | tr -cd "$3" | wc -c | tr -d ' '; }
check "login and a command with shift and symbols, typed on the screen console" K1 K2 "^Hello_World \{1\+2\}\$"
n="$(often K2 K3 x)"
if [ "$n" -ge 20 ] && [ "$n" -le 50 ]; then pass "a held key repeats ($n letters in 2 s)"; else fail "a held key repeats ($n letters in 2 s)"; fi
n="$(often K3 K4 Y)"
if [ "$n" -ge 1 ] && [ "$n" -le 40 ]; then pass "a disconnect lets go of the key ($n letters in 1 s, then 8 s away)"; else fail "a disconnect lets go of the key ($n letters)"; part K3 K4 | tail -5; fi
check "and of shift: typing goes on in small letters" K3 K4 "^Y+z\$"
check "the keyboard still types while the controller sends keys" K4 K5 "(^| )good( |\$)"
if part K4 K5 | grep -q bad; then fail "rule 2: the keys of a game controller do nothing"; else pass "rule 2: the keys of a game controller do nothing"; fi
check "the UART driver lost nothing" K5 K5b "^lost 0\$"
check "after a reboot the keyboard logs in again" K6 K7 "^again\$"
if part K6 K7 | grep -q bad; then fail "rule 2: also after a reboot"; else pass "rule 2: also after a reboot"; fi
n="$(grep -c "btd: device 2 sends keys, but it was paired without a passkey: ignored" <<< "$log")"
if [ "$n" = 2 ]; then pass "both times it is logged, once"; else fail "both times it is logged, once ($n)"; fi
if [ "$(grep -c "^both: timing agreed" "$it")" -ge 2 ] && [ "$(grep -c "^keyboard: timing agreed" "$it")" -ge 3 ]; then pass "the devices got the timing they asked for"; else fail "the devices got the timing they asked for"; fi
if grep "btd" <<< "$log" | grep -qiE "hello|password|again|key [0-9a-f]|[0-9]{6}"; then fail "btd logs nothing typed"; else pass "btd logs nothing typed"; fi
exit $failed
