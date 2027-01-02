#!/bin/bash -l
# Real builds for #1191: four images of one commit, four manifests.
cd ~/redox-rpi-rel || exit 1
L=~/rpi-project/release/test1191; mkdir -p $L; : > $L/ids.txt
run() { n=$1; shift; touch $L/start; if scripts/build-image.sh "$@" > $L/$n.log 2>&1; then grep '^build ' $L/$n.log | tail -1 | sed "s/^/$n: /" >> $L/ids.txt; else echo "$n: FAILED" >> $L/ids.txt; echo "DONE-1191 failed" >> $L/ids.txt; exit 1; fi; }
run plain --log-server off
run de --log-server off --keymap de
run log --log-server 192.0.2.1
run rcA --release v0.0.0-rc1
run rcB --release v0.0.0
run again --log-server off
echo "DONE-1191 ok" >> $L/ids.txt
