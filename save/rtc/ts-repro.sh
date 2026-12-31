#!/usr/bin/env bash
# #859: many timesync runs in a row in QEMU; is the system still alive?
set -u
O=~/rpi-project/scratch/rtc/ts859; rm -rf $O; mkdir -p $O
IMG=$1; N=${2:-200}
cd ~/rpi-project/rtc/src
D="python3 scripts/devsh.py 127.0.0.1 12398"
DEVSH_PORT=12398 timeout 3000 scripts/qemu-raspi3b.sh --usb-net --image $IMG < /dev/null > $O/qemu.out 2>&1 &
for i in $(seq 100); do $D "echo ready" 2>/dev/null | grep -q ready && break; sleep 3; done
sleep 30
grep -a "timesync:" $O/qemu.out | head -3
$D "for i in 1..$N; timesync >> /tmp/ts.log ^>> /tmp/ts.log; echo r\"run \$i\" >> /tmp/ts.log; end &" > /dev/null 2>&1
for k in $(seq 80); do
  sleep 30
  r=$(timeout 40 $D "tail -1 /tmp/ts.log; uptime" 2>&1 | strings | grep -a "run \|up " | tail -2 | tr "\n" " ")
  echo "$(date -u +%T) $r"
  [ -z "$r" ] && { echo "NO ANSWER"; break; }
  echo "$r" | grep -q "run $((N))\b" && break
done
timeout 60 $D "grep -c \"clock set\" /tmp/ts.log; grep -v \"clock set\\|^run\" /tmp/ts.log | sort | uniq -c | head" 2>&1 | strings | tail -8
tail -5 $O/qemu.out
for p in $(pgrep qemu-system); do [ "$(readlink /proc/$p/cwd)" = "$HOME/rpi-project/rtc/src/images" ] && kill $p; done
echo DONE
