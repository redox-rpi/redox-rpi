#!/bin/bash -l
# QEMU check of the new soak1149 card: two cold boots, the second with devshd and the memory file.
R=~/rpi-project/release; C=~/redox-rpi-rel; card=$C/keep/soak1149-c5785d27/soak1149-card.img
exec > $R/soak-qemu.log 2>&1
cd $C; export DEVSH_PORT=13423 SSH_PORT=13422
D=$(mktemp -d $R/soakfat.XXXX); read -r s c < <(partx -g -o START,SECTORS -n 1 $card); dd if=$card of=$D/p1 bs=512 skip=$s count=$c status=none; mkdir $D/f; mcopy -s -n -i $D/p1 ::/ $D/f/ >/dev/null
echo "cmdline $(cat $D/f/cmdline.txt)"; ls $D/f | tr '\n' ' '
for i in 1 2; do echo "--- cold boot $i"; scripts/qemu-raspi3b.sh --direct $D/f --image $card --usb-net --test --timeout 500 --run 'grep -E "BUILD_ID|COMMIT" /etc/redox-rpi-release' --run 'ps | grep -E "devshd|sshd"' --run 'cat /scheme/sys/memory' > $R/soak-boot$i.out 2>&1; echo "rc $?"; cp images/qemu-test.log $R/soak-boot$i.log; echo "panics: $(grep -aciE "panic|reserved" $R/soak-boot$i.log)"; grep -aE "^BUILD_ID|^Kernel|/(devshd|sshd)" $R/soak-boot$i.log; done
rm -rf $D; echo SOAKQEMU-END
