#!/usr/bin/env bash
# QEMU check for the small release card (#1134): on a card without the
# desktop, `pkg install rpi-desktop rpi-games` from the package set of the
# same build, then the desktop and Ri-li start, and Ri-li plays (the audio
# counter keeps rising, as in ../orbital-apps/qemu-rili-check.sh).
#
# Build with the release options and the desktop experiments as --pkg-only
# (docs/packages.md, "The release's package set"), publish the set with
# --flat into <repo dir>, make the direct card (scripts/make-sdcard.sh
# --direct). The card is copied; the original stays as it is. The repository
# is served on 127.0.0.1 for the guest (QEMU's user network: 10.0.2.2).
#
# Usage: qemu-pkg-desktop-check.sh <card image> <repo dir> [port]
# Prints PASS or FAIL per step; exit status 0 when every step passes.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
card="${1:?card image}"
repo="$(cd "${2:?repo dir}" && pwd)"
port="${3:-18134}"
[ -f "$repo/repo.toml" ] && [ -f "$repo/id_ed25519.pub.toml" ] || { echo "$repo is not a flat repository" >&2; exit 2; }
work="$(mktemp -d)"
copy="$work/card.img"
cp "$card" "$copy"
mon="$work/monitor.sock"
log="$ROOT/images/qemu-test.log"
rm -f "$log"
H=/scheme/audiohw

python3 -m http.server "$port" --bind 127.0.0.1 --directory "$repo" > "$work/http.log" 2>&1 &
http_pid=$!
trap 'kill $http_pid 2>/dev/null; rm -rf "$work"' EXIT
sleep 1

(
    # The desktop starts for the user logged in on the console (#814): log
    # in as root there, then close the desktop's welcome terminal.
    for _ in $(seq 1500); do
        cat "$log" 2>/dev/null | tr -d "\r" | grep -aq "^LOGIN-NOW" && break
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
        cat "$log" 2>/dev/null | tr -d "\r" | grep -aq "^CLOSE-WELCOME" && break
        sleep 1
    done
    sleep 5
    python3 -c 'import socket,sys; m=socket.socket(socket.AF_UNIX); m.connect(sys.argv[1]); m.sendall(b"sendkey ret\n")' "$mon"
    for _ in $(seq 400); do [ "$(cat "$log" 2>/dev/null | tr -d '\r' | grep -ac "^loud_chunks")" -ge 2 ] && break; sleep 1; done
    python3 - "$mon" "$ROOT/images/pkg-desktop.ppm" <<'PY'
import socket, sys, time
m = socket.socket(socket.AF_UNIX); m.connect(sys.argv[1])
m.sendall(f"screendump {sys.argv[2]}\n".encode()); time.sleep(3)
PY
) &
helper=$!

"$ROOT/scripts/qemu-raspi3b.sh" --direct "$ROOT/build/fw-direct" --image "$copy" --usb-net \
    --timeout 3000 --monitor "$mon" \
    --run "sleep 60" \
    --run "echo \"flat http://10.0.2.2:$port\" > /etc/pkg.d/40_redox-rpi" \
    --run "echo n | pkg update &> /tmp/u.txt; echo UPDATE-START; cat /tmp/u.txt; echo UPDATE-END" \
    --run "ls /usr/bin/orbital /usr/bin/desktop; echo BEFORE-END" \
    --run "pkg --yes install rpi-desktop rpi-games &> /tmp/i.txt; echo INSTALL-STATUS \$?; tail -5 /tmp/i.txt" \
    --run "ls /usr/bin/orbital /usr/bin/desktop /usr/bin/sopwith /usr/bin/Ri_li; echo AFTER-END" \
    --run "sleep 5; echo LOGIN-NOW; sleep 15" \
    --run "desktop --yes" \
    --run "sleep 20; echo CLOSE-WELCOME; sleep 10" \
    --run "ps | grep -c orbital" \
    --run "grep loud_chunks $H/stats" \
    --run "Ri_li &> /tmp/rili.log &" \
    --run "sleep 25" \
    --run "ps | grep -i ri_li" \
    --run "grep -E '^(chunks|loud_chunks)' $H/stats" \
    --run "sleep 30" \
    --run "grep -E '^(chunks|loud_chunks)' $H/stats" \
    --run "sleep 10" > "$work/qemu.out" 2>&1
echo "qemu status $?"
# The helper may still wait for a line that never came: stop it.
pkill -P "$helper" 2>/dev/null
kill "$helper" 2>/dev/null

out="$(tr -d '\r' < "$log" | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g; s/\x1b\][^\a]*\a//g')"
fail=0
check() { if [ "$2" = 0 ]; then echo "PASS $1"; else echo "FAIL $1"; fail=1; fi; }
update="$(sed -n '/^UPDATE-START/,/^UPDATE-END/p' <<< "$out")"
! grep -aq "Packages to update\|error:" <<< "$update"
check "pkg update on the new card replaces nothing" $?
before="$(sed -n '/^UPDATE-END/,/^BEFORE-END/p' <<< "$out")"
grep -aq "/usr/bin/orbital.*No such file" <<< "$before" && grep -aq "/usr/bin/desktop.*No such file" <<< "$before"
check "the card has neither orbital nor desktop before the install" $?
grep -aq "^INSTALL-STATUS 0" <<< "$out"
check "pkg install rpi-desktop rpi-games" $?
after="$(sed -n '/^INSTALL-STATUS/,/^AFTER-END/p' <<< "$out")"
! grep -aq "No such file" <<< "$after"
check "orbital, desktop, sopwith and Ri_li installed" $?
# A process row of ps: pid, ppid, ruid, ..., then the path.
grep -aqE '^ *[0-9]+ +[0-9]+ +[0-9]+ .*/usr/bin/Ri_li *$' <<< "$out"
check "Ri-li runs in the desktop" $?
loud="$(grep -a "^loud_chunks" <<< "$out" | awk '{print $NF}')"
first="$(sed -n 1p <<< "$loud")"; last="$(tail -1 <<< "$loud")"
[ -n "$first" ] && [ -n "$last" ] && [ "$last" -gt "$first" ] 2>/dev/null
check "Ri-li plays (loud_chunks $first -> $last)" $?
echo "--- install output"
sed -n '/^INSTALL-STATUS/,/^AFTER-END/p' <<< "$out" | head -14
ls -la "$ROOT/images/pkg-desktop.ppm" 2>/dev/null
exit $fail
