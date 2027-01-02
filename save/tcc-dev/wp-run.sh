#!/usr/bin/env bash
# Run-only: boot a kept image in QEMU, run a command over devsh with retries.
# usage: wp-run.sh <image> <tag> <command>
set -uo pipefail
cd ~/redox-rpi-tcc
img=$1; tag=$2; cmd=$3
(DEVSH_PORT=12423 SSH_PORT=12422 setsid nohup scripts/with-build-lock.sh scripts/qemu-raspi3b.sh --usb-net --image $img > keep/qemu-$tag.txt 2>&1 < /dev/null &)
for i in $(seq 1 60); do grep -q "redox login" keep/qemu-$tag.txt && break; sleep 10; done
grep -a "redox-rpi v" keep/qemu-$tag.txt | head -1
sleep 30
for run in 1 2; do
  for try in 1 2 3 4 5; do
    python3 logs/devsh-long.py 127.0.0.1 12423 "$cmd" > keep/$tag-raw-$run.txt 2>&1
    grep -q "Traceback" keep/$tag-raw-$run.txt || break
    echo "devsh try $try failed: $(tail -1 keep/$tag-raw-$run.txt)"; sleep 15
  done
  tr -d "\r" < keep/$tag-raw-$run.txt | sed "s/\x1b\[[0-9;?]*[a-zA-Z]//g; s/\x1b\][^\a]*\a//g" | grep -a "EINTR\|WPSIG\|waitpid\|SIGCONT-REPRO\|panic\|error"
done
grep -a -c "RELIBC PANIC\|UNHANDLED EXCEPTION" keep/qemu-$tag.txt
pkill -f redox-rpi-tcc/build/u-boot/u-boot.bin
echo QEMU-DONE
