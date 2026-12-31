#!/usr/bin/env bash
# qb-run.sh <name> <append> <seconds>: QEMU direct boot, screen dump every 2 s, lit-pixel %
set -u
ROOT=$WORK/redox-rpi-pi400; out=${OUT:-$ROOT/build/fw-direct}; d=$ROOT/keep/qb/$1; rm -rf $d; mkdir -p $d
qemu-system-aarch64 -M raspi3b -smp 4 -m 1024 -kernel $out/kernel8.img -initrd $out/initramfs \
  -dtb $out/qemu.dtb -display none -usb -device usb-kbd ${2:+-append "$2"} \
  -monitor unix:$d/mon,server,nowait -serial file:$d/serial.log -serial null &
pid=$!
sleep 1
for ((t=0; t<=$3; t+=1)); do
  printf 'screendump %s/s%03d.ppm\n' $d $t | python3 -c "import socket,sys,time; s=socket.socket(socket.AF_UNIX); s.connect(sys.argv[1]); s.sendall(sys.stdin.buffer.read()); time.sleep(0.5)" $d/mon
  sleep 0.5
done
kill $pid; wait $pid 2>/dev/null
for f in $d/s*.ppm; do
  python3 -c "
import sys
b=open(sys.argv[1],'rb').read(); parts=b.split(b'\n',3); px=parts[3]
n=len(px)//3; lit=sum(1 for i in range(0,len(px),3) if px[i]|px[i+1]|px[i+2])
print(sys.argv[1].rsplit('/',1)[1], '%.1f%%'%(100*lit/n))" $f
done
grep -n -a -i "quiet\|login:\|switching\|VT #\|Finished graphical" $d/serial.log | cut -c1-160 | head -20
