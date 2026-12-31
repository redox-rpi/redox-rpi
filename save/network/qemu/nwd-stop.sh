#!/bin/bash
# QEMU: stop dwc2d, ping; the watch should name the stuck read and not raise
# the timer alarm.
cd ~/zrtl-q; . ~/.cargo/env
DEVSH_PORT=12397 SSH_PORT=12398 timeout 600 scripts/qemu-raspi3b.sh --image "$1" --usb-net --timeout 400 \
  --expect "devshd: listening" \
  --run "sleep 15" \
  --run 'let pid = "$(grep /bin/dwc2d /scheme/sys/context | cut -d " " -f1)"; echo PID $pid; kill -STOP $pid' \
  --run "ping -c 3 10.0.2.2 &" --run "sleep 45" \
  --run "grep -e netstack -e dwc2d /scheme/sys/context" > logs/nwd-stop.txt 2>&1
echo rc=$?
grep -a -E "netstack-watch|PID" images/qemu-test.log
