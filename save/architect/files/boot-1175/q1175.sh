W=$WORK/boot-1175
cd $WORK/eintr-1728/m
for img in dbg dbg-after; do for i in 1 2 3; do
  DEVSH_PORT=15923 SSH_PORT=15922 python3 $WORK/tsq.py $W/q-$img-$i.log -- scripts/qemu-raspi3b.sh --usb-net --image $W/$img.img
  pgrep -u $USER -f "qemu-system.*eintr-1728" >/dev/null && echo "QEMU left after $img $i"
done; done
date -u > $W/q1175.done
