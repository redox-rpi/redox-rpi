#!/usr/bin/env bash
# QEMU check for #642: boot with USB networking, then free, schemes, errors.
# $1 = worktree, $2 = label
cd "$1"
CR=$'\r'
scripts/qemu-raspi3b.sh --usb-net --test --timeout 600 \
  --run "sleep 30" --run "${CR} free" --run "${CR} ls /scheme/" \
  --run "${CR} ps | wc -l" --run "${CR} ifconfig"
L=images/qemu-test.log
echo "== $2"
grep -a -E "^Mem:|total" $L | tail -2
grep -a -i -E "not found|failed|error|panic" $L | grep -v "echo\|redoxfs\] \|disk.mmc/0p1\|RedoxFS: IO ERROR" | sort | uniq -c | head -20
grep -a -E "dwc2d|gpiod|i2cd|spid|pwmaudiod|switchroot|dhcpd" $L | cut -c1-120 | head -14
n=$(grep -a -n "ls /scheme/; " $L | tail -1 | cut -d: -f1); tail -n +$n $L | sed "s/\x1b\[[0-9;?]*[a-zA-Z]//g" | tr "\r" "\n" | grep -v "^root:~#\|^\s*$\|^>>>" | head -30
