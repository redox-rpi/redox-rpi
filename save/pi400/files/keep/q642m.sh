#!/usr/bin/env bash
# #642: boot time to login and free after 30 s, 2 boots per worktree.
CR=$'\r'
for wt in oom initfs; do for i in 1 2; do
  cd $WORK/redox-rpi-pi400-wt/$wt
  r=$(scripts/qemu-raspi3b.sh --test --timeout 600 --run "sleep 30" --run "${CR} free" 2>&1 | grep "PASS after")
  m=$(grep -a "^Mem:" images/qemu-test.log | tail -1)
  echo "$wt $i | ${r%%:*} | $m"
done; done
