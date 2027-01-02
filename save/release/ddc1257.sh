#!/bin/bash -l
# #1257: stable-image options with experiment ddc, then QEMU: ddc and ddcd there.
R=~/rpi-project/release; C=~/redox-rpi-rel
exec > $R/ddc1257.log 2>&1
trap 'cd $C && git checkout -q --detach 51391216; echo "DDC-END"' EXIT
cd $C
pgrep -f "^(/usr/bin/)?bash .*$C/scripts/build-image.sh" >/dev/null && { echo "build runs"; exit 1; }
git fetch -q origin ddc-stable-1257 && git checkout -q --detach FETCH_HEAD && git log -1 --format="head %h"
mapfile -t options < <(grep -v '^#' config/stable-image.conf | tr -s ' \t' '\n' | grep -v '^$')
echo "options: ${options[*]}"
scripts/build-image.sh "${options[@]}" > $R/ddc1257-build.log 2>&1; echo "build rc $?"; grep -a "^build v" $R/ddc1257-build.log | tail -1
img=upstream/redox/build/aarch64/netboot/harddrive.img; ls -la $img
for e in rpi-fb; do scripts/build-image.sh --experiment rpi-fb --experiment ddc build-dry 2>&1 | grep -a "do not go together"; done
export DEVSH_PORT=13423 SSH_PORT=13422
scripts/qemu-raspi3b.sh --image $img --test --timeout 400 --run 'ls -l /usr/bin/ddc /usr/bin/ddcd; ps | grep -c ddcd; ls /scheme | grep -x ddc; ddc get input; echo DDC-RC $?' > $R/ddc1257-qemu.out 2>&1; echo "qemu rc $?"
tr -d "\r" < images/qemu-test.log | sed "s/\x1b\[[0-9;?]*[a-zA-Z]//g" | grep -av "^.\{300,\}" | grep -aE "ddc|DDC|^[0-9]+$|panic" | tail -15
