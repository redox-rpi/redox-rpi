#!/bin/bash
cd ~/rpi-project/release/netboot-wt || exit 1
RUN='sed -i -e "s|cd [\$]d |cd \$s |" -e "s|t .[\$]f. )|t \${b#\$s/} )|" /usr/share/upstream-tests/os-test.sh; grep -n "exec ./" /usr/share/upstream-tests/os-test.sh; sh /usr/share/upstream-tests/os-test.sh basic'
nice -n 10 scripts/qemu-raspi3b.sh --image ~/rpi-project/release/ut/image2.img --timeout 4800 --run "$RUN" > ~/rpi-project/release/ut/os5.qemu.out 2>&1
cp images/qemu-test.log ~/rpi-project/release/ut/os5.log
tr -d "\r" < images/qemu-test.log | grep -a "^OS-SUITE\|^OS-DONE\|^[0-9]*: .*exec ./\|ion:"
