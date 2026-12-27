#!/usr/bin/env bash
# QEMU test for dhcpd lease renewal (#118): a lease is renewed at T1, a
# lease that ends without an answer is dropped, a NAK drops it at once, and
# dhcpd gets a new one when the server answers again.
#
# Boots the image in QEMU raspi3b without a network card and uses testnetd
# (base 0044, 0130, 0158), a fake adapter with a DHCP server. Its lease
# time is set to 20 s (`/tmp/testnetd.lease`), so T1 is 10 s, and
# `/tmp/testnetd.dhcp` makes the server quiet (`off`) or refuse every
# Request (`nak`). As in test-dhcpd-link.sh, testnetd becomes eth1 and a
# second dhcpd runs with a configuration that names only eth1; its lines
# go to the serial console. The boot dhcpd starts late in QEMU (20-60 s
# after the login); the test waits for it before it writes the
# configuration, or that dhcpd would read it and take eth1 as well.
#
# Needs an image from scripts/build-image.sh (default image).
#
# Usage: scripts/test-dhcpd-renew.sh [--timeout <seconds>]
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
    --run "echo 20 > /tmp/testnetd.lease" \
    --run "echo '[interface.eth1]' > /etc/net/config.toml" \
    --run "echo 'ipv4 = \"dhcp\"' >> /etc/net/config.toml" \
    --run "dhcpd -v &" \
    --run "/usr/lib/drivers/testnetd" \
    --run "sleep 15" \
    --run "echo UP-ADDR \$(cat $N/ifaces/eth1/addr/list)" \
    --run "echo RENEW-A" \
    --run "sleep 25" \
    --run "echo RENEW-B" \
    --run "echo UP-STATUS \$(grep eth1 /tmp/dhcpd.status)" \
    --run "echo off > /tmp/testnetd.dhcp" \
    --run "sleep 35" \
    --run "echo OFF-ADDR \$(cat $N/ifaces/eth1/addr/list)" \
    --run "echo OFF-DEFAULT \$(grep -c default $N/route/list)" \
    --run "rm /tmp/testnetd.dhcp" \
    --run "sleep 15" \
    --run "echo ON-ADDR \$(cat $N/ifaces/eth1/addr/list)" \
    --run "echo ON-DEFAULT \$(grep default $N/route/list)" \
    --run "echo nak > /tmp/testnetd.dhcp" \
    --run "sleep 15" \
    --run "echo NAK-ADDR \$(cat $N/ifaces/eth1/addr/list)" \
    --run "rm /tmp/testnetd.dhcp" \
    --run "sleep 15" \
    --run "echo END-ADDR \$(cat $N/ifaces/eth1/addr/list)" \
    --run "echo END-STATUS \$(grep eth1 /tmp/dhcpd.status)" \
    > /dev/null 2>&1 || rc=$?
log="$(tr -d '\r' < images/qemu-test.log | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g;s/\x1b\][^\x07]*\x07//g')"
[ "$rc" = 0 ] || { echo "QEMU run failed (rc $rc), see images/qemu-test.log" >&2; exit 1; }

fail=0
check() { # <name> <extended regex on a whole line>
    if grep -aqE "^$2\$" <<< "$log"; then echo "pass  $1"; else echo "FAIL  $1 (no line matching $2)"; fail=1; fi
}
check "boot dhcpd running first"     "BOOT-DHCPD 1"
check "lease"                         "UP-ADDR 10\.0\.9\.2/24"
check "log: lease time and T1"        "DHCP: eth1 lease 20 s, renewal after 10 s"
between="$(sed -n '/^RENEW-A$/,/^RENEW-B$/p' <<< "$log")"
renewals="$(grep -acE '^DHCP: eth1 renewed 10\.0\.9\.2$' <<< "$between" || true)"
if [ "$renewals" -ge 2 ]; then echo "pass  renewed $renewals times in 25 s"; else echo "FAIL  renewed $renewals times in 25 s (want 2 or more)"; fail=1; fi
check "status bound while renewing"   "UP-STATUS eth1: bound 10\.0\.9\.2/24 via 10\.0\.9\.1"
check "log: renewal not answered"     "dhcpd: eth1: renewal not answered, asking again every 30 s until the lease ends in [0-9]+ s"
check "log: lease ended"              "DHCP: eth1 lease ended, 10\.0\.9\.2/24 and its routes removed"
check "lease ended: no address"       "OFF-ADDR Not configured"
check "lease ended: no default route" "OFF-DEFAULT 0"
check "new lease when it answers"     "ON-ADDR 10\.0\.9\.2/24"
check "default route back"            "ON-DEFAULT default via 10\.0\.9\.1 dev eth1 .*"
check "log: NAK"                      "DHCP: eth1 lease refused \(NAK\), 10\.0\.9\.2/24 and its routes removed"
check "NAK: no address"               "NAK-ADDR Not configured"
check "lease again after the NAKs"    "END-ADDR 10\.0\.9\.2/24"
check "status bound at the end"       "END-STATUS eth1: bound 10\.0\.9\.2/24 via 10\.0\.9\.1"
grep -aE "^(DHCP|dhcpd):" <<< "$log" | grep -v "MAC\|sent\|option" | head -30
[ "$fail" = 0 ] && echo "dhcpd renewal test: pass" || { echo "dhcpd renewal test: FAIL, see images/qemu-test.log"; exit 1; }
