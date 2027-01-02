#!/usr/bin/env bash
# #327 step 2: image with tcc + cproc-qbe (binutils tools), QEMU runs cproc.ion.
set -uo pipefail
source ~/.cargo/env
cd ~/redox-rpi-tcc
date -u +%T
scripts/build-image.sh --experiment tcc --experiment cproc-qbe > logs/bu.log 2>&1 || { tail -15 logs/bu.log; exit 1; }
tail -1 logs/bu.log
grep -a -A12 "^total\|usr/bin\$" logs/bu.log | grep -E " (as|ld|ar|ranlib|nm|objdump|strip)$" | head -10
m=$(readlink -f build/manifests/netboot-latest.toml)
id=$(grep "^build_id" $m | cut -d\" -f2)
cp $m keep/bu-$id.toml
cp upstream/redox/build/aarch64/minimal/harddrive.img keep/bu-$id.img
img=keep/bu-$id.img
(DEVSH_PORT=12423 SSH_PORT=12422 setsid nohup scripts/with-build-lock.sh scripts/qemu-raspi3b.sh --usb-net --image $img > keep/qemu-bu.txt 2>&1 < /dev/null &)
for i in $(seq 1 60); do grep -q "redox login" keep/qemu-bu.txt && break; sleep 10; done
grep -a "experiments:" keep/qemu-bu.txt | tail -1
sleep 20
python3 logs/devsh-long.py 127.0.0.1 12423 "ion /usr/share/tcc-tests/cproc.ion" 2>&1 | tr -d "\r" | grep -av "getrusage\|^redox login\|^password\|^Type\|Welcome" > keep/cproc-bu.log; cat keep/cproc-bu.log
~/tcc-src/dsh.sh "ls -l /usr/bin/as /usr/bin/ld /usr/bin/ar /usr/bin/ranlib /usr/bin/nm /usr/bin/objdump /usr/bin/strip" 2>&1 | grep usr/bin
cp keep/qemu-bu.txt keep/qemu-bu-$id.txt
pkill -f redox-rpi-tcc/build/u-boot/u-boot.bin
echo QEMU-DONE
