#!/bin/bash -l
# QEMU with a copy of the v0.10.0 card: banner, no devshd, desktop and NetSurf from GitHub with the card's own source line
R=~/rpi-project/release; C=~/redox-rpi-rel; L=$R/relq; exec > $L.log 2>&1
trap 'rm -rf "$W"; echo "RELQ-END"' EXIT
cd $C; export DEVSH_PORT=13423 SSH_PORT=13422; W=$(mktemp -d $R/rlq.XXXX); card=$W/card.img; cp keep/rel-0100/redox-rpi-v0.10.0.img $card; chmod u+w $card
read -r s c < <(partx -g -o START,SECTORS -n 1 $card); dd if=$card of=$W/p1 bs=512 skip=$s count=$c status=none; mkdir $W/f; mcopy -s -n -i $W/p1 ::/ $W/f/ >/dev/null
scripts/qemu-raspi3b.sh --direct $W/f --image $card --usb-net --timeout 1200 --qmp $W/q.sock \
  --run "cat /etc/issue; cat /etc/redox-rpi-release; cat /etc/pkg.d/40_redox-rpi; ls /usr/bin/devshd; sleep 30; df -h /" \
  --run "pkg --yes install rpi-desktop netsurf &> /tmp/i.txt; echo INSTALL-STATUS \$?; tail -32 /tmp/i.txt" \
  --run "cat /etc/pkg/packages.toml; echo TOML-END" --run "desktop --yes" --run "sleep 15; ps; tail -3 /tmp/desktop.log; echo PS-END" --run "sleep 3" > $W/qemu.out 2>&1
echo "qemu status $?"
tr -d "\r" < images/qemu-test.log | sed "s/\x1b\[[0-9;?]*[a-zA-Z]//g; s/\x1b\][^\a]*\a//g" | grep -av "^.\{300,\}" > $L-guest.log
echo "panics: $(grep -aciE 'panic|UNHANDLED|EXCEPTION RAISED' $L-guest.log)"
sed -n '/^redox-rpi v0/,/^Commit complete/p' $L-guest.log | cut -c1-130 | head -80; grep -aE "orbital|launcher|desktop-session" $L-guest.log | grep -a "/usr/bin" | cut -c60-160
python3 - <<'PY'
import re,tomllib,os
t=open(os.path.expanduser("~/rpi-project/release/relq-guest.log"),errors="replace").read()
p=tomllib.load(open(os.path.expanduser("~/redox-rpi-rel/keep/pkg-v0100-final/repo.toml"),"rb"))["packages"]
b=re.split(r"\n\[installed\.",t); got={}
for x in b[1:]:
    n=x.split("]")[0].strip('"'); h=re.search(r'blake3 = "([0-9a-f]+)"',x); r=re.search(r'remote = "([^"]+)"',x); got[n]=(h and h[1],r and r[1])
print(len(got),"installed; from",{v[1]:sum(1 for w in got.values() if w[1]==v[1]) for v in got.values()},"hash differs:",[k for k in got if got[k][0]!=p.get(k)])
PY
