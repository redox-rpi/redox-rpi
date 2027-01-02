#!/bin/bash -l
# Tries the command of docs/packages.md "An image you built yourself" on the tag v0.10.0. Publishes nothing.
source ~/.cargo/env; R=~/rpi-project/release; C=~/redox-rpi-rel; X=upstream/redox; exec > $R/own0100.log 2>&1; trap 'echo "OWN-END rc $?"' EXIT; set -eE
cd $C; git diff --quiet; git checkout -q --detach v0.10.0
(cd $X; for p in base relibc pkgutils; do rm -rf recipes/core/$p/source recipes/core/$p/target repo/aarch64-unknown-redox/$p.*; done; rm -rf recipes/other/wifi/target repo/aarch64-unknown-redox/wifi.*)
date -u; nice -n 15 scripts/build-image.sh --release-netboot --release v0.10.0 --experiment rpi-fb --experiment desktop-via-pkg --experiment sound --experiment wifi --experiment pkg-hold --experiment pkg-repo > $R/own0100-build.log 2>&1 || { tail -15 $R/own0100-build.log; exit 1; }
mkdir -p keep/own0100; scripts/make-sdcard.sh --direct $X/build/aarch64/release-netboot/harddrive.img --card-root --out keep/own0100/my-card.img | tail -4; date -u
cd $R/hang; python3 - <<'P'
s=open("hang3.py").read()
i=s.index("if \"src\" in o:"); s=s[:i]+"out(q.run('pkg search rpi; cat /etc/pkg.d/40_redox-rpi; pkg --yes update &> /tmp/u.txt; tail -n 12 /tmp/u.txt',300))\n"+s[i:]
open("own.py","w").write(s)
P
python3 -u own.py own card=$C/keep/own0100/my-card.img stall=900 "pkgs=rpi-desktop rpi-games"
