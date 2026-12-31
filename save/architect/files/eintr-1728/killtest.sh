#!/usr/bin/env bash
# EINTR kill test (#1728): boot a copy of the image in QEMU on own ports,
# send SIGCONT to each daemon, check they all still run and the console
# has no panic. Stops only its own QEMU (by its port).
# Usage: killtest.sh <clone> <image> <out-dir>
set -u
clone=$1; image=$2; out=$3
P=15323; S=15222
cd "$clone"
mkdir -p "$out"; cp "$image" "$out/hd.img"; con="$out/console.log"; : > "$con"
DEVSH_PORT=$P SSH_PORT=$S timeout 1200 scripts/qemu-raspi3b.sh --usb-net --image "$out/hd.img" \
    < /dev/null > "$con" 2>&1 &
q=$!
stop() { pkill -f "hostfwd=tcp::$P-" 2>/dev/null; wait $q 2>/dev/null; rm -f "$out/hd.img"; }
trap stop EXIT
for _ in $(seq 150); do tr -d '\r' < "$con" | grep -aq 'redox login:' && break; sleep 2; done
for _ in $(seq 60); do python3 scripts/devsh.py 127.0.0.1 $P true >/dev/null 2>&1 && break; sleep 2; done
run() { python3 scripts/devsh.py 127.0.0.1 $P "$@" 2>&1 | tr -d '\r' | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g'; }
ctx() { run "cat /scheme/sys/context" | grep -aE '^[0-9]+ ' | awk '{print $1, $NF}' | sort -u; }
names='ramfs|fbbootlogd|bcm2835-sdhos|lived|fbcond|getty|ptyd'
ctx > "$out/before.txt"
grep -aE "$names" "$out/before.txt" | grep -v '^0 ' > "$out/targets.txt"
echo "targets: $(tr '\n' ' ' < "$out/targets.txt")"
# ptyd last: devsh runs on a pty.
for pid in $(grep -v ptyd "$out/targets.txt" | cut -d' ' -f1) $(grep ptyd "$out/targets.txt" | cut -d' ' -f1); do
    run "kill -s CONT $pid; echo sent=$pid rc=\$?" | grep -ao 'sent=[0-9]* rc=[0-9]*' | tail -1
    sleep 2
done
sleep 5
ctx > "$out/after.txt"
alive=0; gone=""
while read -r pid name; do
    if grep -q "^$pid $name\$" "$out/after.txt"; then alive=$((alive+1)); else gone="$gone $pid:$name"; fi
done < "$out/targets.txt"
echo "alive after SIGCONT: $alive of $(wc -l < "$out/targets.txt"); gone:${gone:- none}"
run "head -c 512 /scheme/disk.mmc/0 | wc -c; echo devsh-ok" | grep -aoE '^ *[0-9]+$|devsh-ok' | tr '\n' ' '; echo
echo "panics: $(grep -aic panicked "$con")"
grep -a panicked "$con" | head
