#!/usr/bin/env bash
# #327 cproc option: build, keep image, QEMU: probes + cproc.ion.
set -uo pipefail
cd ~/redox-rpi-tcc
source ~/.cargo/env
tag=$1
scripts/build-image.sh --experiment timesync --experiment tcc --experiment cproc-qbe > logs/$tag-build.log 2>&1 || { tail -30 logs/$tag-build.log; exit 1; }
id=$(grep -oE "build v[^,]+" logs/$tag-build.log | tail -1 | cut -d" " -f2)
img=keep/$tag-$id.img; cp upstream/redox/build/aarch64/minimal/harddrive.img $img; echo "image $img"
(DEVSH_PORT=12423 SSH_PORT=12422 setsid nohup scripts/with-build-lock.sh scripts/qemu-raspi3b.sh --usb-net --image $img > keep/qemu-$tag.txt 2>&1 < /dev/null &)
for i in $(seq 1 60); do grep -q "redox login" keep/qemu-$tag.txt && break; sleep 10; done
grep -a "redox-rpi v" keep/qemu-$tag.txt | head -1
sleep 30
run() { for try in 1 2 3 4 5; do python3 logs/devsh-long.py 127.0.0.1 12423 "$1" > keep/$tag-$2.txt 2>&1; grep -q Traceback keep/$tag-$2.txt || break; echo "devsh try $try failed"; sleep 15; done
  tr -d "\r" < keep/$tag-$2.txt | sed "s/\x1b\[[0-9;?]*[a-zA-Z]//g; s/\x1b\][^\a]*\a//g" | grep -a "$3"; }
run "ion /usr/share/cproc-probes/run.ion" probes "PROBE"
run "ion /usr/share/tcc-tests/cproc.ion" check "pass\|FAIL\|fail\|ms\|done"
grep -a -c "RELIBC PANIC\|UNHANDLED EXCEPTION" keep/qemu-$tag.txt
grep -a "UNHANDLED EXCEPTION" keep/qemu-$tag.txt | head -3
pkill -f redox-rpi-tcc/build/u-boot/u-boot.bin
echo QEMU-DONE
