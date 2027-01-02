#!/bin/bash -l
# QEMU dry run of soak1149-pi-v2.sh with the old soak card's image.
cd ~/redox-rpi-rel; D=~/rpi-project/release/soakdry; rm -rf $D; mkdir -p $D
export DEVSH_PORT=13423 SSH_PORT=13422
cp ~/rpi-project/scratch/quality/soak1149-harddrive.img $D/i.img
scripts/qemu-raspi3b.sh --image $D/i.img --usb-net --data --test --expect NEVER-MATCHES --timeout 1500 > $D/qemu.log 2>&1 &
sleep 45
for _ in $(seq 60); do python3 scripts/devsh.py 127.0.0.1 $DEVSH_PORT true > /dev/null 2>&1 && break; sleep 3; done
sleep 20
SOAK_HOUR=300 SOAK_GAP=150 timeout 1200 bash ~/rpi-project/release/soak1149-pi-v2.sh 127.0.0.1 2 $D/out > $D/soak.log 2>&1
for p in $(pgrep -u zehrer -f "^qemu-system.*hostfwd=tcp::$DEVSH_PORT-"); do kill $p; done
sleep 3; rm -f $D/i.img; echo SOAKDRY-DONE >> $D/soak.log
