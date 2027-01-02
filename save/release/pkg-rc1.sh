#!/bin/bash
set -e
cd ~/redox-rpi-rel
echo "start $(date -u) $(git rev-parse --short HEAD)"
bash -lc "scripts/build-image.sh --release-netboot --release v0.9.0-rc1 --experiment timesync --experiment rpi-fb --experiment orbital --experiment orbital-apps --experiment cosmic-apps-source --experiment desktop --experiment tcc --experiment sound --experiment hdmi-audio --experiment wifi --experiment pkg-hold --experiment pkg-repo"
echo "image done $(date -u)"
rm -rf keep/pkg-v090-rc1
bash -lc "scripts/publish-pkg-repo.sh --flat --out keep/pkg-v090-rc1"
echo "pkg done $(date -u)"
