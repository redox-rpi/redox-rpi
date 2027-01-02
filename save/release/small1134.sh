#!/bin/bash
# #1134: the release set with the desktop experiments as --pkg-only, not a release build
set -e
cd ~/redox-rpi-rel
echo "start $(date -u) $(git rev-parse --short HEAD)"
bash -lc "scripts/build-image.sh --release-netboot --no-test-experiments --log-server off --experiment timesync --experiment rpi-fb --pkg-only orbital --pkg-only orbital-apps --pkg-only cosmic-apps-source --pkg-only desktop --experiment desktop-via-pkg --experiment tcc --experiment sound --experiment hdmi-audio --experiment wifi --experiment pkg-hold --experiment pkg-repo"
echo "image done $(date -u)"
rm -rf keep/pkg-small
bash -lc "scripts/publish-pkg-repo.sh --flat --out keep/pkg-small --image upstream/redox/build/aarch64/release-netboot/harddrive.img"
for c in rpi-desktop rpi-games cosmic-files cosmic-icons hicolor-icon-theme; do
  bash -lc "scripts/publish-pkg-repo.sh --flat --out keep/pkg-small --closure $c" 2>&1 | tail -1
done
echo "pkg done $(date -u)"
bash -lc "scripts/make-sdcard.sh --direct upstream/redox/build/aarch64/release-netboot/harddrive.img --card-root --family redox-rpi"
echo "card done $(date -u)"
ls -la upstream/redox/build/aarch64/release-netboot/harddrive.img build/*.img* 2>/dev/null
