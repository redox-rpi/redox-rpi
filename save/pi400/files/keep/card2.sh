#!/usr/bin/env bash
set -e
cd $WORK/redox-rpi-pi400
until grep -q ALLDONE keep/nb-usbtrace2.log 2>/dev/null; do
  pgrep -f "keep/nb-usbtrace.sh" >/dev/null || { echo "netboot script ended without ALLDONE"; exit 1; }
  sleep 15
done
git stash -u -q -- patches/experiments/usb-trace
git switch -q usb-trace-card
git -c user.name=stephan-xyz -c user.email=stephan@zehrer.xyz merge -q --no-edit origin/xhcid-concurrent
git stash pop -q
git log --oneline -1
scripts/with-build-lock.sh scripts/build-image.sh --pi400-sdcard --allow-dirty --experiment pi400 --experiment rpi-fb --experiment desktop --experiment orbital --experiment orbital-apps --experiment cosmic-apps-source --experiment timesync --experiment netstack-watch --experiment keyboard-de --experiment usb-trace > build-trace3.log 2>&1
mkdir -p keep/usbtrace-after-0020
cp upstream/redox/build/aarch64/pi400-sdcard/harddrive.img keep/usbtrace-after-0020/harddrive.img
m=$(grep -a "^build v" build-trace3.log | tail -1 | sed 's/.*manifest //'); cp "$m" keep/usbtrace-after-0020/manifest.toml
grep -a "^build v" build-trace3.log | tail -1
echo CARDDONE
