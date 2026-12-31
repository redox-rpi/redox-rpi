#!/usr/bin/env python3
"""pingprobe.py PORT_LISTEN PORT_QEMU GUEST_IP COUNT: sends ICMP echo
requests to the guest over a QEMU socket netdev (UDP, raw Ethernet frames)
from a fake host 10.0.2.99 and counts the replies. Answers ARP for it."""
import socket, struct, sys, time
lp, qp, guest, count = int(sys.argv[1]), int(sys.argv[2]), sys.argv[3], int(sys.argv[4])
ME_IP = socket.inet_aton("10.0.2.99"); ME_MAC = bytes.fromhex("525400aabbcc")
G_IP = socket.inet_aton(guest)
s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM); s.bind(("127.0.0.1", lp)); s.settimeout(0.2)
dst = ("127.0.0.1", qp)
def csum(b):
    if len(b) % 2: b += b"\0"
    t = sum(struct.unpack("!%dH" % (len(b) // 2), b)); t = (t >> 16) + (t & 0xffff); t += t >> 16
    return (~t) & 0xffff
def ip(payload, proto=1):
    h = struct.pack("!BBHHHBBH4s4s", 0x45, 0, 20 + len(payload), 1, 0, 64, proto, 0, ME_IP, G_IP)
    return h[:10] + struct.pack("!H", csum(h)) + h[12:] + payload
gmac = None; replies = set(); sent = 0; t0 = time.time(); last = 0
while time.time() - t0 < 400:
    if gmac is None:
        time.sleep(0.8)
        # ask who has GUEST_IP
        arp = struct.pack("!HHBBH6s4s6s4s", 1, 0x0800, 6, 4, 1, ME_MAC, ME_IP, b"\0" * 6, G_IP)
        s.sendto(b"\xff" * 6 + ME_MAC + b"\x08\x06" + arp, dst)
    elif sent < count and time.time() - last >= 1.0:
        sent += 1; last = time.time()
        icmp = struct.pack("!BBHHH", 8, 0, 0, 0x4242, sent) + b"redox-rpi-ping"
        icmp = icmp[:2] + struct.pack("!H", csum(icmp)) + icmp[4:]
        s.sendto(gmac + ME_MAC + b"\x08\x00" + ip(icmp), dst)
    elif sent >= count and time.time() - last > 3:
        break
    try:
        f, _ = s.recvfrom(2048)
    except socket.timeout:
        continue
    et = f[12:14]
    if et == b"\x08\x06":
        op = struct.unpack("!H", f[20:22])[0]; spa = f[28:32]; tpa = f[38:42]
        if op == 2 and spa == G_IP: gmac = f[22:28]; print("guest mac", gmac.hex(":"))
        if op == 1 and tpa == ME_IP:
            rep = struct.pack("!HHBBH6s4s6s4s", 1, 0x0800, 6, 4, 2, ME_MAC, ME_IP, f[22:28], spa)
            s.sendto(f[6:12] + ME_MAC + b"\x08\x06" + rep, dst)
    elif et == b"\x08\x00" and f[14 + 9] == 1 and f[14 + 16:14 + 20] == ME_IP:
        icmp = f[14 + (f[14] & 15) * 4:]
        if icmp[0] == 0 and icmp[4:6] == b"\x42\x42": replies.add(struct.unpack("!H", icmp[6:8])[0])
print(f"pingprobe: sent {sent}, replies {len(replies)}")
