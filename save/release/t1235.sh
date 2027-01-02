#!/usr/bin/env bash
# #1235: switch experiment sets in one clone, no manual deletes.
set -u; C=~/redox-rpi-rel; R=~/rpi-project/release; O=$R/t1235; mkdir -p $O; cd $C || exit 1
pgrep -f "^(/usr/bin/)?bash .*$C/scripts/build-image.sh" >/dev/null && { echo "FAIL build runs"; echo T1235-DONE; exit 1; }
git fetch -q origin half-patched-1235 && git checkout -q --detach FETCH_HEAD && git log -1 --format="branch %h"
REL="--experiment rpi-fb --pkg-only orbital --pkg-only orbital-apps --pkg-only cosmic-apps-source --pkg-only desktop --experiment desktop-via-pkg --experiment tcc --experiment sound --experiment wifi --experiment pkg-hold --experiment pkg-repo"
X=upstream/redox
step() { # name, options
  local n=$1; shift
  scripts/build-image.sh "$@" > $O/$n.log 2>&1; local rc=$?
  echo "$n rc=$rc $(grep -a '^build v' $O/$n.log | tail -1 | cut -c1-60)"
  grep -aE "source differs|source removed|patch set changed|would create|cook [a-z0-9-]+ - failed|relibc differs" $O/$n.log | sort | uniq -c | sed 's/^/   /'
  [ -d $X/recipes/core/base/source/drivers/net/bcm2835-sdiod ] && echo "   base source has bcm2835-sdiod" || echo "   base source WITHOUT bcm2835-sdiod"
  f=$(find $X/recipes/other/wifi/target -path "*stage/usr/lib/drivers/bcm2835-sdiod" 2>/dev/null | head -1); [ -n "$f" ] && echo "   wifi stage has the driver"
}
step 0-zero-stop --zero2w --experiment rpi-fb
grep -aA4 "If nobody edited" $O/0-zero-stop.log | sed "s/^/   /"
grep -a "^  rm -rf " $O/0-zero-stop.log | while read -r cmd; do eval "$cmd"; echo "   done: $cmd"; done
step 1-zero --zero2w --experiment rpi-fb
step 2-rel --release-netboot $REL
step 3-net --experiment rpi-fb --experiment tcc
step 4-zero --zero2w --experiment rpi-fb
step 5-rel --release-netboot $REL
echo bogus > $X/prefix/aarch64-unknown-redox/.redox-rpi-sysroot-relibc; echo "sysroot stamp set to bogus"
step 6-net-sysroot --experiment rpi-fb --experiment tcc
step 7-rel --release-netboot $REL
git checkout -q --detach 51391216; echo T1235-DONE
