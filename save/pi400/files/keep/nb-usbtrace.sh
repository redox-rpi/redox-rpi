#!/usr/bin/env bash
# Build the before/after netboot images for the usb-trace queue row, after the card build.
set -e
cd $WORK/redox-rpi-pi400

# save the after card



for v in after; do
  git stash -u -q -- patches/experiments/usb-trace
  git switch -q -C nb-$v origin/main
  git -c user.name=stephan-xyz -c user.email=stephan@zehrer.xyz merge -q --no-edit origin/usbhubd-retry
  if [ $v = after ]; then git -c user.name=stephan-xyz -c user.email=stephan@zehrer.xyz merge -q --no-edit origin/xhcid-concurrent origin/usbhidd-idle; fi
  git stash pop -q
  scripts/with-build-lock.sh scripts/build-image.sh --allow-dirty --experiment pi400 --experiment usb-trace > build-nb-$v-0020.log 2>&1
  mkdir -p keep/usbtrace-nb-$v-0020-stage
  m=$(grep -a "^build v" build-nb-$v-0020.log | tail -1 | sed 's/.*manifest //')
  gzip -c upstream/redox/build/aarch64/minimal/harddrive.img > keep/usbtrace-nb-$v-0020-stage/harddrive.img.gz
  cp "$m" keep/usbtrace-nb-$v-0020-stage/manifest.toml
  (cd keep/usbtrace-nb-$v-0020-stage && sha256sum harddrive.img.gz manifest.toml > SHA256SUMS)
  grep -a "^build v" build-nb-$v-0020.log | tail -1
done
echo ALLDONE
