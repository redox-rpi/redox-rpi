#!/usr/bin/env bash
# #1231 part 1: free space before/after bash+sed, three image kinds.
set -u; C=~/redox-rpi-rel; R=~/rpi-project/release; O=$R/b1231; mkdir -p $O; cd $C || exit 1
pgrep -f "^(/usr/bin/)?bash .*$C/scripts/build-image.sh" >/dev/null && { echo "FAIL build runs"; exit 1; }
git fetch -q origin main bash-sed-1231 || exit 1
REL="--experiment rpi-fb --pkg-only orbital --pkg-only orbital-apps --pkg-only cosmic-apps-source --pkg-only desktop --experiment desktop-via-pkg --experiment tcc --experiment sound --experiment wifi --experiment pkg-hold --experiment pkg-repo"
measure() { # name
  img=$(ls -t /home/zehrer/redox-rpi-rel/upstream/redox/build/aarch64/*/harddrive.img | head -1); mnt=$(mktemp -d); cp "$img" $O/$1.img
  /home/zehrer/redox-rpi-rel/upstream/redox/build/fstools/bin/redoxfs -d $O/$1.img $mnt >/dev/null 2>&1 & p=$!; for i in $(seq 20); do mountpoint -q $mnt && break; sleep 0.5; done
  echo "$1 $(basename $(dirname $img)) image $(($(stat -c%s $img)>>20)) MiB; $(df -k --output=size,used,avail $mnt | tail -1)" | tee -a $O/sizes.txt
  ls -la $mnt/usr/bin/sh $mnt/usr/bin/bash $mnt/usr/bin/sed $mnt/usr/bin/clear $mnt/usr/bin/reset $mnt/usr/lib/charset.alias > $O/$1.files 2>&1
  ls $mnt/var/lib/packages > $O/$1.pkgs
  du -sk $mnt/usr/share/terminfo $mnt/usr/lib/libncursesw* $mnt/usr/lib/libreadline* $mnt/usr/bin/bash $mnt/usr/bin/sed >> $O/$1.files 2>&1
  fusermount -u $mnt; wait $p; rmdir $mnt; rm -f $O/$1.img
}
for ref in ${REFS:-origin/main origin/bash-sed-1231}; do
  tag=$([ $ref = origin/main ] && echo before || echo after)
  git checkout -q --detach $ref || exit 1
  for kind in rel net zero; do
    case $kind in rel) opt="--release-netboot $REL";; net) opt="--experiment rpi-fb --experiment tcc";; zero) opt="--zero2w --experiment rpi-fb";; esac
    ( cd upstream/redox && rm -rf recipes/core/base/source recipes/core/base/target recipes/other/wifi/target repo/aarch64-unknown-redox/base.* repo/aarch64-unknown-redox/wifi.* )
    scripts/build-image.sh $opt > $O/$tag-$kind.log 2>&1 || { echo "FAIL $tag-$kind: $(tail -3 $O/$tag-$kind.log)"; continue; }
    grep -a "^build v" $O/$tag-$kind.log | tail -1; grep -aiE "conflict|already|overwrit" $O/$tag-$kind.log | sort | uniq -c | head
    measure $tag-$kind
  done
done
git checkout -q --detach c5785d27; echo B1231-DONE
