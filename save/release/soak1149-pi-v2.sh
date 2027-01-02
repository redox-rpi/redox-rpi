#!/bin/bash
# soak1149-pi-v2.sh <host> <hours> [<out dir>]: memory soak for redox-rpi #1149 on a
# Zero 2 W with network (devshd on port 2323, sshd on 22), run from the build host.
#
# On a fixed clock: every hour `free` and `ps` (PRIVATE per process), every 15 min a
# load cycle, the same as the QEMU soak on #1149: 2 CPU dd on the Pi, 64 MB in over
# ssh to /dev/null, 64 MB out over ssh, read a file; about 4 ssh sessions each.
# Writes <out>/mem.tsv: time, label, total, used, free (KB), sum of PRIVATE (KB),
# used minus that sum (KB; its change over time is the memory outside any
# process, the absolute value is not: ps and free count differently); and <out>/ps-<n>.txt.
# Further columns (v2): processes in ps; the highest PID (PIDs are never reused, so
# it is the number of processes started since boot); KernelHeapUsed, KernelStacks,
# PageTables and KernelOther from /scheme/sys/memory (KB, - if missing). All of
# /scheme/sys/memory is in <out>/kmem-<n>.txt. One devsh session per sample, which
# starts a shell and three programs.
# A test key is made in <out> and put into /home/root/.ssh over devsh.
# DEVSH_PORT, SSH_PORT, SOAK_GAP (seconds between cycles, 900) and SOAK_HOUR
# (seconds per sample, 3600, a multiple of SOAK_GAP) are for a QEMU dry run.
set -u
host=$1; hours=$2
R=${SOAK_REPO:-~/redox-rpi-rel}
out=${3:-$PWD/soak1149-$(date -u +%Y%m%dT%H%M)}
mkdir -p "$out"; L=$out/mem.tsv
[ -f "$out/key" ] || ssh-keygen -q -t ed25519 -N "" -f "$out/key"
d() { timeout 90 python3 $R/scripts/devsh.py "$host" "${DEVSH_PORT:-2323}" "$1" 2>/dev/null | tr -d '\r\000' | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g; s/\x1b\][^\x07]*\x07//g'; }
# PRIVATE column ("32.8 MB", "452 KB") summed in KB, from a ps listing on stdin.
psum() { awk '$1 ~ /^[0-9]+$/ && NF >= 12 { v=$9; u=$10; k = (u=="MB") ? v*1024 : (u=="GB" ? v*1048576 : (u=="KB" ? v : v/1024)); s += k } END { printf "%d", s }'; }
n=0
mem() {
    local f p q kern key v
    n=$((n+1))
    d 'ps; free; cat /scheme/sys/memory' > "$out/raw-$n.txt"
    grep -avE '^ *(Mem|Swap)|^ *[A-Za-z]+: +[0-9]+( kB)? *$' "$out/raw-$n.txt" > "$out/ps-$n.txt"
    grep -aE '^ *[A-Za-z]+: +[0-9]+( kB)?' "$out/raw-$n.txt" > "$out/kmem-$n.txt"
    f=$(grep -a '^Mem' "$out/raw-$n.txt" | tr -s ' ')
    set -- $f
    p=$(psum < "$out/ps-$n.txt")
    q=$(awk '$1 ~ /^[0-9]+$/ && NF >= 12 { n++; if ($1+0 > m) m = $1+0 } END { printf "%d\t%d", n, m }' "$out/ps-$n.txt")
    kern=""
    for key in KernelHeapUsed KernelStacks PageTables KernelOther; do
        v=$(awk -v k="$key:" '$1 == k { print $2; exit }' "$out/kmem-$n.txt"); kern="$kern\t${v:--}"
    done
    printf "%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s$kern\n" "$(date -u +%FT%T)" "$label" "${2:--}" "${3:--}" "${4:--}" "$p" "$(( ${3:-0} - p ))" "$q" >> "$L"
}
[ -s "$L" ] || printf 'time\tlabel\ttotal_kb\tused_kb\tfree_kb\tprivate_sum_kb\tused_minus_private_kb\tprocesses\tlast_pid\theap_used_kb\tstacks_kb\tpage_tables_kb\tkernel_other_kb\n' > "$L"
d "mkdir -p /home/root/.ssh; echo '$(cat "$out/key.pub")' > /home/root/.ssh/authorized_keys; chmod 700 /home/root/.ssh; chmod 600 /home/root/.ssh/authorized_keys" > /dev/null
d 'cat /etc/redox-rpi-release; uptime' > "$out/release.txt"
SO="-o BatchMode=yes -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR -o ConnectTimeout=10 -i $out/key -p ${SSH_PORT:-22}"
z() { timeout ${T:-120} ssh $SO "root@$host" "$@"; }
# Fixed clock: a sample every hour, a load cycle every 15 min (SOAK_GAP).
hr=${SOAK_HOUR:-3600}; gap=${SOAK_GAP:-900}; t0=$(date +%s); c=0
for k in $(seq 0 $(( hours * hr / gap ))); do
    w=$(( t0 + k * gap - $(date +%s) )); [ "$w" -gt 0 ] && sleep "$w"
    if [ $(( k * gap % hr )) -eq 0 ]; then label="hour $(( k * gap / hr ))"; mem; fi
    [ $(( k * gap )) -ge $(( hours * hr )) ] && break
    c=$((c+1))
    T=60 z 'dd if=/dev/zero of=/dev/null bs=64k count=20000 &; dd if=/dev/zero of=/dev/null bs=64k count=20000 &; echo cpu' > /dev/null 2>&1
    a=$( { head -c 67108864 /dev/zero | T=300 z 'cat > /dev/null'; echo $?; } 2>&1 | tail -1 )
    b=$( T=300 z 'dd if=/dev/zero bs=64k count=1024 ^> /dev/null' 2>/dev/null | wc -c )
    T=30 z 'cat /etc/redox-rpi-release' > /dev/null 2>&1
    echo "$(date -u +%FT%T) cycle $c in-rc $a out $((b/1048576))MB" >> "$out/cycles.txt"
done
label=end; sleep 120; mem
cat "$L"
