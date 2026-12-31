#!/usr/bin/env python3
"""Host side for pi-tests (#1293): ack-clock.py [port] [messages]

Waits for one connection from the Pi (nc <this host>:<port>), sends 4 bytes
every 0.5 s and counts how often this host had to send them again. The Pi
has nothing to send itself, so it must acknowledge on its own (delayed ACK).
With netstack's TCP clock standing still no ACK comes, and this host repeats
nearly every message; with a running clock it repeats none or very few.
"""
import socket, struct, sys, time
port = int(sys.argv[1]) if len(sys.argv) > 1 else 5093
count = int(sys.argv[2]) if len(sys.argv) > 2 else 60
def info(s):
    raw = s.getsockopt(socket.IPPROTO_TCP, socket.TCP_INFO, 104)
    return struct.unpack_from("I", raw, 24)[0], struct.unpack_from("I", raw, 68)[0], struct.unpack_from("I", raw, 100)[0]
srv = socket.create_server(("", port)); srv.settimeout(120)
print("READY", flush=True)
s, _ = srv.accept()
s.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
time.sleep(1)
waiting = 0
for _ in range(count):
    s.sendall(b"abc\n")
    time.sleep(0.1)
    waiting += info(s)[0] > 0
    time.sleep(0.4)
_, rtt, again = info(s)
print(f"messages {count}, without an ACK after 100 ms {waiting}, sent again {again}, rtt {rtt / 1000:.1f} ms", flush=True)
s.close()
