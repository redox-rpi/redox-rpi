#!/usr/bin/env bash
# #197: build an image, boot it in QEMU, run N rounds of pkg install/remove vim
# from the local mirror, df after each step.
# usage: pkg-rounds.sh <tag> <rounds> <experiments...>
set -uo pipefail
source ~/.cargo/env
cd ~/redox-rpi-tcc
tag=$1; rounds=$2; shift 2
exps=(); for e in "$@"; do exps+=(--experiment "$e"); done
date -u +%T
rm -rf upstream/redox/recipes/core/base/source   # #393 workaround: fresh base, no drift
scripts/build-image.sh "${exps[@]}" > logs/$tag.log 2>&1 || { tail -15 logs/$tag.log; exit 1; }
m=$(readlink -f build/manifests/netboot-latest.toml)
id=$(grep "^build_id" $m | cut -d\" -f2); echo "build $id"
cp $m keep/$tag-$id.toml; cp upstream/redox/build/aarch64/minimal/harddrive.img keep/$tag-$id.img
img=keep/$tag-$id.img
(DEVSH_PORT=12423 SSH_PORT=12422 setsid nohup scripts/with-build-lock.sh scripts/qemu-raspi3b.sh --usb-net --image $img > keep/qemu-$tag.txt 2>&1 < /dev/null &)
for i in $(seq 1 60); do grep -q "redox login" keep/qemu-$tag.txt && break; sleep 10; done
grep -a "experiments:" keep/qemu-$tag.txt | tail -1
sleep 30
dsh() {
  local out
  for try in 1 2 3 4 5; do
    out=$(python3 logs/devsh-long.py 127.0.0.1 12423 "$1" 2>&1)
    echo "$out" | grep -q Traceback || break
    sleep 15
  done
  echo "$out" | tr -d "\r" | sed "s/\x1b\[[0-9;?]*[a-zA-Z]//g; s/\x1b\][^\a]*\a//g"
}
dsh "mv /etc/pkg.d/50_redox /tmp/50_redox.off; echo http://10.0.2.2:8080/pkg-mirror-t197 > /etc/pkg.d/40_mirror; df / | tail -1" | grep -a "/\|Error\|error" | tail -2
for r in $(seq 1 $rounds); do
  t=$(date +%s)
  a=$(dsh "pkg install --yes vim ^> /tmp/pi.err; echo rc=\$?; df / | tail -1; tail -2 /tmp/pi.err" | grep -a "rc=\|^ */\|scheme\|No space\|rror" | grep -v "root:" | tr "\n" " ")
  b=$(dsh "pkg remove --yes vim ^> /tmp/pr.err; echo rc=\$?; df / | tail -1; tail -2 /tmp/pr.err" | grep -a "rc=\|^ */\|scheme\|No space\|rror" | grep -v "root:" | tr "\n" " ")
  echo "round $r ($(( $(date +%s) - t )) s): install: $a | remove: $b"
  echo "$a" | grep -q "No space" && break
done
grep -a -c "RELIBC PANIC\|UNHANDLED EXCEPTION\|panicked" keep/qemu-$tag.txt
pkill -f redox-rpi-tcc/build/u-boot/u-boot.bin
echo QEMU-DONE
