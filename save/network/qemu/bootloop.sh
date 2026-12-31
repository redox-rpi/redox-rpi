#!/bin/bash
# Boot one image N times in QEMU; a boot is bad when devshd or ping does not
# come within the timeout. Usage: bootloop.sh <image> <boots> [tag]
img=$1; n=$2; tag=${3:-loop}
. ~/.cargo/env
Q=~/zrtl-q; cd $Q
out=$Q/logs/$tag; mkdir -p $out
good=0; bad=0
for i in $(seq $n); do
    start=$(date +%s)
    if DEVSH_PORT=12397 SSH_PORT=12398 timeout 300 scripts/qemu-raspi3b.sh --image "$img" --usb-net --data \
        --expect "devshd: listening" --expect "redox login:" --run "ping -c 1 10.0.2.2" --timeout 200 \
        > $out/run-$i.txt 2>&1 && grep -aq "1 packets received" images/qemu-test.log; then
        good=$((good+1)); r=good
    else
        bad=$((bad+1)); r=BAD; cp images/qemu-test.log $out/bad-$i.log
    fi
    echo "boot $i: $r in $(( $(date +%s) - start )) s (good $good bad $bad)"
done
