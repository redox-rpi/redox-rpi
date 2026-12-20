#!/usr/bin/env bash
# QEMU check of `bt pair`, `bt list` and `bt forget` (#54): the chip and
# three devices near it are played by partner/partner.py (Bumble) on a TCP
# port that the mini UART connects to. The chip start and the scan are
# checked by qemu-check.sh.
#
# Usage: BUMBLE=<source folder of google/bumble> patches/experiments/bluetooth/pair-qemu-check.sh [image]

set -uo pipefail

ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
image="${1:-$ROOT/upstream/redox/build/aarch64/minimal/harddrive.img}"
port="${QEMU_BT_PORT:-12399}"
: "${BUMBLE:?the source folder of https://github.com/google/bumble}"
export BUMBLE
mkdir -p "$ROOT/images"
work="$(mktemp -d)"
it="$ROOT/images/bt-partner.log"
qemu_log="$ROOT/images/qemu-test.log"
rm -f "$qemu_log"
python3 "$(dirname "$0")/partner/partner.py" --port "$port" --kinds both,keyboard,nopasskey \
    --passkey "$work/typed" --keys "$work/keys" > "$it" 2>&1 &
partner=$!
# The person at the keyboard: types the first passkey right, the second one
# wrong, and none after that.
(
    for n in 1 2; do
        for _ in $(seq 8000); do
            key="$(tr -d '\r' 2> /dev/null < "$qemu_log" | sed -n 's/.*Type \([0-9]\{6\}\) on the keyboard.*/\1/p' | sed -n "${n}p")"
            [ -n "$key" ] && break
            sleep 0.1
        done
        [ $n = 2 ] && key=$(((10#$key + 1) % 1000000))
        echo "$key" > "$work/typed.new" && mv "$work/typed.new" "$work/typed"
    done
) &
person=$!
trap 'kill $partner $person 2>/dev/null; rm -rf "$work"' EXIT
for _ in $(seq 100); do grep -q "^ready" "$it" && break; sleep 0.1; done

# In the list: 1 both, 2 keyboard, 3 nopasskey (the same signal, so by name).
file='$(ls -d /scheme/data/bluetooth /etc/bluetooth ^> /dev/null | head -1)'
"$ROOT/scripts/qemu-raspi3b.sh" --image "$image" --timeout 600 \
    --mini-uart "tcp:127.0.0.1:$port" \
    --run "echo A1; bt list; echo A1 \$?" \
    --run "echo A2; echo 2 | bt pair; echo A2 \$?" \
    --run "echo A3; bt list" \
    --run "echo A4; ls -ld $file; ls -l $file/devices" \
    --run "echo A5; echo 2 | bt pair; echo A5 \$?" \
    --run "echo A6; echo 3 | bt pair; echo A6 \$?" \
    --run "echo A7; bt list" \
    --run "echo A8; echo 1 | bt pair; echo A8 \$?" \
    --run "echo A9; bt list" \
    --run "echo B1; echo choose 1 > /scheme/bt/control" \
    --run "echo B2; echo 7 | bt pair; echo B2 \$?" \
    --run "echo B3; echo | bt pair; echo B3 \$?" \
    --run "echo 2 | bt pair > /tmp/cancel &" \
    --run "sleep 14; kill \$(ps | grep '/usr/bin/bt\$' | cut -d' ' -f1); echo KILL \$?" \
    --run "sleep 3; echo B4; grep -c Type /tmp/cancel; bt scan 2; echo B5; bt list" \
    --run "echo 'bt pair; bt list; cat $file/devices' > /tmp/user.ion; chmod 644 /tmp/user.ion; echo B6" \
    --run "su user < /tmp/user.ion" \
    --run "echo B7; bt forget 3; echo B7 \$?; bt forget 1; bt list" \
    --run "echo B8; chmod 644 $file/devices; bt list; echo 2 | bt pair; chmod 600 $file/devices; bt list" \
    --run "echo B9; cat /scheme/bt/status" > /dev/null 2>&1
status=$?
[ -s "$qemu_log" ] || { echo "FAIL: QEMU did not start ($status)"; exit 1; }
log="$(tr -d '\r' < "$qemu_log" | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g')"
failed=0
pass() { echo "PASS: $1"; }
fail() { echo "FAIL: $1"; failed=1; }
# The lines from the marker $1 to the marker $2.
part() { sed -n "/^$1\( [0-9]*\)\?\$/,/^$2\( [0-9]*\)\?\$/p" <<< "$log"; }
check() { if grep -qE "$4" <<< "$(part "$2" "$3")"; then pass "$1"; else fail "$1"; part "$2" "$3" | tail -6 | sed 's/^/    /'; fi; }
never() { if [ "$(part "$2" "$3" | wc -l)" -lt 2 ] || grep -qE "$4" <<< "$(part "$2" "$3")"; then fail "$1"; else pass "$1"; fi; }
[ $status -eq 0 ] || fail "QEMU run ($status)"
check "nothing is paired at first" A1 A2 "^A1 0$"
never "and the list is empty" A1 A2 "^1 "
check "bt pair lists the devices" A2 A3 "^  2 keyboard Test keyboard$"
check "bt pair shows the passkey" A2 A3 "Type [0-9]{6} on the keyboard, then Enter\.$"
check "paired with the right passkey" A2 A3 "^Paired\.$"
check "bt list shows the keyboard" A3 A4 "^1 keyboard Test keyboard \(passkey\)$"
check "the folder is for root only" A4 A5 "^drwx------ .* root +root "
check "the key file is for root only" A4 A5 "^-rw------- .* root +root "
check "a wrong passkey is refused" A5 A6 "^bt: the passkey was wrong$"
check "and bt fails" A5 A6 "^A5 1$"
check "rule 1: a keyboard without a passkey is refused" A6 A7 "^bt: a keyboard has to ask for a passkey"
never "rule 1: it is not stored" A7 A8 "^2 "
check "a gamepad with a keyboard inside is paired" A8 A9 "^Paired\.$"
check "rule 2: it is kept as paired without a passkey" A9 B1 "^2 gamepad Test both \(no passkey\)$"
check "choose without a pairing is refused" B1 B2 "Invalid argument"
check "a wrong number is refused" B2 B3 "^bt: there is no device with this number$"
check "no number cancels" B3 B4 "^Number: bt: no device chosen$"
check "the pairing to cancel showed its passkey" B4 B5 "^1$"
check "and was killed" B3 B4 "KILL 0$"
check "a scan works after that and finds all three devices" B4 B5 "^scan: 3 devices$"
never "and nothing was stored" B5 B6 "^3 "
if [ "$(part B6 B7 | grep -c "^bt: only root may use Bluetooth$")" = 2 ]; then pass "a normal user can neither pair nor list"; else fail "a normal user can neither pair nor list"; fi
check "a normal user cannot read the keys" B6 B7 "^cat: .*Permission denied"
check "bt forget refuses a wrong number" B7 B8 "^bt: there is no paired device with this number$"
check "bt forget deletes a device" B7 B8 "^1 gamepad Test both \(no passkey\)$"
if [ "$(part B8 B9 | grep -c "^bt: the key file is open to other users$")" = 2 ]; then pass "a key file open to others is refused"; else fail "a key file open to others is refused"; part B8 B9; fi
check "and works again when it is closed" B8 B9 "^1 gamepad Test both \(no passkey\)$"
if [ "$(grep -c "^keyboard: paired, authenticated True" "$it")" = 1 ] && grep -q "^keyboard: pairing failed" "$it"; then pass "the devices saw the same"; else fail "the devices saw the same"; tail -20 "$it"; fi

# What the log must not have: the keys (in both byte orders), the addresses,
# and in the lines of btd also names and passkeys.
secrets="$(python3 - "$work/keys" <<'P'
import json, pathlib, re, sys
for path in pathlib.Path(sys.argv[1]).glob("*.json"):
    for key in re.findall(r'"value": "([0-9a-fA-F]{32})"', path.read_text()):
        print(key.lower())
        print(bytes.fromhex(key)[::-1].hex())
P
)"
if [ -z "$secrets" ]; then fail "no keys to look for"
elif grep -qiF "$secrets" <<< "$(tr -d ' :' <<< "$log")"; then fail "no key in the log"
else pass "no key in the log ($(wc -l <<< "$secrets") looked for)"; fi
if grep -qiE "f0:?f1:?f2:?f3:?f4|f4:?f3:?f2:?f1:?f0" <<< "$(grep -v "^le " <<< "$log")"; then fail "no address in the log"; else pass "no address in the log"; fi
if grep "btd" <<< "$log" | grep -v "bt pair" | grep -qE "Test (keyboard|nopasskey|both)|[0-9]{6}"; then fail "btd logs no names and passkeys"; else pass "btd logs no names and passkeys"; fi
if [ "$(grep -cE "btd: device [0-9]+ paired$" <<< "$log")" -ge 2 ]; then pass "btd logs a pairing by its number"; else fail "btd logs a pairing by its number"; fi
exit $failed
