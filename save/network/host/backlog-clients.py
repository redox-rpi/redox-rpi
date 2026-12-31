#!/usr/bin/env python3
"""Clients for pi-tests (#1269): backlog-clients.py <pi> <port>

Start it within 5 s after ACCEPT-READY. 8 clients make 128 requests, then one
connects and resets before accept(), then one more request.
"""
import collections, socket, struct, sys, threading, time
addr = (sys.argv[1], int(sys.argv[2]))
results = collections.Counter()
def client(requests=16):
    for _ in range(requests):
        try:
            with socket.create_connection(addr, 10) as s:
                s.settimeout(60)
                results["ok" if s.recv(16) == b"ok" else "closed without an answer"] += 1
        except OSError as e:
            results[type(e).__name__] += 1
def show(name):
    print(name, ", ".join(f"{n} {k}" for k, n in sorted(results.items())), flush=True)
    results.clear()
threads = [threading.Thread(target=client) for _ in range(8)]
for t in threads: t.start()
for t in threads: t.join()
show("requests:")
time.sleep(1)
s = socket.create_connection(addr, 10)
time.sleep(1)
s.setsockopt(socket.SOL_SOCKET, socket.SO_LINGER, struct.pack("ii", 1, 0))
s.close()
time.sleep(1)
client(1)
show("after a reset before accept():")
