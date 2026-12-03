#!/usr/bin/env bash
# QEMU test for dhcpd on link state (#764, RFC 0004 step 1): link down
# undoes the lease, link up gets a new one, nothing happens in between.
#
# Boots the image in QEMU raspi3b without a network card and uses testnetd
# (base 0044, 0130), a fake adapter with a DHCP server whose link a test can
# pull: `echo 0 > /tmp/testnetd.link`. In QEMU raspi3b dwc2d is eth0 (no
# link, nothing on the USB port), so testnetd becomes eth1. A second dhcpd
# runs with a configuration that names only eth1 (the boot dhcpd reads its
# configuration once and keeps eth0); its lines go to the serial console.
# The boot dhcpd starts 20-60 s after the login in QEMU; the test waits for
# it before it writes the configuration, or that dhcpd would read it and
# take eth1 as well (#881).
# Checks: lease, default route and status line; after link down no
# address, no route through eth1, status "no link" and no dhcpd line for
# 30 s; after link up a new lease and route.
#
# Needs an image from scripts/build-image.sh (default image).
#
# Usage: scripts/test-dhcpd-link.sh [--timeout <seconds>]
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
timeout=600
[ "${1:-}" = "--timeout" ] && timeout="$2"

N=/scheme/netcfg
rc=0
scripts/qemu-raspi3b.sh --test --timeout "$timeout" \
    --run "while test \$(ps | grep -c /usr/bin/dhcpd) = 0; sleep 1; end" \
    --run "echo BOOT-DHCPD \$(ps | grep -c /usr/bin/dhcpd)" \
    --run "echo '[interface.eth1]' > /etc/net/config.toml" \
    --run "echo 'ipv4 = \"dhcp\"' >> /etc/net/config.toml" \
    --run "dhcpd -v &" \
    --run "/usr/lib/drivers/testnetd" \
    --run "sleep 15" \
    --run "echo UP1-ADDR \$(cat $N/ifaces/eth1/addr/list)" \
    --run "cat $N/route/list" \
    --run "echo UP1-STATUS \$(grep eth1 /tmp/dhcpd.status)" \
    --run "echo 0 > /tmp/testnetd.link" \
    --run "sleep 5" \
    --run "echo DOWN-ADDR \$(cat $N/ifaces/eth1/addr/list)" \
    --run "echo DOWN-ROUTES \$(grep -c eth1 $N/route/list)" \
    --run "echo DOWN-DEFAULT \$(grep -c default $N/route/list)" \
    --run "echo DOWN-STATUS \$(grep eth1 /tmp/dhcpd.status)" \
    --run "echo DOWN-LINES-A" \
    --run "sleep 30" \
    --run "echo DOWN-LINES-B" \
    --run "echo 1 > /tmp/testnetd.link" \
    --run "sleep 15" \
    --run "echo UP2-ADDR \$(cat $N/ifaces/eth1/addr/list)" \
    --run "echo UP2-DEFAULT \$(grep default $N/route/list)" \
    --run "echo UP2-STATUS \$(grep eth1 /tmp/dhcpd.status)" \
    --run "cat /tmp/dhcpd.status" \
    > /dev/null 2>&1 || rc=$?
log="$(tr -d '\r' < images/qemu-test.log | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g;s/\x1b\][^\x07]*\x07//g')"
[ "$rc" = 0 ] || { echo "QEMU run failed (rc $rc), see images/qemu-test.log" >&2; exit 1; }

fail=0
check() { # <name> <extended regex on a whole line>
    if grep -aqE "^$2\$" <<< "$log"; then echo "pass  $1"; else echo "FAIL  $1 (no line matching $2)"; fail=1; fi
}
check "boot dhcpd running first"      "BOOT-DHCPD 1"
check "lease on link up"              "UP1-ADDR 10\.0\.9\.2/24"
check "default route via eth1"       "default via 10\.0\.9\.1 dev eth1 .*"
check "status bound"                  "UP1-STATUS eth1: bound 10\.0\.9\.2/24 via 10\.0\.9\.1"
check "log: address removed"          "DHCP: eth1 link down, 10\.0\.9\.2/24 and its routes removed"
check "link down: no address"         "DOWN-ADDR Not configured"
check "link down: no route via eth1" "DOWN-ROUTES 0"
check "link down: no default route"   "DOWN-DEFAULT 0"
check "link down: status no link"     "DOWN-STATUS eth1: no link"
between="$(sed -n '/^DOWN-LINES-A$/,/^DOWN-LINES-B$/p' <<< "$log")"
lines="$(grep -acE '^(DHCP|dhcpd):' <<< "$between" || true)"
if grep -aq '^DOWN-LINES-B$' <<< "$between" && [ "$lines" = 0 ]; then echo "pass  no dhcpd line in 30 s without link"; else echo "FAIL  dhcpd lines without link: $lines"; fail=1; fi
two="$(grep -ac "Address already in use" <<< "$log" || true)"
if [ "$two" = 0 ]; then echo "pass  one dhcpd on eth1 (no port 68 clash)"; else echo "FAIL  $two port 68 clashes: two dhcpd on eth1"; fail=1; fi
check "new lease on link up again"    "UP2-ADDR 10\.0\.9\.2/24"
check "default route back"            "UP2-DEFAULT default via 10\.0\.9\.1 dev eth1 .*"
check "status bound again"            "UP2-STATUS eth1: bound 10\.0\.9\.2/24 via 10\.0\.9\.1"
grep -aE "^(DHCP|dhcpd):" <<< "$log" | head -20
[ "$fail" = 0 ] && echo "dhcpd link test: pass" || { echo "dhcpd link test: FAIL, see images/qemu-test.log"; exit 1; }
