#!/bin/bash -l
# v0.10.1-rc1 from the head of Network's PR against release-v0.10.1: image, packages, card, checks. No tag, publishes nothing.
# Usage: rc1-0101.sh <commit> <rc name> <keep dir name>
source ~/.cargo/env; set -eE; R=~/rpi-project/release; C=~/redox-rpi-rel; REF=$1; RC=$2; K=$C/keep/$3; PK=$C/keep/pkg-$3; OLD=$C/keep/pkg-v0100-final; X=upstream/redox
exec > $R/$3.log 2>&1; trap 'e=$?; echo "RC-END rc $e"' EXIT
[ $(date -u +%Y%m%d%H%M) -ge 202612200530 ] || { echo "before 05:30 UTC: Test 1117 measures on this host"; exit 1; }
cd $C; [ ! -e $K ]; [ ! -e $PK ]; git diff --quiet; git fetch -q origin $REF; git merge-base --is-ancestor v0.10.0 $REF
echo "=== changed against v0.10.0"; git diff --name-only v0.10.0 $REF
[ "$(git diff --name-only v0.10.0 $REF -- patches upstream.lock config tools | sort | sed 's,.*/\(02..\)-.*,\1,' | xargs)" = "0255 0259" ] || { echo "more than the two patches changes the image"; exit 1; }
git checkout -q --detach $REF
(cd $X; for p in base relibc pkgutils; do rm -rf recipes/core/$p/source recipes/core/$p/target repo/aarch64-unknown-redox/$p.*; done; rm -rf recipes/other/wifi/target repo/aarch64-unknown-redox/wifi.*)
O="--no-store --release $RC --experiment rpi-fb --pkg-only orbital --pkg-only orbital-apps --pkg-only cosmic-apps-source --pkg-only desktop --experiment desktop-via-pkg --experiment tcc --experiment sound --experiment wifi --experiment pkg-hold --experiment pkg-repo"
echo "=== build $(git describe) $(date -u)"; scripts/build-image.sh --release-netboot $O > $R/$3-build.log 2>&1 || { tail -15 $R/$3-build.log; exit 1; }
mkdir $K; cp $X/build/aarch64/release-netboot/harddrive.img $K/release-netboot.img
M=$(for f in $(ls -t build/manifests/*.toml); do [ -L $f ] || { echo $f; break; }; done); cp $M $K/release-netboot.manifest.toml; grep -E "^(build_id|commit|dirty|release|experiments) " $M; grep -q '^dirty = "no"' $M
cp $X/recipes/core/bootloader/target/aarch64-unknown-redox/stage/usr/lib/boot/bootloader-live.efi $K/
echo "=== packages"; cp -r $OLD $PK; scripts/publish-pkg-repo.sh --flat --out $PK --image $K/release-netboot.img | tail -2
diff <(sort $OLD/repo.toml) <(sort $PK/repo.toml) || true; P=build/tools/bin/pkgar; W=$(mktemp -d $R/rcw.XXXX)
for f in $PK/*.pkgar; do n=$(basename $f .pkgar); cmp -s $f $OLD/$n.pkgar && continue; mkdir $W/$n-o $W/$n-n; $P extract --pkey $OLD/id_ed25519.pub.toml --archive $OLD/$n.pkgar $W/$n-o; $P extract --pkey $OLD/id_ed25519.pub.toml --archive $f $W/$n-n; echo "-- $n differs in:"; diff -rq --no-dereference $W/$n-o $W/$n-n || true; done; rm -rf $W
echo "=== card"; scripts/make-sdcard.sh --direct $K/release-netboot.img --card-root --family redox-rpi --out $K/redox-rpi-$RC.img | tail -4
stat -c '%s %n' $K/*.img; for p in 1 2; do read -r s c < <(partx -g -o START,SECTORS -n $p $K/redox-rpi-$RC.img); echo "devshd in p$p: $(dd if=$K/redox-rpi-$RC.img bs=512 skip=$s count=$c status=none | grep -c -a devshd || true)"; done
(cd $K; sha256sum *.img *.toml *.efi > SHA256SUMS); echo "=== image done $(date -u)"
echo "=== the same with devshd, for the regression set"; scripts/build-image.sh $O > $R/$3-net-build.log 2>&1 || { tail -15 $R/$3-net-build.log; exit 1; }
cp $X/build/aarch64/minimal/harddrive.img $K/netboot-devshd.img; (cd $K; sha256sum *.img *.toml *.efi > SHA256SUMS); echo "all done $(date -u)"
