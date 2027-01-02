#!/bin/bash
# v0.10.0-rc3 from main with #1236 (copy of rebuild-1190.sh). Publishes nothing.
# Usage: rc3-build.sh preflight | rc3 | rc3-net
set -u
R=~/rpi-project/release; C=~/redox-rpi-rel; X=upstream/redox
fail() { echo "FAILED: $*"; echo RC3B-DONE; exit 1; }
what=${1:?preflight, rc3 or rc3-net}
source ~/.cargo/env; cd $C || fail cd
git fetch -q origin main || fail fetch
M=$(git rev-parse FETCH_HEAD); echo "main ${M:0:8} $(date -u)"
has() { git cat-file -e "$M:$1" 2>/dev/null; }
git ls-tree --name-only "$M" patches/kernel/ | grep -q "/0093-.*frame-0" || fail "main has no kernel 0093 (#1195)"
has scripts/build-id.sh || fail "main has no build-id.sh (#1214)"
has scripts/test-dhcpd-ports.sh && git ls-tree --name-only "$M" patches/base/ | grep -q "netstack-give-an-automatic-port-back" || fail "main has no netstack port fix (#1224)"
has scripts/check-core-recipes.py || fail "main has no check-core-recipes.py (#1042)"
git ls-tree --name-only "$M" patches/base/ | grep -q "/0250-netstack-send-IP-packets-of-at-most-1400" || fail "main has no Wi-Fi MTU fix (#1236)"
git diff --quiet && git diff --cached --quiet || fail "tracked changes in the clone"
pgrep -f "^(/usr/bin/)?bash .*$C/scripts/build-image.sh" >/dev/null && fail "a build runs in this clone"
grep -H "^core/" $X/.redox-rpi-recipes && fail "a core recipe is in the list of the last build (#1041)"
echo "preflight ok"; [ "$what" = preflight ] && { echo RC3B-DONE; exit 0; }

case $what in
  rc3) ref=$M; net=--release-netboot
    opt="$net --no-store --release v0.10.0-rc3 --experiment rpi-fb --pkg-only orbital --pkg-only orbital-apps --pkg-only cosmic-apps-source --pkg-only desktop --experiment desktop-via-pkg --experiment tcc --experiment sound --experiment wifi --experiment pkg-hold --experiment pkg-repo" ;;
  rc3-net) # same commit and options with devshd, for the regression set (Quality)
    ref=$(sed -n 's/^commit = "\(.*\)"/\1/p' $R/rc3b-rc3-manifest.toml 2>/dev/null); [ -n "$ref" ] || fail "build rc3 first"
    opt="--no-store --release v0.10.0-rc3 --experiment rpi-fb --pkg-only orbital --pkg-only orbital-apps --pkg-only cosmic-apps-source --pkg-only desktop --experiment desktop-via-pkg --experiment tcc --experiment sound --experiment wifi --experiment pkg-hold --experiment pkg-repo" ;;
  soak) ref=$M; opt=""; for e in rpi-fb tcc sshd pkg-hold pkg-repo mdns dwc2d-netstats usb-hub-drop; do opt="$opt --experiment $e"; done ;;
  dev5) ref=homenode-dev5; opt="--release-netboot --no-test-experiments"; for e in rpi-fb tcc sshd pkg-hold pkg-repo mdns dwc2d-netstats usb-hub-drop homenode-admin; do opt="$opt --experiment $e"; done
    git merge-base --is-ancestor "$M" homenode-dev5 || fail "homenode-dev5 is not on this main yet (new branch from main plus d520b45d)" ;;
  *) fail "unknown step $what" ;;
esac
( cd $X && rm -rf recipes/core/base/source recipes/core/base/target recipes/core/relibc/source recipes/core/relibc/target recipes/other/wifi/target repo/aarch64-unknown-redox/base.* repo/aarch64-unknown-redox/relibc.* repo/aarch64-unknown-redox/wifi.* ) # #1235
git checkout -q $([ $what = dev5 ] || echo --detach) "$ref" || fail checkout
echo "options: $opt"
log=$R/rc3b-$what-build.log
scripts/build-image.sh $opt > "$log" 2>&1 || fail "build: $(tail -3 "$log")"
grep -a "^build v" "$log" | tail -1
grep -a "source differs" "$log" && fail "source drift"

echo "--- sources"
man=$(ls -t build/manifests/*.toml | while read -r f; do [ -L "$f" ] || { echo "$f"; break; }; done); cp "$man" $R/rc3b-$what-manifest.toml
grep -E "^(build_id|commit|dirty|experiments) " "$man"
grep -q '^dirty = "no"' "$man" || fail "dirty build"
grep -q "base/0250-netstack-send-IP-packets" "$man" || fail "manifest does not list base 0250 (#1236)"
grep -E "^experiments" "$man"
grep -q "kernel/0093-" "$man" || fail "manifest does not list kernel 0093"
grep -q "netstack-give-an-automatic-port-back" "$man" || fail "manifest does not list the netstack port fix (#1224)"
grep -q "sibling_addr == 0" $X/recipes/core/kernel/source/src/memory/mod.rs || fail "kernel source without 0093"
grep -q "ORDER_COUNT: u32 = 13" $X/recipes/core/kernel/source/src/memory/mod.rs || fail "kernel source without 0049"
python3 - "$X" <<'P' || fail "a core recipe lost its pin or patches (#1041)"
import glob,os,re,sys
bad=0
for d in sorted(glob.glob("patches/*/")):
    n=d.split("/")[1]; r=f"{sys.argv[1]}/recipes/core/{n}/recipe.toml"
    k=len(glob.glob(d+"*.patch"))
    if n=="experiments" or not k or not os.path.exists(r): continue
    t=open(r).read(); p=len(set(re.findall(r"[\w.+-]+\.patch",t))); rev=bool(re.search(r"^rev *=",t,re.M))
    print(f"{n}: {p} patches in the recipe, {k} in the repository, pinned {rev}")
    # pkgutils and netutils are built only when an option asks for them
    if (p<k or not rev) and n not in ("pkgutils","netutils"): bad=1
sys.exit(bad)
P

img=$(ls -t $X/build/aarch64/*/harddrive.img | head -1); echo "image $img"
echo "--- binaries in the image"
W=$(mktemp -d $R/scratch-1190.XXXX); mkdir $W/m; bad=0
read -r s c < <(partx -g -o START,SECTORS -t gpt "$img" | sort -k2 -n | tail -1)
dd if="$img" of=$W/p.img bs=512 skip=$s count=$c status=none
($X/build/fstools/bin/redoxfs $W/p.img $W/m >/dev/null 2>&1 &); sleep 4
[ -f $W/m/etc/passwd ] || { rm -rf $W; fail "root fs not mounted"; }
for b in su sudo login passwd ion coreutils; do t=$(file $W/m/usr/bin/$b | grep -oE "(statically|dynamically) linked"); echo "$b ${t:-missing}"; [ "$t" = "statically linked" ] || bad=1; done
strings -a $W/m/usr/bin/su | grep -q "^nscalled" && echo "su patch in" || { echo "su patch MISSING"; bad=1; }
fusermount -u $W/m; sleep 1; rm -rf $W
[ $bad = 0 ] || fail "binaries"
echo "built and checked; next by hand: QEMU boots, card, card check"; echo RC3B-DONE
