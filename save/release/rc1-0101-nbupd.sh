#!/bin/bash -l
# The update part of the 3B+ row in QEMU: v0.10.0 network-boot image, pkg update from the lab server.
R=~/rpi-project/release; C=~/redox-rpi-rel; cd $C; export DEVSH_PORT=13423 SSH_PORT=13422
exec > $R/rc1-0101-nbupd.log 2>&1
until grep -q RC1QEMU-END $R/rc1-0101-qemu.log; do sleep 5; done
scripts/qemu-raspi3b.sh --image keep/rel-0100/release-netboot.img --usb-net --test --timeout 900 \
 --run 'sleep 20; df -h /; sha256sum /usr/bin/netstack' \
 --run 'echo "flat http://10.0.2.2:8080/pkg-v0101-rc1" > /etc/pkg.d/40_redox-rpi' \
 --run 'for p in base base-initfs bootloader kernel relibc pkgutils; echo "$p 10.0.2.2" >> /tmp/hold; end; cp /tmp/hold /etc/pkg/hold; cat /etc/pkg/hold' \
 --run 'pkg --yes update &> /tmp/u.txt; echo UPDATE $?; tail -25 /tmp/u.txt' \
 --run 'df -h /; sha256sum /usr/bin/netstack; pkg --yes update &> /tmp/u2.txt; echo AGAIN $?; tail -3 /tmp/u2.txt'
echo "rc $?"; cp images/qemu-test.log $R/rc1-0101-nbupd-serial.log; grep -aciE "panic" images/qemu-test.log; echo NBUPD-END
