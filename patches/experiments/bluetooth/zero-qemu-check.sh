#!/usr/bin/env bash
# QEMU check for the Pi Zero 2 W's Bluetooth chip (#1329): fake-hci.py
# answers Read Local Version as the Zero's CYW43436 (subversion 410c), so
# `bt up` and btd must load BCM43430B0.hcd and come up with it. QEMU's board
# is a 3B, so the Zero's power lines (GPIO 41 and 42) are not touched here;
# the lab Zero checks them.
#
# Usage: patches/experiments/bluetooth/zero-qemu-check.sh [image]

set -uo pipefail

ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
image="${1:-$ROOT/upstream/redox/build/aarch64/minimal/harddrive.img}"
port="${QEMU_BT_PORT:-12399}"
hci_log="$ROOT/images/fake-hci.log"
mkdir -p "$ROOT/images"
rm -f "$hci_log"
FAKE_SUBVERSION=410c python3 "$(dirname "$0")/fake-hci.py" "$port" "$hci_log" &
fake=$!
trap 'kill $fake 2>/dev/null' EXIT
for _ in $(seq 50); do
    grep -q "^listening" "$hci_log" 2>/dev/null && break
    sleep 0.1
done

"$ROOT/scripts/qemu-raspi3b.sh" --image "$image" --timeout 300 \
    --mini-uart "tcp:127.0.0.1:$port" \
    --run "echo Z0 \$(wc -c < /usr/lib/firmware/brcm/BCM43430B0.hcd)" \
    --run "echo Z1; bt up; echo Z1 \$?" \
    --run "echo Z2; bt scan 2; echo Z2 \$?" \
    --run "echo Z3; cat /scheme/bt/status" > /dev/null 2>&1
status=$?
log="$(tr -d '\r' < "$ROOT/images/qemu-test.log" | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g')"
failed=0
check() {
    if grep -qE "$2" <<< "$log"; then echo "PASS: $1"; else echo "FAIL: $1"; failed=1; fi
}
[ $status -eq 0 ] || { echo "FAIL: QEMU run ($status)"; failed=1; }
check "the image has the Zero's firmware file, 44376 bytes" "^Z0 44376$"
check "ROM version: the CYW43436's subversion" "^version: .*subversion 410c, firmware build 0$"
records=$(grep -oE "^firmware: /usr/lib/firmware/brcm/BCM43430B0\.hcd, [0-9]+ records" <<< "$log" | head -1 | grep -oE "[0-9]+ records" | cut -d' ' -f1)
if [ -n "$records" ]; then echo "PASS: bt up loads BCM43430B0.hcd ($records records)"; else echo "FAIL: bt up loads BCM43430B0.hcd"; failed=1; fi
if [ -n "$records" ] && grep -q "^launch after $records records$" "$hci_log"; then echo "PASS: the fake chip saw the whole file"; else echo "FAIL: the fake chip saw the whole file"; failed=1; fi
check "firmware build after loading" "firmware build 344$"
check "bt up succeeds" "^Z1 0$"
check "a scan works with it" "^Z2 0$"
check "btd's chip is on with its firmware" "^firmware 344$"
if grep -qE "^firmware: .*BCM4345C" <<< "$log"; then echo "FAIL: no other chip's file is loaded"; failed=1; else echo "PASS: no other chip's file is loaded"; fi
check "the run reached the end" "^Z3$"
if grep -qE "panicked at|KERNEL PANIC|RELIBC PANIC" <<< "$log"; then echo "FAIL: no panic"; failed=1; else echo "PASS: no panic"; fi
exit $failed
