#!/usr/bin/env bash
# #293: v0.4.1 release options plus tcc: netboot, SD card, Zero 2 W (timesync + tcc).
set -euo pipefail
source ~/.cargo/env
cd ~/redox-rpi-tcc
OPTS=(--experiment timesync --experiment rpi-fb --experiment orbital --experiment orbital-apps --experiment cosmic-apps-source --experiment desktop --experiment tcc)
mkdir -p keep
for v in netboot sdcard zero2w; do
  extra=(); d=minimal; o=("${OPTS[@]}")
  [ $v = sdcard ] && { extra=(--sdcard); d=sdcard; }
  [ $v = zero2w ] && { extra=(--zero2w); d=zero2w; o=(--experiment timesync --experiment tcc); }
  date -u +%T; scripts/build-image.sh "${extra[@]}" "${o[@]}" > logs/tcc-release-$v.log 2>&1
  tail -1 logs/tcc-release-$v.log
  id=$(grep "^build_id" "$(readlink -f build/manifests/$v-latest.toml)" | cut -d\" -f2)
  cp "$(readlink -f build/manifests/$v-latest.toml)" keep/rel-$v-$id.toml
  cp upstream/redox/build/aarch64/$d/harddrive.img keep/rel-$v-$id.img
  grep -E "Installing to RedoxFS|Install size" logs/tcc-release-$v.log | tail -2
done
date -u +%T; echo TCC-RELEASE-BUILD-DONE
