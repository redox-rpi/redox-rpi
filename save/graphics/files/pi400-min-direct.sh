#!/bin/bash
# Pi 400 daily card (family redox-rpi-pi400-min-direct) from origin/main, successor of dev-328., with --pkg-repo pi400-min-direct.
cd ~/redox-rpi-graphics || exit 1
. ~/.cargo/env; export PYTHONDONTWRITEBYTECODE=1
R=$PWD; H=$R/keep/st-hold; mkdir -p $H
back() { cd $R; git checkout -q -- patches/experiments; git checkout -q usb-mouse-stall; for e in ffmpeg-bench video-player; do if [ -d $H/$e/clips ]; then mkdir -p $R/patches/experiments/$e; mv $H/$e/clips $R/patches/experiments/$e/clips; fi; done; ls -d $R/patches/experiments/{ffmpeg-bench,video-player}/clips; echo ALLDONE; }
trap back EXIT
for e in ffmpeg-bench video-player; do if [ -d patches/experiments/$e/clips ]; then mkdir -p $H/$e; mv patches/experiments/$e/clips $H/$e/clips; rmdir patches/experiments/$e 2>/dev/null; fi; done
git fetch -q origin main && git checkout -q --detach FETCH_HEAD || exit 1; git log -1 --format="%h %ci %s"
U=upstream/redox

E=""; for e in pi400 pi400-mem timesync rpi-fb sound wifi keyboard-de redox-fatfs2 orbital orbital-apps cosmic-apps-source desktop sdl1-orbital tuxtype netsurf desktop-via-pkg pkg-hold pkg-repo; do E="$E --experiment $e"; done
nice -n 10 scripts/with-build-lock.sh scripts/build-image.sh --no-test-experiments --sdcard --keymap de $E --pkg-repo pi400-min-direct > logs/p400d-build.log 2>&1
B=$?; echo "build exit $B"; [ $B = 0 ] || { grep -a -A12 -E "^error" logs/p400d-build.log | head -40; tail -15 logs/p400d-build.log; exit 1; }
M=$(readlink -f build/manifests/sdcard-latest.toml); echo "MANIFEST $M"; grep -E "^build_id|^experiments" $M
K=keep/p400d2; rm -rf $K; mkdir -p $K; cp $M $K/manifest.toml; cp $U/build/aarch64/sdcard/harddrive.img $K/harddrive.img
nice -n 10 scripts/make-sdcard.sh --direct $K/harddrive.img --card-root --board pi4 --keymap de --family redox-rpi-pi400-min-direct --manifest $K/manifest.toml --out $K/card.img > logs/p400d-card.log 2>&1
C=$?; echo "card exit $C"; tail -5 logs/p400d-card.log; ls -la $K
