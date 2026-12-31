#!/usr/bin/env bash
# QEMU test for #644, pipe case in the background, then the threads left.
cd $WORK/redox-rpi-pi400-wt/oom
CR=$'\r'
scripts/qemu-raspi3b.sh --test --timeout 1400 \
  --run "free" \
  --run "${CR} oomtest pipe &" \
  --run "${CR} sleep 40" \
  --run "${CR} grep -i oomtest /scheme/sys/context" \
  --run "${CR} free"
