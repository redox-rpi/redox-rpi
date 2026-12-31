#!/bin/bash
# QEMU check for #345: SIGSTOP then SIGCONT on inputd and logd.
# Usage: sig-test.sh <image> <tag> <inputd-pid> <logd-pid>
cd ~/zrtl-q; . ~/.cargo/env
img="$1"; tag="$2"; ip="$3"; lp="$4"
rm -f images/qemu-test.log
DEVSH_PORT=12405 SSH_PORT=12406 timeout 600 scripts/qemu-raspi3b.sh --image "$img" --usb-net --timeout 400 \
  --expect "devshd: listening" \
  --run "sleep 3; echo CTX-BEFORE; grep inputd /scheme/sys/context; grep logd /scheme/sys/context" \
  --run "kill -STOP $ip; sleep 3; kill -CONT $ip; sleep 3; echo INPUTD-SIGNALLED" \
  --run "kill -STOP $lp; sleep 3; kill -CONT $lp; sleep 3; echo LOGD-SIGNALLED" \
  --run "echo CTX-AFTER; grep inputd /scheme/sys/context; grep logd /scheme/sys/context" \
  --run "echo SIG-DONE" > logs/sig-$tag.txt 2>&1
echo rc=$?
tail -2 logs/sig-$tag.txt
sed "s/\x1b\[[0-9;?]*[a-zA-Z]//g; s/\x1b\][^\x07]*\x07//g" images/qemu-test.log | tr "\r" "\n" | grep -av "^root:~# " | grep -a -E "CTX-|SIGNALLED|SIG-DONE|inputd|logd|panick|UNHANDLED|unreachable|Abort" | uniq | tail -30
