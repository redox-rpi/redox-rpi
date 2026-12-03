#!/usr/bin/env bash
# QEMU test for adapters that go away (#53, base 0165): when testnetd ends,
# netstack drops eth1 with its address and routes, dhcpd drops its lease
# and status line, and eth0 keeps the default route. When testnetd starts
# again, eth1 comes back under the same name and gets a new lease.
#
# Boots the image in QEMU raspi3b with the USB network card (eth0, QEMU's
# DHCP) and starts testnetd (base 0044), a fake adapter with a DHCP server,
# as eth1. One dhcpd handles both: the boot dhcpd is stopped once it runs
# (it starts 20-60 s after the login in QEMU), and a new one is started
# with a configuration that names eth0 and eth1. Two dhcpds would each set
# their own default route.
#
# Needs an image from scripts/build-image.sh (default image).
#
# Usage: scripts/test-adapter-gone.sh [--timeout <seconds>]
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
timeout=600
[ "${1:-}" = "--timeout" ] && timeout="$2"

N=/scheme/netcfg
T=/usr/lib/drivers/testnetd
rc=0
scripts/qemu-raspi3b.sh --test --usb-net --timeout "$timeout" \
    --run "while test \$(ps | grep -c /usr/bin/dhcpd) = 0; sleep 1; end" \
    --run "kill \$(ps | grep /usr/bin/dhcpd | cut -d' ' -f1)" \
    --run "sleep 2" \
    --run "echo '[interface.eth0]' > /etc/net/config.toml" \
    --run "echo 'ipv4 = \"dhcp\"' >> /etc/net/config.toml" \
    --run "echo '[interface.eth1]' >> /etc/net/config.toml" \
    --run "echo 'ipv4 = \"dhcp\"' >> /etc/net/config.toml" \
    --run "$T" \
    --run "dhcpd -v &" \
    --run "sleep 20" \
    --run "echo UP-IFACES @(ls $N/ifaces)" \
    --run "echo UP-ADDR \$(cat $N/ifaces/eth1/addr/list)" \
    --run "echo UP-DEFAULT \$(grep default $N/route/list)" \
    --run "echo UP-STATUS \$(grep eth1 /tmp/dhcpd.status)" \
    --run "kill \$(ps | grep $T | cut -d' ' -f1)" \
    --run "sleep 8" \
    --run "echo GONE-IFACES @(ls $N/ifaces)" \
    --run "echo GONE-ROUTES \$(grep -c eth1 $N/route/list)" \
    --run "echo GONE-STATUS \$(grep -c eth1 /tmp/dhcpd.status)" \
    --run "echo GONE-DEFAULT \$(grep default $N/route/list)" \
    --run "echo GONE-ETH0 \$(cat $N/ifaces/eth0/addr/list)" \
    --run "$T" \
    --run "sleep 15" \
    --run "echo BACK-IFACES @(ls $N/ifaces)" \
    --run "echo BACK-ADDR \$(cat $N/ifaces/eth1/addr/list)" \
    --run "echo BACK-STATUS \$(grep eth1 /tmp/dhcpd.status)" \
    --run "echo BACK-DEFAULT \$(grep default $N/route/list)" \
    > /dev/null 2>&1 || rc=$?
log="$(tr -d '\r' < images/qemu-test.log | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g;s/\x1b\][^\x07]*\x07//g')"
[ "$rc" = 0 ] || { echo "QEMU run failed (rc $rc), see images/qemu-test.log" >&2; exit 1; }

fail=0
check() { # <name> <extended regex on a whole line>
    if grep -aqE "^$2\$" <<< "$log"; then echo "pass  $1"; else echo "FAIL  $1 (no line matching $2)"; fail=1; fi
}
check "eth0 and eth1"                "UP-IFACES .*eth0 eth1.*"
check "eth1 lease"                   "UP-ADDR 10\.0\.9\.2/24"
check "default route on eth0"        "UP-DEFAULT default via 10\.0\.2\.2 dev eth0 .*"
check "eth1 status bound"            "UP-STATUS eth1: bound 10\.0\.9\.2/24 via 10\.0\.9\.1"
check "log: netstack drops eth1"     ".*(link eth1.*dropping it|adapter network\.test0 \(eth1\) went away).*"
check "log: dhcpd drops the lease"   "dhcpd: eth1 went away, its lease is dropped"
check "eth1 gone from ifaces"        "GONE-IFACES eth0"
check "no route through eth1"        "GONE-ROUTES 0"
check "no eth1 status line"          "GONE-STATUS 0"
check "default route stays on eth0"  "GONE-DEFAULT default via 10\.0\.2\.2 dev eth0 .*"
check "eth0 keeps its address"       "GONE-ETH0 10\.0\.2\.[0-9]+/24"
check "eth1 back, same name"         "BACK-IFACES .*eth0 eth1.*"
check "eth1 new lease"               "BACK-ADDR 10\.0\.9\.2/24"
check "eth1 status bound again"      "BACK-STATUS eth1: bound 10\.0\.9\.2/24 via 10\.0\.9\.1"
check "default route still on eth0"  "BACK-DEFAULT default via 10\.0\.2\.2 dev eth0 .*"
grep -aE "went away|interface eth1 removed|dropping it|adapter network" <<< "$log" | head -12
[ "$fail" = 0 ] && echo "adapter gone test: pass" || { echo "adapter gone test: FAIL, see images/qemu-test.log"; exit 1; }
