#!/usr/bin/env bash
# QEMU check for egui-demo (#1217), on Mesa's software renderer: starts the
# desktop and egui-demo, types "hello", clicks the button and the slider,
# then runs the bench. Screenshots:
# images/egui-demo.ppm after the start, images/egui-demo-input.ppm after the
# input. Prints the program's lines.
# Build with the experiments in patches/experiments/egui-demo/README.md.
# Usage: qemu-check.sh [image]
set -uo pipefail
ROOT="${ROOT:-$(cd "$(dirname "$0")/../.." && pwd)}"
image="${1:-$ROOT/upstream/redox/build/aarch64/minimal/harddrive.img}"
mon=$ROOT/images/qemu-monitor-egui.sock
shot=$ROOT/images/egui-demo.ppm
log=$ROOT/images/qemu-test.log
rm -f "$mon" "$shot" "${shot%.ppm}-input.ppm" "$log"
# Screen pixels: the window opens at 112,88 on the 640x480 screen.
click() { echo "pointer-bench 0.3 --screen 640 480 --drag $1 $2 --radius 0; sleep 3"; }
wait_for() {
    for _ in $(seq 600); do
        [ -f "$log" ] && tr -d "\r" < "$log" | grep -aq "^$1" && return
        sleep 1
    done
}
monitor() {
    python3 - "$mon" "$@" <<'PY'
import socket, sys, time
m = socket.socket(socket.AF_UNIX); m.connect(sys.argv[1])
for line in sys.argv[2:]:
    m.sendall((line + "\n").encode()); time.sleep(0.2)
time.sleep(3)
PY
}
(
    # The desktop starts for the user logged in on the console (#814).
    wait_for LOGIN-NOW
    monitor "sendkey r" "sendkey o" "sendkey o" "sendkey t" "sendkey ret"
    monitor "sendkey p" "sendkey a" "sendkey s" "sendkey s" "sendkey w" \
        "sendkey o" "sendkey r" "sendkey d" "sendkey ret"
    wait_for CLOSE-WELCOME
    sleep 5
    monitor "sendkey ret"
    wait_for SHOT-START
    monitor "screendump $shot"
    wait_for SHOT-INPUT
    monitor "screendump ${shot%.ppm}-input.ppm"
) &
"$ROOT/scripts/qemu-raspi3b.sh" --image "$image" --timeout 1500 --monitor "$mon" \
    --run "sleep 25; echo LOGIN-NOW; sleep 15" \
    --run "desktop --yes" \
    --run "sleep 20; echo CLOSE-WELCOME; sleep 15" \
    --run "egui-demo 480x320 > /tmp/egui.log ^> /tmp/egui.err &" \
    --run "sleep 30; echo SHOT-START; sleep 6" \
    --run "pointer-bench --type hello; sleep 2" \
    --run "$(click 147 159)" \
    --run "$(click 200 202)" \
    --run "echo SHOT-INPUT; sleep 6" \
    --run "ps | grep egui-demo; sleep 10; ps | grep egui-demo" \
    --run "cat /tmp/egui.log; tail -20 /tmp/egui.err" \
    --run "kill \$(pidof egui-demo); sleep 2" \
    --run "egui-demo --bench 640x480 1280x720; echo RC \$?" \
    --run "grep -a -i -e error -e panic /tmp/desktop.log | tail -5" > /dev/null 2>&1
echo "qemu status $?"
tr '\r' '\n' < "$log" | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g; s/\x1b\][^\x07]*\x07//g' |
    grep -av "^root:" | grep -aE "^egui-demo|^RC |panic|UNHANDLED|ERROR|bin/egui-demo *$" | tail -40
ls -la "$shot" "${shot%.ppm}-input.ppm"
