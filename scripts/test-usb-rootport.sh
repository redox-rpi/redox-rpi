#!/usr/bin/env bash
# Check unplug and replug on the USB root port in QEMU (#798). On the Zero
# 2 W the USB socket is the controller's root port, so a keyboard with a
# built-in hub sits right on it; on the 3B+ the onboard hub is always there.
#
# QEMU's dwc2 has one port and puts its own hub there for any device that is
# not a hub, so the device on the root port here is an explicit usb-hub with
# a keyboard and a mouse behind it. The test unplugs that hub through QEMU's
# monitor and plugs a new one in, a few times, the later ones 0.2 s apart.
#
# Pass: every unplug is seen as a root port removal (keyboard and mouse
# removed), every replug finds both again, and no "controller stuck" line
# comes: an unplug is not a reason to restart the controller.
#
# Needs an image built with scripts/build-image.sh.
#
# Usage:
#   scripts/test-usb-rootport.sh [image] [cycles]

set -uo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
image="${1:-$ROOT/upstream/redox/build/aarch64/minimal/harddrive.img}"
cycles="${2:-5}"
socket="$ROOT/images/qemu-monitor.sock"
log="$ROOT/images/qemu-test.log"
failed=0

# Send monitor commands; prints their output.
monitor() {
    python3 - "$socket" "$@" <<'PYEOF'
import socket, sys
mon = socket.socket(socket.AF_UNIX)
mon.connect(sys.argv[1])
mon.settimeout(5)
def until_prompt():
    data = b""
    while not data.endswith(b"(qemu) "):
        chunk = mon.recv(4096)
        if not chunk:
            break
        data += chunk
    return data.decode(errors="replace")
until_prompt()
for cmd in sys.argv[2:]:
    mon.sendall(cmd.encode() + b"\n")
    out = until_prompt().replace("\r", "")
    print("\n".join(l for l in out.split("\n")[1:] if not l.startswith("(qemu)")))
PYEOF
}

count() {
    tr -d '\r' < "$log" 2>/dev/null | grep -acE "$1"
}

# Wait up to $2 seconds until the log has $3 lines matching $1; says how
# long it took.
wait_for() {
    local i
    for i in $(seq $(($2 * 10))); do
        if [ "$(count "$1")" -ge "$3" ]; then
            echo "  after $((i * 100)) ms: $1"
            return 0
        fi
        sleep 0.1
    done
    return 1
}

check() {
    if "${@:2}"; then
        echo "PASS: $1"
    else
        echo "FAIL: $1"
        failed=1
    fi
}

rm -f "$socket" "$log"
timeout 1500 "$ROOT/scripts/qemu-raspi3b.sh" --test --timeout 1480 --expect NEVER-MATCHES \
    --device usb-hub,id=root0,port=1 --monitor "$socket" --image "$image" \
    < /dev/null > "$ROOT/images/qemu-rootport.out" 2>&1 &
qemu=$!
trap 'kill $qemu 2>/dev/null; wait $qemu 2>/dev/null' EXIT
for _ in $(seq 60); do
    [ -f "$log" ] && [ -S "$socket" ] && break
    sleep 1
done

if ! wait_for "dwc2d: keyboard at address" 600 1 || ! wait_for "login:" 600 1; then
    echo "FAIL: no login prompt with the keyboard on a hub on the root port"
    exit 1
fi
sleep 5
stuck_before=$(count "dwc2d: controller stuck")
removed=0 keyboards=1 mice=0
hub=root0
for c in $(seq 1 "$cycles"); do
    gap=2
    [ "$c" -gt 2 ] && gap=0.2
    echo "== cycle $c: unplug the hub on the root port, plug a new one in after $gap s"
    monitor "device_del $hub" > /dev/null
    removed=$((removed + 1))
    check "cycle $c: root port removal seen" wait_for "dwc2d: device on root port removed" 5 $removed
    check "cycle $c: keyboard removed" wait_for "dwc2d: keyboard removed" 5 $keyboards
    [ "$mice" -eq 0 ] || check "cycle $c: mouse removed" wait_for "dwc2d: mouse removed" 5 $mice
    sleep "$gap"
    hub=root$c
    monitor "device_add usb-hub,id=$hub,port=1" \
        "device_add usb-kbd,id=kbd$c,bus=usb-bus.0,port=1.1" \
        "device_add usb-mouse,id=mouse$c,bus=usb-bus.0,port=1.2" > /dev/null
    keyboards=$((keyboards + 1)) mice=$((mice + 1))
    check "cycle $c: keyboard found again" wait_for "dwc2d: keyboard at address" 15 $keyboards
    check "cycle $c: mouse found again" wait_for "dwc2d: mouse at address" 15 $mice
    sleep 3
done
check "no controller restart for an unplug" test "$(count "dwc2d: controller stuck")" -eq "$stuck_before"
check "no panic" bash -c "! tr -d '\r' < '$log' | grep -aqE 'KERNEL PANIC|UNHANDLED EXCEPTION|panicked'"
check "QEMU still runs" kill -0 $qemu
echo "== dwc2d after boot"
tr -d '\r' < "$log" | grep -a "dwc2d" | sed -n '/devices ready/,$p' \
    | grep -avE "interface|endpoint|HID country|polls on channel" | cut -c1-200
[ "$failed" -eq 0 ] && echo "PASS: all" || echo "FAIL: see above"
exit "$failed"
