#!/bin/bash
# matrix2.sh <version>:<trigger>:<skip>:<n>:<tag>...
cd ~/rpi-project/release/hang
for c in "$@"; do IFS=: read v t k n g <<<"$c"; a=(); [ $v = rc ] && a=(card=$HOME/redox-rpi-rel/keep/rc1-0101/redox-rpi-v0.10.1-rc1.img "src=flat https://github.com/redox-rpi/pkg/releases/download/v0.10.0")
[ $t = f ] && a+=(drop=start "until=Downloading desktop") || a+=("drop=Extracting desktop-runas" "until=Extracting liborbital")
python3 -u hang3.py m-$v-$t$k-$g loss=0,0 pkgs=rpi-desktop skip=$k n=$n stall=${STALL:-600} "${a[@]}" > out-m-$v-$t$k-$g.txt 2>&1; done
