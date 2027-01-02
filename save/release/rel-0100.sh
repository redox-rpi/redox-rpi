#!/bin/bash -l
# v0.10.0 from the tested rc3 image: only the release name changes (3 text files). Then the card as for rc3.
source ~/.cargo/env; R=~/rpi-project/release; C=~/redox-rpi-rel; O=$C/keep/rc3-0100; K=$C/keep/rel-0100; tool=$C/tools/redoxfs-file/target/release/redoxfs-file
exec > $R/rel-0100.log 2>&1
trap 'echo "REL-END rc $?"' EXIT; set -eE
[ ! -e $K ] || { echo "$K exists"; exit 1; }
cd $C; [ "$(git rev-parse HEAD)" = "$(git rev-parse v0.10.0^{commit} 2>/dev/null || (git fetch -q --tags origin; git rev-parse v0.10.0^{commit}))" ] && echo "clone on the tag v0.10.0"
[ -z "$(git status --porcelain --untracked-files=no)" ] && echo "clean"
(cd $O && grep -E "  (release-netboot.img|redox-rpi-v0.10.0-rc3.img)$" SHA256SUMS | sha256sum -c)
mkdir $K; I=$K/release-netboot.img; cp $O/release-netboot.img $I; chmod u+w $I; W=$(mktemp -d)
for f in issue redox-rpi-release redox-rpi-manifest; do
  $tool $I get /etc/$f $W/$f >/dev/null; sed 's/v0\.10\.0-rc3/v0.10.0/g' $W/$f > $W/$f.new
  $tool $I put /etc/$f $W/$f.new >/dev/null; $tool $I get /etc/$f $W/$f.back >/dev/null; cmp $W/$f.new $W/$f.back
  echo "--- $f"; diff $W/$f $W/$f.new || true
done
h=$(sha256sum < $I | cut -d' ' -f1); o=$(sha256sum < $O/release-netboot.img | cut -d' ' -f1)
M=$K/release-netboot.manifest.toml; sed -e 's/^release = "v0.10.0-rc3"/release = "v0.10.0"/' -e "s/$o/$h/" $O/release-netboot.manifest.toml > $M
echo "--- manifest"; diff $O/release-netboot.manifest.toml $M || true
cp $M "build/manifests/release-netboot-v0.10.0-dev-144-g51391216+x7c81-v0.10.0.toml"
card=$K/redox-rpi-v0.10.0.img
scripts/make-sdcard.sh --direct $I --card-root --family redox-rpi --out $card | tail -5
cmp $M $card.manifest.toml && echo "card manifest ok"
echo "=== card against the rc3 card"; stat -c '%s %n' $O/redox-rpi-v0.10.0-rc3.img $card
part() { read -r s c < <(partx -g -o START,SECTORS -n $2 $1); dd if=$1 bs=512 skip=$s count=$c status=none of=$3; }
part $O/redox-rpi-v0.10.0-rc3.img 1 $W/o1; part $card 1 $W/n1; mkdir $W/fo $W/fn; mcopy -s -n -i $W/o1 ::/ $W/fo/ >/dev/null; mcopy -s -n -i $W/n1 ::/ $W/fn/ >/dev/null
diff -rq $W/fo $W/fn && echo "boot partition: same files" || true; cat $W/fn/.uuid; grep -c KEYMAP $W/fn/cmdline.txt || true
part $O/redox-rpi-v0.10.0-rc3.img 2 $W/o2; part $card 2 $W/n2; mkdir $W/mo $W/mn; F=upstream/redox/build/fstools/bin/redoxfs
($F $W/o2 $W/mo >/dev/null 2>&1 &); ($F $W/n2 $W/mn >/dev/null 2>&1 &); sleep 4
ls $W/mo | wc -l; diff -r --no-dereference $W/mo $W/mn | cut -c1-200 || true
diff <(cd $W/mo && find . -printf '%p %m %U %G %s %l\n' | grep -vE '/etc/(issue|redox-rpi-(release|manifest)) ' | sort) <(cd $W/mn && find . -printf '%p %m %U %G %s %l\n' | grep -vE '/etc/(issue|redox-rpi-(release|manifest)) ' | sort) >/dev/null && echo "root: $(cd $W/mn && find . | wc -l) entries, same names, modes, owners, sizes, links" || echo "root: entries DIFFER"
cat $W/mn/etc/redox-rpi-release $W/mn/etc/pkg.d/40_redox-rpi; ls $W/mn/usr/bin/devshd || true; ls $W/mn/usr/bin/ion
fusermount -u $W/mo; fusermount -u $W/mn; sleep 1
echo "devshd in p1 $(grep -c -a devshd $W/n1 || true), in p2 $(grep -c -a devshd $W/n2 || true); rc3 name in the card: $(grep -c -a 'v0\.10\.0-rc3' $card || true)"
rm -rf $W; (cd $K && sha256sum *.img *.toml | tee SHA256SUMS)
