#!/usr/bin/env bash
# PR #1034 evidence: normal release-netboot build passes the size check, a 384 MiB one is refused.
cd ~/redox-rpi-rel || exit 1
L=logs/979; mkdir -p $L
git checkout -q patches/experiments/pkg-repo/config.toml
git fetch -q origin netboot-size-979 && git checkout -q --detach FETCH_HEAD
git log --oneline -1 > $L/commit2.txt
: normal done
echo rerun > $L/result.txt
ls -l upstream/redox/build/aarch64/release-netboot/harddrive.img | awk "{print \"normal image bytes\", \$5}" >> $L/result.txt
mkdir -p patches/experiments/size-test-979
printf "# Temporary test of PR #1034: a 384 MiB network-boot image (as in Test 881).\n[general]\nfilesystem_size = 384\n" > patches/experiments/size-test-979/config.toml
echo "Temporary test experiment for PR #1034; removed after the test." > patches/experiments/size-test-979/README.md
bash -lc "scripts/build-image.sh --release-netboot --no-test-experiments --log-server off --experiment size-test-979 --allow-dirty" > $L/big2.log 2>&1
echo "big exit $?" >> $L/result.txt
grep -a "^error: the network-boot image" $L/big2.log >> $L/result.txt
ls -l upstream/redox/build/aarch64/release-netboot/harddrive.img | awk "{print \"big image bytes\", \$5}" >> $L/result.txt
rm -rf patches/experiments/size-test-979
git fetch -q origin main && git checkout -q --detach FETCH_HEAD
echo "clone now $(git log --oneline -1 | cut -c1-8), status: $(git status --short | grep -v "^?? keep/" | wc -l) changes" >> $L/result.txt
