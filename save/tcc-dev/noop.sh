#!/usr/bin/env bash
set -uo pipefail
source ~/.cargo/env
cd ~/redox-rpi-tcc
scripts/build-image.sh --allow-dirty --experiment timesync --experiment tcc --experiment zz-noop > logs/noop.log 2>&1 || { tail -3 logs/noop.log; exit 1; }
tail -1 logs/noop.log
img=keep/noop.img; cp upstream/redox/build/aarch64/minimal/harddrive.img $img
(DEVSH_PORT=12423 SSH_PORT=12422 setsid nohup scripts/with-build-lock.sh scripts/qemu-raspi3b.sh --usb-net --image $img > keep/qemu-noop.txt 2>&1 < /dev/null &)
sleep 5; for i in $(seq 1 60); do grep -q "redox login" keep/qemu-noop.txt && break; sleep 10; done
sleep 40
pid=$(ps -eo pid,args | grep "[q]emu-system" | grep "hostfwd=tcp::12423" | awk "{print \$1}"); [ -n "$pid" ] && kill $pid
echo "noop: panics $(grep -a -c "RELIBC PANIC" keep/qemu-noop.txt) $(grep -a -m1 experiments: keep/qemu-noop.txt)"
echo NOOP-DONE
