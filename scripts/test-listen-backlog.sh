#!/usr/bin/env bash
# QEMU test for connections that wait on a listening port (#1269): a plain
# accept loop in the guest (scripts/listen-backlog.c, compiled there with
# tcc) sleeps 8 s first, while 8 clients on this host connect at once. They
# make 128 requests, 8 at a time. No connection may be reset. Before base
# 0254 only one could wait.
#
# Then the server sleeps again, and a client connects and resets before
# accept(). The next request must still be answered: before base 0254 the
# port did not listen any more.
#
# It also prints netstack's memory: before, while the 8 connections wait and
# with 20 idle listening ports.
#
# Needs an image with the experiment tcc (default image).
#
# Usage: scripts/test-listen-backlog.sh [--timeout <seconds>] [--image <file>]
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
timeout=600
image=()
while [ $# -gt 0 ]; do
    case "$1" in
        --timeout) timeout="$2"; shift 2 ;;
        --image) image=(--image "$2"); shift 2 ;;
        *) echo "unknown option $1" >&2; exit 2 ;;
    esac
done
export SSH_PORT="${SSH_PORT:-12222}"

src=(--run "rm -f /tmp/lb.c")
while IFS= read -r line; do src+=(--run "echo '$line' >> /tmp/lb.c"); done < scripts/listen-backlog.c

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
rm -f images/qemu-test.log
python3 - "$SSH_PORT" > "$tmp/clients" <<'PY' &
import collections, socket, struct, sys, threading, time
port = int(sys.argv[1])
def ready():
    try:
        return any(l.strip() == b"ACCEPT-READY" for l in open("images/qemu-test.log", "rb"))
    except FileNotFoundError:
        return False
end = time.time() + 600
while not ready():
    if time.time() > end: sys.exit("no ACCEPT-READY")
    time.sleep(0.5)
results = collections.Counter()
def client(requests=16):
    for _ in range(requests):
        try:
            with socket.create_connection(("127.0.0.1", port), 10) as s:
                s.settimeout(60)
                results["ok" if s.recv(16) == b"ok" else "closed without an answer"] += 1
        except OSError as e:
            results[type(e).__name__] += 1
threads = [threading.Thread(target=client) for _ in range(8)]
for t in threads: t.start()
for t in threads: t.join()
def show(name):
    print(name, ", ".join(f"{n} {k}" for k, n in sorted(results.items())), flush=True)
    results.clear()
show("requests:")
time.sleep(1)
s = socket.create_connection(("127.0.0.1", port), 10)
time.sleep(1)
s.setsockopt(socket.SOL_SOCKET, socket.SO_LINGER, struct.pack("ii", 1, 0))
s.close()
time.sleep(1)
client(1)
show("after a reset before accept():")
PY
clients=$!

rc=0
scripts/qemu-raspi3b.sh ${image[@]+"${image[@]}"} --usb-net --test --timeout "$timeout" \
    "${src[@]}" \
    --run "tcc -o /tmp/lb /tmp/lb.c; echo COMPILED \$?" \
    --run "echo MEM-BEFORE; ps | grep -E 'MEM|netstack|smolnetd'" \
    --run "/tmp/lb a 128 8 &" \
    --run "sleep 5; echo MEM-8-WAITING; ps | grep -E 'MEM|netstack|smolnetd'" \
    --run "sleep 60; echo MEM-AFTER; ps | grep -E 'MEM|netstack|smolnetd'" \
    --run "/tmp/lb i 20 &" \
    --run "sleep 5; echo MEM-20-IDLE-PORTS; ps | grep -E 'MEM|netstack|smolnetd'" \
    --run "echo BACKLOG-DONE" \
    > /dev/null 2>&1 || rc=$?
wait "$clients" || true
log="$(tr -d '\r' < images/qemu-test.log | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g;s/\x1b\][^\x07]*\x07//g')"
grep -aE -A3 '^MEM-' <<< "$log" | grep -aE '^MEM-|netstack|smolnetd' || true
cat "$tmp/clients"

fail=0
[ "$rc" = 0 ] || { echo "FAIL  QEMU run (rc $rc)"; fail=1; }
grep -aq '^COMPILED 0$' <<< "$log" || { echo "FAIL  the server did not compile (tcc in the image?)"; fail=1; }
check() { # <name> <line of the clients>
    if grep -qxF "$2" "$tmp/clients"; then echo "pass  $1"; else echo "FAIL  $1"; fail=1; fi
}
check "all 128 requests answered" "requests: 128 ok"
check "the port still listens after a reset before accept()" "after a reset before accept(): 1 ok"
[ "$fail" = 0 ] && echo "listen backlog test: pass" || { echo "listen backlog test: FAIL, see images/qemu-test.log"; exit 1; }
