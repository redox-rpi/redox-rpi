#!/usr/bin/env bash
# Check USB sticks with exFAT in QEMU (#1422): plug in an exFAT stick made by
# another system; usbmountd mounts it read only as /scheme/usb0. Files read
# back with the SHA-256 the other system gave, also a file in a FAT chain
# and one with a long Unicode name; deleted files stay away; writes fail;
# eject, and the stick image is unchanged on the host. Plug it in again and
# unplug without eject.
#
# The build host has no mkfs.exfat, so the stick comes from elsewhere, for
# example from a Mac (a real macOS exFAT, as on most sticks):
#
#   hdiutil create -size 256m -fs ExFAT -volname EXTEST -layout MBRSPUD t.dmg
#   hdiutil attach -nobrowse t.dmg            # mounts /Volumes/EXTEST
#   cd /Volumes/EXTEST
#   head -c 100000000 /dev/urandom > film-test.bin
#   for i in $(seq 300); do echo "datei $i" > datei-$i.txt; done
#   for i in $(seq 3 3 300); do rm datei-$i.txt; done        # deleted entries
#   : > a.frag; : > b.frag
#   for i in $(seq 40); do head -c 200000 /dev/urandom >> a.frag
#       head -c 150000 /dev/urandom >> b.frag; done          # FAT chains
#   mkdir -p 'Filme/Ünterordner mit langem Namen'
#   echo 'Grüße aus einem langen Namen' > 'Filme/Ünterordner mit langem Namen/Grüße – Name 😀.txt'
#   shasum -a 256 film-test.bin a.frag b.frag datei-1.txt datei-2.txt > ~/exfat.sums
#   cd; hdiutil detach /Volumes/EXTEST
#   hdiutil convert t.dmg -format UDTO -o exfat-stick   # raw: exfat-stick.cdr
#
# Needs a network-boot image (devshd). The host port for devshd is 12323,
# or FAT_PORT=<port>; SSH_PORT as in scripts/qemu-raspi3b.sh.
#
# Usage:
#   scripts/test-usb-exfat.sh <stick.img> <sums> [image]

set -uo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
[ $# -ge 2 ] || { sed -n '2,32p' "$0"; exit 2; }
source_stick="$1"
sums="$2"
image="${3:-$ROOT/upstream/redox/build/aarch64/minimal/harddrive.img}"
socket="$ROOT/images/qemu-monitor-exfat.sock"
log="$ROOT/images/qemu-usb-exfat.log"
stick="$ROOT/images/usb-exfat-test.img"
port=${FAT_PORT:-12323}
failed=0

# devsh output is a terminal's: drop escape sequences and the prompt lines.
devsh() {
    python3 "$ROOT/scripts/devsh.py" 127.0.0.1 "$port" "$@" 2>/dev/null | python3 -c '
import re, sys
s = sys.stdin.buffer.read().decode(errors="replace")
s = re.sub(r"\x1b\[[0-9;?]*[a-zA-Z]|\x1b\][^\x07]*\x07", "", s).replace("\x00", "")
for line in s.replace("\r", "\n").split("\n"):
    if line.strip() and "# " not in line and "login:" not in line and "password:" not in line:
        print(line)
'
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

# Waits until the log has $1 at least $3 times (default once), $2 seconds.
wait_log() {
    local _
    for _ in $(seq "$2"); do
        [ "$(tr -d '\r' < "$log" | grep -acE "$1")" -ge "${3:-1}" ] && return 0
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

cp "$source_stick" "$stick"
before=$(sha256sum < "$stick" | cut -c1-64)

rm -f "$socket" "$log"
DEVSH_PORT=$port timeout 1200 "$ROOT/scripts/qemu-raspi3b.sh" --usb-net --monitor "$socket" \
    --image "$image" < /dev/null > "$log" 2>&1 &
qemu=$!
trap 'kill $qemu 2>/dev/null; sleep 1; pkill -P $qemu 2>/dev/null' EXIT

for _ in $(seq 60); do
    kill -0 "$qemu" 2>/dev/null || { echo "FAIL: QEMU did not start:"; tail -n 2 "$log"; exit 1; }
    devsh "echo ready" | grep -q ready && break
    sleep 3
done

monitor "drive_add 0 if=none,id=stick,file=$stick,format=raw,readonly=off" \
    "device_add usb-storage,drive=stick,id=stick0" > /dev/null
check "stick mounted read only" wait_log "usbmountd: .*\(exFAT, read only\) on /scheme/usb0" 30
tr -d '\r' < "$log" | grep -aE "dwc2d: mass storage|usbmountd|fatfsd" | sed 's/^/      /'

# The files the other system wrote, by SHA-256 (names in the sums file are
# relative to the stick's root).
while read -r sha name; do
    name="${name#\*}"
    name="${name#./}"
    check "$name reads back" bash -c "python3 '$ROOT/scripts/devsh.py' 127.0.0.1 $port 'sha256sum /scheme/usb0/$name' 2>/dev/null | grep -aq '$sha'"
done < "$sums"

out=$(devsh "ls /scheme/usb0" "ls /scheme/usb0/Filme" "cat /scheme/usb0/Filme/*/Gr*")
check "200 of 300 small files (100 deleted)" bash -c "[ \$(grep -aoE '(^|[[:space:]])datei-[0-9]+\.txt' <<< \"\$1\" | sort -u | wc -l) -eq 200 ]" _ "$out"
check "deleted file not listed" bash -c "! grep -aqE '(^|[[:space:]])datei-3\.txt' <<< \"\$1\"" _ "$out"
check "file with a long Unicode name" bash -c "grep -aq 'Grüße aus' <<< \"\$1\"" _ "$out"

out=$(devsh "echo x > /scheme/usb0/new.txt" "rm -f /scheme/usb0/datei-1.txt" "mkdir /scheme/usb0/neu" \
    "ls /scheme/usb0/new.txt /scheme/usb0/neu" "cat /scheme/usb0/datei-1.txt")
echo "$out" | grep -avE '^$' | sed 's/^/      /'
check "writes refused (read only)" bash -c "grep -aqi 'read-only' <<< \"\$1\"" _ "$out"
check "file still there after rm" bash -c "grep -aqx 'datei 1' <<< \"\$1\"" _ "$out"

out=$(devsh "usbmountd eject usb0")
check "eject" grep -aq 'usb0 unmounted' <<< "$out"
check "fatfsd unmounted" wait_log "fatfsd: unmounted" 10
monitor "device_del stick0" > /dev/null
check "stick removed" wait_log "dwc2d: mass storage /scheme/.* removed" 10
check "stick image unchanged on the host" bash -c "[ \"\$(sha256sum < '$stick' | cut -c1-64)\" = '$before' ]"

# Plugged in again, then unplugged without eject.
monitor "drive_add 0 if=none,id=stick2,file=$stick,format=raw" \
    "device_add usb-storage,drive=stick2,id=stick1" > /dev/null
check "mounted again" wait_log "usbmountd: .*\(exFAT, read only\) on /scheme/usb0" 30 2
monitor "device_del stick1" > /dev/null
check "fatfsd ends when the stick goes away" wait_log "usbmountd: /scheme/usb0 ended" 15 2
tr -d '\r' < "$log" | grep -aE "usbmountd|fatfsd" | tail -n 6 | sed 's/^/      /'
exit $failed
