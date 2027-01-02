#!/usr/bin/env bash
# #338: netboot image with the scanf-pipe fix, then QEMU runs check.ion.
set -uo pipefail
source ~/.cargo/env
cd ~/redox-rpi-tcc
date -u +%T
scripts/build-image.sh --experiment timesync --experiment tcc --experiment scanf-pipe > logs/scanf-netboot.log 2>&1 || { tail -5 logs/scanf-netboot.log; exit 1; }
tail -1 logs/scanf-netboot.log
m=$(readlink -f build/manifests/netboot-latest.toml)
id=$(grep "^build_id" $m | cut -d\" -f2)
cp $m keep/scanf-netboot-$id.toml
cp upstream/redox/build/aarch64/minimal/harddrive.img keep/scanf-netboot-$id.img
img=keep/scanf-netboot-$id.img
(DEVSH_PORT=12423 SSH_PORT=12422 setsid nohup scripts/with-build-lock.sh scripts/qemu-raspi3b.sh --usb-net --image $img > keep/qemu-scanf.txt 2>&1 < /dev/null &)
for i in $(seq 1 60); do grep -q "redox login" keep/qemu-scanf.txt && break; sleep 10; done
grep -a "experiments:" keep/qemu-scanf.txt | tail -1
sleep 20
~/tcc-src/dsh.sh "ion /usr/share/scanf-pipe/check.ion" 2>&1 | grep -v "getrusage\|^redox login\|^password\|^Type\|^#"
echo QEMU-DONE
