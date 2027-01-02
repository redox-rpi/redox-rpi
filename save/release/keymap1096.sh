#!/bin/bash
# scripts/test-keymap.sh on #1096's head, after the dev5 rebuild.
H=9317d481c368a8592c7c4c0e9b268e90e3f5aac4; R=~/rpi-project/release
fail() { echo "FAILED: $*"; echo KEYMAP-DONE; exit 1; }
until grep -q "^DEV5B-DONE" $R/dev5b.log; do pgrep -f "^bash -l ./dev5b.sh" >/dev/null || { sleep 5; grep -q "^DEV5B-DONE" $R/dev5b.log || fail "dev5b ended early"; }; sleep 10; done
grep -q "^BINARIES-OK" $R/dev5b.log || fail "dev5 not ok, clone left as it is"
while pgrep -f "^bash -l ./dev5b.sh" >/dev/null; do sleep 2; done
cd ~/redox-rpi-rel || fail cd
git diff --quiet || fail "tracked changes"
git checkout -q --detach $H || fail checkout
echo "head $(git rev-parse --short HEAD) $(date -u)"
X=upstream/redox
# #1041: the first run after an experiment that patches a core recipe leaves it bare; run the recipe step twice.
for i in 1 2; do scripts/build-image.sh --no-test-experiments --log-server off --recipes-only > $R/keymap-recipes$i.log 2>&1 || true; done
[ -s $X/.redox-rpi-recipes ] && grep "^core/" $X/.redox-rpi-recipes && fail "core recipe still listed"
rm -rf $X/recipes/core/userutils/{source,target} $X/repo/aarch64-unknown-redox/userutils.{pkgar,toml}
scripts/build-image.sh --release v0.10.0-rc1 --keymap de > $R/keymap-refuse.log 2>&1; echo "refusal exit $?: $(tail -1 $R/keymap-refuse.log)"
img=$X/build/aarch64/minimal/harddrive.img; K=$PWD/keep/keymap-1096; mkdir -p $K
scripts/build-image.sh --no-test-experiments --log-server off > $R/keymap-us-build.log 2>&1 || fail "us build: $(tail -2 $R/keymap-us-build.log)"
cp $img $K/us.img; grep -a "^build v\|source differs" $R/keymap-us-build.log
scripts/build-image.sh --no-test-experiments --log-server off --keymap de > $R/keymap-de-build.log 2>&1 || fail "de build: $(tail -2 $R/keymap-de-build.log)"
cp $img $K/de.img; grep -a "^build v\|source differs" $R/keymap-de-build.log; grep "^keymap" build/manifests/netboot-latest.toml
run() { echo "== $*"; scripts/test-keymap.sh "$@" 2>&1 | grep -aE "PASS|FAIL|rror"; echo "exit ${PIPESTATUS[0]}"; }
run $K/us.img
run --us $K/us.img
run --etc $K/de.img
run --override $K/de.img
echo KEYMAP-DONE
