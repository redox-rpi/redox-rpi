#!/bin/bash
cd ~/redox-rpi-rel
E="--experiment timesync --experiment rpi-fb --experiment orbital --experiment orbital-apps --experiment cosmic-apps-source --experiment desktop --experiment tcc --experiment sound --experiment hdmi-audio --experiment wifi --experiment pkg-hold --experiment pkg-repo"
echo "start $(date -u) $(git rev-parse --short HEAD)"
bash -lc "scripts/build-image.sh --release v0.9.0-rc1 $E"; echo "netboot exit $? $(date -u)"
bash -lc "scripts/build-image.sh --release-netboot --release v0.9.0-rc1 $E"; echo "release-netboot exit $? $(date -u)"
