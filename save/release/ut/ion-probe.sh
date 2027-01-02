#!/bin/bash
cd ~/rpi-project/release/netboot-wt || exit 1
RUN='echo "P1 \$b"; echo "P2 \${b#\$s/}"; echo "P3 x%y#z"; sh -c "b=basic/dirent/readdir; s=basic; echo P4 \${b#\$s/} \$s"'
nice -n 10 scripts/qemu-raspi3b.sh --image ~/rpi-project/release/ut/image2.img --timeout 300 --run "$RUN" > /dev/null 2>&1
tr -d "\r" < images/qemu-test.log | grep -a "^P[0-9]\|ion:"
