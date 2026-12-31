#!/usr/bin/env python3
"""Shows the IPv4 packets this host receives from one address, headers only.

    sudo python3 -I seen.py <source address> <seconds>

Listens, changes nothing, writes no file. Addresses are printed as P (the
Pi), so the output can go into a report.
"""
import socket, struct, sys, time

def ones(b):
    b += b"\0" * (len(b) % 2)
    s = sum(struct.unpack(f"!{len(b) // 2}H", b))
    while s >> 16:
        s = (s & 0xffff) + (s >> 16)
    return s

def describe(p):
    n = (p[0] & 15) * 4
    total = struct.unpack("!H", p[2:4])[0]
    ttl, proto, dst, body = p[8], p[9], socket.inet_ntoa(p[16:20]), p[n:total]
    pseudo = p[12:20] + struct.pack("!BBH", 0, proto, len(body))
    ip = "ok" if ones(p[:n]) == 0xffff else "BAD"
    if proto == 1:
        l4, what = ones(body), f"icmp type {body[0]}"
    elif proto == 6:
        sp, dp = struct.unpack("!HH", body[:4])
        l4, what = ones(pseudo + body), f"tcp {sp} > {dp} flags 0x{body[13]:02x}"
    elif proto == 17:
        sp, dp = struct.unpack("!HH", body[:4])
        l4, what = ones(pseudo + body), f"udp {sp} > {dp}"
    else:
        return f"P > {dst} proto {proto} ttl {ttl} len {total} ip-sum {ip}"
    return f"P > {dst} {what} ttl {ttl} len {total} ip-sum {ip} sum {'ok' if l4 == 0xffff else 'BAD'}"

if __name__ == "__main__":
    src, end = socket.inet_aton(sys.argv[1]), time.time() + float(sys.argv[2])
    s = socket.socket(socket.AF_PACKET, socket.SOCK_DGRAM, socket.htons(0x0800))
    s.settimeout(1)
    count, start = 0, time.time()
    while time.time() < end:
        try:
            p = s.recv(65535)
        except socket.timeout:
            continue
        if p[12:16] == src:
            count += 1
            print(f"{time.time() - start:6.2f} {describe(p)}", flush=True)
    print(f"{count} packets")
