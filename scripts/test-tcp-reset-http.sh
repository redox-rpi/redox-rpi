#!/usr/bin/env bash
# A server that ends each HTTP response with a TCP reset (#1600), in QEMU.
#
# The host serves a flat package repository over HTTP/1.0 without a
# Content-Length, so the client reads each body until the connection ends,
# and ends it with RST (SO_LINGER 0) instead of FIN, once the client has
# acknowledged the last byte. Linux answers the read after that reset
# with ECONNRESET, and ureq (pkg) takes it as the end of the body. netstack answered ENOTCONN,
# so pkg failed with "Transport endpoint is not connected (os error 107)".
#
# Checks: `pkg --yes install <package>` from that repository ends with 0,
# says nothing of os error 107, and the server saw each file through to its
# reset. Needs an image with pkg that reads `flat` lines (patches/pkgutils)
# and the network (QEMU --usb-net). One QEMU per clone (images/run.img).
#
# With --serve it only runs the server, in the foreground until stopped,
# for a test on a Pi: there `flat http://<host>:<port>` in /etc/pkg.d.
#
# Usage:
#   scripts/test-tcp-reset-http.sh <harddrive.img> <flat repository dir> <package>
#   scripts/test-tcp-reset-http.sh --serve <flat repository dir> [port]

set -uo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
port="${RESET_HTTP_PORT:-18600}"
# Seconds between the last acknowledgement and the reset (see the server)
delay="${RESET_HTTP_DELAY:-5}"
serve=0
if [ "${1:-}" = --serve ]; then
    serve=1
    repo="$(cd "$2" && pwd)"
    port="${3:-$port}"
else
    image="$1"
    repo="$(cd "$2" && pwd)"
    package="$3"
fi
log="$ROOT/images/reset-http.log"
mkdir -p "$ROOT/images"
rm -f "$log"

python3 -u - "$port" "$repo" "$delay" > "$log" 2>&1 <<'PY' &
import fcntl, os, socket, socketserver, struct, sys, termios, time

port, root, delay = int(sys.argv[1]), sys.argv[2], float(sys.argv[3])

class Handler(socketserver.StreamRequestHandler):
    def handle(self):
        line = self.rfile.readline().decode("latin-1").split()
        while self.rfile.readline() not in (b"\r\n", b"\n", b""):
            pass
        name = os.path.basename(line[1]) if len(line) > 1 else ""
        path = os.path.join(root, name)
        if not name or not os.path.isfile(path):
            self.wfile.write(b"HTTP/1.0 404 Not Found\r\n\r\n")
            print(f"404 {name}", flush=True)
            return
        with open(path, "rb") as f:
            body = f.read()
        self.wfile.write(b"HTTP/1.0 200 OK\r\nContent-Type: application/octet-stream\r\n\r\n" + body)
        self.wfile.flush()
        # A reset drops what the kernel has not sent yet: wait until the
        # client has every byte (TIOCOUTQ: unsent and unacknowledged), then
        # wait some more. In QEMU the acknowledgement comes from QEMU's user
        # network (slirp), which still has to pass the data on to the guest
        # and drops what is left on the reset: a cut body, as on Linux when a
        # reset overtakes data (pkg then finds a size mismatch).
        deadline = time.time() + 120
        while time.time() < deadline:
            left = struct.unpack("i", fcntl.ioctl(self.connection, termios.TIOCOUTQ, b"\0" * 4))[0]
            if left == 0:
                break
            time.sleep(0.05)
        time.sleep(delay)
        self.connection.setsockopt(socket.SOL_SOCKET, socket.SO_LINGER, struct.pack("ii", 1, 0))
        print(f"reset after {name} ({len(body)} bytes)", flush=True)

    def finish(self):
        self.connection.close()

class Server(socketserver.ThreadingTCPServer):
    allow_reuse_address = True
    daemon_threads = True

with Server(("0.0.0.0", port), Handler) as server:
    print("listening", flush=True)
    server.serve_forever()
PY
server=$!
if [ $serve -eq 1 ]; then
    trap 'kill $server 2>/dev/null' EXIT INT TERM
    echo "serving $repo on port $port, log $log"
    wait $server
    exit
fi
trap 'kill $server 2>/dev/null' EXIT
for _ in $(seq 50); do
    grep -q "^listening" "$log" 2>/dev/null && break
    sleep 0.1
done

"$ROOT/scripts/qemu-raspi3b.sh" --image "$image" --timeout 600 --usb-net \
    --run "echo flat http://10.0.2.2:$port > /etc/pkg.d/30_reset; pkg --yes install $package; echo R1 \$?" > /dev/null 2>&1
status=$?
out="$(tr -d '\r' < "$ROOT/images/qemu-test.log" | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g')"
failed=0
check() {
    if eval "$2"; then echo "PASS: $1"; else echo "FAIL: $1"; failed=1; fi
}
check "QEMU run" "[ $status -eq 0 ]"
check "pkg install from the resetting server ends with 0" "grep -q '^R1 0$' <<< \"\$out\""
check "no os error 107" "! grep -q 'os error 107' <<< \"\$out\""
check "the server reset the connection after the package" "grep -q '^reset after $package.pkgar' \"$log\""
check "no panic" "! grep -qE 'panicked at|KERNEL PANIC|RELIBC PANIC' <<< \"\$out\""
grep -E "^(reset|404)" "$log" | sort | uniq -c
grep -E "error|^R1" <<< "$out" | head -5
exit $failed
