#!/usr/bin/env bash
# v0.9.0 rc1 fit check: release build of origin/main (or $1), report the RedoxFS fill level. Nothing published.
cd ~/redox-rpi-rel || exit 1
L=logs/fit-rc1; rm -rf $L; mkdir -p $L
git fetch -q origin ${1:-main} && git checkout -q --detach FETCH_HEAD
git log --oneline -1 > $L/commit.txt
E="--experiment timesync --experiment rpi-fb --experiment orbital --experiment orbital-apps --experiment cosmic-apps-source --experiment desktop --experiment tcc --experiment sound --experiment hdmi-audio --experiment wifi --experiment pkg-hold --experiment pkg-repo"
bash -lc "scripts/build-image.sh --release-netboot --release v0.9.0-rc0 $E" > $L/build.log 2>&1
echo "build exit $?" > $L/result.txt
grep -a "no space\|No space\|Installing to RedoxFS partition" $L/build.log | sed "s/\x1b\[[0-9;]*m//g" | sort -u >> $L/result.txt
I=upstream/redox/build/aarch64/release-netboot/harddrive.img
W=~/rpi-project/release/fit-check; mkdir -p $W/root
off=$(sfdisk -d $I | awk "/type=/ && !/type=(EF|U|C12A7328)/ {print}" | tail -1)
echo "partition line: $off" >> $L/result.txt
start=$(echo "$off" | sed -E "s/.*start= *([0-9]+).*/\1/"); size=$(echo "$off" | sed -E "s/.*size= *([0-9]+).*/\1/")
dd if=$I of=$W/p.img bs=512 skip=$start count=$size status=none
(build/fstools/bin/redoxfs $W/p.img $W/root > $W/rfs.log 2>&1 &); sleep 6
df -B1 $W/root | tail -1 >> $L/result.txt
fusermount3 -u $W/root; rm -f $W/p.img
