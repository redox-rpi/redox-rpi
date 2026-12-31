#!/usr/bin/env python3
"""#184 QEMU check, host side.
out PORT HALF: listen on 127.0.0.1:PORT (Redox nc connects to 10.0.2.2:PORT).
in PORT HALF LOG MARK: once MARK shows in LOG, connect to 127.0.0.1:PORT
  (forwarded to Redox port 22, where nc -l waits).
HALF: comma list of connection numbers that the host half-closes after 3 s
(shutdown write: nc sees EOF and exits, then Redox closes its side). For
each connection, wait up to 25 s for Redox to end it: FIN, RST or NONE."""
import socket, sys, threading, time
mode, port = sys.argv[1], int(sys.argv[2])
half = {int(x) for x in sys.argv[3].split(",") if x}
WAIT, TOTAL = 25, 600
t0 = time.time()
def log(*a):
    print(f"[{time.time()-t0:7.1f}] FINTEST", *a, flush=True)
def watch(c, name, n):
    if n in half:
        time.sleep(3)
        c.shutdown(socket.SHUT_WR); log(name, "host sent its FIN")
    c.settimeout(WAIT)
    start = time.time()
    try:
        while True:
            d = c.recv(4096)
            if not d:
                log(name, f"FIN from Redox after {time.time()-start:.1f}s"); break
    except socket.timeout:
        log(name, f"NONE from Redox within {WAIT}s")
    except ConnectionResetError:
        log(name, f"RST from Redox after {time.time()-start:.1f}s")
    c.close()
if mode == "out":
    s = socket.socket(); s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    s.bind(("127.0.0.1", port)); s.listen(5); s.settimeout(1)
    n = 0
    while time.time() - t0 < TOTAL:
        try: c, a = s.accept()
        except socket.timeout: continue
        n += 1; log(f"out{n}", "accepted", a)
        threading.Thread(target=watch, args=(c, f"out{n}", n), daemon=True).start()
else:
    logf, mark = sys.argv[4], sys.argv[5].encode()
    while time.time() - t0 < TOTAL:
        try:
            if mark in open(logf, "rb").read(): break
        except OSError: pass
        time.sleep(1)
    log("mark seen")
    for attempt in range(20):
        time.sleep(2)
        c = socket.create_connection(("127.0.0.1", port), timeout=5)
        c.settimeout(2)
        try:
            d = c.recv(1)
            log("not listening yet", d); c.close(); continue
        except socket.timeout: pass
        except ConnectionResetError: c.close(); continue
        log("in1", "connected"); watch(c, "in1", 1); break
time.sleep(1)
