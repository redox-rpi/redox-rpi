#!/usr/bin/env python3
"""A pretend BCM43455 Bluetooth controller for the QEMU check: listens on a
TCP port that QEMU's mini UART connects to and answers HCI (H4 framing)
like the chip would: reset, firmware upload (Download Minidriver, Write
RAM, Launch RAM), version (build 0 before the upload, 344 after), address,
name, an LE scan with two advertisers and an inquiry with one device.
One advertiser's name holds zero and control bytes, and one report is cut in
half when the scan stops, as on the Pi (test 1121). That is the first scan;
the second one gets 1000 short reports, the later ones none.
Two commands of its own (fc98, fc97) make it lose its firmware.
Update UART Baud Rate (fc18) is taken and logged, or refused after its own
command fc96. Local loopback (1802) gives an ACL link whose data packets
come back, as the chip does.
Writes what it was sent to the log file.

Usage: fake-hci.py <port> <log>
FAKE_SUBVERSION (hex, default 6119, the 3B+'s BCM4345C0) sets the
subversion of Read Local Version: 410c plays the Zero 2 W's CYW43436
(zero-qemu-check.sh, #1329).
"""

import os
import socket
import struct
import sys

port, log_path = int(sys.argv[1]), sys.argv[2]
SUBVERSION = int(os.environ.get("FAKE_SUBVERSION", "6119"), 16)
log = open(log_path, "w", buffering=1)


def event(code, params):
    return bytes([0x04, code, len(params)]) + params


def complete(opcode, ret):
    return event(0x0E, bytes([1]) + struct.pack("<H", opcode) + ret)


def status(opcode, st=0):
    return event(0x0F, bytes([st, 1]) + struct.pack("<H", opcode))


ADDR = bytes.fromhex("ac1f00c04543")  # 43:45:C0:00:1F:AC, the chip's default
BEACON = bytes.fromhex("665544332211")  # 11:22:33:44:55:66
PHONE = bytes.fromhex("0c0b0a090807")  # 07:08:09:0A:0B:0C
PC = bytes.fromhex("feedbeefcafe")  # FE:CA:EF:BE:ED:FE


def adv_report(addr, data, rssi):
    return event(0x3E, bytes([0x02, 1, 0x00, 0x00]) + addr + bytes([len(data)]) + data + struct.pack("<b", rssi))


def answer(opcode, params, state):
    if opcode == 0x0C03:
        return complete(opcode, b"\x00")
    if opcode == 0xFC2E:
        state["minidriver"] = True
        return complete(opcode, b"\x00")
    if opcode == 0xFC4C:
        if not state["minidriver"]:
            return complete(opcode, b"\x0c")  # command disallowed
        state["records"] += 1
        return complete(opcode, b"\x00")
    if opcode == 0xFC4E:
        state["records"] += 1
        state["build"] = 344
        log.write(f"launch after {state['records']} records\n")
        return complete(opcode, b"\x00")
    if opcode == 0xFC18:
        rate = struct.unpack("<I", params[2:6])[0] if len(params) >= 6 else 0
        if state.get("refuse_baud"):
            state["refuse_baud"] = False
            log.write(f"baud {rate} refused\n")
            return complete(opcode, b"\x01")
        log.write(f"baud {rate}\n")
        return complete(opcode, b"\x00")
    if opcode == 0xFC96:  # only here: refuse the next fc18
        state["refuse_baud"] = True
        return complete(opcode, b"\x00")
    if opcode == 0x1005:  # ACL 1021 bytes x 8, SCO 64 x 1
        return complete(opcode, b"\x00" + struct.pack("<HBHH", 1021, 64, 8, 1))
    if opcode == 0x1802:
        state["loopback"] = params[:1] == b"\x01"
        out = b""
        if state["loopback"]:
            # Connection Complete for an ACL link (handle 0x0b) and a SCO one,
            # before the Command Complete as the Pi 400's chip sends them
            # (Pi test 1281).
            out += event(0x03, b"\x00\x0b\x00" + ADDR + b"\x01\x00")
            out += event(0x03, b"\x00\x0c\x00" + ADDR + b"\x00\x00")
        return out + complete(opcode, b"\x00")
    if opcode == 0xFC98:  # only here: what switching Wi-Fi off and on does to the chip
        state["build"], state["minidriver"] = 0, False
        return complete(opcode, b"\x00")
    if opcode == 0xFC97:  # only here: the same, but during the next scan
        state["reset_in_scan"] = True
        return complete(opcode, b"\x00")
    if opcode == 0x1001:
        # HCI 7 (4.1), revision = build, LMP 7, Broadcom, subversion
        return complete(opcode, b"\x00" + struct.pack("<BHBHH", 7, state["build"], 7, 15, SUBVERSION))
    if opcode == 0x1009:
        return complete(opcode, b"\x00" + ADDR)
    if opcode == 0x0C14:
        return complete(opcode, b"\x00" + b"BCM4345C0".ljust(248, b"\x00"))
    if opcode == 0x2002:  # LE buffers of their own: 251 bytes x 8
        return complete(opcode, b"\x00" + struct.pack("<HB", 251, 8))
    if opcode in (0x0C45, 0x0C56, 0x0C24, 0x0C1A):  # classic setup (#1497 step 2b)
        log.write(f"classic {opcode:04x} {params.hex()}\n")
        return complete(opcode, b"\x00")
    if opcode in (0x0C01, 0x0C6D, 0x200B):
        return complete(opcode, b"\x00")
    if opcode == 0x200C:
        out = complete(opcode, b"\x00")
        if params[:1] == b"\x01":
            if state.pop("reset_in_scan", False):
                state["build"], state["minidriver"] = 0, False
                return out
            state["scans"] += 1
            if state["scans"] > 1:
                return out + adv_report(BEACON, b"", -42) * (1000 if state["scans"] == 2 else 0)
            name = b"redox-beacon"
            out += adv_report(BEACON, bytes([2, 0x01, 0x06, len(name) + 1, 0x09]) + name, -42)
            out += adv_report(PHONE, bytes([2, 0x01, 0x1A, 7, 0x09]) + b"a\x1b[2\0\0", -70)
            cut = adv_report(PC, bytes([2, 0x01, 0x06]), -80)
            out, state["rest"] = out + cut[:7], cut[7:]
            return out
        return state.pop("rest", b"") + out
    if opcode == 0x0401:
        # One device: address, page scan mode, 2 reserved, class, clock offset.
        result = event(0x02, bytes([1]) + PC + b"\x01\x00\x00" + bytes.fromhex("0c010a") + b"\x00\x00")
        return status(opcode) + result + event(0x01, b"\x00")
    return complete(opcode, b"\x01")  # unknown command


server = socket.socket()
server.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
server.bind(("127.0.0.1", port))
server.listen(1)
log.write(f"listening on {port}\n")
conn, _ = server.accept()
log.write("connected\n")
state = {"minidriver": False, "records": 0, "build": 0, "scans": 0}
buf = b""
while True:
    data = conn.recv(4096)
    if not data:
        break
    buf += data
    while buf:
        if buf[0] == 0x02:
            if len(buf) < 5 or len(buf) < 5 + (buf[3] | buf[4] << 8):
                break
            size = 5 + (buf[3] | buf[4] << 8)
            packet, buf = buf[:size], buf[size:]
            state["acl"] = state.get("acl", 0) + 1
            if state.get("loopback"):
                conn.sendall(packet + event(0x13, b"\x01" + packet[1:3] + b"\x01\x00"))
            continue
        if buf[0] != 0x01:
            log.write(f"stray byte {buf[0]:02x}\n")
            buf = buf[1:]
            continue
        if len(buf) < 4 or len(buf) < 4 + buf[3]:
            break
        opcode = buf[1] | buf[2] << 8
        params = buf[4 : 4 + buf[3]]
        buf = buf[4 + buf[3] :]
        if opcode != 0xFC4C:
            log.write(f"command {opcode:04x} {params.hex()}\n")
        if opcode == 0x0C03 and state["build"] == 0:
            state["minidriver"] = False
        conn.sendall(answer(opcode, params, state))
log.write(f"closed, {state['records']} firmware records, {state.get('acl', 0)} ACL packets\n")
