#!/bin/bash
# #81: many opens of a netstack scheme while netstack scans /scheme. $1 = image, $2 = tag.
cd ~/redox-rpi-zrtl
L='for i in 1..20000; read x < /scheme/netcfg/route/list; end'
SSH_PORT=12392 DEVSH_PORT=12391 scripts/with-build-lock.sh scripts/qemu-raspi3b.sh --image "$1" --usb-net --timeout 1500 \
  --run "sleep 15; ion -c '$L; echo LOOP-A-DONE' & ion -c '$L; echo LOOP-B-DONE' & ion -c '$L; echo LOOP-C-DONE' &" \
  --run "sleep 30; for k in 1..40; echo T \$k; ping -c 1 10.0.2.2; sleep 10; end; echo STRESS-END" > logs/nsstress-$2.log 2>&1
echo qemu=$?
perl -pe 's/\e\][^\a]*\a//g; s/\e\[[0-9;?]*[a-zA-Z]//g; s/\r/\n/g' images/qemu-test.log > logs/nsstress-$2-clean.log
grep -a "LOOP-.-DONE\|STRESS-END" logs/nsstress-$2-clean.log | grep -av "^root\|echo" | sort | uniq -c
grep -a "^T [0-9]" logs/nsstress-$2-clean.log | tail -1
grep -a -c "1 packets received" logs/nsstress-$2-clean.log
tail -2 logs/nsstress-$2.log
