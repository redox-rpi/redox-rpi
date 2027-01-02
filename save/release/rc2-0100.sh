#!/bin/bash -l
# v0.10.0-rc2: image, packages, card, then the same with devshd. Publishes nothing.
set -e
R=~/rpi-project/release; C=~/redox-rpi-rel; K=$C/keep/rc2-0100; T=$R/rc2-0100.log
exec > "$T" 2>&1
trap 'echo "RC2-END rc $?"' EXIT
[ ! -e "$K" ] || { echo "$K exists"; exit 1; }
[ ! -e "$C/keep/pkg-v0100-rc2" ] || { echo "packages exist"; exit 1; }
$R/rebuild-1190.sh rc2
cd $C; mkdir -p $K
img=upstream/redox/build/aarch64/release-netboot/harddrive.img
cp $img $K/release-netboot.img; cp $R/rebuild-1190-rc2-manifest.toml $K/release-netboot.manifest.toml
echo "image kept $(date -u)"
scripts/publish-pkg-repo.sh --flat --out keep/pkg-v0100-rc2 --image $img
scripts/publish-pkg-repo.sh --flat --out keep/pkg-v0100-rc2 --closure rpi-desktop --closure rpi-games --closure cosmic-files --closure cosmic-icons --closure hicolor-icon-theme | tail -3
echo "pkg done $(date -u)"
touch $K/.mark
scripts/make-sdcard.sh --direct $K/release-netboot.img --card-root --family redox-rpi --out $K/redox-rpi-v0.10.0-rc2.img
ls -la $K; echo "card done $(date -u)"
$R/rebuild-1190.sh rc2-net
cp upstream/redox/build/aarch64/minimal/harddrive.img $K/netboot-devshd.img; cp $R/rebuild-1190-rc2-net-manifest.toml $K/netboot-devshd.manifest.toml
(cd $K && sha256sum *.img* *.toml > SHA256SUMS); echo "all done $(date -u)"
