#!/usr/bin/env bash
# #678 0059: build with 0059 + fmap-fault-fix + mmap-stop, run mmapstop cases.
cd $WORK/redox-rpi-pi400-wt/oom || exit 1
scripts/build-image.sh --allow-dirty --experiment fmap-fault-fix --experiment mmap-stop > $WORK/redox-rpi-pi400/keep/b678.log 2>&1 || { echo build failed; grep -a -E "^error|error\[" $WORK/redox-rpi-pi400/keep/b678.log | head; tail -5 $WORK/redox-rpi-pi400/keep/b678.log; exit 1; }
tail -1 $WORK/redox-rpi-pi400/keep/b678.log
CR=$'\r'
scripts/qemu-raspi3b.sh --test --timeout 900 --run "sleep 15" \
  --run "${CR} mmapstop -s none; echo RC-shared \$?" \
  --run "${CR} mmapstop none; echo RC-none \$?" \
  --run "${CR} mmapstop kill; echo RC-kill \$?" \
  --run "${CR} mmapstop stop; echo RC-stop \$?" \
  --run "${CR} free" > /dev/null 2>&1
echo "qemu rc=$?"
tr -d '\r' < images/qemu-test.log | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g;s/\x1b\][^\x07]*\x07//g' | grep -a -E "^RC-|mmapstop:|PANIC|panic|todo|^Mem:" | tail -30
