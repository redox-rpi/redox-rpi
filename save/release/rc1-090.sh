#!/bin/bash
set -e
cd ~/redox-rpi-rel
echo "start $(date -u) $(git rev-parse --short HEAD)"
bash -lc "scripts/build-image.sh --netboot --release v0.9.0-rc1 --experiment timesync --experiment rpi-fb --experiment orbital --experiment orbital-apps --experiment cosmic-apps-source --experiment desktop --experiment tcc --experiment sound --experiment hdmi-audio --experiment wifi --experiment pkg-hold --experiment pkg-repo"
echo "netboot done $(date -u)"
bash -lc "scripts/true
echo "card done $(date -u)"
