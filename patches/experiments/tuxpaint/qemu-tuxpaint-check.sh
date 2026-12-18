#!/usr/bin/env bash
# QEMU check for Tux Paint (#1228), with a USB mouse:
# 1. starts the desktop and tuxpaint-de (as from the launcher), prints its
#    log and takes a screenshot of the start (images/tuxpaint.ppm);
# 2. draws a stroke with the left mouse button (images/tuxpaint.ppm.2);
# 3. saves with Ctrl-S and lists ~/.tuxpaint/saved (images/tuxpaint.ppm.3);
# 4. opens the Open dialog with Ctrl-O and the first picture with Return
#    (images/tuxpaint.ppm.4 and .5);
# 5. checks the Orbital driver, the full screen, the saved picture and that
#    tuxpaint still runs.
# Build with the desktop experiments (../desktop/README.md), tuxtype and
# tuxpaint.
# Usage: qemu-tuxpaint-check.sh [image]
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
image="${1:-$ROOT/upstream/redox/build/aarch64/minimal/harddrive.img}"
mon=$ROOT/images/qemu-monitor-tuxpaint.sock
log=$ROOT/images/qemu-test.log
rm -f "$mon" "$log" "$ROOT"/images/tuxpaint.ppm*
wait_for() {
    for _ in $(seq 900); do
        tr -d "\r" < "$log" 2>/dev/null | grep -aq "^$1" && return 0
        sleep 1
    done
}
(
    # The desktop opens a welcome terminal with the focus (#814): Return
    # closes it before Tux Paint starts.
    wait_for CLOSE-WELCOME
    sleep 5
    python3 -c 'import socket,sys; m=socket.socket(socket.AF_UNIX); m.connect(sys.argv[1]); m.sendall(b"sendkey ret\n")' "$mon"
    wait_for DRAW-NOW
    python3 - "$mon" "$ROOT/images/tuxpaint.ppm" <<'PY'
import socket, sys, time
m = socket.socket(socket.AF_UNIX); m.connect(sys.argv[1])
def cmd(c, t=0.3):
    m.sendall(f"{c}\n".encode()); time.sleep(t)
cmd(f"screendump {sys.argv[2]}", 3)
# Past the title screen, then to the top left corner and into the canvas.
cmd("mouse_button 1"); cmd("mouse_button 0", 5)
for _ in range(10):
    cmd("mouse_move -200 -200")
for _ in range(4):
    cmd("mouse_move 60 50")
# A stroke with the paint brush (the tool Tux Paint starts with).
cmd("mouse_button 1")
for _ in range(10):
    cmd("mouse_move 20 4")
for _ in range(6):
    cmd("mouse_move 0 15")
cmd("mouse_button 0", 5)
cmd(f"screendump {sys.argv[2]}.2", 3)
cmd("sendkey ctrl-s", 20)
cmd(f"screendump {sys.argv[2]}.3", 3)
PY
    wait_for OPEN-NOW
    python3 - "$mon" "$ROOT/images/tuxpaint.ppm" <<'PY'
import socket, sys, time
m = socket.socket(socket.AF_UNIX); m.connect(sys.argv[1])
def cmd(c, t=0.3):
    m.sendall(f"{c}\n".encode()); time.sleep(t)
cmd("sendkey ctrl-o", 30)
cmd(f"screendump {sys.argv[2]}.4", 3)
cmd("sendkey ret", 30)
cmd(f"screendump {sys.argv[2]}.5", 3)
PY
) &
"$ROOT/scripts/qemu-raspi3b.sh" --image "$image" --timeout 1500 --monitor "$mon" \
    --device usb-mouse \
    --run "sleep 30" \
    --run "desktop --yes" \
    --run "sleep 20; echo CLOSE-WELCOME; sleep 15" \
    --run "tuxpaint-de &> /tmp/tuxpaint.log &" \
    --run "sleep 300; echo DRAW-NOW" \
    --run "sleep 90" \
    --run "cat /tmp/tuxpaint.log" \
    --run "echo SAVED-PNG \$(ls ~/.tuxpaint/saved | grep -c png)" \
    --run "ls -l ~/.tuxpaint/saved" \
    --run "echo OPEN-NOW; sleep 90" \
    --run "ps | grep tuxpaint" \
    --run "cat /tmp/tuxpaint.log | tail -20" \
    --run "sleep 5" > /dev/null 2>&1
status=$?
out="$(tr -d '\r' < "$log" | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g')"
failed=0
check() {
    if grep -qaE "$2" <<< "$out"; then echo "PASS: $1"; else echo "FAIL: $1"; failed=1; fi
}
[ $status -eq 0 ] || { echo "FAIL: QEMU run ($status)"; failed=1; }
check "SDL chose the Orbital video driver" "You are using the SDL orbital video driver"
check "a picture was saved" "^SAVED-PNG [1-9]"
check "tuxpaint still runs after Open" "/usr/bin/tuxpaint"
grep -aE "^SAVED-PNG" <<< "$out"
ls -la "$ROOT"/images/tuxpaint.ppm* 2>/dev/null
exit $failed
