#!/bin/bash -l
# v0.10.0 plus PRs #1281 and #1283 (pkgutils 0003, 0004) built as a netboot payload, then pkg remove rpi-games / netsurf on the card in QEMU. Publishes nothing.
source ~/.cargo/env
R=~/rpi-project/release; C=~/redox-rpi-rel; L=$R/pi1281; exec > $L.log 2>&1
trap 'rm -rf "$W"; echo "RM-END"' EXIT
cd $C || exit 1
git checkout -q --detach v0.10.0 && git -c user.name=stephan-xyz -c user.email=zehrer-xyz@users.noreply.github.com cherry-pick e4d9639d f5346ac1 365fea79 >/dev/null || { echo "cherry-pick failed"; exit 1; }
echo "build $(git describe) $(date -u)"
scripts/build-image.sh --release-netboot --no-store --experiment rpi-fb --pkg-only orbital --pkg-only orbital-apps --pkg-only cosmic-apps-source --pkg-only desktop --experiment desktop-via-pkg --experiment tcc --experiment sound --experiment wifi --experiment pkg-hold --experiment pkg-repo > $L-build.log 2>&1 || { echo "build failed"; tail -15 $L-build.log; exit 1; }
echo "built $(date -u)"; grep -oE "000[0-9]-[^\"]*" upstream/redox/recipes/core/pkgutils/recipe.toml
K=$C/keep/pkg1281-netboot; mkdir $K || exit 1; cp upstream/redox/build/aarch64/release-netboot/harddrive.img $K/; cp "$(readlink -f build/manifests/release-netboot-latest.toml)" $K/manifest.toml; (cd $K && sha256sum harddrive.img manifest.toml > SHA256SUMS; cat SHA256SUMS; grep -E "^(build_id|commit|dirty)" manifest.toml)
export DEVSH_PORT=13423 SSH_PORT=13422; W=$(mktemp -d $R/rm.XXXX); card=$W/card.img
scripts/make-sdcard.sh --direct upstream/redox/build/aarch64/release-netboot/harddrive.img --card-root --family redox-rpi-test --out $card 2>&1 | tail -2
read -r s c < <(partx -g -o START,SECTORS -n 1 $card); dd if=$card of=$W/p1 bs=512 skip=$s count=$c status=none; mkdir $W/f; mcopy -s -n -i $W/p1 ::/ $W/f/ >/dev/null
st="echo HAVE; ls /usr/bin/desktop /usr/bin/launcher /usr/bin/curl /usr/bin/openssl /usr/bin/Ri_li /usr/bin/sopwith /usr/bin/netsurf-fb; grep -F '[installed.' /etc/pkg/packages.toml; df -h /"
# what the fix must keep working after the removals: the desktop starts, curl still links
scripts/qemu-raspi3b.sh --direct $W/f --image $card --usb-net --timeout 2400 --qmp $W/q.sock \
  --run "echo 'flat https://github.com/redox-rpi/pkg/releases/download/v0.10.0' > /etc/pkg.d/40_redox-rpi; cat /etc/pkg.d/40_redox-rpi; sleep 30" \
  --run "pkg --yes install rpi-desktop rpi-games &> /tmp/i.txt; echo INSTALL-1 \$?; tail -3 /tmp/i.txt; ls /tmp/pkg_download" --run "$st" \
  --run "pkg --yes remove rpi-games &> /tmp/u.txt; echo REMOVE-GAMES \$?; cat /tmp/u.txt" --run "$st" \
  --run "pkg --yes install netsurf &> /tmp/i.txt; echo INSTALL-2 \$?; tail -3 /tmp/i.txt; ls /tmp/pkg_download" --run "$st" \
  --run "pkg --yes remove netsurf &> /tmp/u.txt; echo REMOVE-NETSURF \$?; cat /tmp/u.txt" --run "$st" \
  --run "curl --version; desktop --yes" --run "sleep 15; ps; tail -3 /tmp/desktop.log; echo PS-END" --run "sleep 3" > $W/qemu.out 2>&1
echo "qemu status $?"
tr -d "\r" < images/qemu-test.log | sed "s/\x1b\[[0-9;?]*[a-zA-Z]//g; s/\x1b\][^\a]*\a//g" | grep -av "^.\{300,\}" > $L-guest.log
grep -aciE "panic|UNHANDLED|EXCEPTION RAISED" $L-guest.log | sed 's/^/panics+exceptions: /'
sed -n '/^flat http/,$p' $L-guest.log | grep -avE "RUN-DONE|^ *$" | cut -c1-150
