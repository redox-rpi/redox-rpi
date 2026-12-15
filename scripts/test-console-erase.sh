#!/usr/bin/env bash
# Check that Backspace on the console erases a whole UTF-8 character, not
# one byte (#962), in QEMU: KEYMAP=de, type into `cat > file` on QEMU's USB
# keyboard (canonical mode, so ptyd does the line editing), then show the
# file's bytes on the serial console. Any image since base 0216.
# Uses no network port, so it can run while other QEMU tests use port 12323.
#
# Usage (on the build host):
#   scripts/test-console-erase.sh [image]

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
image="${1:-$ROOT/upstream/redox/build/aarch64/minimal/harddrive.img}"
socket="$ROOT/images/qemu-erase-monitor.sock"
log="$ROOT/images/qemu-test.log"
out="$ROOT/images/qemu-erase.out"
mkdir -p "$ROOT/images"
rm -f "$socket" "$log"

# The serial console only waits while the USB keyboard types, then shows the
# file's bytes in hex.
"$ROOT/scripts/qemu-raspi3b.sh" --monitor "$socket" --image "$image" --timeout 600 \
    --append "KEYMAP=de" \
    --run "sleep 150" --run "od -An -tx1 /home/root/erase.txt" \
    < /dev/null > "$out" 2>&1 &
qemu=$!
trap 'kill $qemu 2>/dev/null || true' EXIT

# Same waits as scripts/test-keymap.sh: rootfs services up, then the
# framebuffer getty.
for _ in $(seq 300); do
    grep -aq "sleep 150" "$log" 2>/dev/null && grep -aq "devshd" "$log" && break
    sleep 2
done
sleep 30

# QEMU key names, i.e. the keys of a US keyboard.
sendkeys() {
    python3 - "$socket" "$@" <<'PYEOF'
import socket, sys, time
mon = socket.socket(socket.AF_UNIX)
mon.connect(sys.argv[1])
for key in sys.argv[2:]:
    mon.sendall(f"sendkey {key}\n".encode())
    time.sleep(0.15)
time.sleep(1)
PYEOF
}

sendkeys r o o t ret
sleep 2
sendkeys p a s s w o r d ret
sleep 4
# cat > /home/root/erase.txt
sendkeys c a t spc shift-less spc shift-7 h o m e shift-7 r o o t shift-7 e r a s e dot t x t ret
sleep 1
# line 1: ö (2 bytes), Backspace, a; line 2: € (3 bytes), Backspace, b;
# line 3: x ö ö, Backspace, y (only the last ö goes; on the German layout
# the US z key types y); then Ctrl-D
sendkeys semicolon backspace a ret alt_r-e backspace b ret x semicolon semicolon backspace z ret ctrl-d
sleep 2
# What the screen shows, for a failure.
python3 - "$socket" "$ROOT/images/qemu-erase.ppm" <<'PYEOF'
import socket, sys, time
mon = socket.socket(socket.AF_UNIX)
mon.connect(sys.argv[1])
mon.sendall(f"screendump {sys.argv[2]}\n".encode())
time.sleep(2)
PYEOF

wait $qemu || { cat "$out"; echo "FAIL: QEMU run, see $log"; exit 1; }
# a \n b \n x ö y \n
expected="61 0a 62 0a 78 c3 b6 79 0a"
got=$(sed -e "s/\x1b\[[0-9;?]*[a-zA-Z]//g; s/\x1b\][^\a]*\a//g" "$log" | tr '\r' '\n' \
    | grep -aE '^ *([0-9a-f]{2} )*[0-9a-f]{2} *$' | tail -1 | sed 's/^ *//; s/ *$//' || true)
if [ "$got" = "$expected" ]; then
    echo "PASS: Backspace erased whole characters ($got)"
else
    echo "FAIL: expected bytes $expected, od printed: ${got:-nothing}, see $log, screen $ROOT/images/qemu-erase.ppm"
    exit 1
fi
