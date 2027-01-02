#!/bin/bash -l
# QEMU checks on the v0.10.0-rc3 card: three cold boots, then the pkg install of the desktop and games.
R=~/rpi-project/release; C=~/redox-rpi-rel; K=$C/keep/rc3-0100; card=$K/redox-rpi-v0.10.0-rc3.img
exec > $R/rc3-qemu.log 2>&1
cd $C; export DEVSH_PORT=13423 SSH_PORT=13422
echo "--- card"; COMMIT=${COMMIT:?} $R/tester-check.sh $card.xz
D=$(mktemp -d $R/rc3fat.XXXX); read -r s c < <(partx -g -o START,SECTORS -n 1 $card); dd if=$card of=$D/p1 bs=512 skip=$s count=$c status=none; mkdir $D/f; mcopy -s -n -i $D/p1 ::/ $D/f/ >/dev/null
for i in 1 2 3; do echo "--- cold boot $i"; scripts/qemu-raspi3b.sh --direct $D/f --image $card --usb-net --test --timeout 400 --run 'cat /etc/redox-rpi-release' > $R/rc3-boot$i.out 2>&1; echo "rc $?"; cp images/qemu-test.log $R/rc3-boot$i.log; grep -aciE "panic|reserved" $R/rc3-boot$i.log; grep -aE "redox-rpi v|RELEASE=" $R/rc3-boot$i.log | head -3; done
rm -rf $D
echo "--- pkg"; patches/experiments/desktop-via-pkg/qemu-pkg-desktop-check.sh $card keep/pkg-v0100-rc3; echo "rc $?"; cp images/qemu-test.log $R/rc3-pkg.log
echo RC3QEMU-END
