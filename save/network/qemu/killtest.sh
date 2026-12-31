#!/bin/bash
# killtest.sh <image> <out>: boot in QEMU, kill -s CONT netstack 5 times,
# then check netstack runs and devsh (TCP through netstack) still answers.
set -u
img=$1; out=$2
cd "${REDOX_RPI:?a redox-rpi checkout}"
export DEVSH_PORT=12763 SSH_PORT=12764
cp "$img" $out-run.img; : > $out-console.log
timeout 900 scripts/qemu-raspi3b.sh --usb-net --image $out-run.img > $out-console.log 2>&1 &
q=$!
for _ in $(seq 300); do tr -d "\r" < $out-console.log | grep -aq "redox login:" && break; sleep 2; done
for _ in $(seq 60); do python3 scripts/devsh.py 127.0.0.1 $DEVSH_PORT true > /dev/null 2>&1 && break; sleep 2; done
D() { timeout 120 python3 scripts/devsh.py 127.0.0.1 $DEVSH_PORT "$@"; }
pid=$(D "ps" | tr -d "\r\000" | awk "\$NF ~ /\/netstack\$/ && \$1 ~ /^[0-9]+\$/ {print \$1; exit}")
echo "netstack pid: ${pid:-none}"
for i in 1 2 3 4 5; do D "kill -s CONT $pid; echo rc=\$?" | grep rc=; sleep 1; done
sleep 3
after=$(D "ps" | tr -d "\r\000" | awk "\$NF ~ /\/netstack\$/ && \$1 ~ /^[0-9]+\$/ {print \$1; exit}")
echo "netstack after: ${after:-none}"
if [ -n "$pid" ] && [ "$after" = "$pid" ]; then echo "RESULT PASS netstack $pid survived 5x SIGCONT, devsh still answers"; else echo "RESULT FAIL netstack before ${pid:-none} after ${after:-none}"; fi
grep -a "smolnetd\|smoltcpd\|netstack" $out-console.log | tail -5
pkill -f "hostfwd=tcp::$DEVSH_PORT-" 2>/dev/null; wait $q 2>/dev/null; rm -f $out-run.img
