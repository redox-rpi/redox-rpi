#!/bin/bash -l
# QEMU checks on v0.10.1-rc1. Nothing is published.
R=~/rpi-project/release; C=~/redox-rpi-rel; K=$C/keep/rc1-0101; card=$K/redox-rpi-v0.10.1-rc1.img
exec > $R/rc1-0101-qemu.log 2>&1
cd $C; export DEVSH_PORT=13423 SSH_PORT=13422
echo "--- tcp"; for i in 1 2; do scripts/test-tcp-resend.sh --image $K/release-netboot.img; echo "rc $?"; done
xz -T4 -k $card; echo "--- card"; COMMIT=97f639d5 $R/tester-check.sh $card.xz
D=$(mktemp -d $R/rc1fat.XXXX); read -r s c < <(partx -g -o START,SECTORS -n 1 $card); dd if=$card of=$D/p1 bs=512 skip=$s count=$c status=none; mkdir $D/f; mcopy -s -n -i $D/p1 ::/ $D/f/ >/dev/null
for i in 1 2 3; do echo "--- cold boot $i"; scripts/qemu-raspi3b.sh --direct $D/f --image $card --usb-net --test --timeout 400 --run 'cat /etc/redox-rpi-release' > $R/rc1-0101-boot$i.out 2>&1; echo "rc $?"; cp images/qemu-test.log $R/rc1-0101-boot$i.log; grep -aciE "panic|reserved" $R/rc1-0101-boot$i.log; grep -aE "redox-rpi v|RELEASE=|BUILD_ID" $R/rc1-0101-boot$i.log | head -3; done
rm -rf $D
echo "--- regression"; scripts/regression-qemu.sh --out $R/rc1-0101-reg > $R/rc1-0101-reg.out 2>&1; echo "rc $?"; tail -25 $R/rc1-0101-reg.out
echo RC1QEMU-END
