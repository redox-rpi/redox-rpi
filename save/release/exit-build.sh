#!/bin/bash -l
# rpi-desktop with the Exit fix (#1254) for v0.10.0: built from main with rc3's release set, as netsurf was.
# Then a separate combined repository: rc3 set + netsurf + the new rpi-desktop. rc3's files stay as they are.
# Usage: exit-build.sh <merge commit of #1254 on main>
M=${1:?merge commit}
R=~/rpi-project/release; C=~/redox-rpi-rel; RC3=51391216
OLD=$C/keep/pkg-v0100-rc3; NS=$C/keep/pkg-netsurf-v0100; D=$C/keep/pkg-v0100-exit; W=/srv/tftp/pkg-v0100-exit
exec > $R/exit-build.log 2>&1
trap 'echo "EXB-END rc $?"' EXIT
set -eE
[ ! -e "$D" ] && [ ! -e "$W" ] || { echo "$D or $W exists"; exit 1; }
cd $C
if pgrep -f "$C/scripts/build-image.sh" >/dev/null; then echo "a build runs in this clone"; exit 1; fi
(cd $OLD && sha256sum *) > $R/exit-rc3-before.sha
git fetch -q origin main; git merge-base --is-ancestor $M origin/main; echo "$M is on main"
git checkout -q --detach $M; git log -1 --format="head %h %s"
git diff --quiet $RC3 HEAD -- config/upstream.lock patches/relibc patches/base patches/kernel; echo "upstream.lock, relibc, base, kernel as rc3"
echo "changed in tools/ and the desktop experiments since rc3:"
git diff --name-only $RC3 HEAD -- tools patches/experiments/{orbital,orbital-apps,desktop,desktop-via-pkg}
scripts/build-image.sh --release-netboot --no-test-experiments --experiment rpi-fb --pkg-only orbital --pkg-only orbital-apps \
    --pkg-only cosmic-apps-source --pkg-only desktop --experiment desktop-via-pkg --experiment tcc \
    --experiment sound --experiment wifi --experiment pkg-hold --experiment pkg-repo --pkg-only netsurf > $R/exit-build-image.log 2>&1
grep -a "^build v" $R/exit-build-image.log | tail -1
cp -r $OLD $D; chmod -R u+w $D; cp $NS/netsurf.pkgar $NS/netsurf.toml $D/
scripts/publish-pkg-repo.sh --flat --out $D rpi-desktop
echo "--- index against rc3's (want: netsurf new, rpi-desktop changed)"
diff <(sed '1,/^\[packages\]/d' $OLD/repo.toml | LC_ALL=C sort) <(sed '1,/^\[packages\]/d' $D/repo.toml | LC_ALL=C sort) || true
echo "--- package contents, old against new (want: only usr/bin/desktop-session)"
T=$(mktemp -d); for n in old new; do mkdir $T/$n; done
(umask 000; build/tools/bin/pkgar extract --pkey $OLD/id_ed25519.pub.toml --archive $OLD/rpi-desktop.pkgar $T/old
 build/tools/bin/pkgar extract --pkey $D/id_ed25519.pub.toml --archive $D/rpi-desktop.pkgar $T/new)
diff -r --no-dereference $T/old $T/new || true
diff <(cd $T/old && find . -printf '%p %m %l\n' | sort) <(cd $T/new && find . -printf '%p %m %l\n' | sort) && echo "same files, modes and links"
rm -rf $T
echo "--- toml"; diff $OLD/rpi-desktop.toml $D/rpi-desktop.toml || true
(cd $OLD && sha256sum *) | cmp - $R/exit-rc3-before.sha && echo "pkg-v0100-rc3 unchanged"
cp -r $D $W; git checkout -q --detach $RC3
