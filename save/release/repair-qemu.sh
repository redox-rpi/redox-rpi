#!/bin/bash -l
# rc3 card: install desktop+games, uninstall rpi-games, is the card usable, can pkg repair it from GitHub, reboot,
# then netsurf in and out. Lists of files and packages are taken at each point and compared here.
R=~/rpi-project/release; C=~/rpi-project/release/qr1; K=$C/keep/rc3-0100; L=$R/repair-qemu
exec > $L.log 2>&1
trap 'kill $h 2>/dev/null; rm -rf "$W"; echo "RQ-END"' EXIT
cd $C; export DEVSH_PORT=13433 SSH_PORT=13432
W=$(mktemp -d $R/rq.XXXX); card=$W/card.img; cp $K/redox-rpi-v0.10.0-rc3.img $card; chmod u+w $card
read -r s c < <(partx -g -o START,SECTORS -n 1 $card); dd if=$card of=$W/p1 bs=512 skip=$s count=$c status=none
mkdir $W/f; mcopy -s -n -i $W/p1 ::/ $W/f/ >/dev/null
python3 -m http.server 18145 --bind 127.0.0.1 --directory keep/pkg-v0100-final > $W/h.log 2>&1 & h=$!
get() { tools/redoxfs-file/target/release/redoxfs-file images/run.img get "$1" "$2" >/dev/null; }
snap() { echo "ls -R /usr /etc &> /home/root/f-$1; cp /etc/pkg/packages.toml /home/root/p-$1; df -h /"; }
work="echo WORKS-\$(date +%s); ping -c 2 10.0.2.2; ls -l /usr/bin/wifi-set /usr/bin/sudo /usr/bin/pkg; sudo id; su user -c id; net-setup; ls /usr/bin/curl /usr/bin/openssl; echo WORKS-END"
local="cp /etc/pkg.d/40_redox-rpi /tmp/gh; echo 'flat http://10.0.2.2:18145' > /etc/pkg.d/40_redox-rpi"
boot() { scripts/qemu-raspi3b.sh --direct $W/f --image "$1" --usb-net --timeout 700 --qmp $W/q.sock "${@:3}" > $W/qemu.out 2>&1; echo "boot $2: qemu status $?"
  tr -d "\r" < images/qemu-test.log | sed "s/\x1b\[[0-9;?]*[a-zA-Z]//g; s/\x1b\][^\a]*\a//g" | grep -av "^.\{300,\}" > $L-$2.log
  echo "panics: $(grep -aciE 'panic|UNHANDLED|EXCEPTION RAISED' $L-$2.log)"; }
boot $card 1 --run "sleep 30; $(snap fresh)" --run "$work" --run "$local" \
  --run "pkg --yes install rpi-desktop rpi-games &> /tmp/i.txt; echo INSTALL \$?; tail -3 /tmp/i.txt" --run "$(snap both)" \
  --run "cp /tmp/gh /etc/pkg.d/40_redox-rpi; cat /etc/pkg.d/40_redox-rpi" \
  --run "pkg --yes remove rpi-games; echo UNINST \$?" --run "$(snap nogames)" --run "$work" --run "sleep 8"
cp images/run.img $W/card2.img
boot $W/card2.img 2 --run "sleep 30; echo REBOOTED; $work" \
  --run "pkg --yes install rpi-desktop; echo REPAIR \$?" --run "$(snap repaired)" --run "pkg --yes install curl openssl3; echo REPAIR2 \$?" --run "$(snap repaired2)" --run "$work" --run "sleep 8"
for x in fresh both nogames repaired repaired2; do get /home/root/f-$x $W/f-$x; get /home/root/p-$x $W/p-$x; done
python3 - $W <<'PY'
import sys,tomllib
w=sys.argv[1]
def pk(x):
    try: return set(tomllib.load(open(f"{w}/p-{x}","rb"))["installed"])
    except Exception as e: print("no list",x,e); return set()
def fl(x):
    d="";o=set()
    try:
        for l in open(f"{w}/f-{x}",errors="replace"):
            l=l.rstrip()
            if l.endswith(":") and l.startswith("/"): d=l[:-1]
            elif l: o|={d+"/"+n for n in l.split()}
    except Exception as e: print("no files",x,e)
    return o
a,f0=pk("fresh"),fl("fresh"); print("fresh:",len(a),"packages",len(f0),"files")
for x in "both nogames repaired repaired2".split():
    b,g=pk(x),fl(x); print(f"{x}: {len(b)} packages; MISSING against fresh {sorted(a-b)}; extra {sorted(b-a)}; files missing {len(f0-g)} {sorted(f0-g)[:12]}")
PY
for b in 1 2; do echo "===== boot $b"; grep -aE -A45 "^(UNINST|REPAIR|NSUNINST|INSTALL|NSINSTALL|WORKS-|Packages to|REBOOTED)" $L-$b.log | grep -avE "RUN-DONE|^ *$|^--$" | cut -c1-140 | head -170; done
