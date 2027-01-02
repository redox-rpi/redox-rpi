#!/usr/bin/env bash
# Build (cproc-build.sh), then boot the image in QEMU and run cproc.ion.
set -uo pipefail
cd ~/redox-rpi-tcc
logs/cproc-build.sh || exit 1
img=$(ls -t keep/cproc-netboot-*.img | head -1)
echo "image $img"
(DEVSH_PORT=12423 SSH_PORT=12422 setsid nohup scripts/qemu-raspi3b.sh --usb-net --image $img > keep/qemu-cproc.txt 2>&1 < /dev/null &)
for i in $(seq 1 60); do grep -q "redox login" keep/qemu-cproc.txt && break; sleep 10; done
sleep 20
~/tcc-src/dsh.sh "ion /usr/share/tcc-tests/cproc.ion" 2>&1 | grep -v "getrusage\|^redox login\|^password\|^Type\|^#"
echo QEMU-DONE
