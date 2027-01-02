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
  --run "curl -s -o /tmp/wv http://10.0.2.2:18187/webview-headless; chmod +x /tmp/wv; ls /usr/share/fonts; free" \
  --run "mkdir /tmp/f; for f in [Sans-Fira-Regular Sans-Fira-Bold Sans-Fira-SemiBold Mono-Fira-Regular Mono-Fira-Bold]; curl -s -o /tmp/f/\$f.ttf http://10.0.2.2:18187/\$f.ttf; end; ls -l /tmp/f" --run "cd /tmp; env RUST_BACKTRACE=1 WEBVIEW_FONTS=/tmp/f /tmp/wv; echo WV-STATUS \$?; ls -l /tmp/webview-demo.png; free; echo WV-DONE"
cp redox-rpi/images/qemu-test.log out/headless-qemu.log
