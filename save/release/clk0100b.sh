#!/bin/bash -l
# #1293: two network-boot test images from one setup: v0.10.0, and v0.10.0 plus only the patch file of PR #1294. No release, publishes nothing.
source ~/.cargo/env; set -eE; R=~/rpi-project/release; C=~/redox-rpi-rel; exec > $R/clk0100b.log 2>&1
trap 'cd $C; git checkout -q --detach v0.10.0; echo "CLK-END rc $?"' EXIT
cd $C; git diff --quiet; git fetch -q origin 21fa034151487037c7eaa710b500e49e43e851bb; X=upstream/redox
fresh() { (cd $X; for p in base "$@"; do rm -rf recipes/core/$p/source recipes/core/$p/target repo/aarch64-unknown-redox/$p.*; done; rm -rf recipes/other/wifi/target repo/aarch64-unknown-redox/wifi.*); }
one() { # name
  echo "== $1: $(git describe) $(date -u)"; K=$C/keep/$1; mkdir $K
  scripts/build-image.sh --no-store --experiment wifi > $R/clk-$1.log 2>&1 || { tail -15 $R/clk-$1.log; exit 1; }
  M=$(readlink -f "$(ls -t build/manifests/*.toml | head -1)"); cp $M $K/manifest.toml; grep -E "^(build_id|commit|dirty|experiments)" $M; grep -E "base/02(50|55|59)" $M || true
  cp $X/build/aarch64/minimal/harddrive.img $K/harddrive.img; cp $X/recipes/core/base/target/aarch64-unknown-redox/stage/usr/bin/netstack $R/clk-$1.netstack
  cp $X/recipes/core/bootloader/target/aarch64-unknown-redox/stage/usr/lib/boot/bootloader-live.efi $K/; cp ~/zrtl-q/keep/pclk-21fa0341/3bp/ack-clock.py $K/
  cp $X/repo/aarch64-unknown-redox/repo.toml $R/clk-$1.repo.toml
  (cd $K; gzip -k1 harddrive.img; sha256sum * > SHA256SUMS; ls -la); }
git checkout -q --detach v0.10.0; REF=${1:?commit of PR 1294}; N=${2:?name}; git fetch -q origin $REF
git checkout $REF -- $(git diff --name-only v0.10.0 $REF -- patches/base | grep -E "/(0255|0259)-"); git diff --cached --name-only; [ $(git diff --cached --name-only | wc -l) = 2 ]; [ -z "$(git diff --cached --name-only -- $(git ls-files patches/base | grep -vE "/(0255|0259)-"))" ]
grep -h "^diff --git" patches/base/0255-* patches/base/0259-*
git -c user.name=stephan-xyz -c user.email=zehrer-xyz@users.noreply.github.com commit -qm "Test: v0.10.0 plus the two patches of #1294 (not for push)"
git diff --stat v0.10.0 HEAD; fresh; one $N
echo "== packages that differ"; diff $R/clk-clk-v0100-old.repo.toml $R/clk-$N.repo.toml || true
cmp $R/clk-clk-v0100-old.netstack $R/clk-$N.netstack && { echo "netstack is the same: patch not in"; exit 1; }
echo "done $(date -u)"
