#!/bin/bash
# Independent check of a card image before it goes to an outside tester.
# Usage: tester-check.sh <card.img.xz> [<clone it was built in>]
set -u
IMG=$(readlink -f "$1"); CL=${2:-}; bad=0
ok() { echo "PASS  $*"; }; no() { echo "FAIL  $*"; bad=1; }; t() { if eval "$2"; then ok "$1"; else no "$1"; fi; }
W=$(mktemp -d ~/rpi-project/release/scratch-tst.XXXX); mkdir $W/fat $W/root $W/data
F=~/redox-rpi-rel/upstream/redox/build/fstools/bin/redoxfs
echo "file $IMG $(stat -c %s "$IMG") bytes"; echo "sha256 $(sha256sum < "$IMG" | cut -c1-64)"
xz -dc "$IMG" > $W/card.img || exit 1
partx -g -o NR,START,SECTORS,TYPE $W/card.img
while read -r n s c; do dd if=$W/card.img of=$W/p$n.img bs=512 skip=$s count=$c status=none; done < <(partx -g -o NR,START,SECTORS $W/card.img)
mcopy -s -n -i $W/p1.img ::/ $W/fat/ >/dev/null
($F $W/p2.img $W/root >/dev/null 2>&1 &); [ -f $W/p3.img ] && ($F $W/p3.img $W/data >/dev/null 2>&1 &); sleep 4
R=$W/root; D=$W/data; M=$R/etc/redox-rpi-manifest
echo "--- release file"; cat $R/etc/redox-rpi-release | grep -E "BUILD_ID|IMAGE|COMMIT|EXPERIMENTS"; grep -E "^(dirty|experiments|log_server|build_server|pkg_repo|keymap)" $M | sed -E 's/([0-9]+\.){3}[0-9]+/<LAN>/g'
t "commit ${COMMIT:-68ecedc1}, clean" 'grep -q "^commit = \"${COMMIT:-68ecedc1}" $M && grep -q "^dirty = \"no\"" $M'
echo "--- boot partition"; ls $W/fat | tr "\n" " "; echo; grep -vE "^#|^$" $W/fat/config.txt | tr "\n" " "; echo; echo "cmdline: $(cat $W/fat/cmdline.txt)"
for f in bcm2710-rpi-3-b.dtb start.elf fixup.dat bootcode.bin kernel8.img initramfs LICENCE.broadcom; do t "boot partition has $f" "[ -s $W/fat/$f ]"; done
echo "--- 3B Wi-Fi"
B=$R/usr/lib/firmware/brcm; ls -l $B | awk '{print $5,$9}'
while read -r h f; do t "$f is the pinned file" '[ "$(sha256sum < $B/$f | cut -c1-64)" = "$h" ]'; done <<X
0717f8e798f3962230e76e9d840385ba127a38d31d6a55acd5c97cf53e4acc9d brcmfmac43430-sdio.bin
3376b9c9b32d16bf762e21c7fafb665365070ae240d092498d0d1987c22022aa brcmfmac43430-sdio.clm_blob
fc3949a4c32f07c18308e7e145c7615be314158e7d714a80e04e4791f16495f9 brcmfmac43430-sdio.txt
ae0db6cc4db33941148df0f67de53e76a77b1b5a46b3165edb7040aa2750015f LICENCE.cypress
b16056fc91b82a0e3e8de8f86c2dac98201aa9dc3cbd33e8d38f1b087fcec30d LICENCE.broadcom_bcm43xx
X
S=$R/usr/lib/drivers/bcm2835-sdiod
t "bcm2835-sdiod knows the 43430 files (0238)" 'strings -a $S | grep -q "brcmfmac43430-sdio"'
t "bcm2835-sdiod knows the 3B (0238)" 'strings -a $S | grep -q "raspberrypi,3-model-b"'
t "manifest lists base 0238" 'grep -q "base/0238-bcm2835-sdiod" $M'
t "Wi-Fi service in the image" 'ls $R/usr/lib/init.d | grep -q sdiod'
if [ -n "$CL" ]; then X=$CL/upstream/redox/recipes
  t "0238 in base source (rpi-firmwared, sdiod)" 'git -C $X/core/base/source diff | grep -q "brcmfmac43430-sdio"'
  for p in "usr/lib/drivers/bcm2835-sdiod" "usr/bin/rpi-firmwared"; do f=$(find $X/*/*/target/aarch64-unknown-redox/stage -path "*$p" 2>/dev/null | head -1); g=$(find $R -path "*$(basename $p)" -type f | head -1); echo "$p: image ${g#$R} $(sha256sum < "${g:-/dev/null}" | cut -c1-12), clone $(sha256sum < "${f:-/dev/null}" | cut -c1-12)"; done
fi
echo "--- settings"
t "Wi-Fi off, no name, no passphrase" '[ "$(grep -cE "^(wifi = \"off\"|ssid = \"\"|psk = \"\")" $R/etc/net/config.toml)" = 3 ] && ! grep -qE "^(ssid|psk) = \"..*\"" $R/etc/net/config.toml'
t "no /etc/net/wifi" '[ ! -e $R/etc/net/wifi ]'
t "US keyboard: no KEYMAP=, no /etc/keymap" '! grep -q KEYMAP $W/fat/cmdline.txt && [ ! -e $R/etc/keymap ]'
t "no log server" '! grep -qsE "^LOG_SERVER=.+" $R/etc/logsink.conf && ! grep -q "^log_server" $M'
t "no build server, no lab package repository" '! grep -qE "^(build_server|pkg_repo)" $M'
echo "pkg.d: $(cat $R/etc/pkg.d/* 2>/dev/null | grep -v "^#" | tr "\n" " ")"; echo "hold: $(cat $R/etc/pkg/hold 2>/dev/null | head -3 | tr "\n" " ")"
echo "data partition: $(find $D -mindepth 1 2>/dev/null | head -5 | tr "\n" " ")"; echo "etc/net: $(ls $R/etc/net | tr "\n" " ")"; echo "init.d: $(ls $R/usr/lib/init.d | tr "\n" " ")"
echo "--- keys, names, addresses"
K=$(find $R $D \( -name "authorized_keys*" -o -name "id_*" -o -name "*.key" -o -name "ssh_host_*" -o -name ".netrc" -o -name ".git-credentials" -o -name "*token*" -o -type d -name .ssh \) | grep -v "/etc/ssl/certs"); echo "${K//$W/}"; t "no keys or tokens" '[ -z "$K" ]'
for p in $(cat "${PRIVATE_PATTERNS:-$HOME/.config/redox-rpi/private-patterns}"); do  # one pattern per line: host names, LAN ranges, names
  n=$(grep -rlaE "$p" $R $D $W/fat 2>/dev/null); r=$(grep -caE "$p" $W/card.img); echo "$p: files [$(echo "$n" | sed "s|$W/||" | head -5 | tr "\n" " ")] lines in the raw card: $r"; done
echo "zehrer outside /home/zehrer paths: $(grep -aoE ".{0,12}zehrer.{0,20}" $W/card.img | grep -avE "/home/zehrer/|zehrer-xyz" | sort | uniq -c | head -5)"; echo "zehrer-xyz: $(grep -rlaE "zehrer-xyz" $R $W/fat | sed "s|$W/||" | head -3 | tr "\n" " ")"
echo "10./172. addresses in /etc: $(grep -rnaE "\b(10|172\.(1[6-9]|2[0-9]|3[01]))(\.[0-9]+){2,3}\b" $R/etc --include="*" 2>/dev/null | grep -v "/ssl/" | cut -c1-120 | head -3)"
echo "--- tokens and upload addresses"
TK='gh[pousr]_[A-Za-z0-9]{30,}|github_pat_[A-Za-z0-9_]{20,}|BEGIN [A-Z ]*PRIVATE KEY|AKIA[0-9A-Z]{16}|xox[baprs]-[A-Za-z0-9-]{10,}|glpat-[A-Za-z0-9_-]{15,}'
H=$(grep -rlaE "$TK" $R $D $W/fat 2>/dev/null); echo "${H//$W/}"; t "no token or private key pattern" '[ -z "$H" ]'
echo "URLs in scripts and settings (look at each):"; grep -rIohE "(https?|ftp|tftp)://[A-Za-z0-9._:-]+" $R/etc $R/usr/lib/init.d $R/usr/lib/redox-rpi $W/fat/*.txt 2>/dev/null | sort | uniq -c
echo "text scripts in the image:"; for f in $(find $R/usr/bin $R/usr/lib/redox-rpi $R/home -type f -size -200k 2>/dev/null); do head -c 2 $f | grep -q '#!' && { echo "${f#$R}: $(grep -cE '\b(curl|wget|nc|scp|ssh|ftp)\b' $f) lines with a network tool"; }; done
echo "--- #1041"
for b in su sudo login passwd ion coreutils; do t "$b is static" 'file $R/usr/bin/$b | grep -q "statically linked"'; done
t "su has our patch" 'strings -a $R/usr/bin/su | grep -q "^nscalled"'
if [ -n "$CL" ]; then for r in userutils ion uutils relibc base kernel redoxfs bootloader coreutils; do s=$CL/upstream/redox/recipes/core/$r; echo "$r: patches in recipe $(sed -n "/^patches = \[/,/\]/p" $s/recipe.toml | grep -o "[0-9a-z-]*\.patch" | wc -l), in the repository $(ls $CL/patches/$r 2>/dev/null | grep -c "patch$"), rev pinned $(grep -c "^rev = " $s/recipe.toml)"; done; strings -a $R/usr/bin/ion | grep -c "out of memory" | sed "s/^/ion lines with our out-of-memory text: /"; fi
cd /; fusermount -u $R; fusermount -u $D 2>/dev/null; sleep 1
[ "${KEEP:-}" ] && echo "kept $W" || rm -rf $W
[ $bad = 0 ] && echo CHECK-OK || echo CHECK-FAILED
