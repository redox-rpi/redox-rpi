#!/bin/bash
# QEMU check for #374: the error ping gets for an unknown name / a dead server.
# Usage: eai-test.sh <image> <tag>
cd ~/zrtl-q; . ~/.cargo/env
img="$1"; tag="$2"
rm -f images/qemu-test.log
DEVSH_PORT=12407 SSH_PORT=12408 timeout 700 scripts/qemu-raspi3b.sh --image "$img" --usb-net --timeout 500 \
  --expect "devshd: listening" \
  --run "sleep 8; echo T-NONAME; ping -c 1 nosuchname.invalid; echo T-NONAME-END" \
  --run "echo T-OK; ping -c 1 www.bbc.co.uk; echo T-OK-END" \
  --run "echo 10.0.2.99 > /scheme/netcfg/resolv/nameserver; echo T-DEAD; date +%s; ping -c 1 www.bbc.co.uk; date +%s; echo T-DEAD-END" \
  --run "echo EAI-DONE" > logs/eai-$tag.txt 2>&1
echo rc=$?
tail -1 logs/eai-$tag.txt
sed "s/\x1b\[[0-9;?]*[a-zA-Z]//g; s/\x1b\][^\x07]*\x07//g" images/qemu-test.log | tr "\r" "\n" | grep -av "^root:~# " | grep -a -E "^T-|ping|resolve|rror|again|Again|PING|packets|^[0-9]{10}$|EAI-DONE" | grep -v "^ *[0-9]*: " | uniq | tail -25
