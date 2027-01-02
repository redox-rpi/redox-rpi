#!/bin/bash -l
# pkg uninstall on a copy of the rc3 card: what goes with rpi-games. MODE=asis: the published set.
# MODE=nozlib: a copy of its .toml files where rpi-games, rpi-desktop do not name zlib (in the image anyway).
MODE=${1:?asis|nozlib}
R=~/rpi-project/release; C=~/redox-rpi-rel; K=$C/keep/rc3-0100; L=$R/uninst-$MODE
exec > $L.log 2>&1
trap 'kill $h 2>/dev/null; chmod -R u+w "$W"; rm -rf "$W"; echo "UQ-END"' EXIT
while pgrep -f "$R/github-qemu.sh|bash ./github-qemu.sh" >/dev/null; do sleep 10; done
cd $C; export DEVSH_PORT=13423 SSH_PORT=13422
W=$(mktemp -d $R/uq.XXXX); card=$W/card.img; cp $K/redox-rpi-v0.10.0-rc3.img $card; chmod u+w $card
read -r s c < <(partx -g -o START,SECTORS -n 1 $card); dd if=$card of=$W/p1 bs=512 skip=$s count=$c status=none
mkdir $W/f; mcopy -s -n -i $W/p1 ::/ $W/f/ >/dev/null
cp -r keep/pkg-v0100-exit $W/repo; chmod -R u+w $W/repo
[ $MODE = nozlib ] && sed -i '/^depends/s/, "zlib"//' $W/repo/rpi-games.toml $W/repo/rpi-desktop.toml
grep ^depends $W/repo/rpi-games.toml $W/repo/rpi-desktop.toml $W/repo/netsurf.toml | sed "s#.*/##"
python3 -m http.server 18135 --bind 127.0.0.1 --directory $W/repo > $W/h.log 2>&1 & h=$!
st="echo HAVE; ls /usr/bin/desktop /usr/bin/launcher /usr/bin/curl /usr/bin/openssl /usr/bin/Ri_li /usr/bin/pkg; df -h /"
scripts/qemu-raspi3b.sh --direct $W/f --image $card --usb-net --timeout 2400 --qmp $W/q.sock \
  --run "sleep 60" --run "echo 'flat http://10.0.2.2:18135' > /etc/pkg.d/40_redox-rpi" \
  --run "grep -A8 'installed.zlib' /etc/pkg/packages.toml" \
  --run "pkg --yes install rpi-desktop rpi-games &> /tmp/i.txt; echo INSTALL-STATUS \$?" --run "$st" \
  --run "pkg --yes uninstall rpi-games &> /tmp/u.txt; echo UNINST-GAMES \$?; cat /tmp/u.txt" --run "$st" \
  --run "pkg --yes install rpi-desktop rpi-games &> /tmp/i.txt; echo REINSTALL \$?; tail -30 /tmp/i.txt" --run "$st" \
  --run "pkg --yes uninstall rpi-desktop &> /tmp/u.txt; echo UNINST-DESKTOP \$?; cat /tmp/u.txt" --run "$st" --run "sleep 3" > $W/qemu.out 2>&1
echo "qemu status $?"
tr -d "\r" < images/qemu-test.log | sed "s/\x1b\[[0-9;?]*[a-zA-Z]//g; s/\x1b\][^\a]*\a//g" | grep -av "^.\{300,\}" > $L-guest.log
grep -aciE "panic|UNHANDLED|EXCEPTION RAISED" $L-guest.log | sed 's/^/panics+exceptions: /'
sed -n '/^\[installed.zlib/,$p' $L-guest.log | grep -avE "RUN-DONE|^ *$" | cut -c1-160
