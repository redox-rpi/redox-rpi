#!/bin/bash -l
# QEMU: unchanged rc3 card (copy), rc3 package set + the netsurf test repo; pkg install
# rpi-desktop rpi-games netsurf; NetSurf 600x400 with a local page and an https page; Ri-li still starts.
R=~/rpi-project/release; C=~/redox-rpi-rel; K=$C/keep/rc3-0100
exec > $R/ns-qemu.log 2>&1
trap 'echo "NSQ-END"' EXIT
cd $C; export DEVSH_PORT=13423 SSH_PORT=13422
W=$(mktemp -d $R/nsq.XXXX); card=$W/card.img; cp $K/redox-rpi-v0.10.0-rc3.img $card
read -r s c < <(partx -g -o START,SECTORS -n 1 $card); dd if=$card of=$W/p1 bs=512 skip=$s count=$c status=none; mkdir $W/f; mcopy -s -n -i $W/p1 ::/ $W/f/ >/dev/null
python3 -m http.server 18134 --bind 127.0.0.1 --directory /srv/tftp/pkg-netsurf-rc3 > $W/h1.log 2>&1 & h1=$!
mon=$W/mon.sock; log=$C/images/qemu-test.log; rm -f $log images/netsurf-rc3.ppm*
waitl() { for _ in $(seq 1500); do tr -d "\r" < $log 2>/dev/null | grep -aq "^$1" && return 0; sleep 1; done; }
mk() { python3 -c 'import socket,sys,time
m=socket.socket(socket.AF_UNIX); m.connect(sys.argv[1])
for k in sys.argv[2:]: m.sendall(f"{k}\n".encode()); time.sleep(0.25)
time.sleep(2)' $mon "$@"; }
(
  waitl LOGIN-NOW; mk "sendkey r" "sendkey o" "sendkey o" "sendkey t" "sendkey ret"; sleep 2
  mk "sendkey p" "sendkey a" "sendkey s" "sendkey s" "sendkey w" "sendkey o" "sendkey r" "sendkey d" "sendkey ret"
  waitl CLOSE-WELCOME; sleep 5; mk "sendkey ret"
  waitl SHOT-LOCAL; mk "screendump $C/images/netsurf-rc3.ppm"
  waitl SHOT-HTTPS; mk "screendump $C/images/netsurf-rc3.ppm.2"
) & helper=$!
scripts/qemu-raspi3b.sh --direct $W/f --image $card --usb-net --timeout 3600 --monitor $mon \
  --run "sleep 60; df -h /" \
  --run "echo 'flat http://10.0.2.2:18134' > /etc/pkg.d/40_redox-rpi" \
  --run "pkg --yes install rpi-desktop netsurf &> /tmp/i.txt; echo INSTALL-STATUS \$?; tail -8 /tmp/i.txt" \
  --run "ls -l /usr/bin/netsurf-fb /usr/lib/libSDL-1.2.so.0; echo AFTER-END" \
  --run "echo '<html><head><title>Local test</title></head><body><h1>NetSurf local page</h1><p>Hallo <b>Redox</b> on the Pi.</p></body></html>' > /tmp/ns-test.html" \
  --run "sleep 5; echo LOGIN-NOW; sleep 15" \
  --run "desktop --yes" \
  --run "sleep 20; echo CLOSE-WELCOME; sleep 15" \
  --run "ion -c 'netsurf-fb -w 600 -h 400 /tmp/ns-test.html &> /tmp/ns-local.log; echo EXIT \$? >> /tmp/ns-local.log' &" \
  --run "sleep 90; echo SHOT-LOCAL; sleep 10" \
  --run "netsurf-fb -w 600 -h 400 https://www.redox-os.org/ &> /tmp/ns-https.log &" \
  --run "sleep 180; echo SHOT-HTTPS; sleep 10" \
  --run "ps | grep -c netsurf-fb" \
  --run "echo LOCAL-LOG; tail -20 /tmp/ns-local.log; echo HTTPS-LOG; tail -30 /tmp/ns-https.log" \
  --run "sleep 5" > $W/qemu.out 2>&1
echo "qemu status $?"
pkill -P $helper 2>/dev/null; kill $helper $h1 2>/dev/null
tr -d "\r" < $log | sed "s/\x1b\[[0-9;?]*[a-zA-Z]//g" > $R/ns-qemu-guest.log
grep -aE "INSTALL-STATUS|netsurf-fb|libSDL|EXIT|panic|PANIC|UNHANDLED|Segmentation|^[0-9]+$" $R/ns-qemu-guest.log | tail -30
cat $W/h1.log | grep netsurf | grep -a GET | head -5
rm -rf $W
