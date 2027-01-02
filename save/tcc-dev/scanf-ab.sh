#!/usr/bin/env bash
# #338 A/B: the same commit without (A) and with (B) scanf-pipe; each image
# boots twice in QEMU, then the RELIBC PANIC lines are counted.
set -uo pipefail
source ~/.cargo/env
cd ~/redox-rpi-tcc
boot() {  # image, log
  (DEVSH_PORT=12423 SSH_PORT=12422 setsid nohup scripts/with-build-lock.sh scripts/qemu-raspi3b.sh --usb-net --image $1 > $2 2>&1 < /dev/null &)
  for i in $(seq 1 60); do grep -q "redox login" $2 && break; sleep 10; done
  sleep 40
  ~/tcc-src/dsh.sh "ion /usr/share/scanf-pipe/check.ion" > $2.dsh 2>&1
  pid=$(ps -eo pid,args | grep "[q]emu-system" | grep "hostfwd=tcp::12423" | awk "{print \$1}"); [ -n "$pid" ] && kill $pid
  sleep 5
  echo "$2: panics $(grep -a -c "RELIBC PANIC" $2), check: $(grep -E "pass|FAIL" $2.dsh | tr "\n" " ")"
}
for v in A B; do
  exp=(--experiment timesync --experiment tcc); [ $v = B ] && exp+=(--experiment scanf-pipe)
  scripts/build-image.sh "${exp[@]}" > logs/scanf-ab-$v.log 2>&1 || { echo "$v build failed"; tail -3 logs/scanf-ab-$v.log; continue; }
  tail -1 logs/scanf-ab-$v.log
  cp upstream/redox/build/aarch64/minimal/harddrive.img keep/scanf-ab-$v.img
  boot keep/scanf-ab-$v.img keep/qemu-ab-$v-1.txt
  boot keep/scanf-ab-$v.img keep/qemu-ab-$v-2.txt
done
echo AB-DONE
