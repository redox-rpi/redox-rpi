#!/bin/bash -l
# after the nightly window (05:05 UTC): build clk-v0100-fix2, then the QEMU check
cd ~/rpi-project/release; s=$(( $(date -u -d "2026-12-20 05:05" +%s) - $(date +%s) )); [ $s -gt 0 ] && sleep $s
bash -l ./clk0100b.sh fdf64f94517b55c4a968362357a25a5e11c6bd64 clk-v0100-fix2
python3 -I clkq.py clk-v0100-fix2 5195 > clkq-fix2.log 2>&1; echo WAIT-END >> clkq-fix2.log
