#!/bin/bash
# QEMU: stop inputd, type on the USB keyboard, then ping. Without
# dwc2d-aside the key events should block dwc2d and the network (#92).
# Usage: inputd-stop.sh <image> <tag>
cd ~/zrtl-q; . ~/.cargo/env
img="$1"; tag="$2"; mon=~/zrtl-q/mon-$tag.sock; log=images/qemu-test.log
rm -f "$mon" $log
(
  # Wait for the marker, then send key presses through the monitor.
  for i in $(seq 1 600); do grep -aq "INPUTD-STOPPED" $log 2>/dev/null && break; sleep 1; done
  sleep 6
  python3 - "$mon" <<'PY'
import socket, sys, time
s = socket.socket(socket.AF_UNIX); s.connect(sys.argv[1]); time.sleep(0.5); s.recv(65536)
for i in range(200):
    s.sendall(b"sendkey a\n"); time.sleep(0.03)
time.sleep(0.5); print("sent 200 keys")
PY
) > logs/inputd-stop-keys-$tag.txt 2>&1 &
DEVSH_PORT=12397 SSH_PORT=12398 timeout 700 scripts/qemu-raspi3b.sh --image "$img" --usb-net --monitor "$mon" --timeout 500 \
  --expect "devshd: listening" \
  --run "sleep 15" \
  --run 'let pid = "$(grep /bin/inputd /scheme/sys/context | cut -d " " -f1)"; grep inputd /scheme/sys/context; head -1 /scheme/sys/context; echo PID $pid; kill -STOP $pid; echo INPUTD-STOPPED' \
  --run "sleep 20" \
  --run "grep inputd /scheme/sys/context" --run "ping -c 3 10.0.2.2" --run "sleep 30" \
  --run "grep inputd /scheme/sys/context" --run "grep dwc2d /scheme/sys/context" --run "grep netstack /scheme/sys/context" > logs/inputd-stop-$tag.txt 2>&1
echo rc=$?
wait
cat logs/inputd-stop-keys-$tag.txt
grep -a -E "netstack-watch|dwc2d-watch|dwc2d: inputd|PID|bytes from|packets|INPUTD" $log | tail -25
