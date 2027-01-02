#!/bin/bash -l
# rpi-desktop and rpi-games from the exit set on a copy of the rc3 card: full pkg output, sizes, what is installed
R=~/rpi-project/release; C=~/redox-rpi-rel; K=$C/keep/rc3-0100; L=$R/github-qemu
exec > $L.log 2>&1
trap 'rm -rf "$W"; echo "GQ-END"' EXIT
cd $C; export DEVSH_PORT=13423 SSH_PORT=13422
W=$(mktemp -d $R/gh.XXXX); card=$W/card.img; cp $K/redox-rpi-v0.10.0-rc3.img $card; chmod u+w $card
read -r s c < <(partx -g -o START,SECTORS -n 1 $card); dd if=$card of=$W/p1 bs=512 skip=$s count=$c status=none
mkdir $W/f; mcopy -s -n -i $W/p1 ::/ $W/f/ >/dev/null
scripts/qemu-raspi3b.sh --direct $W/f --image $card --usb-net --timeout 2400 --qmp $W/q.sock \
  --run "sleep 60" --run "cat /etc/pkg.d/40_redox-rpi" --run "df -h /" \
  --run "pkg --yes install rpi-desktop rpi-games &> /tmp/i.txt; echo INSTALL-STATUS \$?; tail -40 /tmp/i.txt" \
  --run "df -h /; echo INSTALLED; grep -E 'ri-li|sopwith|rpi-games|rpi-desktop' /etc/pkg/packages.toml; cat /etc/pkg/packages.toml; ls /usr/bin/Ri_li /usr/bin/sopwith; echo LS-END" --run "sleep 3" > $W/qemu.out 2>&1
echo "qemu status $?"
tr -d "\r" < images/qemu-test.log | sed "s/\x1b\[[0-9;?]*[a-zA-Z]//g; s/\x1b\][^\a]*\a//g" | grep -av "^.\{300,\}" > $L-guest.log
grep -aciE "panic|UNHANDLED|EXCEPTION RAISED" $L-guest.log | sed 's/^/panics+exceptions: /'
sed -n '/^flat http/,$p' $L-guest.log | cut -c1-160 | head -90
