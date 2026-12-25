#!/usr/bin/env bash
# QEMU check of Bluetooth game controllers (#1551): `bt pair` finds a classic
# controller (class of device: gamepad) and pairs it with Just Works, btd
# reads its HID report descriptor by SDP, opens the HID channels (PSM 0x11,
# 0x13) and sends its reports to inputd as controller events, which
# `gamepad-test --console` prints, as for a USB gamepad. Then the controller
# drops its link and connects again by itself, opening the HID channels
# itself (as one that wakes up); after `bt disconnect` what it held is let
# go. The controller is partner/partner.py's `classicpad`, an Xbox One S
# with its real report descriptor (Bumble).
#
# The image needs --experiment bluetooth --experiment gamepad-test.
#
# Usage: BUMBLE=<source folder of google/bumble> patches/experiments/bluetooth/hid-qemu-check.sh [image]

set -uo pipefail

ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
image="${1:-$ROOT/upstream/redox/build/aarch64/minimal/harddrive.img}"
port="${QEMU_BT_PORT:-12399}"
: "${BUMBLE:?the source folder of https://github.com/google/bumble}"
export BUMBLE
mkdir -p "$ROOT/images"
work="$(mktemp -d)"
it="$ROOT/images/bt-hid.log"
qemu_log="$ROOT/images/qemu-test.log"
rm -f "$qemu_log"
python3 "$(dirname "$0")/partner/partner.py" --port "$port" --kinds classicpad --do "$work/do" --keys "$work/keys" > "$it" 2>&1 &
partner=$!
# What the controller does when the image says so.
(
    for step in "P1 press" "W1 wake" "P2 press"; do
        until tr -d '\r' 2> /dev/null < "$qemu_log" | grep -q "^${step%% *}\$"; do sleep 0.1; done
        echo "${step#* }" > "$work/do.new" && mv "$work/do.new" "$work/do"
    done
) &
events=$!
trap 'kill $partner $events 2>/dev/null; rm -rf "$work"' EXIT
for _ in $(seq 100); do grep -q "^ready" "$it" && break; sleep 0.1; done

"$ROOT/scripts/qemu-raspi3b.sh" --image "$image" --timeout 400 \
    --mini-uart "tcp:127.0.0.1:$port" \
    --run "gamepad-test --console > /tmp/pad.txt &" \
    --run "echo H1; echo 1 | bt pair; echo H1 \$?" \
    --run "sleep 8; echo H2; cat /scheme/bt/devices; bt list; echo H3" \
    --run "echo P1; sleep 5; echo H4; cat /tmp/pad.txt; echo H5" \
    --run "echo W1; sleep 15; echo W2; cat /scheme/bt/devices; echo W3" \
    --run "echo P2; sleep 5; echo H6; cat /tmp/pad.txt; echo H7" \
    --run "echo D1; bt disconnect 1; echo D1 \$?; sleep 2; echo D2; cat /tmp/pad.txt; echo D3" > /dev/null 2>&1
status=$?
[ -s "$qemu_log" ] || { echo "FAIL: QEMU did not start ($status)"; exit 1; }
log="$(tr -d '\r' < "$qemu_log" | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g')"
partner_log="$(cat "$it")"
failed=0
pass() { echo "PASS: $1"; }
fail() { echo "FAIL: $1"; failed=1; }
part() { sed -n "/^$1\( [0-9]*\)\?\$/,/^$2\( [0-9]*\)\?\$/p" <<< "$log"; }
check() { if grep -qE "$4" <<< "$(part "$2" "$3")"; then pass "$1"; else fail "$1"; part "$2" "$3" | tail -6 | sed 's/^/    /'; fi; }
count() { if [ "$(grep -cE "$3" <<< "$4")" $2 ]; then pass "$1"; else fail "$1 ($(grep -cE "$3" <<< "$4"))"; fi; }
[ $status -eq 0 ] || fail "QEMU run ($status)"
# gamepad-test's lines in a part, e.g. "controller 1: button A pressed".
pad() { part "$1" "$2" | sed -n 's/^gamepad-test: controller [0-9]*: //p' | sed 's/  *|.*//'; }

check "bt pair lists the controller as a gamepad" H1 H2 "^  1 gamepad Test classicpad$"
check "bt pair pairs it" H1 H2 "^Paired\."
check "and ends well" H1 H2 "^H1 0$"
check "devices shows it connected, as a gamepad" H2 H3 "^1 classic connected - gamepad Test classicpad$"
count "the controller was paired once, Just Works" "-eq 1" "^classicpad: paired$" "$partner_log"
count "btd read its report descriptor" "-ge 1" "^btd: hid: device 1 report descriptor: 05 01 09 05 a1 01 85 01" "$log"
count "and took it for an Xbox controller" "-ge 1" "^btd: hid: device 1: gamepad, 6 axis\(es\), 12 button\(s\), hat, mapped as Xbox Bluetooth layout$" "$log"
count "btd opened the HID channels" "-ge 1" "^classicpad: hid open$" "$partner_log"
count "the controller sent its reports" "-ge 1" "^classicpad: pressed$" "$partner_log"
first="$(pad H4 H5)"
count "A came as button A" "-eq 1" "^button A pressed$" "$first"
count "and was let go" "-eq 1" "^button A released$" "$first"
count "the right stick as RX" "-ge 1" "^axis RX -32767$" "$first"
count "LT as the Z trigger" "-ge 1" "^axis Z 255$" "$first"
count "nothing else: no key, no unknown button" "-eq 0" "^(button [^ ]+ pressed|axis [A-Z]+ -?[0-9]+)$" "$(grep -vE "^(button A (pressed|released)|axis (X|Y|RX|RY|Z|RZ) -?[0-9]+)$" <<< "$first")"
# The wake: the controller connects to the host and opens HID itself.
count "the controller woke and opened HID itself" "-eq 1" "^classicpad: woke and opened hid$" "$partner_log"
check "it is connected again" W2 W3 "^1 classic connected - gamepad Test classicpad$"
count "btd took its channels a second time" "-ge 2" "^btd: hid: device 1: gamepad" "$log"
second="$(pad H6 H7 | tail -n +"$(($(wc -l <<< "$first") + 1))")"
count "after the wake, A came again" "-eq 1" "^button A pressed$" "$second"
count "and the right stick" "-ge 1" "^axis RX -32767$" "$second"
check "bt disconnect" D1 D2 "^D1 0$"
count "btd ended its HID" "-ge 1" "^btd: hid: device 1 ended$" "$log"
count "the controller saw HID closed" "-ge 1" "^classicpad: hid closed$" "$partner_log"
if grep -qE "panicked at|KERNEL PANIC|RELIBC PANIC" <<< "$log"; then fail "no panic"; else pass "no panic"; fi
if grep -qE "(^| )[0-2] [0-9a-f]{12} [0-9a-f]{32}" <<< "$log"; then fail "no key in the serial log"; else pass "no key in the serial log"; fi
exit $failed
