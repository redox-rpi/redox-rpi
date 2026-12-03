#!/usr/bin/env bash
# QEMU check for Ri-li (#528): starts the desktop, then Ri_li; prints its
# log, whether it runs and the audio counter before, 25 s and 55 s after
# the start (it keeps rising while the menu music plays, #533), and takes two
# screenshots (images/rili.ppm, images/rili.ppm.2: the loading screen and
# the language menu). Build with the desktop experiments (see
# ../desktop/README.md). Usage: qemu-rili-check.sh [image]
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
image="${1:-$ROOT/upstream/redox/build/aarch64/minimal/harddrive.img}"
mon=$ROOT/images/qemu-monitor-rili.sock
rm -f "$mon"
H=/scheme/audiohw
log=$ROOT/images/qemu-test.log
rm -f "$log"
(
    # Since #814 the desktop starts for the user logged in on the console:
    # log in as root there first, then close the desktop's welcome terminal.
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
    for _ in $(seq 400); do [ "$(tr -d '\r' < "$log" 2>/dev/null | grep -ac "^loud_chunks")" -ge 2 ] && break; sleep 1; done
    python3 - "$mon" "$ROOT/images/rili.ppm" <<'PY'
import socket, sys, time
m = socket.socket(socket.AF_UNIX); m.connect(sys.argv[1])
m.sendall(f"screendump {sys.argv[2]}\n".encode()); time.sleep(50)
m.sendall(f"screendump {sys.argv[2]}.2\n".encode()); time.sleep(3)
PY
) &
"$ROOT/scripts/qemu-raspi3b.sh" --image "$image" --timeout 900 --monitor "$mon" \
    --run "sleep 25; echo LOGIN-NOW; sleep 15" \
    --run "desktop --yes" \
    --run "sleep 20; echo CLOSE-WELCOME; sleep 10" \
    --run "grep loud_chunks $H/stats" \
    --run "Ri_li &> /tmp/rili.log &" \
    --run "sleep 25" \
    --run "cat /tmp/rili.log" \
    --run "ps | grep -i ri_li" \
    --run "grep -E '^(chunks|loud_chunks|mode|output)' $H/stats" \
    --run "sleep 30" \
    --run "grep -E '^(chunks|loud_chunks)' $H/stats" \
    --run "sleep 60" > /dev/null 2>&1
echo "qemu status $?"
tr -d '\r' < "$ROOT/images/qemu-test.log" | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g' | grep -aiE -A3 "rili|ri_li|loud_chunks|orbital window|audio driver|Impossible|error" | grep -v "^--" | tail -40
ls -la "$ROOT/images/rili.ppm"
