#!/bin/bash
# QEMU try of Pi row 326 (#151): 382 MB nc download into /scheme/data.
# Usage: dl-test.sh <image> <tag> [rounds]
cd ~/zrtl-q; . ~/.cargo/env
img="$1"; tag="$2"; rounds="${3:-30}"
runs=(--run "sleep 5; ls /scheme/data"
      --run "ion -c 'echo -e \"GET /models/Qwen3-0.6B-Q4_0.gguf HTTP/1.0\n\"; sleep 900' | nc 10.0.2.2:8080 > /scheme/data/dl.bin &")
for i in $(seq $rounds); do runs+=(--run "sleep 10; echo SIZE-$i \$(ls -l /scheme/data/dl.bin)"); done
runs+=(--run "echo DL-DONE")
DEVSH_PORT=12403 SSH_PORT=12404 timeout 1500 scripts/qemu-raspi3b.sh --image "$img" --usb-net --sd-size 1024 --data --timeout 1400 \
  --expect "devshd: listening" "${runs[@]}" > logs/dl-$tag.txt 2>&1
echo rc=$?
tail -2 logs/dl-$tag.txt
sed "s/\x1b\[[0-9;?]*[a-zA-Z]//g; s/\x1b\][^\x07]*\x07//g" images/qemu-test.log | tr "\r" "\n" | grep -av "^root:~# " | grep -a -E "SIZE-|netstack-watch|dwc2d|DL-DONE|rror" | uniq | tail -50
