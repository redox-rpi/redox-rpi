#!/bin/bash
# #1133: release set without hdmi-audio, then the sound QEMU check
set -e
cd ~/redox-rpi-rel
git fetch -q origin drop-hdmi-audio-1133 && git checkout -q --detach FETCH_HEAD
echo "start $(date -u) $(git rev-parse --short HEAD)"
bash -lc "scripts/build-image.sh --release-netboot --no-test-experiments --log-server off --experiment timesync --experiment rpi-fb --experiment orbital --experiment orbital-apps --experiment cosmic-apps-source --experiment desktop --experiment tcc --experiment sound --experiment wifi --experiment pkg-hold --experiment pkg-repo"
echo "image done $(date -u)"
img=upstream/redox/build/aarch64/release-netboot/harddrive.img
grep -a "experiments\|build_id" build/*.manifest.toml 2>/dev/null | head -4 || true
set +e
bash -lc "patches/experiments/sound/qemu-check.sh $img"
echo "sound check status $?"
echo "ALL-DONE $(date -u)"
