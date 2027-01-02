#!/usr/bin/env bash
# #327 probes: wait for the build, keep the image, boot QEMU, run /usr/share/cprobe/run.ion once.
set -uo pipefail
cd ~/redox-rpi-tcc
while pgrep -f redox-rpi-tcc/scripts/build-image.sh >/dev/null; do sleep 10; done
id=$(grep -oE "build v[^,]+" logs/cproc-probe-build.log | tail -1 | cut -d" " -f2)
img=keep/cprobe-$id.img
cp upstream/redox/build/aarch64/minimal/harddrive.img $img
echo "image $img"
(DEVSH_PORT=12423 SSH_PORT=12422 setsid nohup scripts/with-build-lock.sh scripts/qemu-raspi3b.sh --usb-net --image $img > keep/qemu-cprobe.txt 2>&1 < /dev/null &)
for i in $(seq 1 60); do grep -q "redox login" keep/qemu-cprobe.txt && break; sleep 10; done
grep -a "redox-rpi v" keep/qemu-cprobe.txt | head -1
sleep 30
for try in 1 2 3 4 5; do
  python3 logs/devsh-long.py 127.0.0.1 12423 "ion /usr/share/cprobe/run.ion" > keep/cprobe-raw.txt 2>&1
  grep -q "Traceback" keep/cprobe-raw.txt || break
  echo "devsh try $try failed"; sleep 15
done
tr -d "\r" < keep/cprobe-raw.txt | sed "s/\x1b\[[0-9;?]*[a-zA-Z]//g; s/\x1b\][^\a]*\a//g" | grep -a "PROBE"
grep -a -c "RELIBC PANIC\|UNHANDLED EXCEPTION" keep/qemu-cprobe.txt
pkill -f redox-rpi-tcc/build/u-boot/u-boot.bin
echo QEMU-DONE
