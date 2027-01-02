#!/bin/bash
# Check only (#1134): the release set on main 85353dd7 + ten merge-next PRs. Nothing is published.
cd ~/redox-rpi-rel || exit 1
while [ "$(date -u +%H)" -ge 2 ] && [ "$(date -u +%H)" -lt 5 ]; do sleep 60; done
while systemctl --user is-active redox-stable.service redox-visit.service | grep -q "^activ"; do sleep 60; done
[ "$(git rev-parse --abbrev-ref HEAD)" = check-1134 ] || { echo "wrong branch"; echo ALL-DONE; exit 1; }
echo "start $(date -u) $(git rev-parse --short HEAD)"
img=upstream/redox/build/aarch64/release-netboot/harddrive.img
out=keep/pkg-check-1134
set_args="--experiment rpi-fb --pkg-only orbital --pkg-only orbital-apps --pkg-only cosmic-apps-source --pkg-only desktop --experiment desktop-via-pkg --experiment tcc --experiment sound --experiment wifi --experiment pkg-hold --experiment pkg-repo"
run() { echo "STEP $1 $(date -u +%H:%M:%S)"; shift; bash -lc "$*"; local s=$?; echo "STEP-STATUS $s $(date -u +%H:%M:%S)"; return $s; }
release() {
  run build "scripts/build-image.sh --release-netboot --no-test-experiments --log-server off $set_args" || return 1
  cp build/manifests/release-netboot-latest.toml ~/rpi-project/release/check-1134-manifest.toml
  rm -rf $out
  run packages "scripts/publish-pkg-repo.sh --flat --out $out --image $img" || return 1
  run closures "scripts/publish-pkg-repo.sh --flat --out $out --closure rpi-desktop --closure rpi-games --closure cosmic-files --closure cosmic-icons --closure hicolor-icon-theme" || return 1
  run card "scripts/make-sdcard.sh --direct $img --card-root --family redox-rpi" || return 1
  ls -l build/sdcard-direct.img*
  run qemu "DEVSH_PORT=13423 SSH_PORT=13422 patches/experiments/desktop-via-pkg/qemu-pkg-desktop-check.sh build/sdcard-direct.img $out"
  cp images/qemu-test.log ~/rpi-project/release/check-1134-qemu.log
}
release
run sshd "scripts/build-image.sh --release-netboot --no-test-experiments --log-server off $set_args --experiment sshd"
cp build/manifests/release-netboot-latest.toml ~/rpi-project/release/check-1134-sshd-manifest.toml
echo ALL-DONE
