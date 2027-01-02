#!/bin/bash -l
# Trial for v0.10.1: the tag v0.10.0 plus the one netstack line (#1293), same options. Which packages change? Publishes nothing.
source ~/.cargo/env; set -eE; R=~/rpi-project/release; C=~/redox-rpi-rel; V=$R/v0101; exec > $V/build.log 2>&1
trap 'echo "T-END rc $?"' EXIT
cd $C; git diff --quiet; git checkout -q --detach 5b2d54ef; X=upstream/redox; S=$X/recipes/core/base/source/netstack/src/scheme/mod.rs
P=patches/base/0251-netstack-the-clock-for-smoltcp-runs-trial.patch
# as for rc3: core recipes fresh (#1235); pkgutils was built with two more patches for Test 1135
(cd $X; for p in base relibc pkgutils; do rm -rf recipes/core/$p/source recipes/core/$p/target repo/aarch64-unknown-redox/$p.*; done; rm -rf recipes/other/wifi/target repo/aarch64-unknown-redox/wifi.*)
echo "build $(git describe) $(date -u)"
scripts/build-image.sh --release-netboot --no-store --release v0.10.1-rc9 --experiment rpi-fb --pkg-only orbital --pkg-only orbital-apps --pkg-only cosmic-apps-source --pkg-only desktop --experiment desktop-via-pkg --experiment tcc --experiment sound --experiment wifi --experiment pkg-hold --experiment pkg-repo > $V/build-full.log 2>&1 || { tail -15 $V/build-full.log; exit 1; }
echo "built $(date -u)"; cp $X/build/aarch64/release-netboot/harddrive.img $V/trial.img
rm -rf $V/pkg-all; scripts/publish-pkg-repo.sh --flat --out $V/pkg-all --image $V/trial.img | tail -3
scripts/publish-pkg-repo.sh --flat --out $V/pkg-all --closure rpi-desktop --closure rpi-games --closure cosmic-files --closure cosmic-icons --closure hicolor-icon-theme | tail -3
echo "=== packages that differ from v0.10.0"; diff keep/pkg-v0100-final/repo.toml $V/pkg-all/repo.toml || true
