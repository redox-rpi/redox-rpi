#!/bin/bash
# #1651 (Orbital 0003, #1650): Pi 400 netboot image like Test 1360 (video-cursor-bench), with the patch.
# Rebuild with experiments pi400 and pi400-mem (the first build lacked them: GIC fix, Tests 1360/1378 hung).
cd ~/redox-rpi-graphics || exit 1
. ~/.cargo/env; export PYTHONDONTWRITEBYTECODE=1
SHA=b2c6e65096622c22e0dbe9bff5523a902706a3b0
R=$PWD; H=$R/keep/st-hold; mkdir -p $H
back() { cd $R; git checkout -q usb-mouse-stall; for e in ffmpeg-bench; do if [ -d $H/$e/clips ]; then mkdir -p $R/patches/experiments/$e; mv $H/$e/clips $R/patches/experiments/$e/clips; fi; done; ls -d $R/patches/experiments/{ffmpeg-bench,video-player}/clips; echo ALLDONE; }
trap back EXIT
for e in ffmpeg-bench; do if [ -d patches/experiments/$e/clips ]; then mkdir -p $H/$e; mv patches/experiments/$e/clips $H/$e/clips; rmdir patches/experiments/$e 2>/dev/null; fi; done
git fetch -q origin orbital-input-1650 main && git checkout -q --detach $SHA || exit 1; git log -1 --format="%h %s"; ls patches/experiments/video-player/clips | head -3
U=upstream/redox
rm -rf $U/recipes/core/base/{source,target} $U/recipes/core/kernel/{source,target}; rm -f $U/repo/aarch64-unknown-redox/{base,kernel}.*; rm -rf $U/recipes/other/vc4d/{source,target} $U/recipes/other/ddc/{source,target} $U/recipes/gui/orbital/{source,target}; rm -f $U/repo/aarch64-unknown-redox/{vc4d,ddc,orbital}.*
X=""; for e in pi400 pi400-mem vc4d vc4d-trace pointer-bench orbital desktop video-player; do X="$X --experiment $e"; done
nice -n 10 scripts/with-build-lock.sh scripts/build-image.sh --keymap de $X > logs/orb1650b-build.log 2>&1
B=$?; echo "build exit $B"; [ $B = 0 ] || { grep -a -A12 -E "^error" logs/orb1650b-build.log | head -40; tail -15 logs/orb1650b-build.log; exit 1; }
grep -c "notify_reads" $U/recipes/gui/orbital/source/src/core.rs; grep -c "cursor_batch" $U/recipes/gui/orbital/source/src/scheme.rs
K=keep/orb1650b-pi400-netboot; rm -rf $K; mkdir -p $K
gzip -c $U/build/aarch64/minimal/harddrive.img > $K/harddrive.img.gz; cp "$(readlink -f build/manifests/netboot-latest.toml)" $K/manifest.toml
(cd $K; sha256sum harddrive.img.gz manifest.toml > SHA256SUMS; sha256sum -c SHA256SUMS); grep -E "^build_id|^experiments" $K/manifest.toml
