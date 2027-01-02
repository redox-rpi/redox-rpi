#!/bin/bash
set -e
cd ~/redox-rpi-rel && git checkout -q --detach 00bca1dc
echo "start $(date -u) $(git rev-parse --short HEAD)"
bash -lc "scripts/build-image.sh --release-netboot --release v0.9.0 --experiment timesync --experiment rpi-fb --experiment orbital --experiment orbital-apps --experiment cosmic-apps-source --experiment desktop --experiment tcc --experiment sound --experiment hdmi-audio --experiment wifi --experiment pkg-hold --experiment pkg-repo"
echo "image done $(date -u)"
rm -rf keep/pkg-v090
bash -lc "scripts/publish-pkg-repo.sh --flat --out keep/pkg-v090"
echo "pkg done $(date -u)"
bash -lc "scripts/make-sdcard.sh --direct upstream/redox/build/aarch64/release-netboot/harddrive.img --card-root --family redox-rpi"
echo "card done $(date -u)"
ls -la build/*.img* 2>/dev/null | tail -5
