#!/usr/bin/env bash
# QEMU check for NetSurf (#1230), with QEMU's USB network card:
# 1. starts the desktop and netsurf-fb with a local HTML page given as a
#    path (/tmp/ns-test.html), as the launcher does, and takes a screenshot
#    (images/netsurf.ppm). (Redox's shell turns a "file:///..." word into
#    "///...", so a path, not a file: URL);
# 2. starts a second netsurf-fb with an https page and takes a screenshot
#    (images/netsurf.ppm.2);
# 3. prints both logs and checks that NetSurf still runs and did not panic.
# The window is 600x400: QEMU's display is 640x480, and a NetSurf window
# larger than the display crashes SDL 1.2's Orbital driver (it draws past
# the smaller window Orbital gives it). NetSurf's default is 800x600.
# Build with the desktop experiments (../desktop/README.md) and netsurf.
# Usage: qemu-netsurf-check.sh [image] [https URL]
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
image="${1:-$ROOT/upstream/redox/build/aarch64/minimal/harddrive.img}"
url="${2:-https://www.redox-os.org/}"
mon=$ROOT/images/qemu-monitor-netsurf.sock
log=$ROOT/images/qemu-test.log
rm -f "$mon" "$log" "$ROOT"/images/netsurf.ppm*
wait_for() {
    for _ in $(seq 900); do
        tr -d "\r" 2>/dev/null < "$log" | grep -aq "^$1" && return 0
        sleep 1
    done
}
shot() {
    python3 -c 'import socket,sys,time; m=socket.socket(socket.AF_UNIX); m.connect(sys.argv[1]); m.sendall(f"{sys.argv[2]}\n".encode()); time.sleep(2)' "$mon" "$1"
}
(
    # The desktop opens a welcome terminal with the focus (#814).
    wait_for CLOSE-WELCOME
    sleep 5
    shot "sendkey ret"
    wait_for SHOT-LOCAL
    shot "screendump $ROOT/images/netsurf.ppm"
    wait_for SHOT-HTTPS
    shot "screendump $ROOT/images/netsurf.ppm.2"
    wait_for SHOT-LOCAL2
    shot "screendump $ROOT/images/netsurf.ppm.3"
) &
"$ROOT/scripts/qemu-raspi3b.sh" --image "$image" --timeout 1200 --monitor "$mon" --usb-net \
    --run "sleep 30" \
    --run "echo '<html><head><title>Local test</title></head><body><h1>NetSurf local page</h1><p>Hallo <b>Redox</b> on the Pi.</p><ul><li>one</li><li>two</li></ul></body></html>' > /tmp/ns-test.html" \
    --run "desktop --yes" \
    --run "sleep 20; echo CLOSE-WELCOME; sleep 15" \
    --run "ion -c 'netsurf-fb -w 600 -h 400 /tmp/ns-test.html &> /tmp/ns-local.log; echo EXIT \$? >> /tmp/ns-local.log' &" \
    --run "sleep 90; echo SHOT-LOCAL; sleep 10" \
    --run "netsurf-fb -w 600 -h 400 $url &> /tmp/ns-https.log &" \
    --run "sleep 180; echo SHOT-HTTPS; sleep 10" \
    --run "ion -c 'netsurf-fb -w 400 -h 300 /tmp/ns-test.html &> /tmp/ns-local2.log; echo EXIT \$? >> /tmp/ns-local2.log' &" \
    --run "sleep 60; echo SHOT-LOCAL2; sleep 10" \
    --run "echo LOCAL2-LOG; cat /tmp/ns-local2.log | tail -30" \
    --run "echo LOCAL-LOG; cat /tmp/ns-local.log | tail -30" \
    --run "echo HTTPS-LOG; cat /tmp/ns-https.log | tail -40" \
    --run "ps | grep netsurf" \
    --run "sleep 5" > /dev/null 2>&1
status=$?
out="$(tr -d '\r' < "$log" | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g')"
failed=0
check() {
    if grep -qaE "$2" <<< "$out"; then echo "PASS: $1"; else echo "FAIL: $1"; failed=1; fi
}
[ $status -eq 0 ] || { echo "FAIL: QEMU run ($status)"; failed=1; }
if grep -qa "RELIBC PANIC" <<< "$out"; then
    echo "FAIL: no relibc panic"; grep -a -A2 "RELIBC PANIC" <<< "$out" | head -6; failed=1
else
    echo "PASS: no relibc panic"
fi
if grep -qa "EXCEPTION RAISED.*netsurf-fb" <<< "$out"; then
    echo "FAIL: netsurf-fb did not crash"; failed=1
else
    echo "PASS: netsurf-fb did not crash"
fi
if grep -qa "^EXIT" <<< "$out"; then
    echo "FAIL: the local page opened (netsurf-fb exited)"; failed=1
else
    echo "PASS: the local page opened (netsurf-fb did not exit)"
fi
check "netsurf-fb still runs" "^ *[0-9]+ .*netsurf-fb"
ls -la "$ROOT"/images/netsurf.ppm* 2>/dev/null
exit $failed
