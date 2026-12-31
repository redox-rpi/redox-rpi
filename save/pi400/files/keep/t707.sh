#!/usr/bin/env bash
# #707: fork-shared 2 GiB fails with ENOMEM, then no leftover child in ps.
cd $WORK/redox-rpi-pi400-wt/oom || exit 1
scripts/build-image.sh --experiment oom-test > $WORK/redox-rpi-pi400/keep/b707.log 2>&1 || { echo build failed; grep -a -E "^error" -A6 $WORK/redox-rpi-pi400/keep/b707.log | head -30; exit 1; }
tail -1 $WORK/redox-rpi-pi400/keep/b707.log
CR=$'\r'
scripts/qemu-raspi3b.sh --test --timeout 900 --run "sleep 15" \
  --run "${CR} oomtest fork-shared; echo RC-2g \$?" \
  --run "${CR} ps | grep -c oomtest" \
  --run "${CR} oomtest fork-shared; echo RC-2g-again \$?" \
  --run "${CR} ps | grep -c oomtest" \
  --run "${CR} oomtest fork-shared 64; echo RC-64 \$?" \
  --run "${CR} ps | grep -c oomtest" \
  --run "${CR} free" > /dev/null 2>&1
echo "qemu rc=$?"
tr -d '\r' < images/qemu-test.log | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g;s/\x1b\][^\x07]*\x07//g' | grep -a -E "^RC-|^[0-9]+$|oomtest:|PANIC|panic|UNHANDLED|^Mem:" | tail -24
scripts/regression-qemu.sh 2>&1 | grep -E "^FAIL|pass, |regression set"
