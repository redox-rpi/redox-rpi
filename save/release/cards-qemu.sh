#!/bin/bash -l
R=~/rpi-project/release; C=~/redox-rpi-rel; cd $C; d=keep/d5-v0.10.0-dev-127-g503735a9+x9d89+oe40d
exec > $R/cards-qemu.log 2>&1
export DEVSH_PORT=13423 SSH_PORT=13422
fat() { D=$(mktemp -d $R/cfat.XXXX); read -r s c < <(partx -g -o START,SECTORS -n 1 $1); dd if=$1 of=$D/p1 bs=512 skip=$s count=$c status=none; mkdir $D/f; mcopy -s -n -i $D/p1 ::/ $D/f/ >/dev/null; }
echo "--- dev5 baseline"; fat $d/baseline.img; echo "cmdline $(cat $D/f/cmdline.txt)"
for i in 1 2; do scripts/qemu-raspi3b.sh --direct $D/f --image $d/baseline.img --usb-net --test --timeout 500 --run 'cat /etc/redox-rpi-release' --run 'cat /etc/hostname' > $R/dev5-boot$i.out 2>&1; echo "boot $i rc $?"; cp images/qemu-test.log $R/dev5-boot$i.log; echo "panics: $(grep -aciE "panic|reserved" $R/dev5-boot$i.log)"; grep -aE "^BUILD_ID|^homenode" $R/dev5-boot$i.log; done; rm -rf $D
echo "--- soak card with its script"; card=keep/soak1149-c5785d27/soak1149-card.img; fat $card; O=$R/soakcard-out; rm -rf $O
scripts/qemu-raspi3b.sh --direct $D/f --image $card --usb-net --test --expect NEVER-MATCHES --timeout 1500 > $R/soakcard-qemu.out 2>&1 &
sleep 40; for _ in $(seq 60); do python3 scripts/devsh.py 127.0.0.1 $DEVSH_PORT true > /dev/null 2>&1 && break; sleep 3; done; sleep 20
SOAK_HOUR=300 SOAK_GAP=300 timeout 1200 bash $R/soak1149-pi-v2.sh 127.0.0.1 1 $O > $R/soakcard.out 2>&1; echo "script rc $?"
cat $O/mem.tsv $O/cycles.txt; grep -a BUILD_ID $O/release.txt
for p in $(pgrep -u zehrer -f "^qemu-system.*hostfwd=tcp::$DEVSH_PORT-"); do kill $p; done; rm -rf $D
echo CARDSQEMU-END
