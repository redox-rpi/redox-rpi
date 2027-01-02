#!/bin/bash
cd ~/redox-rpi-rel
E="--experiment pi400 --experiment pi400-mem --experiment timesync --experiment rpi-fb --experiment orbital --experiment orbital-apps --experiment cosmic-apps-source --experiment desktop --experiment tcc --experiment sound --experiment hdmi-audio --experiment wifi --experiment pkg-hold --experiment pkg-repo"
echo "start $(date -u) $(git rev-parse --short HEAD)"
bash -lc "scripts/build-image.sh --no-test-experiments $E"; echo "pi400 exit $? $(date -u)"
