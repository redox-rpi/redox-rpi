#!/usr/bin/env bash
# QEMU test for #644: each oomtest case on its own console line.
cd $WORK/redox-rpi-pi400-wt/oom
CR=$'\r'
scripts/qemu-raspi3b.sh --test --timeout 1400 \
  --run "free" \
  --run "${CR} oomtest" --run "${CR} echo rc1=\$?" \
  --run "${CR} oomtest -t 4" --run "${CR} echo rc2=\$?" \
  --run "${CR} oomtest pipe" --run "${CR} echo rc3=\$?" \
  --run "${CR} free" --run "${CR} grep -c oomtest /scheme/sys/context"
