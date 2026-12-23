#!/usr/bin/env bash
# QEMU check for testchat (#1373): boots the image with USB networking and runs
# `testchat --console` on the serial shell against the host daemon
# (scripts/testchat.py). It checks that a step reaches the Pi and that the
# answers come back, each with a Pi and a host timestamp. This exercises the
# real cross-compiled binary end to end; the window and the Ja/Nein/jetzt
# buttons are checked on a desktop image and on the Pi in a person test.
#
# Build the image with --experiment testchat. Usage: qemu-check.sh [image]
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
image="${1:-$ROOT/upstream/redox/build/aarch64/minimal/harddrive.img}"
# Free ports, so a parallel QEMU in another clone does not clash. The guest
# reaches the daemon at 10.0.2.2:<port> over user networking without a host
# forward; --usb-net still adds devshd/sshd forwards, so give those free ports.
free_port() { python3 -c 'import socket;s=socket.socket();s.bind(("127.0.0.1",0));print(s.getsockname()[1]);s.close()'; }
port="${TESTCHAT_PORT:-$(free_port)}"
export DEVSH_PORT="$(free_port)" SSH_PORT="$(free_port)"
ctrl="$ROOT/images/testchat-check.sock"
log="$ROOT/images/testchat-chat.jsonl"
rm -f "$ctrl" "$log"

# The daemon, with two steps queued; the Pi gets them replayed on connect.
python3 "$ROOT/scripts/testchat.py" --control "$ctrl" serve --port "$port" --log "$log" &
daemon=$!
trap 'kill "$daemon" 2>/dev/null' EXIT
for _ in $(seq 50); do [ -S "$ctrl" ] && break; sleep 0.1; done
python3 "$ROOT/scripts/testchat.py" --control "$ctrl" send "Step 1: type Ja and press Enter"
python3 "$ROOT/scripts/testchat.py" --control "$ctrl" send "Step 2: type jetzt and press Enter"

# Boot; on the serial shell, feed two answers to testchat --console. The guest
# reaches the host at 10.0.2.2 over QEMU user networking (--usb-net). The
# connect retries for a while, so a slow DHCP only makes it slower.
"$ROOT/scripts/qemu-raspi3b.sh" --image "$image" --usb-net --timeout 400 \
    --run 'printf "Ja\njetzt\n" | testchat --console 10.0.2.2 '"$port"'; echo TC-DONE $?' \
    > "$ROOT/images/testchat-qemu.log" 2>&1
echo "qemu status $?"

# The answers reach the daemon over TCP; give them a moment, then check.
python3 - "$ctrl" <<'PY'
import json, socket, sys, time

ctrl = sys.argv[1]


def history():
    s = socket.socket(socket.AF_UNIX)
    s.connect(ctrl)
    s.sendall(b'{"cmd":"history"}\n')
    buf = b""
    while b"\n" not in buf:
        buf += s.recv(65536)
    s.close()
    return json.loads(buf.split(b"\n", 1)[0])["log"]


answers = []
for _ in range(50):
    answers = [e for e in history() if e["dir"] == "pi"]
    if len(answers) >= 2:
        break
    time.sleep(0.2)

ok = True


def check(cond, msg):
    global ok
    print(("PASS " if cond else "FAIL ") + msg)
    ok = ok and cond


texts = [a["text"] for a in answers]
check(texts[:2] == ["Ja", "jetzt"], f"both answers came back in order: {texts}")
check(all(isinstance(a.get("ts_pi"), (int, float)) for a in answers[:2]),
      "each answer has a Pi timestamp")
check(all(isinstance(a.get("ts_host"), (int, float)) for a in answers[:2]),
      "each answer has a host timestamp")
steps = [e["text"] for e in history() if e["dir"] == "host"]
check(any("Step 1" in s for s in steps), "the step was recorded on the host")
print("ALL PASS" if ok else "SOME FAIL")
sys.exit(0 if ok else 1)
PY
