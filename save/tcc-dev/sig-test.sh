#!/usr/bin/env bash
# #205: netboot image with the sig-pipe repro, then QEMU runs check.ion.
set -uo pipefail
source ~/.cargo/env
cd ~/redox-rpi-tcc
date -u +%T
scripts/build-image.sh --experiment timesync --experiment tcc --experiment sig-pipe --experiment chaos > logs/sig-netboot.log 2>&1 || { tail -5 logs/sig-netboot.log; exit 1; }
tail -1 logs/sig-netboot.log
m=$(readlink -f build/manifests/netboot-latest.toml)
id=$(grep "^build_id" $m | cut -d\" -f2)
cp $m keep/sig-netboot-$id.toml
cp upstream/redox/build/aarch64/minimal/harddrive.img keep/sig-netboot-$id.img
img=keep/sig-netboot-$id.img
(DEVSH_PORT=12423 SSH_PORT=12422 setsid nohup scripts/with-build-lock.sh scripts/qemu-raspi3b.sh --usb-net --image $img > keep/qemu-sig.txt 2>&1 < /dev/null &)
for i in $(seq 1 60); do grep -q "redox login" keep/qemu-sig.txt && break; sleep 10; done
grep -a "experiments:" keep/qemu-sig.txt | tail -1
sleep 20
~/tcc-src/dsh.sh "ion /usr/share/sig-pipe/check.ion" 2>&1 | grep -v "getrusage\|^redox login\|^password\|^Type\|^#"
for s in 0x218d87da9382bd2e 1 2; do ~/tcc-src/dsh.sh "chaos --kind signals --round-seed $s" 2>&1 | grep -a "signals:" | tail -1; done
cp keep/qemu-sig.txt keep/qemu-sig-$id.txt
pkill -f redox-rpi-tcc/build/u-boot/u-boot.bin
echo QEMU-DONE
