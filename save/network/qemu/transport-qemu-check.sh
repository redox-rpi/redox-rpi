#!/usr/bin/env bash
# QEMU check of the adapter seam (#1497 decision 5): btd works with a second
# transport and knows no chip. hci-tcpd connects to partner/partner.py
# (Bumble's chip, its firmware already running) over QEMU's user network and
# serves /scheme/hci1; bcm-hcid keeps /scheme/hci0, off. btd takes the
# adapter that is ready.
#
# Usage: BUMBLE=<source folder of google/bumble> patches/experiments/bluetooth/transport-qemu-check.sh [image]

set -uo pipefail

ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
image="${1:-$ROOT/upstream/redox/build/aarch64/minimal/harddrive.img}"
port="${QEMU_BT_TCP_PORT:-12420}"
: "${BUMBLE:?the source folder of https://github.com/google/bumble}"
export BUMBLE
mkdir -p "$ROOT/images"
it="$ROOT/images/bt-transport.log"
python3 "$(dirname "$0")/partner/partner.py" --port "$port" --running --kinds keyboard,quiet > "$it" 2>&1 &
partner=$!
trap 'kill $partner 2>/dev/null' EXIT
for _ in $(seq 100); do grep -q "^ready" "$it" && break; sleep 0.1; done

"$ROOT/scripts/qemu-raspi3b.sh" --image "$image" --timeout 400 --usb-net \
    --run "echo T1; cat /scheme/hci0/ctl" \
    --run "hci-tcpd 10.0.2.2:$port &" \
    --run "sleep 3; echo T2; ls /scheme | grep '^hci'; cat /scheme/hci1/ctl" \
    --run "echo T3; bt info | grep -e ^version -e ^adapter" \
    --run "echo T4; bt scan 3" \
    --run "echo T5; cat /scheme/bt/status" \
    --run "echo T6; cat /scheme/hci0/ctl; echo T7" > /dev/null 2>&1
status=$?
log="$(tr -d '\r' < "$ROOT/images/qemu-test.log" | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g')"
failed=0
part() { sed -n "/^$1\$/,/^$2\$/p" <<< "$log"; }
check() {
    if grep -qE "$4" <<< "$(part "$2" "$3")"; then echo "PASS: $1"; else echo "FAIL: $1"; part "$2" "$3" | tail -6 | sed 's/^/    /'; failed=1; fi
}
[ $status -eq 0 ] || { echo "FAIL: QEMU run ($status)"; failed=1; }
check "hci0 (bcm-hcid) is there and off" T1 T2 "^ready no$"
check "hci-tcpd takes the next number, hci1" T2 T3 "^hci1$"
check "hci1 is ready, transport tcp" T2 T3 "^transport tcp$"
check "bt info talks to hci1" T3 T4 "^adapter: hci1, tcp, speed -$"
check "the chip behind hci1 answers" T3 T4 "^version: .*firmware build [1-9][0-9]*$"
check "btd scans through hci1" T4 T5 "^scan: [1-9][0-9]* devices$"
check "btd's status names hci1" T5 T6 "^adapter hci1$"
check "btd left hci0 off" T6 T7 "^ready no$"
if grep -q "connected" "$it"; then echo "PASS: Bumble's chip got the connection"; else echo "FAIL: Bumble's chip got the connection"; failed=1; fi
if grep -qE "panicked|KERNEL PANIC" <<< "$log"; then echo "FAIL: a panic"; failed=1; else echo "PASS: no panic"; fi
exit $failed
