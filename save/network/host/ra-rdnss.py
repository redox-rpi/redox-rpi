#!/usr/bin/env python3
"""An IPv6 name server on a QEMU socket netdev (mcast), for redox-rpi #1568.

Sends router advertisements with only an RDNSS option for fec0::53 (router
lifetime 0: not a router) every 2 s, answers neighbor solicitations for
fec0::53, and answers DNS queries to it: static.redox-os.org A gets
192.0.2.1, every other name NXDOMAIN (an empty answer for its AAAA)."""
import select, socket, struct, sys, time

group, port, seconds = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
MAC = bytes.fromhex("525600000099")
LL = bytes.fromhex("fe800000000000000000000000000099")
NS = bytes.fromhex("fec00000000000000000000000000053")
ALL = bytes.fromhex("ff020000000000000000000000000001")
KNOWN = "static.redox-os.org"

def csum(src, dst, nh, payload):
    data = src + dst + struct.pack("!I3xB", len(payload), nh) + payload
    if len(data) % 2:
        data += b"\0"
    s = sum(struct.unpack("!%dH" % (len(data) // 2), data))
    while s >> 16:
        s = (s & 0xFFFF) + (s >> 16)
    return ~s & 0xFFFF

def ip6(src, dst, nh, payload, hops=255):
    return struct.pack("!IHBB", 6 << 28, len(payload), nh, hops) + src + dst + payload

def icmp6(src, dst, body):
    body = body[:2] + b"\0\0" + body[4:]
    c = csum(src, dst, 58, body)
    return ip6(src, dst, 58, body[:2] + struct.pack("!H", c) + body[4:])

def frame(dmac, packet):
    return dmac + MAC + b"\x86\xdd" + packet

def ra():
    opt = struct.pack("!BBHI", 25, 3, 0, 600) + NS
    body = struct.pack("!BBHBBHII", 134, 0, 0, 64, 0, 0, 0, 0) + opt
    return frame(bytes.fromhex("333300000001"), icmp6(LL, ALL, body))

def name_of(q, off):
    labels = []
    while q[off]:
        n = q[off]
        labels.append(q[off + 1:off + 1 + n].decode())
        off += 1 + n
    return ".".join(labels), off + 1

def dns_reply(q):
    tid, flags, qd = struct.unpack("!HHH", q[:6])
    name, end = name_of(q, 12)
    qtype, = struct.unpack("!H", q[end:end + 2])
    question = q[12:end + 4]
    if name.lower() == KNOWN:
        answers = b""
        an = 0
        if qtype == 1:
            answers = b"\xc0\x0c" + struct.pack("!HHIH", 1, 1, 60, 4) + bytes([192, 0, 2, 1])
            an = 1
        rcode = 0
    else:
        answers, an, rcode = b"", 0, 3
    return struct.pack("!HHHHHH", tid, 0x8180 | rcode, 1, an, 0, 0) + question + answers

out = socket.socket(socket.AF_INET, socket.SOCK_DGRAM, socket.IPPROTO_UDP)
out.setsockopt(socket.IPPROTO_IP, socket.IP_MULTICAST_TTL, 1)
out.setsockopt(socket.IPPROTO_IP, socket.IP_MULTICAST_LOOP, 1)
inp = socket.socket(socket.AF_INET, socket.SOCK_DGRAM, socket.IPPROTO_UDP)
inp.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
inp.bind((group, port))
inp.setsockopt(socket.IPPROTO_IP, socket.IP_ADD_MEMBERSHIP, socket.inet_aton(group) + socket.inet_aton("0.0.0.0"))
send = lambda f: out.sendto(f, (group, port))
end = time.time() + seconds
t0 = time.time()
log = lambda s: print(f"{time.time()-t0:8.3f} {s}", file=sys.stderr, flush=True)
next_ra = 0
queries = 0
while time.time() < end:
    if time.time() >= next_ra:
        send(ra())
        next_ra = time.time() + 2
    r, _, _ = select.select([inp], [], [], 0.5)
    if not r:
        continue
    f, _ = inp.recvfrom(65536)
    if len(f) < 54 or f[12:14] != b"\x86\xdd" or f[6:12] == MAC:
        continue
    smac, nh, src, dst, pl = f[6:12], f[20], f[22:38], f[38:54], f[54:]
    if nh == 58 and pl[0] == 135:
        log(f"NS seen for {pl[8:24].hex()}")
    if nh == 58 and pl[0] == 135 and pl[8:24] == NS:
        body = struct.pack("!BBHI", 136, 0, 0, 0x60000000) + NS + struct.pack("!BB", 2, 1) + MAC
        send(frame(smac, icmp6(NS, src, body)))
        log(f"NS from {src.hex()[:8]}.. answered")
    elif nh == 17 and dst == NS and struct.unpack("!H", pl[2:4])[0] == 53:
        sport = struct.unpack("!H", pl[0:2])[0]
        reply = dns_reply(pl[8:])
        log(f"query {name_of(pl[8:], 12)[0]} type {struct.unpack('!H', pl[8:][name_of(pl[8:], 12)[1]:name_of(pl[8:], 12)[1]+2])[0]} id {pl[8:10].hex()}")
        udp = struct.pack("!HHHH", 53, sport, 8 + len(reply), 0) + reply
        c = csum(NS, src, 17, udp) or 0xFFFF
        udp = udp[:6] + struct.pack("!H", c) + udp[8:]
        send(frame(smac, ip6(NS, src, 17, udp, 64)))
        queries += 1
print(f"ra-rdnss: {queries} queries answered", file=sys.stderr)
