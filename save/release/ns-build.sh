#!/bin/bash -l
# NetSurf (#1244) for v0.10.0: rc3's release set plus --pkg-only netsurf from the PR head,
# published alone into a separate test repository. rc3's files stay as they are.
R=~/rpi-project/release; C=~/redox-rpi-rel; O=$C/keep/pkg-netsurf-test
exec > $R/ns-build.log 2>&1
trap 'echo "NS-END rc $?"' EXIT
set -e
[ ! -e "$O" ] || { echo "$O exists"; exit 1; }
cd $C
git fetch -q origin netsurf-1230 && git checkout -q --detach FETCH_HEAD; git log -1 --format="head %h"
git merge-base --is-ancestor 51391216 HEAD
git diff --quiet 51391216 HEAD -- config/upstream.lock patches/relibc patches/base && echo "upstream.lock, relibc, base as rc3"
scripts/build-image.sh --release-netboot --no-test-experiments --experiment rpi-fb --pkg-only orbital --pkg-only orbital-apps \
    --pkg-only cosmic-apps-source --pkg-only desktop --experiment desktop-via-pkg --experiment tcc \
    --experiment sound --experiment wifi --experiment pkg-hold --experiment pkg-repo --pkg-only netsurf
scripts/publish-pkg-repo.sh --flat --out $O netsurf
ls -la $O; cat $O/netsurf.toml
cmp <(grep blake3 keep/pkg-v0100-rc3/sdl1.toml) <(grep blake3 upstream/redox/repo/aarch64-unknown-redox/sdl1.toml) && echo "sdl1 same as rc3" || echo "sdl1 rebuilt (differs from rc3's; not published)"
