#!/usr/bin/env bash
# #678: B = without 0061 (so the write blocks: tests 0060/0062), A = all patches.
cd $WORK/redox-rpi-pi400-wt/oom || exit 1
CR=$'\r'
mm() {
  scripts/qemu-raspi3b.sh --test --timeout 900 --run "sleep 15" \
    --run "${CR} mmapstop none; echo RC-none \$?" \
    --run "${CR} mmapstop -s none; echo RC-shared \$?" \
    --run "${CR} mmapstop kill; echo RC-kill \$?" \
    --run "${CR} mmapstop stop; echo RC-stop \$?" \
    --run "${CR} ps | grep -c mmapstop" --run "${CR} free" > /dev/null 2>&1
  echo "qemu rc=$?"
  tr -d '\r' < images/qemu-test.log | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g;s/\x1b\][^\x07]*\x07//g' | grep -a -E "^RC-|blocked|did not|reaped|killing PID|PANIC|panic|todo|^Mem:|^[0-9]+$" | tail -20
}
P=patches/kernel/0061-memory-a-write-to-a-present-page-of-a-private-file-m.patch
echo "=== B: without 0061"
mv $P $WORK/redox-rpi-pi400/keep/p642/
scripts/build-image.sh --allow-dirty --experiment mmap-stop > $WORK/redox-rpi-pi400/keep/b678b.log 2>&1; rc=$?
mv $WORK/redox-rpi-pi400/keep/p642/$(basename $P) $P
[ $rc = 0 ] || { echo build B failed; grep -a -E "^error" -A5 $WORK/redox-rpi-pi400/keep/b678b.log | head -30; exit 1; }
tail -1 $WORK/redox-rpi-pi400/keep/b678b.log
mm
echo "=== A: all patches"
scripts/build-image.sh --allow-dirty --experiment mmap-stop > $WORK/redox-rpi-pi400/keep/b678a.log 2>&1 || { echo build A failed; exit 1; }
tail -1 $WORK/redox-rpi-pi400/keep/b678a.log
mm
scripts/regression-qemu.sh 2>&1 | grep -E "^FAIL|pass, |regression set"
