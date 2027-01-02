#!/usr/bin/env bash
# #1293: netstack must send a lost TCP segment again, and soon acknowledge
# received data although the program has nothing to send.
#
# In QEMU: scripts/tcp-resend-check.py plays a server on the guest's subnet
# over QEMU's socket netdev. It sends 20 short messages, and it ignores the
# first two copies of the line the guest sends. Pass: at least 15 messages
# are acknowledged within 100 ms, and the line comes a third time.
#
# With a TCP clock that stands still (v0.10.0) the line comes once and the
# ACK only with the next data. With a netstack that does not set its timer
# for what TCP has to do next, the ACKs take up to 500 ms. nc runs in the
# background, because it would then never end. Takes about 1 minute.
#
# Usage:
#   scripts/test-tcp-resend.sh [qemu-raspi3b.sh options, e.g. --image <img>]
# Each run takes its own random multicast group and port (#1066).
# TCP_RESEND_SOCKET=<group:port> sets one.

set -uo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
sock=${TCP_RESEND_SOCKET:-239.255.$((RANDOM % 254 + 1)).$((RANDOM % 254 + 1)):$((20000 + RANDOM % 20000))}
mkdir -p "$ROOT/images"
peer_log="$ROOT/images/tcp-resend-peer.log"
log="$ROOT/images/qemu-test.log"

python3 "$ROOT/scripts/tcp-resend-check.py" --socket "$sock" --seconds 500 \
    > "$peer_log" 2>&1 &
peer=$!

"$ROOT/scripts/qemu-raspi3b.sh" --usb-net-socket "$sock" --timeout 500 "$@" \
    --run 'echo 10.0.3.15/24 > /scheme/netcfg/ifaces/eth0/addr/set' \
    --run "echo 'sleep 10; echo lost; sleep 32' > /tmp/feed" \
    --run 'ion /tmp/feed | nc 10.0.3.2:5000 > /tmp/data ^> /tmp/nc-err &' \
    --run 'sleep 51; echo RESEND-END' \
    < /dev/null > "$ROOT/images/tcp-resend-qemu.out" 2>&1
qemu_status=$?

# With QEMU gone nothing can come any more.
[ $qemu_status -eq 0 ] || kill "$peer" 2> /dev/null
wait "$peer"
peer_status=$?
cat "$peer_log"
result=$(sed -n 's/^result: //p' "$peer_log")

if [ $qemu_status -ne 0 ] || [ -z "$result" ]; then
    echo "FAIL: test did not run through (QEMU exit $qemu_status, log $log)"
    exit 1
elif [ $peer_status -eq 0 ]; then
    echo "PASS: a lost TCP segment is sent again (${result#pass, })"
else
    echo "FAIL: $result"
    exit 1
fi
