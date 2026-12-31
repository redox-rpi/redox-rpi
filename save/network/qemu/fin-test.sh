#!/bin/bash
# QEMU check for #184: a connection Redox closes gets a FIN.
# T2: Redox nc connects out, host half-closes, nc exits -> FIN expected.
# T3: host connects to Redox nc -l :22 (hostfwd), host half-closes -> FIN.
# T4: Redox nc connects out and is killed (Redox closes first) -> FIN.
# Usage: fin-test.sh <image> <tag>
cd ~/zrtl-q; . ~/.cargo/env
img="$1"; tag="$2"
OUT=12401; SSHP=12402
rm -f images/qemu-test.log
python3 ~/zrtl-q/keep/finlisten.py out $OUT 1 > logs/fin-out-$tag.txt 2>&1 &
lo=$!
python3 ~/zrtl-q/keep/finlisten.py in $SSHP 1 images/qemu-test.log T3-GO > logs/fin-in-$tag.txt 2>&1 &
li=$!
DEVSH_PORT=12400 SSH_PORT=$SSHP timeout 900 scripts/qemu-raspi3b.sh --image "$img" --usb-net --timeout 500 \
  --expect "devshd: listening" \
  --run "sleep 10" \
  --run "echo T2-GO; nc 10.0.2.2:$OUT; echo T2-END" \
  --run "sleep 3; echo T3-GO; nc -l 0.0.0.0:22; echo T3-END" \
  --run "sleep 25; echo T4-GO" \
  --run "nc 10.0.2.2:$OUT &" \
  --run "sleep 4; echo PID \$!; kill \$!; echo T4-END" \
  --run "sleep 30; echo ALL-DONE" > logs/fin-$tag.txt 2>&1
echo rc=$?
kill $lo $li 2>/dev/null
tail -2 logs/fin-$tag.txt
sed "s/\x1b\[[0-9;?]*[a-zA-Z]//g; s/\x1b\][^\x07]*\x07//g" images/qemu-test.log | tr "\r" "\n" | grep -av "^root:~# " | grep -a -E "T[0-9]-|PID|ion:|nc|ALL-DONE" | uniq | tail -20
echo "--- host out"; cat logs/fin-out-$tag.txt
echo "--- host in"; cat logs/fin-in-$tag.txt
