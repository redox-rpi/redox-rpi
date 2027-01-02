#!/bin/bash -l
source ~/.cargo/env; cd ~/redox-rpi-rel; R=~/rpi-project/release/hang
scripts/make-sdcard.sh --direct upstream/redox/build/aarch64/release-netboot/harddrive.img --card-root --root-free 1024 --out keep/own0100/my-card-1g.img > $R/own1g-card.txt 2>&1 || { tail -5 $R/own1g-card.txt > $R/out-own1g.txt; echo OWN1G-END >> $R/out-own1g.txt; exit 1; }
cd $R; python3 -u own.py own1g card=$HOME/redox-rpi-rel/keep/own0100/my-card-1g.img stall=900 "pkgs=rpi-desktop rpi-games" > out-own1g.txt 2>&1; echo OWN1G-END >> out-own1g.txt
