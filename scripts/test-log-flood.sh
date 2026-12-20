#!/usr/bin/env bash
# QEMU test for the log flood with a syslog server that does not answer
# (#1268): a second logsink sends the log to an address in QEMU's network
# where nobody is, while a loop writes log lines. netstack may log the
# dropped packets at most once a minute, and the shell must still react.
# Before base 0253 it logged about 9,000 lines a minute.
#
# Then the normal case: a third logsink sends to a receiver on this host,
# which must get every one of 300 further lines, once and in order.
#
# Needs an image from scripts/build-image.sh (default image).
#
# Usage: scripts/test-log-flood.sh [--timeout <seconds>] [--image <file>]
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
timeout=600
image=()
while [ $# -gt 0 ]; do
    case "$1" in
        --timeout) timeout="$2"; shift 2 ;;
        --image) image=(--image "$2"); shift 2 ;;
        *) echo "unknown option $1" >&2; exit 2 ;;
    esac
done

# The receiver: any free UDP port; QEMU's 10.0.2.2 is this host's loopback.
tmp="$(mktemp -d)"
python3 - "$tmp" <<'PY' &
import os, socket, sys
s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
s.bind(("127.0.0.1", 0))
with open(sys.argv[1] + "/port.new", "w") as f:
    f.write(str(s.getsockname()[1]))
os.rename(sys.argv[1] + "/port.new", sys.argv[1] + "/port")
with open(sys.argv[1] + "/got", "wb", buffering=0) as out:
    while True:
        out.write(s.recv(65535) + b"\n")
PY
receiver=$!
trap 'kill "$receiver" 2>/dev/null || true; rm -rf "$tmp"' EXIT
for _ in $(seq 50); do [ ! -f "$tmp/port" ] || break; sleep 0.1; done
port="$(cat "$tmp/port")"

rc=0
scripts/qemu-raspi3b.sh ${image[@]+"${image[@]}"} --usb-net --test --timeout "$timeout" \
    --run "while test \$(grep -c default /scheme/netcfg/route/list) = 0; sleep 1; end" \
    --run "env LOG_SERVER=10.0.2.99 LOG_FILE=off logsink &" \
    --run "sleep 5" \
    --run "for i in 1..=300; echo flood-test line \$i > /scheme/log; end" \
    --run "echo LINES-WRITTEN" \
    --run "sleep 90" \
    --run "echo SHELL-REACTS" \
    --run "env LOG_SERVER=10.0.2.2:$port LOG_FILE=off logsink &" \
    --run "sleep 5" \
    --run "for i in 1..=300; echo normal-test line \$i > /scheme/log; end" \
    --run "sleep 10" \
    --run "echo NORMAL-DONE" \
    > /dev/null 2>&1 || rc=$?
log="$(tr -d '\r' < images/qemu-test.log | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g;s/\x1b\][^\x07]*\x07//g')"

fail=0
check() { # <name> <extended regex>
    if grep -aqE "$2" <<< "$log"; then echo "pass  $1"; else echo "FAIL  $1 (no line matching $2)"; fail=1; fi
}
check "logsink sends to the server"   "logsink: sending the log to the syslog server 10\.0\.2\.99:514"
check "the queue did fill up"         "@netstack::link::ethernet.*Dropped packet on eth0"
check "the shell reacts"              "^SHELL-REACTS$"
drops="$(grep -ac '@netstack::.*Dropped packet' <<< "$log" || true)"
if [ "$drops" -le 3 ]; then echo "pass  lines about dropped packets: $drops"; else echo "FAIL  lines about dropped packets: $drops, at most 3 allowed"; fail=1; fi
got="$(grep -aoE 'normal-test line [0-9]+$' "$tmp/got" | grep -oE '[0-9]+$' || true)"
if [ "$got" = "$(seq 300)" ]; then
    echo "pass  a server that answers gets all 300 lines"
else
    echo "FAIL  a server that answers got $(grep -c . <<< "$got" || true) of 300 lines, or not in order"; fail=1
fi
[ "$rc" = 0 ] || { echo "FAIL  QEMU run (rc $rc)"; fail=1; }
[ "$fail" = 0 ] && echo "log flood test: pass" || { echo "log flood test: FAIL, see images/qemu-test.log"; exit 1; }
