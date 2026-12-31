#!/bin/bash
# PR #1781: vc4-prime on vc4d main bceeece1 (vc4d#75 + #76), build check, Pi 3B+ netboot image.
cd ~/redox-rpi-graphics || exit 1
. ~/.cargo/env; export PYTHONDONTWRITEBYTECODE=1
SHA=694133347b737c5a42087a33e5935142930616b2
R=$PWD; H=$R/keep/st-hold; mkdir -p $H
back() { cd $R; git checkout -q -- patches/experiments; git checkout -q usb-mouse-stall; for e in ffmpeg-bench video-player; do if [ -d $H/$e/clips ]; then mkdir -p $R/patches/experiments/$e; mv $H/$e/clips $R/patches/experiments/$e/clips; fi; done; ls -d $R/patches/experiments/{ffmpeg-bench,video-player}/clips; echo ALLDONE; }
trap back EXIT
for e in ffmpeg-bench video-player; do if [ -d patches/experiments/$e/clips ]; then mkdir -p $H/$e; mv patches/experiments/$e/clips $H/$e/clips; rmdir patches/experiments/$e 2>/dev/null; fi; done
git fetch -q origin vc4d-bump-1549 && git checkout -q --detach $SHA || exit 1; git log -1 --format="%h %s"
U=upstream/redox
rm -rf $U/recipes/core/base/{source,target} $U/recipes/core/kernel/{source,target}; rm -f $U/repo/aarch64-unknown-redox/{base,kernel}.*; rm -rf $U/recipes/other/vc4d/{source,target} $U/recipes/other/ddc/{source,target}; rm -f $U/repo/aarch64-unknown-redox/{vc4d,ddc}.*
X=""; for e in v3d-vc4 v3d21d vc4-ioctl mesa-vc4 drm-prime vc4-prime orbital desktop vc4-orbital pointer-bench; do X="$X --experiment $e"; done
nice -n 10 scripts/with-build-lock.sh scripts/build-image.sh $X > logs/r1781-build.log 2>&1
B=$?; echo "build exit $B"; [ $B = 0 ] || { grep -a -A12 -E "^error" logs/r1781-build.log | head -40; tail -15 logs/r1781-build.log; exit 1; }
(cd $U/recipes/other/vc4d/source && git log -1 --format=%h); grep -c "PRIME_FD_TO_HANDLE\|v3d21d-uncached" -r $U/recipes/other/vc4d/source/src/bin/v3d21d.rs
K=keep/r1781-3bp-netboot; rm -rf $K; mkdir -p $K
gzip -c $U/build/aarch64/minimal/harddrive.img > $K/harddrive.img.gz; cp "$(readlink -f build/manifests/netboot-latest.toml)" $K/manifest.toml
(cd $K; sha256sum harddrive.img.gz manifest.toml > SHA256SUMS; sha256sum -c SHA256SUMS); grep -E "^build_id|^experiments" $K/manifest.toml
