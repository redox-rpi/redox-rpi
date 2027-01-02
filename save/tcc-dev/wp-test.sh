#!/usr/bin/env bash
# #386: image with tcc + sigcont-restart, QEMU runs check.ion.
set -uo pipefail
source ~/.cargo/env
cd ~/redox-rpi-tcc
tag=${1:-sc}
date -u +%T
[ "${FRESH_BASE:-0}" = 1 ] && rm -rf upstream/redox/recipes/core/base/source  # #393 workaround
scripts/build-image.sh ${EXTRA:-} --experiment tcc --experiment sigcont-restart --experiment waitpid-signal > logs/$tag.log 2>&1 || { tail -15 logs/$tag.log; exit 1; }
tail -1 logs/$tag.log
m=$(readlink -f build/manifests/netboot-latest.toml)
id=$(grep "^build_id" $m | cut -d\" -f2)
cp $m keep/$tag-$id.toml
cp upstream/redox/build/aarch64/minimal/harddrive.img keep/$tag-$id.img
img=keep/$tag-$id.img
(DEVSH_PORT=12423 SSH_PORT=12422 setsid nohup scripts/with-build-lock.sh scripts/qemu-raspi3b.sh --usb-net --image $img > keep/qemu-$tag.txt 2>&1 < /dev/null &)
for i in $(seq 1 60); do grep -q "redox login" keep/qemu-$tag.txt && break; sleep 10; done
grep -a "experiments:" keep/qemu-$tag.txt | tail -1
sleep 20
for run in 1; do
python3 logs/devsh-long.py 127.0.0.1 12423 "ion /usr/share/waitpid-signal/check.ion" 2>&1 | tr -d "\r" | tee keep/wp-raw-$run.txt | grep -a "EINTR\|WPSIG\|waitpid\|error\|panic" | sed "s/\x1b\[[0-9;?]*[a-zA-Z]//g"
done
grep -a -c "RELIBC PANIC\|UNHANDLED EXCEPTION" keep/qemu-$tag.txt
cp keep/qemu-$tag.txt keep/qemu-$tag-$id.txt
pkill -f redox-rpi-tcc/build/u-boot/u-boot.bin
echo QEMU-DONE
