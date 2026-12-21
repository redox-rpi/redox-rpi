#!/usr/bin/env bash
# Check USB sticks in dwc2d (base 0265, #25) in QEMU: plug a stick in
# through QEMU's monitor after boot, read its first block through the disk
# scheme, copy it to block 2048, check the copy in the image on the host,
# unplug the stick, and plug it in again. Then a second stick next to it, a
# long read with the network and the keyboard in use, unplugging during a
# read, and a controller restart (#835) with a stick plugged in.
#
# Works with any image. devshd port 12323, or STORAGE_PORT=<port>.
#
# Usage:
#   scripts/test-usb-storage.sh [image]

set -uo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
image="${1:-$ROOT/upstream/redox/build/aarch64/minimal/harddrive.img}"
socket="$ROOT/images/qemu-monitor-storage.sock"
log="$ROOT/images/qemu-usb-storage.log"
stick="$ROOT/images/usb-stick-test.img"
big="$ROOT/images/usb-stick-test2.img"
port=${STORAGE_PORT:-12323}
marker="REDOX-RPI-USB-STICK-TEST-$$"
failed=0

devsh() {
    python3 "$ROOT/scripts/devsh.py" 127.0.0.1 "$port" "$@" 2>/dev/null
}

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
    print(until_prompt().replace("\r", "").split("\n", 1)[-1])
PYEOF
}

wait_log() {
    local _
    for _ in $(seq "$2"); do
        tr -d '\r' < "$log" | grep -aqE "$1" && return 0
        sleep 1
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

# A 16 MiB stick with the marker at the start of block 0.
rm -f "$stick"
truncate -s 16M "$stick"
printf '%s' "$marker" | dd of="$stick" conv=notrunc status=none

rm -f "$socket" "$log"
DEVSH_PORT=$port timeout 600 "$ROOT/scripts/qemu-raspi3b.sh" --usb-net --monitor "$socket" \
    --image "$image" < /dev/null > "$log" 2>&1 &
qemu=$!
trap 'kill $qemu 2>/dev/null; sleep 1; pkill -P $qemu 2>/dev/null' EXIT

for _ in $(seq 60); do
    devsh "echo ready" | grep -q ready && break
    sleep 3
done

monitor "drive_add 0 if=none,id=stick,file=$stick,format=raw" \
    "device_add usb-storage,drive=stick,id=stick0" > /dev/null
check "stick found" wait_log "dwc2d: mass storage /scheme/disk\.usb-dwc2" 30
scheme=$(tr -d '\r' < "$log" | grep -aoE "/scheme/disk\.usb-dwc2\+[0-9.]+-scsi" | head -1)
echo "      $scheme"
tr -d '\r' < "$log" | grep -aE "dwc2d: mass storage" | sed 's/^/      /'

# devsh output is a terminal's: escape sequences around the lines, and a
# raw block's NUL bytes would go through it too, so only look at the start.
check "scheme lists the whole disk" bash -c "python3 '$ROOT/scripts/devsh.py' 127.0.0.1 $port 'ls -l $scheme/' 2>/dev/null | grep -aqE ' 16777216 .* 0\b'"
check "first block read" bash -c "python3 '$ROOT/scripts/devsh.py' 127.0.0.1 $port 'dd if=$scheme/0 bs=512 count=1 | head -c ${#marker}' 2>/dev/null | grep -aq '$marker'"
# The disk scheme opens a disk once for writing at a time, so the copy goes
# through a file.
devsh "dd if=$scheme/0 of=/tmp/block0 bs=512 count=1; dd if=/tmp/block0 of=$scheme/0 bs=512 seek=2048 conv=notrunc" > /dev/null
sleep 1

monitor "device_del stick0" > /dev/null
check "stick removed" wait_log "dwc2d: mass storage /scheme/.* removed" 10
check "disk gone" bash -c "! python3 '$ROOT/scripts/devsh.py' 127.0.0.1 $port 'ls -l $scheme/' 2>/dev/null | grep -aqE ' 16777216 .* 0\b'"

# QEMU writes through to the image file.
check "block 2048 written" bash -c "dd if='$stick' bs=512 skip=2048 count=1 status=none | grep -aq '$marker'"

# The same port (QEMU's hub is on root port 1) again: the scheme gets the
# same name, which needs the old one gone from the namespace.
monitor "drive_add 0 if=none,id=stick2,file=$stick,format=raw" \
    "device_add usb-storage,drive=stick2,id=stick1,port=1.3" > /dev/null
check "stick found again" bash -c "for _ in \$(seq 30); do [ \$(tr -d '\r' < '$log' | grep -acE 'dwc2d: mass storage /scheme/.*blocks') -ge 2 ] && exit 0; sleep 1; done; exit 1"
check "same scheme name" bash -c "[ \$(tr -d '\r' < '$log' | grep -ac 'dwc2d: mass storage $scheme:') -ge 2 ]"
check "block 2048 read after plugging in again" bash -c "python3 '$ROOT/scripts/devsh.py' 127.0.0.1 $port 'dd if=$scheme/0 bs=512 skip=2048 count=1 | head -c ${#marker}' 2>/dev/null | grep -aq '$marker'"

count() {
    tr -d '\r' < "$log" | grep -acE "$1"
}

more_than() {
    local _
    for _ in $(seq "$3"); do
        [ "$(count "$1")" -gt "$2" ] && return 0
        sleep 1
    done
    return 1
}

echo "== a second stick of 256 MiB next to the first"
rm -f "$big"
head -c 268435456 /dev/urandom > "$big"
big_sha=$(sha256sum < "$big" | cut -c1-64)
before=$(count "mass storage /scheme/.*blocks")
monitor "drive_add 0 if=none,id=big,file=$big,format=raw" \
    "device_add usb-storage,drive=big,id=big0,port=1.4" > /dev/null
check "second stick found" more_than "mass storage /scheme/.*blocks" "$before" 30
second=$(tr -d '\r' < "$log" | grep -aoE "/scheme/disk\.usb-dwc2\+[0-9.]+-scsi: .* 256 MiB" | tail -1 | cut -d: -f1)
echo "      $second"
check "first stick still there" bash -c "python3 '$ROOT/scripts/devsh.py' 127.0.0.1 $port 'dd if=$scheme/0 bs=512 count=1 | head -c ${#marker}' 2>/dev/null | grep -aq '$marker'"

# The keyboard is QEMU's own; dwc2d prints the events it sends to inputd.
devsh "touch /tmp/dwc2d-input-log" > /dev/null
sleep 3
devsh "sha256sum $second/0 $second/0 $second/0 $second/0 &> /tmp/big.sha &" > /dev/null
start=$(date +%s)
keys=$(count "dwc2d: keyboard: usage")
slowest=0
for _ in 1 2 3 4 5; do
    t=$(date +%s%N)
    devsh "echo still here" | grep -aq "still here" || slowest=999999
    monitor "sendkey a" > /dev/null
    t=$((($(date +%s%N) - t) / 1000000))
    [ $t -gt $slowest ] && slowest=$t
done
echo "      during the read: slowest round of a devshd session and a key $slowest ms"
done_reads=$(devsh "cat /tmp/big.sha" | grep -acE "[0-9a-f]{64}")
check "read still running meanwhile" [ "$done_reads" -lt 4 ]
check "network answers during a long read" [ "$slowest" -lt 20000 ]
sleep 2
echo "      keyboard events: $(($(count "dwc2d: keyboard: usage") - keys))"
check "keys arrive during a long read" [ "$(($(count "dwc2d: keyboard: usage") - keys))" -ge 10 ]
sha_done() {
    local _
    for _ in $(seq 60); do
        [ "$(devsh "cat /tmp/big.sha" | grep -ac "$big_sha")" -ge 4 ] && return 0
        sleep 5
    done
    return 1
}
check "256 MiB read back right, four times" sha_done
echo "      after $(($(date +%s) - start)) s"

echo "== unplugged during a read"
devsh "dd if=$second/0 of=/dev/null bs=65536 &> /tmp/dd.out &" > /dev/null
sleep 2
before=$(count "mass storage /scheme/.* removed")
monitor "device_del big0" > /dev/null
check "second stick removed" more_than "mass storage /scheme/.* removed" "$before" 15
check "network still answers" bash -c "python3 '$ROOT/scripts/devsh.py' 127.0.0.1 $port 'echo still here' 2>/dev/null | grep -aq 'still here'"

echo "== controller restart with a stick plugged in"
before=$(count "mass storage ${scheme/+/\\+}:.*blocks")
devsh "echo restart > /tmp/dwc2d-cycle" > /dev/null
check "stick back after the restart" more_than "mass storage ${scheme/+/\\+}:.*blocks" "$before" 40
check "stick reads after the restart" bash -c "for _ in 1 2 3 4 5 6; do python3 '$ROOT/scripts/devsh.py' 127.0.0.1 $port 'dd if=$scheme/0 bs=512 skip=2048 count=1 | head -c ${#marker}' 2>/dev/null | grep -aq '$marker' && exit 0; sleep 5; done; exit 1"
rm -f "$big"
exit $failed
