#!/usr/bin/env bash
# QEMU GUI screendump check for testchat (#1373): boots a desktop image, starts
# the desktop, launches the testchat window against the host daemon, sends two
# steps, and captures a screenshot of the window. It confirms the window opens
# and connects (the daemon logs the Pi's hello) and leaves a screenshot to look
# at; the Ja / Nein / jetzt buttons and typing are confirmed in the person test.
#
# Build the image with --experiment orbital --experiment desktop --experiment
# testchat. Usage: qemu-check-desktop.sh [image]
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
image="${1:-$ROOT/upstream/redox/build/aarch64/minimal/harddrive.img}"
free_port() { python3 -c 'import socket;s=socket.socket();s.bind(("127.0.0.1",0));print(s.getsockname()[1]);s.close()'; }
port="${TESTCHAT_PORT:-$(free_port)}"
export DEVSH_PORT="$(free_port)" SSH_PORT="$(free_port)"
ctrl="$ROOT/images/testchat-desk.sock"
dlog="$ROOT/images/testchat-desk-daemon.log"
mon="$ROOT/images/testchat-desk-monitor.sock"
shot="$ROOT/images/testchat-desktop.ppm"
png="$ROOT/images/testchat-desktop.png"
qlog="$ROOT/images/qemu-test.log"
rm -f "$ctrl" "$dlog" "$mon" "$shot" "$png"

python3 "$ROOT/scripts/testchat.py" --control "$ctrl" serve --port "$port" --log \
    "$ROOT/images/testchat-desk-chat.jsonl" > "$dlog" 2>&1 &
daemon=$!
trap 'kill "$daemon" 2>/dev/null' EXIT
for _ in $(seq 50); do [ -S "$ctrl" ] && break; sleep 0.1; done
python3 "$ROOT/scripts/testchat.py" --control "$ctrl" send "Person test: tap Ja, Nein or jetzt"
python3 "$ROOT/scripts/testchat.py" --control "$ctrl" send "This window is the test chat"

# Coordinator: once testchat has launched and Orbital has had time to draw it,
# close a welcome window if one is up and take a screenshot.
(
    for _ in $(seq 900); do
        tr -d '\r' < "$qlog" 2>/dev/null | grep -aq '^TC-LAUNCHED' && break
        sleep 1
    done
    sleep 25
    python3 - "$mon" "$shot" <<'PY'
import socket, sys, time
m = socket.socket(socket.AF_UNIX); m.connect(sys.argv[1]); time.sleep(0.2)
# A welcome window may be in front; Enter closes it, then the testchat window
# is frontmost. Harmless if there is none.
m.sendall(b"sendkey ret\n"); time.sleep(2)
m.sendall(f"screendump {sys.argv[2]}\n".encode()); time.sleep(3)
PY
) &

# Orbital is a system scheme, so testchat run from the serial shell opens a
# window on the desktop. --usb-net gives the guest the host at 10.0.2.2.
"$ROOT/scripts/qemu-raspi3b.sh" --image "$image" --usb-net --timeout 1200 --monitor "$mon" \
    --run "sleep 20; desktop --yes" \
    --run "sleep 30; echo DESKTOP-UP" \
    --run "testchat 10.0.2.2 $port & echo TC-LAUNCHED" \
    --run "sleep 40" > /dev/null 2>&1
echo "qemu status $?"

[ -f "$shot" ] && command -v ffmpeg >/dev/null && ffmpeg -loglevel error -y -i "$shot" "$png" 2>/dev/null
echo "=== daemon log ==="; cat "$dlog" 2>/dev/null
echo "=== screenshot ==="; ls -la "$shot" "$png" 2>/dev/null

ok=1
grep -aq "Pi says hello" "$dlog" 2>/dev/null && echo "PASS the testchat window connected (hello seen)" || { echo "FAIL no hello: the window did not connect"; ok=0; }
[ -s "$shot" ] && echo "PASS a screenshot was captured" || { echo "FAIL no screenshot"; ok=0; }
[ "$ok" = 1 ] && echo "ALL PASS" || echo "SOME FAIL"
exit $(( ok == 1 ? 0 : 1 ))
