#!/bin/bash
# Test row for redox-rpi #1777: do IPv6 logins the Pi cannot answer block IPv4 logins for good?
# Run on the build host while the lab Pi 3B+ is network-booted with this payload's image.
#   t1777.sh PI_IPV4 HOST_IFACE
# PI_IPV4: the Pi's IPv4 address (devsh 2323 and ssh 22); HOST_IFACE: the build host's LAN interface (for fe80::…%IFACE).
# Env: REPO (redox-rpi clone with scripts/devsh.py, default ~/rpi-project/pitest/redox-rpi), WATCH (s after each part, default 600),
#      DEVSH_PORT (default 2323), SSH_PORT (default 22; IPv4 only, IPv6 always uses 22).
# Output: t1777-<time>.log next to this script (addresses masked: <pi4>, <pi-ll>, <pi-v6>, <v6>).
set -u
PI=$1; IF=$2
HERE=$(cd "$(dirname "$0")" && pwd); KEY=$HERE/test-key; chmod 600 "$KEY"
REPO=${REPO:-~/rpi-project/pitest/redox-rpi}; WATCH=${WATCH:-600}; DPORT=${DEVSH_PORT:-2323}; SPORT=${SSH_PORT:-22}
OUT=$HERE/t1777-$(date -u +%Y%m%dT%H%M%SZ).log; RAW=$OUT.raw
SSHO=(-i "$KEY" -o BatchMode=yes -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR)
dsh() { python3 "$REPO/scripts/devsh.py" "$PI" "$DPORT" "$@" 2>&1 | tr -d '\r\000' | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g; s/\x1b\][^\x07]*\x07//g; s/\x1b\[2K//g' | grep -av '⏎\|########\|^#\|login:\|password:\|Welcome to Redox\|^redox-rpi v\|^experiments:\|root:\|^exit$\|^ *$'; }
mask() { sed -E "s#fe80::/64#FE80NET#g; s#ff00::/8#FF00NET#g; s#ff02::#FF02X#g; s/$(echo "$PI" | sed 's/\./\\./g')/<pi4>/g; s/\b(10|192\.168|172\.(1[6-9]|2[0-9]|3[01]))(\.[0-9]{1,3}){2,3}(\/[0-9]+)?/<lan4>/g; s/fe80::[0-9a-f:]*[0-9a-f](%[a-z0-9]+)?/<ll>/g; s/[0-9a-f]{1,4}(:[0-9a-f]{1,4})*::([0-9a-f]{1,4}(:[0-9a-f]{1,4})*)?(\/[0-9]+)?/<v6>/g; s/\b[0-9a-f]{1,4}(:[0-9a-f]{1,4}){4,7}(\/[0-9]+)?/<v6>/g; s#FE80NET#fe80::/64#g; s#FF00NET#ff00::/8#g; s#FF02X#ff02::#g"; }
log() { echo "$(date -u +%H:%M:%S) $*" | tee -a "$RAW" | mask >> "$OUT"; echo "$(date -u +%H:%M:%S) $*" | mask; }

log "== t1777 start; image: $(python3 "$REPO/scripts/devsh.py" "$PI" "$DPORT" "echo" 2>&1 | tr -d '\000' | grep -aoE 'redox-rpi v[^ ]+' | head -1)"
dsh "mkdir -p /home/root/.ssh" "echo '$(cat "$KEY.pub")' > /home/root/.ssh/authorized_keys" "chmod 600 /home/root/.ssh/authorized_keys" > /dev/null
log "sshd running: $(dsh 'pgrep sshd' | grep -acE '^[0-9]+$') process(es)"
ADDRS=$(dsh "cat /scheme/netcfg/ifaces/eth0/addr/list")
LL=$(echo "$ADDRS" | grep -aoE '^fe80::[0-9a-f:]+' | head -1)
G6=$(echo "$ADDRS" | grep -aoE '^[0-9a-f]{1,4}:[0-9a-f:]+' | grep -v '^fe80' | head -3 | tr '\n' ' ')
log "Pi IPv6: link-local $( [ -n "$LL" ] && echo yes || echo NONE ), other addresses: $(echo $G6 | wc -w)"
log "routes: $(dsh 'cat /scheme/netcfg/route/list' | grep -a ':' | tr -s ' ' | tr '\n' '|')"
[ -z "$LL" ] && { log "RESULT: the Pi has no IPv6 link-local address, the row cannot run"; exit 1; }

# IPv4 login every 15 s in the background: "ok" or the error
( while :; do
    t0=$(date +%s)
    r=$(timeout 25 ssh -4 -p "$SPORT" "${SSHO[@]}" -o ConnectTimeout=10 root@"$PI" 'echo V4OK' 2>&1 | tr '\n' ' ')
    case "$r" in *V4OK*) s=ok ;; *) s="FAIL ${r:0:90}" ;; esac
    echo "$(date -u +%H:%M:%S) v4 $s ($(( $(date +%s) - t0 )) s)" | mask >> "$OUT.v4"
    sleep 15
  done ) & W=$!
trap 'kill $W 2>/dev/null' EXIT

v6try() {  # v6try LABEL ADDR
  local r; r=$(timeout 40 ssh -6 "${SSHO[@]}" -o ConnectTimeout=20 root@"$2" 'echo V6OK' 2>&1 | tr '\n' ' ')
  case "$r" in *V6OK*) log "  ssh -6 $1: ok" ;; *) log "  ssh -6 $1: FAIL ${r:0:100}" ;; esac
}
v6round() {  # three tries to each address, 20 s apart
  for n in 1 2 3; do
    v6try "link-local (try $n)" "$LL%$IF"
    for a in $G6; do v6try "prefix address (try $n)" "$a"; done
    sleep 20
  done
}
pilog() { dsh "grep -a -E 'No route|drop connection|Timeout before|penalt|sshd' /var/log/boot.log" | grep -aE 'No route|drop connection|Timeout before|penalt|fatal|exit' | sed 's/\x1b\[[0-9;]*m//g' | tail -${1:-8} | mask | sed 's/^/    pi: /' | tee -a "$OUT"; }
watch() { log "  watching IPv4 for $WATCH s after the last IPv6 try"; sleep "$WATCH"; log "  sshd: $(dsh 'pgrep sshd' | grep -acE '^[0-9]+$'), sshd-session: $(dsh 'pgrep sshd-session' | grep -acE '^[0-9]+$')"; pilog 8; }

sleep 30
log "== part a: routes as the image sets them"
v6round; A_END=$(date -u +%H:%M:%S); watch
log "== part b1: without the link-local route (fe80 /64)"
dsh "echo fe80::/64 > /scheme/netcfg/route/rm" > /dev/null
log "routes: $(dsh 'cat /scheme/netcfg/route/list' | grep -a ':' | tr -s ' ' | tr '\n' '|')"
v6round
log "== part b2: also without the prefix routes and ::/0 (the state reported in #1777)"
for r in $(dsh 'cat /scheme/netcfg/route/list' | grep -aoE '^[0-9a-f:]+/[0-9]+' | grep -vE '^(ff00::/8|::1/128)$'); do dsh "echo $r > /scheme/netcfg/route/rm" > /dev/null; done
dsh "echo ::/0 > /scheme/netcfg/route/rm" > /dev/null
log "routes: $(dsh 'cat /scheme/netcfg/route/list' | grep -a ':' | tr -s ' ' | tr '\n' '|')"
v6round; B_END=$(date -u +%H:%M:%S); watch
kill $W 2>/dev/null; sleep 1
cat "$OUT.v4" >> "$OUT"

# summary: IPv4 failures per part and the longest run of failures
python3 - "$OUT.v4" "$A_END" "$B_END" <<'PY' | tee -a "$OUT"
import sys
rows = [l.split(" ", 2) for l in open(sys.argv[1]) if " v4 " in l]
fails, run, longest, first, last = 0, 0, 0, None, None
for t, _, rest in rows:
    if rest.startswith("FAIL"):
        fails += 1; run += 1; longest = max(longest, run); first = first or t; last = t
    else:
        run = 0
print(f"SUMMARY: IPv4 checks {len(rows)}, failed {fails}, longest run of failures {longest} checks (~{longest*15} s+), first fail {first}, last fail {last}; part a ended {sys.argv[2]}, part b ended {sys.argv[3]}")
print(f"SUMMARY: last IPv4 check {'ok' if rows and not rows[-1][2].startswith('FAIL') else 'FAILED'}")
PY
rm -f "$RAW"
echo "log: $OUT"
