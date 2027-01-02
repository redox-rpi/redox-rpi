#!/bin/bash
# v0.10.0-rc1: small release card (#1134), release set without hdmi-audio (#1153)
set -e
cd ~/redox-rpi-rel && git fetch -q --tags origin main && git checkout -q --detach FETCH_HEAD
echo "start $(date -u) $(git rev-parse --short HEAD)"
bash -lc "scripts/build-image.sh --release-netboot --release v0.10.0-rc1 --experiment timesync --experiment rpi-fb --pkg-only orbital --pkg-only orbital-apps --pkg-only cosmic-apps-source --pkg-only desktop --experiment desktop-via-pkg --experiment tcc --experiment sound --experiment wifi --experiment pkg-hold --experiment pkg-repo"
echo "image done $(date -u)"
img=upstream/redox/build/aarch64/release-netboot/harddrive.img
rm -rf keep/pkg-v0100-rc1
bash -lc "scripts/publish-pkg-repo.sh --flat --out keep/pkg-v0100-rc1 --image $img"
bash -lc "scripts/publish-pkg-repo.sh --flat --out keep/pkg-v0100-rc1 --closure rpi-desktop --closure rpi-games --closure cosmic-files --closure cosmic-icons --closure hicolor-icon-theme" 2>&1 | tail -3
echo "pkg done $(date -u)"
bash -lc "scripts/make-sdcard.sh --direct $img --card-root --family redox-rpi"
echo "card done $(date -u)"
ls -la build/*.img* 2>/dev/null | tail -5
echo ALL-DONE
