#!/usr/bin/env bash
# #291: image with no-backtrace, QEMU, check env and ping output over devsh.
set -uo pipefail
source ~/.cargo/env
cd ~/redox-rpi-tcc
date -u +%T
scripts/build-image.sh --experiment no-backtrace > logs/bt.log 2>&1 || { tail -5 logs/bt.log; exit 1; }
tail -1 logs/bt.log
m=$(readlink -f build/manifests/netboot-latest.toml)
id=$(grep "^build_id" $m | cut -d\" -f2)
cp $m keep/bt-$id.toml
cp upstream/redox/build/aarch64/minimal/harddrive.img keep/bt-$id.img
img=keep/bt-$id.img
(DEVSH_PORT=12423 SSH_PORT=12422 setsid nohup scripts/with-build-lock.sh scripts/qemu-raspi3b.sh --usb-net --image $img > keep/qemu-bt.txt 2>&1 < /dev/null &)
for i in $(seq 1 60); do grep -q "redox login" keep/qemu-bt.txt && break; sleep 10; done
grep -a "experiments:" keep/qemu-bt.txt | tail -1
sleep 20
echo "== env"; ~/tcc-src/dsh.sh "env" 2>&1 | grep -a -c RUST_BACKTRACE
echo "== ping"; ~/tcc-src/dsh.sh "ping -c 1 no.such.name" 2>&1 | tail -12
echo "== ping with RUST_BACKTRACE=1"; ~/tcc-src/dsh.sh "env RUST_BACKTRACE=1 ping -c 1 no.such.name" 2>&1 | tail -12
echo "== boot log backtraces"; grep -a -c "Stack backtrace\|stack backtrace" keep/qemu-bt.txt
cp keep/qemu-bt.txt keep/qemu-bt-$id.txt
pkill -f redox-rpi-tcc/build/u-boot/u-boot.bin
echo QEMU-DONE
