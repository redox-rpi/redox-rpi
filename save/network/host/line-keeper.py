#!/usr/bin/env python3
"""Host side for pi-tests (#1291): line-keeper.py [port] [seconds]

Waits for one connection from the Pi, for example
    while true; echo tick; sleep 1; end | nc <this host>:<port>
on the Pi, and sends one line per second the other way. Prints every gap of
more than 3 s in what arrives and how the connection ended.
"""
import select, socket, sys, time
port = int(sys.argv[1]) if len(sys.argv) > 1 else 5093
seconds = int(sys.argv[2]) if len(sys.argv) > 2 else 120
srv = socket.create_server(("", port)); srv.settimeout(120)
print("READY", flush=True)
s, _ = srv.accept()
start = last = time.time(); sent = start; lines = 0; end = "still open"
while time.time() - start < seconds:
    r, _, _ = select.select([s], [], [], 0.2)
    now = time.time()
    if r:
        try:
            data = s.recv(4096)
        except OSError as e:
            end = f"broken after {now - start:.0f} s: {type(e).__name__}"; break
        if not data:
            end = f"closed by the Pi after {now - start:.0f} s"; break
        if now - last > 3:
            print(f"gap of {now - last:.1f} s at {last - start:.0f} s", flush=True)
        lines += data.count(b"\n"); last = now
    if now - sent >= 1:
        try:
            s.sendall(b"tock\n")
        except OSError as e:
            end = f"broken after {now - start:.0f} s: {type(e).__name__}"; break
        sent = now
print(f"lines {lines}, last one {time.time() - last:.0f} s ago, connection {end}", flush=True)
