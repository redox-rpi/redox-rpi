#!/bin/bash
# #81 hang after testnetd: QEMU run with ($1=with) or without ($1=without) testnetd, ~25 min.
cd ~/redox-rpi-zrtl
IMG=keep/nsm3-v0.4.0-dev-363-gd0e656c4.img
START="sleep 15; echo NOTESTNETD"
P2=""
if [ "$1" = with ]; then START="sleep 15; /usr/lib/drivers/testnetd &"; P2="ping -c 2 10.0.9.1;"; fi
LOOP="for i in 1..60; echo ROUND \$i; ping -c 2 10.0.2.2; $P2 cat /scheme/netcfg/ifaces/eth0/addr/list; for j in 1..30; ls / > /dev/null; end; sleep 15; end; cat /tmp/testnetd.log"
SSH_PORT=12392 DEVSH_PORT=12391 scripts/with-build-lock.sh scripts/qemu-raspi3b.sh --image $IMG --usb-net --timeout 2400 \
  --run "$START" --run "$LOOP" > logs/nsm-$1-qemu.log 2>&1
echo qemu=$?
perl -pe 's/\e\][^\a]*\a//g; s/\e\[[0-9;?]*[a-zA-Z]//g; s/\r/\n/g' images/qemu-test.log > logs/nsm-$1-clean.log
grep -a "ROUND" logs/nsm-$1-clean.log | grep -av "^root" | tail -1
grep -a -c "0.00% packet loss" logs/nsm-$1-clean.log
grep -a "packet loss" logs/nsm-$1-clean.log | grep -av " 0.00%" | head -3
grep -a "dhcp \|panic\|rror" logs/nsm-$1-clean.log | grep -av "redoxfs\|RedoxFS" | tail -5
tail -3 logs/nsm-$1-qemu.log
