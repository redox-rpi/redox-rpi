#!/usr/bin/env bash
# Boot the desktop card in QEMU and run the headless webview demo on the console.
set -uo pipefail
cd ~/rpi-project/servo
work=$(mktemp -d); cp out/card.img $work/card.img
read -r s n < <(partx -g -o START,SECTORS -n 1 $work/card.img)
dd if=$work/card.img of=$work/fat bs=512 skip=$s count=$n status=none
mkdir $work/fw; mcopy -s -n -i $work/fat ::/ $work/fw/ >/dev/null
python3 -m http.server 18187 --bind 127.0.0.1 --directory out/www > $work/http.log 2>&1 & h=$!
trap 'kill $h; rm -rf $work' EXIT
sleep 1
DEVSH_PORT=12392 SSH_PORT=12292 redox-rpi/scripts/qemu-raspi3b.sh --direct $work/fw --image $work/card.img --usb-net --timeout 1500 --run "sleep 40" \
  --run "echo start" \
  --run "curl -s -o /tmp/boa http://10.0.2.2:18187/boa; curl -s -o /tmp/test.js http://10.0.2.2:18187/test.js; chmod +x /tmp/boa; ls -l /tmp/boa" --run "free; /tmp/boa /tmp/test.js; echo BOA-STATUS \$?; free; echo BOA-DONE"
cp redox-rpi/images/qemu-test.log out/boa-qemu.log
