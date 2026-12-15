#!/usr/bin/env bash
# QEMU test for netstack's port list (#1219): after many sockets with an
# automatic port, dhcpd can still use port 68 and get a lease.
#
# Boots the image in QEMU raspi3b without a network card and uses testnetd,
# a fake adapter with a DHCP server, as eth1 (see test-dhcpd-link.sh for why
# a second dhcpd runs and why the test waits for the boot dhcpd first).
# After the first lease it opens 200 UDP sockets one after the other, each
# with an automatic port, takes the link down and up again, and wants a new
# lease. Before base 0248 the 69th such socket blocked port 68 for good.
#
# Needs an image from scripts/build-image.sh (default image).
#
# Usage: scripts/test-dhcpd-ports.sh [--timeout <seconds>] [--image <file>]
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

rc=0
scripts/qemu-raspi3b.sh ${image[@]+"${image[@]}"} --test --timeout "$timeout" \
    --run "while test \$(ps | grep -c /usr/bin/dhcpd) = 0; sleep 1; end" \
    --run "echo '[interface.eth1]' > /etc/net/config.toml" \
    --run "echo 'ipv4 = \"dhcp\"' >> /etc/net/config.toml" \
    --run "dhcpd -v &" \
    --run "/usr/lib/drivers/testnetd" \
    --run "sleep 15" \
    --run "echo FIRST-STATUS \$(grep eth1 /tmp/dhcpd.status)" \
    --run "for i in 1..=200; echo x > /scheme/udp/10.0.9.1:9; end" \
    --run "echo SOCKETS-DONE" \
    --run "echo 0 > /tmp/testnetd.link" \
    --run "sleep 5" \
    --run "echo 1 > /tmp/testnetd.link" \
    --run "sleep 15" \
    --run "echo SECOND-STATUS \$(grep eth1 /tmp/dhcpd.status)" \
    > /dev/null 2>&1 || rc=$?
log="$(tr -d '\r' < images/qemu-test.log | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g;s/\x1b\][^\x07]*\x07//g')"
[ "$rc" = 0 ] || { echo "QEMU run failed (rc $rc), see images/qemu-test.log" >&2; exit 1; }

fail=0
check() { # <name> <extended regex on a whole line>
    if grep -aqE "^$2\$" <<< "$log"; then echo "pass  $1"; else echo "FAIL  $1 (no line matching $2)"; fail=1; fi
}
bound="eth1: bound 10\.0\.9\.2/24 via 10\.0\.9\.1"
check "lease before"             "FIRST-STATUS $bound"
check "200 sockets opened"       "SOCKETS-DONE"
check "new lease after them"     "SECOND-STATUS $bound"
used="$(grep -ac "Address already in use" <<< "$log" || true)"
if [ "$used" = 0 ]; then echo "pass  port 68 never in use"; else echo "FAIL  port 68 in use: $used times"; fail=1; fi
[ "$fail" = 0 ] && echo "dhcpd port test: pass" || { echo "dhcpd port test: FAIL, see images/qemu-test.log"; exit 1; }
