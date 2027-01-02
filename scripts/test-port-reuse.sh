#!/usr/bin/env bash
# A TCP server that was stopped can listen on its port again (#1226).
#
# A second devshd serves on a test port. Three rounds, each ending with a
# new server: no connections, 30 connections closed normally, 30
# connections closed with a reset (SO_LINGER 0). In each round, while a
# server runs, a second server on the same port must be refused (Address
# already in use); after kill -9 a new server must get the port. Before the
# netstack refactor that came with the upstream bump in #1401, the port's
# handle count did not go down when an accepted connection closed, so the
# port stayed in use until the next boot.
#
# QEMU (raspi3b, USB network): the test port is 22, which the host reaches
# at SSH_PORT (default 12222); devshd at DEVSH_PORT (default 12323).
# A Pi on the network: --host <address>, devshd on 2323, test port 2324.
#
# Usage:
#   scripts/test-port-reuse.sh [--image <file>]
#   scripts/test-port-reuse.sh --host <address> [--port <test port>]
set -uo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
image=()
host=""
port=""
while [ $# -gt 0 ]; do
    case "$1" in
        --image) image=(--image "$2"); shift 2 ;;
        --host) host="$2"; shift 2 ;;
        --port) port="$2"; shift 2 ;;
        *) echo "unknown option $1" >&2; exit 2 ;;
    esac
done

if [ -z "$host" ]; then
    addr=127.0.0.1
    dport="${DEVSH_PORT:-12323}"
    guest_port=22
    host_port="${SSH_PORT:-12222}"
    mkdir -p "$ROOT/images"
    log="$ROOT/images/qemu-port-reuse.log"
    DEVSH_PORT=$dport SSH_PORT=$host_port timeout 900 "$ROOT/scripts/qemu-raspi3b.sh" \
        --usb-net ${image[@]+"${image[@]}"} < /dev/null > "$log" 2>&1 &
    qemu=$!
    # QEMU runs below the wrapper script: stop it by its devshd port.
    trap 'pkill -f "[q]emu-system-aarch64.*hostfwd=tcp::$dport-"; kill $qemu 2>/dev/null' EXIT
else
    addr="$host"
    dport=2323
    guest_port="${port:-2324}"
    host_port="$guest_port"
fi

devsh() {
    python3 "$ROOT/scripts/devsh.py" "$addr" "$dport" "$@" 2>/dev/null | tr -d '\r\000'
}

failed=0
check() { # <name> <yes|no>
    if [ "$2" = yes ]; then echo "PASS: $1"; else echo "FAIL: $1"; failed=1; fi
}
starts_with() { # <line> <prefix>
    case "$1" in "$2"*) echo yes ;; *) echo no ;; esac
}

for _ in $(seq 100); do
    devsh "echo ready" | grep -q ready && break
    sleep 3
done
devsh "echo ready" | grep -q ready || { echo "FAIL: devshd does not answer"; exit 1; }

# ps shows one line per thread and no arguments: the test servers are the
# devshd processes other than the one that was there first.
devshd_pids() {
    devsh "ps" | awk '$NF == "/usr/bin/devshd" && $1 ~ /^[0-9]+$/ {print $1}' | sort -un
}
boot_pid="$(devshd_pids | head -1)"

# Starts a server and prints its first line: listening, or cannot listen.
start_server() {
    devsh "devshd $guest_port ^> /tmp/port-reuse-$1.log & disown" > /dev/null
    sleep 4
    devsh "cat /tmp/port-reuse-$1.log" | grep -a -m1 "^devshd: "
}

stop_servers() {
    for pid in $(devshd_pids | grep -vx "$boot_pid"); do
        devsh "kill -9 $pid" > /dev/null
    done
    sleep 3
}

# 30 connections, each answered by the server, then closed or reset.
connections() {
    python3 - "$addr" "$host_port" "$1" <<'PY'
import socket, struct, sys, time
addr, port, mode = sys.argv[1], int(sys.argv[2]), sys.argv[3]
answered = 0
for _ in range(30):
    s = socket.create_connection((addr, port), timeout=10)
    s.settimeout(5)
    try:
        if s.recv(64):
            answered += 1
    except OSError:
        pass
    if mode == "reset":
        s.setsockopt(socket.SOL_SOCKET, socket.SO_LINGER, struct.pack("ii", 1, 0))
    s.close()
    time.sleep(0.3)
print(answered)
PY
}

listening="devshd: listening on port $guest_port"
in_use="devshd: cannot listen on port $guest_port: Address already in use"
check "a server listens on port $guest_port" "$(starts_with "$(start_server first)" "$listening")"
for round in none close reset; do
    echo "== $round"
    if [ "$round" != none ]; then
        n="$(connections "$round")"
        check "30 connections answered and closed ($round): $n" "$([ "$n" = 30 ] && echo yes || echo no)"
        sleep 5
    fi
    check "a second server on the busy port is refused" \
        "$(starts_with "$(start_server "$round-second")" "$in_use")"
    stop_servers
    check "after kill -9 a new server gets the port" \
        "$(starts_with "$(start_server "$round-again")" "$listening")"
done
stop_servers

[ "$failed" = 0 ] && echo "port reuse: pass" || { echo "port reuse: FAIL"; exit 1; }
