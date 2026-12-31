# #1777: do silent connections hold sshd's login slots past LoginGraceTime?  r1777.sh IMAGE TAG [N_SILENT]
set -e
cd ~/rpi-project/ssh
S=~/rpi-project/scratch/ssh; T=$S/t; C=$S/c1777; mkdir -p $C; TAG=$2; N=${3:-2}
D() { $T/d.sh "$@" | tr -d "\r\000" | grep -av "^experiments:\|^root:\|^exit$" || true; }
cp $1 $C/k.img; LOG=$C/serial-$TAG.log
setsid python3 $T/qboot.py $C/k.img 12541 $LOG > /dev/null 2>&1 < /dev/null & Q=$!
SIL=
trap 'kill $SIL 2>/dev/null || true; kill $Q 2>/dev/null || true; for p in $(pgrep -f "c1777/k.img"); do kill -9 $p || true; done; rm -f $C/k.img' EXIT
for i in $(seq 30); do sleep 1; DP=$(tr -d "\r" < $LOG 2>/dev/null | grep -ao "devsh on 127.0.0.1:[0-9]*" | head -1 | cut -d: -f2); [ -n "$DP" ] && break; done; export DP
SP=$(tr -d "\r" < $LOG | grep -ao "ssh on 127.0.0.1:[0-9]*" | head -1 | cut -d: -f2)
for i in $(seq 180); do sleep 5; $T/d.sh "echo UP\$((1+1))" | grep -aq "UP2" && break; done
echo "boot: $(tr -d "\r" < $LOG | grep -ao "redox-rpi v[^ ]*" | head -1); devsh $DP, ssh $SP"
for i in $(seq 60); do D "pgrep sshd" | grep -aqE "^[0-9]+$" && break; sleep 2; done
# banner within 10 s, or what happened instead
banner() {
  python3 - "$SP" <<'PY'
import socket, sys, time
t = time.time()
try:
    s = socket.create_connection(("127.0.0.1", int(sys.argv[1])), timeout=10)
    s.settimeout(10)
    d = s.recv(64)
    print(("banner " + d.split(b"\r")[0].decode(errors="replace")) if d else "closed without banner", end="")
    s.close()
except socket.timeout:
    print("no banner within 10 s", end="")
except ConnectionRefusedError:
    print("refused", end="")
except Exception as e:
    print(type(e).__name__, e, end="")
print(f" ({time.time()-t:.1f} s)")
PY
}
state() { echo "  [$1] $(banner); sshd processes: $(D "pgrep sshd" | grep -acE "^[0-9]+$"), sshd-session: $(D "pgrep sshd-session" | grep -acE "^[0-9]+$")"; }
state "before"
# N silent clients: connect and send nothing, keep the socket open
python3 - "$SP" "$N" > $C/silent-$TAG.out 2>&1 <<'PY' &
import socket, sys, time
socks = []
for i in range(int(sys.argv[2])):
    s = socket.create_connection(("127.0.0.1", int(sys.argv[1])), timeout=10)
    socks.append(s); time.sleep(1)
print("open", len(socks), flush=True)
start = time.time()
for s in socks:
    s.setblocking(False)
while time.time() - start < 400:
    for i, s in enumerate(socks):
        if s is None: continue
        try:
            d = s.recv(256)
            if d == b"":
                print(f"silent {i}: closed by sshd after {time.time()-start:.0f} s", flush=True); socks[i] = None
        except BlockingIOError:
            pass
        except Exception as e:
            print(f"silent {i}: {type(e).__name__} after {time.time()-start:.0f} s", flush=True); socks[i] = None
    time.sleep(1)
PY
SIL=$!
sleep 5
for t in 5 60 115 130 180 240; do
  now=$(( $(date +%s) )); [ -z "$T0" ] && T0=$((now-5))
  while [ $(( $(date +%s) - T0 )) -lt $t ]; do sleep 1; done
  state "+${t} s"
done
echo "  silent clients: $(tr "\n" "|" < $C/silent-$TAG.out)"
echo "  sshd log lines:"; D "grep -a -iE 'sshd|MaxStartups|grace|Timeout before' /var/log/boot.log" | grep -aiE "drop|timeout|grace|fatal|error|exit" | tail -12 | cut -c1-200 | sed "s/^/    /"
