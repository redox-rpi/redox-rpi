#!/usr/bin/env bash
# QEMU check for Sopwith's high score file (Test 1183, PR #1390).
# Sopwith wrote its table with fprintf() and never closed the file; relibc's
# exit() then flushed only stdout and stderr, so hiscores.txt stayed empty.
# Since relibc 0058 exit() flushes every stream, but until then the table
# sits in the buffer: a power cut or a kill after a new high score still
# leaves 0 bytes. With the fclose() the file is complete as soon as the name
# is entered.
#
# 1. seeds hiscores.txt with one entry of -99999 points, so any game counts;
# 2. starts Sopwith, "single player versus computer" (C), flies the plane
#    into the ground until the 5 lives are gone, enters the name ABC;
# 3. reads the file while Sopwith still runs (the check: not empty, has ABC);
# 4. quits Sopwith (Q in the menu), reads the file again, starts Sopwith
#    once more and takes screenshots (images/sopwith-*.ppm).
# Build with the desktop experiments and orbital-apps:
#   scripts/build-image.sh --experiment timesync --experiment rpi-fb \
#     --experiment orbital --experiment orbital-apps --experiment desktop
# Usage: patches/experiments/orbital-apps/qemu-sopwith-hiscore-check.sh [image]
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
image="${1:-$ROOT/upstream/redox/build/aarch64/minimal/harddrive.img}"
mon=$ROOT/images/qemu-monitor-sopwith.sock
log=$ROOT/images/qemu-test.log
rm -f "$mon" "$log" "$ROOT"/images/sopwith-*.ppm
F='/home/root/.local/share/SDL Sopwith/hiscores.txt'
D='/home/root/.local/share/SDL Sopwith'
wait_for() {
    for _ in $(seq 600); do
        tr -d "\r" < "$log" 2>/dev/null | grep -aq "^$1" && return 0
        sleep 1
    done
    return 1
}
(
    # The desktop opens a welcome terminal with the focus: Return closes it.
    wait_for CLOSE-WELCOME
    sleep 5
    python3 -c 'import socket,sys; m=socket.socket(socket.AF_UNIX); m.connect(sys.argv[1]); m.sendall(b"sendkey ret\n")' "$mon"
    wait_for SOP-STARTED
    sleep 20
    python3 - "$mon" "$ROOT/images/sopwith" <<'PY'
import socket, sys, time
m = socket.socket(socket.AF_UNIX); m.connect(sys.argv[1])
def shot(n):
    m.sendall(f"screendump {sys.argv[2]}-{n}.ppm\n".encode()); time.sleep(3)
def keys(names, wait=0.5):
    for k in names:
        m.sendall(f"sendkey {k}\n".encode()); time.sleep(wait)
shot("1-title")
keys(["c"]); time.sleep(8)
shot("2-game")
# Each life: speed up (X), take off, then hold "/" (pull down) until the
# nose points at the ground. A crash costs 50 points; 5 crashes end the
# game. A sixth round is spare: its keys land in the name prompt and the
# backspaces below clear them.
for life in range(6):
    keys(["x"] * 6, 0.3); time.sleep(3)
    m.sendall(b"sendkey slash 1500\n"); time.sleep(8)
    shot(f"3-life{life}")
time.sleep(8)
shot("3-newscore")
keys(["backspace"] * 12, 0.2)
keys(["a", "b", "c", "ret"]); time.sleep(6)
shot("4-after-name")
PY
    wait_for READ-DONE
    python3 - "$mon" "$ROOT/images/sopwith" <<'PY'
import socket, sys, time
m = socket.socket(socket.AF_UNIX); m.connect(sys.argv[1])
m.sendall(f"screendump {sys.argv[2]}-5-menu.ppm\n".encode()); time.sleep(3)
m.sendall(b"sendkey q\n"); time.sleep(3)
PY
    wait_for SOP-AGAIN
    sleep 20
    python3 -c 'import socket,sys,time; m=socket.socket(socket.AF_UNIX); m.connect(sys.argv[1]); m.sendall(("screendump %s-6-again.ppm\n" % sys.argv[2]).encode()); time.sleep(3)' "$mon" "$ROOT/images/sopwith"
) &
"$ROOT/scripts/qemu-raspi3b.sh" --image "$image" --timeout 900 --monitor "$mon" \
    --run "mkdir -p '$D'; echo 'SED -99999 0 0' > '$F'; cat '$F'" \
    --run "desktop --yes" \
    --run "sleep 20; echo CLOSE-WELCOME; sleep 15" \
    --run "sopwith &> /tmp/sop.log &" \
    --run "echo SOP-STARTED; sleep 210" \
    --run "echo SIZE-RUNNING \$(wc -c < '$F'); echo ABC-RUNNING \$(grep -c ABC '$F'); echo READ-DONE" \
    --run "sleep 15; echo SOP-PS \$(ps | grep -c /usr/bin/sopwith)" \
    --run "echo SIZE-AFTER-EXIT \$(wc -c < '$F'); cat '$F'" \
    --run "sopwith &> /tmp/sop2.log &" \
    --run "echo SOP-AGAIN; sleep 40" \
    --run "cat /tmp/sop.log /tmp/sop2.log" > /dev/null 2>&1
status=$?
out="$(tr -d '\r' < "$log" | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g')"
failed=0
check() {
    if grep -qaE "$2" <<< "$out"; then echo "PASS: $1"; else echo "FAIL: $1"; failed=1; fi
}
[ $status -eq 0 ] || { echo "FAIL: QEMU run ($status)"; failed=1; }
check "seeded table" "^SED -99999 0 0$"
check "Sopwith opened a window" "Initializing orbital window"
# The table is on disk as soon as the name is entered, before Sopwith ends.
check "file written while Sopwith runs" "^SIZE-RUNNING [1-9][0-9]*$"
check "the new score is in it while Sopwith runs" "^ABC-RUNNING [1-9]"
check "the new score is kept after the quit" "^ABC +-?[0-9]+ "
check "Sopwith quit from its menu" "^SOP-PS 0$"
check "file not empty after the quit" "^SIZE-AFTER-EXIT [1-9][0-9]*$"
grep -aE "^SIZE-(RUNNING|AFTER-EXIT) " <<< "$out"
ls -la "$ROOT"/images/sopwith-*.ppm 2>/dev/null
exit $failed
