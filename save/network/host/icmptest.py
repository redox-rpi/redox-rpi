#!/usr/bin/env python3
"""Does the guest answer an ARP request and an ICMP echo request from the LAN?

usb-net talks UDP to this relay and the relay to QEMU's slirp (keep/qemu-relay.sh).
After boot the relay injects, as if from the host 10.0.2.2: a broadcast ARP
request for 10.0.2.15, then ICMP echo requests, and reports the guest's answers.
"""
import os, socket, struct, subprocess, sys, threading, time

image = sys.argv[1]
Q = os.path.expanduser("~/zrtl-q")
P1, R1, P2, R2 = 12393, 12394, 12395, 12396
HOST_MAC = bytes.fromhex("525500 0a0202".replace(" ", ""))  # slirp's gateway MAC
HOST_IP, GUEST_IP = socket.inet_aton("10.0.2.2"), socket.inet_aton("10.0.2.15")

g = socket.socket(socket.AF_INET, socket.SOCK_DGRAM); g.bind(("127.0.0.1", R1))
s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM); s.bind(("127.0.0.1", R2))
state = {"guest_mac": None, "arp_replies": 0, "echo_replies": 0}

def csum(b):
    if len(b) % 2:
        b += b"\0"
    t = sum(struct.unpack(f"!{len(b)//2}H", b))
    t = (t >> 16) + (t & 0xffff); t += t >> 16
    return (~t) & 0xffff

def up():
    while True:
        f = g.recv(65536)
        if len(f) >= 14:
            etype = f[12:14]
            if etype == b"\x08\x06" and f[20:22] == b"\x00\x02" and f[38:42] == HOST_IP:
                state["arp_replies"] += 1
                state["guest_mac"] = f[22:28]
                print(f"  ARP reply from the guest: {f[28:32] == GUEST_IP and '10.0.2.15' or f[28:32]} is {f[22:28].hex(':')}", flush=True)
            if etype == b"\x08\x00":
                if f[26:30] == GUEST_IP and state["guest_mac"] is None:
                    state["guest_mac"] = f[6:12]
                ihl = (f[14] & 15) * 4
                if f[23] == 1 and f[30:34] == HOST_IP and f[14 + ihl] == 0 and f[26:30] == GUEST_IP:
                    seq = struct.unpack("!H", f[14 + ihl + 6:14 + ihl + 8])[0]
                    if seq >= 0x7000:
                        state["echo_replies"] += 1
                        print(f"  echo reply from the guest, seq {seq - 0x7000}", flush=True)
        s.sendto(f, ("127.0.0.1", P2))

def down():
    while True:
        g.sendto(s.recv(65536), ("127.0.0.1", P1))

for f in (up, down):
    threading.Thread(target=f, daemon=True).start()

def inject(frame):
    g.sendto(frame, ("127.0.0.1", P1))

def arp_request():
    arp = struct.pack("!HHBBH", 1, 0x0800, 6, 4, 1) + HOST_MAC + HOST_IP + b"\0" * 6 + GUEST_IP
    inject(b"\xff" * 6 + HOST_MAC + b"\x08\x06" + arp)

def echo_request(dst_mac, seq):
    icmp = struct.pack("!BBHHH", 8, 0, 0, 0x4242, 0x7000 + seq) + b"redox-rpi-icmptest"
    icmp = icmp[:2] + struct.pack("!H", csum(icmp)) + icmp[4:]
    ip = struct.pack("!BBHHHBBH4s4s", 0x45, 0, 20 + len(icmp), seq, 0, 64, 1, 0, HOST_IP, GUEST_IP)
    ip = ip[:10] + struct.pack("!H", csum(ip)) + ip[12:]
    inject(dst_mac + HOST_MAC + b"\x08\x00" + ip + icmp)

for old in (f"{Q}/images/qemu-test.log",):
    if os.path.exists(old):
        os.unlink(old)
env = dict(os.environ, DEVSH_PORT="12397", SSH_PORT="12398", RELAY_PORTS=f"{P1},{R1},{P2},{R2}")
q = subprocess.Popen([f"{Q}/keep/qemu-relay.sh", "--image", image, "--usb-net", "--timeout", "400",
                      "--expect", "devshd: listening", "--run", "sleep 150"],
                     cwd=Q, env=env, stdout=open(f"{Q}/logs/icmptest-qemu.log", "w"),
                     stderr=subprocess.STDOUT, start_new_session=True)
log = f"{Q}/images/qemu-test.log"
t0 = time.time()
while time.time() - t0 < 300:
    try:
        if b"devshd: listening" in open(log, "rb").read():
            break
    except FileNotFoundError:
        pass
    time.sleep(2)
print(f"devshd up after {time.time() - t0:.0f} s; guest MAC {state['guest_mac'] and state['guest_mac'].hex(':')}", flush=True)
time.sleep(20)
print("ARP request for 10.0.2.15 (broadcast):", flush=True)
for _ in range(3):
    arp_request(); time.sleep(1)
mac = state["guest_mac"]
if mac is None:
    print("no guest MAC known, no echo test")
else:
    print("ICMP echo requests to the guest:", flush=True)
    for seq in range(5):
        echo_request(mac, seq); time.sleep(1)
time.sleep(3)
print(f"result: {state['arp_replies']} ARP replies to 3 requests, {state['echo_replies']} echo replies to 5 requests", flush=True)
import signal
os.killpg(q.pid, signal.SIGTERM)
