#!/usr/bin/env python3
"""tos-check.py <address> [port]: TCP connects with the SYN marked by IP_TOS,
3 tries per value, 3 s timeout. Prints one line per value; never the address."""
import socket, sys, time
addr = sys.argv[1]; port = int(sys.argv[2]) if len(sys.argv) > 2 else 22
VALUES = [("BE", 0x00), ("ECT", 0x02), ("CS1", 0x20), ("AF11", 0x28), ("AF21", 0x48), ("CS3", 0x60),
          ("AF41", 0x88), ("CS5", 0xa0), ("EF", 0xb8), ("CS6", 0xc0), ("CS7", 0xe0)]
lost = 0
for name, tos in VALUES:
    ok, ms = 0, []
    for _ in range(3):
        s = socket.socket(); s.setsockopt(socket.IPPROTO_IP, socket.IP_TOS, tos); s.settimeout(3)
        t = time.time()
        try:
            s.connect((addr, port)); ok += 1; ms.append(round((time.time() - t) * 1000))
        except OSError:
            pass
        s.close(); time.sleep(0.3)
    lost += ok < 3
    print(f"{name:5} 0x{tos:02x} prio {tos >> 5}: {ok}/3 {ms}")
print("RESULT", "PASS all values connect" if not lost else f"FAIL {lost} values lost")
