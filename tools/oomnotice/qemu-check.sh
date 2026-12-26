#!/usr/bin/env bash
# QEMU check for oomnotice (#791): starts the desktop, runs oomtest twice
# from the serial shell (each in its own ion: --run joins the commands into
# one line, and ion drops the rest of a line after a killed job), takes a screenshot of the notice
# (images/oomnotice.ppm) and prints oomnotice's lines from the desktop log.
# Build with the desktop experiments (../../patches/experiments/desktop/README.md)
# and oom-test. Usage: qemu-check.sh [image]
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
image="${1:-$ROOT/upstream/redox/build/aarch64/minimal/harddrive.img}"
mon=$ROOT/images/qemu-monitor-oomnotice.sock
shot=$ROOT/images/oomnotice.ppm
rm -f "$mon" "$shot"
log=$ROOT/images/qemu-test.log
rm -f "$log"
(
    # The desktop starts for the user logged in on the console (#814).
    for _ in $(seq 400); do
        tr -d "\r" < "$log" 2>/dev/null | grep -aq "^LOGIN-NOW" && break
        sleep 1
    done
    python3 - "$mon" <<'PY'
import socket, sys, time
m = socket.socket(socket.AF_UNIX); m.connect(sys.argv[1])
def keys(names):
    for k in names:
        m.sendall(f"sendkey {k}\n".encode()); time.sleep(0.2)
keys(["r", "o", "o", "t", "ret"]); time.sleep(2)
keys(list("password") + ["ret"]); time.sleep(4)
PY
    for _ in $(seq 400); do
        tr -d "\r" < "$log" 2>/dev/null | grep -aq "^CLOSE-WELCOME" && break
        sleep 1
    done
    sleep 5
    python3 -c 'import socket,sys; m=socket.socket(socket.AF_UNIX); m.connect(sys.argv[1]); m.sendall(b"sendkey ret\n")' "$mon"
    for _ in $(seq 900); do
        [ "$(tr -d '\r' < "$log" 2>/dev/null | grep -ac "^OOM-RC")" -ge 2 ] && break
        sleep 1
    done
    sleep 3
    python3 - "$mon" "$shot" <<'PY'
import socket, sys, time
m = socket.socket(socket.AF_UNIX); m.connect(sys.argv[1])
m.sendall(f"screendump {sys.argv[2]}\n".encode()); time.sleep(3)
PY
) &
"$ROOT/scripts/qemu-raspi3b.sh" --image "$image" --timeout 1200 --monitor "$mon" \
    --run "sleep 25; echo LOGIN-NOW; sleep 15" \
    --run "desktop --yes" \
    --run "sleep 20; echo CLOSE-WELCOME; sleep 15" \
    --run "ps | grep oomnotice" \
    --run "ion -c oomtest; echo OOM-RC \$?" \
    --run "ion -c oomtest; echo OOM-RC \$?" \
    --run "sleep 10" \
    --run "grep oomnotice /tmp/desktop.log" \
    --run "cat /scheme/proc/oom" > /dev/null 2>&1
echo "qemu status $?"
tr -d '\r' < "$log" | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g' |
    grep -aE "oomnotice|OUT OF MEMORY|out of memory|OOM-RC|panic" | tail -30
ls -la "$shot"
