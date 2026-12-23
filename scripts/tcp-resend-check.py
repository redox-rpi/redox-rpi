#!/usr/bin/env python3
"""Host side of the QEMU test for lost TCP segments (redox-rpi #1293).

Plays 10.0.3.2 with a TCP server on port 5000 over QEMU's socket netdev,
like tcp-reset-check.py, whose frame code it uses. After the connection is
open it checks two things that need a running TCP clock in the guest:

- it sends 4 bytes twenty times, and the guest must acknowledge them
  although it has nothing to send itself (the delayed ACK, 10 ms): 15 of
  them within 100 ms. Messages 370 ms apart meet every phase of netstack's
  regular wake-up each 500 ms, so a netstack that only acknowledges then
  fails;
- it ignores the first two copies of the first data segment of the guest, as
  if they got lost. The guest must send the segment a third time, within
  --patience seconds after the first copy (smoltcp: 1 s and 3 s after it).

Prints `result: pass ...` and exits 0, or `result: ...` with what was
missing and exits 1.

Usage: tcp-resend-check.py --socket 239.255.77.78:17778 [--seconds 600]
                           [--patience 30]
"""

import argparse
import importlib.util
import pathlib
import socket
import struct
import sys
import time

spec = importlib.util.spec_from_file_location(
    "tcp_reset_check", pathlib.Path(__file__).with_name("tcp-reset-check.py"))
base = importlib.util.module_from_spec(spec)
spec.loader.exec_module(base)

LOST_COPIES = 2
HELLO = b"hey\n"
HELLOS = 20
HELLO_EVERY = 0.37
ACK_LIMIT = 0.1
IN_TIME = 15


class Peer(base.Peer):
    def __init__(self, sock, group):
        super().__init__(sock, group, 0)
        self.hello_at = None
        self.hellos = 0
        self.ack_after = []
        self.acked = 0
        self.copies = []
        self.done = False

    def burst(self):
        """The connection is open."""
        self.hello()

    def next_seq(self):
        return base.ISS + 1 + self.hellos * len(HELLO)

    def hello(self):
        """Sends bytes that need a delayed ACK."""
        self.send_tcp(base.PSH | base.ACK, self.next_seq(), HELLO)
        self.hellos += 1
        self.hello_at = time.time()

    def idle(self):
        if 0 < self.hellos < HELLOS and not self.copies and time.time() - self.hello_at > HELLO_EVERY:
            self.hello()

    def tcp(self, frame):
        seg = frame[14 + (frame[14] & 0x0F) * 4:14 + struct.unpack("!H", frame[16:18])[0]]
        if self.state != "sending" or frame[23] != 6 or len(seg) < 20:
            return super().tcp(frame)
        sport, dport, seq, ack, off, flags = struct.unpack("!HHIIBB", seg[:14])
        if dport != base.PORT or sport != self.guest_port:
            return None
        now = time.time()
        if self.acked < self.hellos and ack == self.next_seq():
            self.acked = self.hellos
            self.ack_after.append(now - self.hello_at)
            base.log(f"guest acknowledged message {self.hellos} after {self.ack_after[-1] * 1000:.0f} ms")
        data = seg[(off >> 4) * 4:]
        if data and seq == self.rcv_nxt:
            self.copies.append(now)
            base.log(f"data segment, copy {len(self.copies)}, {now - self.copies[0]:.1f} s after the first")
            if len(self.copies) > LOST_COPIES:
                self.rcv_nxt += len(data)
                self.send_tcp(base.RST | base.ACK, self.next_seq())
                self.done = True
        return None


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--socket", required=True)
    ap.add_argument("--seconds", type=int, default=600)
    ap.add_argument("--patience", type=int, default=30)
    args = ap.parse_args()
    mgroup, mport = args.socket.rsplit(":", 1)
    group = (mgroup, int(mport))

    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM, socket.IPPROTO_UDP)
    s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    s.bind(("", group[1]))
    s.setsockopt(socket.IPPROTO_IP, socket.IP_ADD_MEMBERSHIP,
                 socket.inet_aton(mgroup) + socket.inet_aton("0.0.0.0"))
    s.setsockopt(socket.IPPROTO_IP, socket.IP_MULTICAST_TTL, 0)
    s.setsockopt(socket.IPPROTO_IP, socket.IP_MULTICAST_LOOP, 1)
    s.settimeout(0.02)

    peer = Peer(s, group)
    base.log(f"10.0.3.2:{base.PORT} waits for a connection on {args.socket}")
    end = time.time() + args.seconds
    while time.time() < end and not peer.done:
        peer.idle()
        if peer.copies and time.time() - peer.copies[0] > args.patience:
            break
        try:
            frame = s.recv(2048)
        except socket.timeout:
            continue
        if len(frame) < 42 or frame[6:12] == base.HOST_MAC:
            continue
        if frame[12:14] == b"\x08\x06":
            peer.arp(frame)
        elif frame[12:14] == b"\x08\x00":
            peer.tcp(frame)

    wrong = []
    if not peer.copies:
        wrong.append("no data from the guest")
    elif not peer.done:
        wrong.append(f"a lost segment came {len(peer.copies)} time(s) in {args.patience} s, not {LOST_COPIES + 1}")
    in_time = sum(t <= ACK_LIMIT for t in peer.ack_after)
    if peer.hellos and in_time < IN_TIME:
        wrong.append(f"only {in_time} of {peer.hellos} messages acknowledged within {ACK_LIMIT * 1000:.0f} ms")
    if wrong:
        print("result: " + "; ".join(wrong))
        sys.exit(1)
    print(f"result: pass, copy {len(peer.copies)} came {peer.copies[-1] - peer.copies[0]:.1f} s after the first, "
          f"{in_time} of {peer.hellos} messages acknowledged within {ACK_LIMIT * 1000:.0f} ms")


if __name__ == "__main__":
    main()
