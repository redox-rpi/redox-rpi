#!/bin/bash -l
# QEMU on a copy of the rc3 card (#1253): the old rpi-desktop from the rc3 set, pkg update to the new one,
# then Exit. MODE=click clicks the real Exit entry (EXIT_XY); MODE=stub replaces the launcher by a script
# that ends with 0 after 25 s, as in #1254. MODE=menu only opens the menu, for its position.
# MODE=old clicks the real Exit with the old package (the bug, for comparison).
# MODE=fresh installs from the new set at once, then as stub.
MODE=${MODE:-stub}; EXIT_XY=${EXIT_XY:-60 416}; START_XY=${START_XY:-22 460}
R=~/rpi-project/release; C=~/redox-rpi-rel; K=$C/keep/rc3-0100; L=$R/exit-qemu-$MODE
exec > $L.log 2>&1
trap 'kill $h1 $h2 $helper 2>/dev/null; rm -rf "$W"; echo "EXQ-END"' EXIT
cd $C; export DEVSH_PORT=13423 SSH_PORT=13422
W=$(mktemp -d $R/exq.XXXX); card=$W/card.img; cp $K/redox-rpi-v0.10.0-rc3.img $card; chmod u+w $card
read -r s c < <(partx -g -o START,SECTORS -n 1 $card); dd if=$card of=$W/p1 bs=512 skip=$s count=$c status=none
mkdir $W/f; mcopy -s -n -i $W/p1 ::/ $W/f/ >/dev/null
python3 -m http.server 18134 --bind 127.0.0.1 --directory keep/pkg-v0100-rc3 > $W/h1.log 2>&1 & h1=$!
python3 -m http.server 18135 --bind 127.0.0.1 --directory keep/pkg-v0100-exit > $W/h2.log 2>&1 & h2=$!
qmp=$W/qmp.sock; log=$C/images/qemu-test.log; rm -f $log
waitl() { for _ in $(seq 1500); do tr -d "\r" < $log 2>/dev/null | grep -aq "^$1" && return 0; sleep 1; done; }
cat > $W/q.py <<'PY'
import json, socket, sys, time
s = socket.socket(socket.AF_UNIX); s.connect(sys.argv[1]); f = s.makefile("rw")
def cmd(e, **a):
    f.write(json.dumps({"execute": e, "arguments": a}) + "\n"); f.flush()
    while True:
        r = json.loads(f.readline())
        if "return" in r or "error" in r: return r
f.readline(); cmd("qmp_capabilities")
for w in sys.argv[2:]:
    k, _, v = w.partition("=")
    if k == "key": cmd("human-monitor-command", **{"command-line": "sendkey " + v})
    if k == "shot": cmd("screendump", filename=v)
    if k == "sleep": time.sleep(float(v))
    if k in ("down", "up"): cmd("input-send-event", events=[{"type": "btn", "data": {"button": "left", "down": k == "down"}}])
    if k == "click":
        x, y = map(int, v.split(","))
        pos = [{"type": "abs", "data": {"axis": a, "value": p * 32767 // n}} for a, p, n in (("x", x, 640), ("y", y, 480))]
        cmd("input-send-event", events=pos); time.sleep(1.5)
        for down in (True, False):
            cmd("input-send-event", events=[{"type": "btn", "data": {"button": "left", "down": down}}]); time.sleep(0.8 if down else 0.3)
    time.sleep(0.3)
PY
q() { python3 $W/q.py $qmp "$@"; }
(
  waitl LOGIN-NOW; q key=r key=o key=o key=t key=ret sleep=2 key=p key=a key=s key=s key=w key=o key=r key=d key=ret
  waitl CLOSE-WELCOME; q sleep=5 shot=$L-1.ppm key=ret sleep=3
  waitl EXIT-NOW
  case $MODE in
    menu)  q click=${START_XY/ /,} shot=$L-a.ppm sleep=3 shot=$L-menu.ppm click=${START_XY/ /,} shot=$L-b.ppm sleep=2 down sleep=2 shot=$L-c.ppm up sleep=1 shot=$L-d.ppm ;;
    # The first press only reaches the bar after the welcome window closed; the second opens the menu.
    click|old) q click=${START_XY/ /,} sleep=1 click=${START_XY/ /,} sleep=2 shot=$L-menu.ppm click=${EXIT_XY/ /,} sleep=8 shot=$L-after.ppm ;;
    *)     q sleep=35 shot=$L-after.ppm ;;
  esac
) & helper=$!
new="echo 'flat http://10.0.2.2:18135' > /etc/pkg.d/40_redox-rpi"
if [ $MODE = fresh ]; then first=(--run "$new"); upd=(); else
  first=(--run "echo 'flat http://10.0.2.2:18134' > /etc/pkg.d/40_redox-rpi")
  upd=(--run "grep oomnotice /usr/bin/desktop-session" --run "$new"
       --run "pkg --yes update &> /tmp/u.txt; echo UPDATE-STATUS \$?; tail -15 /tmp/u.txt"); fi
case $MODE in menu|old) upd=() ;; esac  # the old package stays
stub=(); case $MODE in stub|fresh) stub=(--run "echo '#!/usr/bin/ion' > /tmp/l; echo 'sleep 25' >> /tmp/l; echo 'exit 0' >> /tmp/l; cp /tmp/l /usr/bin/launcher; chmod 755 /usr/bin/launcher") ;; esac
scripts/qemu-raspi3b.sh --direct $W/f --image $card --usb-net --device usb-tablet --timeout 2400 --qmp $qmp \
  --run "sleep 60" "${first[@]}" \
  --run "pkg --yes install rpi-desktop &> /tmp/i.txt; echo INSTALL-STATUS \$?; tail -4 /tmp/i.txt" ${upd[@]+"${upd[@]}"} \
  --run "echo SESSION-FILE; grep oomnotice /usr/bin/desktop-session" ${stub[@]+"${stub[@]}"} \
  --run "sleep 3; echo LOGIN-NOW; sleep 15" --run "desktop --yes" --run "sleep 8; echo CLOSE-WELCOME; sleep 10" \
  --run "echo PS-BEFORE; ps" --run "echo EXIT-NOW; sleep 45" --run "echo PS-AFTER; ps" --run "echo DESKTOP-LOG; tail -8 /tmp/desktop.log" \
  --run "echo AGAIN; desktop --yes; echo AGAIN-STATUS \$?; sleep 5; ps" --run "sleep 3" > $W/qemu.out 2>&1
echo "qemu status $?"
tr -d "\r" < $log | sed "s/\x1b\[[0-9;?]*[a-zA-Z]//g; s/\x1b\][^\a]*\a//g" | grep -av "^.\{300,\}" > $L-guest.log
grep -aciE "panic|UNHANDLED|EXCEPTION RAISED" $L-guest.log | sed 's/^/panics+exceptions: /'
sed -n '/^INSTALL-STATUS/,$p' $L-guest.log | grep -aE "STATUS|oomnotice|^PS-|AGAIN|DESKTOP-LOG|desktop|orbital|launcher|rpi-desktop|netsurf|exited|~ |\+ " | cut -c1-160
