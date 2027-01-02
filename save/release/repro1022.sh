#!/bin/bash
# #1135 / Test 1022: reproduce pkg update after an earlier upstream pull, on the v0.9.0 release card in QEMU
cd ~/redox-rpi-rel
cp build/sdcard-direct.img /tmp/r1022.img
bash -l scripts/qemu-raspi3b.sh --direct build/fw-direct --image /tmp/r1022.img --sd-size 1024 --usb-net --timeout 3000 \
  --run "sleep 90" --run "date" \
  --run "mv /etc/pkg.d/40_redox-rpi /home/root/40" \
  --run "pkg --yes update &> /home/root/u1.txt" --run "echo U1; head -4 /home/root/u1.txt; tail -4 /home/root/u1.txt" \
  --run "grep -A3 \"installed.bzip2]\" /etc/pkg/packages.toml" \
  --run "od -An -tx1 -j64 -N4 /var/lib/packages/bzip2.pkgar_head" \
  --run "grep -A1 \"pubkeys\" /etc/pkg/packages.toml" \
  --run "mv /home/root/40 /etc/pkg.d/40_redox-rpi" \
  --run "echo n | pkg update &> /home/root/u2.txt; echo U2; head -8 /home/root/u2.txt; tail -4 /home/root/u2.txt" \
  --run "pkg --yes update &> /home/root/u3.txt; echo U3; tail -8 /home/root/u3.txt" \
  > ~/rpi-project/release/repro1022.out 2>&1
echo "exit $?" >> ~/rpi-project/release/repro1022.out
cp images/qemu-test.log ~/rpi-project/release/repro1022.log 2>/dev/null
rm -f /tmp/r1022.img
