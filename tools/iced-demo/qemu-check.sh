#!/usr/bin/env bash
# QEMU check for iced-demo (#1180): starts the desktop, then iced-demo from
# the serial shell; types "hello" and Enter (the text field has the focus
# from the start), clicks "+" twice when PLUS_X/PLUS_Y are set (screen
# pixels, 640x480), takes screenshots (images/iced-demo.ppm after the
# start, images/iced-demo-input.ppm after the input) and prints the app's
# lines, its CPU time and the desktop log's errors.
# ICED_ENV is put in front of the command, e.g. ICED_ENV="env ICED_BACKEND=tiny-skia"
# for an image built with the wgpu feature as well.
# Build with the desktop experiments, iced-demo and pointer-bench.
# Usage: qemu-check.sh [image]
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
image="${1:-$ROOT/upstream/redox/build/aarch64/minimal/harddrive.img}"
mon=$ROOT/images/qemu-monitor-iced.sock
shot=$ROOT/images/iced-demo.ppm
rm -f "$mon" "$shot" "${shot%.ppm}-input.ppm"
log=$ROOT/images/qemu-test.log
rm -f "$log"
ICED_ENV="${ICED_ENV:-}"
click=""
if [ -n "${PLUS_X:-}" ] && [ -n "${PLUS_Y:-}" ]; then
    click="pointer-bench 0.3 --screen 640 480 --drag $PLUS_X $PLUS_Y --radius 0; sleep 1; pointer-bench 0.3 --screen 640 480 --drag $PLUS_X $PLUS_Y --radius 0; sleep 2"
else
    click="echo no click"
fi
wait_for() {
    for _ in $(seq 600); do
        tr -d "\r" < "$log" 2>/dev/null | grep -aq "^$1" && return
        sleep 1
    done
}
dump() {
    python3 - "$mon" "$1" <<'PY'
import socket, sys, time
m = socket.socket(socket.AF_UNIX); m.connect(sys.argv[1])
m.sendall(f"screendump {sys.argv[2]}\n".encode()); time.sleep(3)
PY
}
(
    # The desktop starts for the user logged in on the console (#814).
    wait_for LOGIN-NOW
    python3 - "$mon" <<'PY'
import socket, sys, time
m = socket.socket(socket.AF_UNIX); m.connect(sys.argv[1])
def keys(names):
    for k in names:
        m.sendall(f"sendkey {k}\n".encode()); time.sleep(0.2)
keys(["r", "o", "o", "t", "ret"]); time.sleep(2)
keys(list("password") + ["ret"]); time.sleep(4)
PY
    wait_for CLOSE-WELCOME
    sleep 5
    python3 -c 'import socket,sys; m=socket.socket(socket.AF_UNIX); m.connect(sys.argv[1]); m.sendall(b"sendkey ret\n")' "$mon"
    wait_for SHOT-START
    dump "$shot"
    wait_for SHOT-INPUT
    dump "${shot%.ppm}-input.ppm"
) &
"$ROOT/scripts/qemu-raspi3b.sh" --image "$image" --timeout 1200 --monitor "$mon" \
    --run "sleep 25; echo LOGIN-NOW; sleep 15" \
    --run "desktop --yes" \
    --run "sleep 20; echo CLOSE-WELCOME; sleep 15" \
    --run "$ICED_ENV iced-demo > /tmp/iced.log ^> /tmp/iced.err &" \
    --run "sleep 30; echo SHOT-START; sleep 6" \
    --run "pointer-bench --type hello; pointer-bench --keys enter; sleep 2" \
    --run "$click" \
    --run "echo SHOT-INPUT; sleep 6" \
    --run "ps | grep -e iced-demo -e orbital" \
    --run "sleep 10; ps | grep iced-demo" \
    --run "cat /tmp/iced.log; tail -20 /tmp/iced.err" \
    --run "grep -a -i -e error -e panic /tmp/desktop.log | tail -5" > /dev/null 2>&1
echo "qemu status $?"
tr -d '\r' < "$log" | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g; s/\x1b\][^\x07]*\x07//g' |
    grep -aE "iced-demo|iced|wgpu|tiny|softbuffer|panic|ERROR" | grep -v "^root" | tail -40
ls -la "$shot" "${shot%.ppm}-input.ppm"
