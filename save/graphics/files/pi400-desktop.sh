#!/bin/bash
# Pi 400 daily card (family redox-rpi-pi400-daily), branch pi400-daily-0101 = main 6554ba99 + daily patches.
cd ~/redox-rpi-graphics || exit 1
. ~/.cargo/env; export PYTHONDONTWRITEBYTECODE=1
R=$PWD; H=$R/keep/st-hold; mkdir -p $H
back() { cd $R; git checkout -q -- patches/experiments; git checkout -q usb-mouse-stall; for e in ffmpeg-bench video-player; do if [ -d $H/$e/clips ]; then mkdir -p $R/patches/experiments/$e; mv $H/$e/clips $R/patches/experiments/$e/clips; fi; done; ls -d $R/patches/experiments/{ffmpeg-bench,video-player}/clips; echo ALLDONE; }
trap back EXIT
for e in ffmpeg-bench video-player; do if [ -d patches/experiments/$e/clips ]; then mkdir -p $H/$e; mv patches/experiments/$e/clips $H/$e/clips; rmdir patches/experiments/$e 2>/dev/null; fi; done
git checkout -q pi400-daily-0101 || exit 1; git log -1 --format="%h %s"; git status --short | grep -v "^??"
U=upstream/redox

E=""; for e in pi400 pi400-mem timesync rpi-fb sound wifi keyboard-de redox-fatfs2 orbital orbital-apps cosmic-apps-source desktop desktop-autologin pi400-daily quiet-boot pkg-hold pkg-repo; do E="$E --experiment $e"; done
nice -n 10 scripts/with-build-lock.sh scripts/build-image.sh --no-test-experiments --sdcard --keymap de $E --pkg-repo pi400-min-direct > logs/p4d-build.log 2>&1
B=$?; echo "build exit $B"; [ $B = 0 ] || { grep -a -B3 -A12 -E "^error|FAILED|does not apply" logs/p4d-build.log | head -60; tail -15 logs/p4d-build.log; exit 1; }
M=$(readlink -f build/manifests/sdcard-latest.toml); echo "MANIFEST $M"; grep -E "^build_id|^experiments|^dirty|^commit" $M
K=keep/p4d; rm -rf $K; mkdir -p $K; cp $M $K/manifest.toml; cp $U/build/aarch64/sdcard/harddrive.img $K/harddrive.img
nice -n 10 scripts/make-sdcard.sh --direct $K/harddrive.img --card-root --data-size 0 --board pi4 --keymap de --family redox-rpi-pi400-daily --manifest $K/manifest.toml --out $K/card.img > logs/p4d-card.log 2>&1
C=$?; echo "card exit $C"; tail -6 logs/p4d-card.log
off=$(( $(sfdisk -d $K/card.img | grep "card.img1" | sed "s/.*start= *\([0-9]*\).*/\1/") * 512 ))
mtype -i $K/card.img@@$off ::/cmdline.txt | tr -d "\n" > $K/cmdline.txt; printf " quiet VC4D_CHECK=off\n" >> $K/cmdline.txt
mcopy -o -i $K/card.img@@$off $K/cmdline.txt ::/cmdline.txt; echo "cmdline: $(mtype -i $K/card.img@@$off ::/cmdline.txt)"
ls -la $K
