#!/usr/bin/env python3
"""A pretend BCM43455 Bluetooth controller for the QEMU check: listens on a
TCP port that QEMU's mini UART connects to and answers HCI (H4 framing)
like the chip would: reset, firmware upload (Download Minidriver, Write
RAM, Launch RAM), version (build 0 before the upload, 344 after), address,
name, an LE scan with two advertisers and an inquiry with one device.
One advertiser's name holds zero and control bytes, and one report is cut in
half when the scan stops, as on the Pi (test 1121).
A third advertiser is a keyboard that takes a connection (only with
`--keyboard`): a GATT server with the HID service, whose report
descriptor is longer than one ATT packet, sending key reports once the host
subscribes. Writes what it was sent to the log file.

Usage: fake-hci.py <port> <log> [--keyboard]
"""

import socket
import struct
import sys
import threading
import time

port, log_path = int(sys.argv[1]), sys.argv[2]
with_keyboard = "--keyboard" in sys.argv[3:]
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


def adv_report(addr, data, rssi, kind=0):
    return event(0x3E, bytes([0x02, 1, 0x00, kind]) + addr + bytes([len(data)]) + data + struct.pack("<b", rssi))


KEYBOARD = bytes.fromhex("c03fdb000ff0")
HANDLE = 0x0040
MTU = 100
REPORTS = 200
# A boot keyboard's report descriptor, padded with a vendor collection so
# that it needs several ATT reads (MTU 100).
REPORT_MAP = bytes.fromhex(
    "05010906a1018501050719e029e715002501750195088102950175088101"
    "95067508150025650507190029658100c0"
) + bytes.fromhex("0600ff0901a1018502150026ff007508951409018102c0") * 6


def uuid(value):
    return struct.pack("<H", value)


# Attribute handle -> (type, value).
ATTRIBUTES = {
    1: (0x2800, uuid(0x1800)),
    2: (0x2803, bytes([0x02]) + uuid(3) + uuid(0x2A00)),
    3: (0x2A00, b"keyboard"),
    4: (0x2800, uuid(0x1812)),
    5: (0x2803, bytes([0x02]) + uuid(6) + uuid(0x2A4B)),
    6: (0x2A4B, REPORT_MAP),
    7: (0x2803, bytes([0x12]) + uuid(8) + uuid(0x2A4D)),
    8: (0x2A4D, bytes(8)),
    9: (0x2902, bytes(2)),
    10: (0x2908, bytes([1, 1])),
}
SERVICES = {1: 3, 4: 10}


def att_error(request, handle, code):
    return bytes([0x01, request]) + uuid(handle) + bytes([code])


def same_length(items):
    """The items from the first on that have its length and fit one packet."""
    out = b""
    for item in items:
        if len(item) != len(items[0]) or len(out) + len(item) > MTU - 2:
            break
        out += item
    return bytes([len(items[0])]) + out


def att(request, state):
    """The answer of the keyboard's GATT server to one ATT request."""
    op = request[0]
    number = lambda at: struct.unpack_from("<H", request, at)[0]
    if op == 0x02:
        return bytes([0x03]) + uuid(MTU)
    if op == 0x06:  # Find By Type Value: the services with this UUID
        found = [
            uuid(start) + uuid(end)
            for start, end in SERVICES.items()
            if number(1) <= start <= number(3) and ATTRIBUTES[start][1] == request[7:]
        ]
        return bytes([0x07]) + b"".join(found) if found else att_error(op, number(1), 0x0A)
    if op in (0x08, 0x10):  # Read By (Group) Type
        found = [
            uuid(handle) + (uuid(SERVICES[handle]) if op == 0x10 else b"") + value
            for handle, (kind, value) in ATTRIBUTES.items()
            if number(1) <= handle <= number(3) and uuid(kind) == request[5:]
        ]
        return bytes([op + 1]) + same_length(found) if found else att_error(op, number(1), 0x0A)
    if op == 0x04:  # Find Information
        found = [uuid(h) + uuid(kind) for h, (kind, _) in ATTRIBUTES.items() if number(1) <= h <= number(3)]
        return bytes([0x05, 1]) + b"".join(found[: (MTU - 2) // 4]) if found else att_error(op, number(1), 0x0A)
    if op in (0x0A, 0x0C):  # Read, Read Blob
        if number(1) not in ATTRIBUTES:
            return att_error(op, number(1), 0x01)
        at = number(3) if op == 0x0C else 0
        return bytes([op + 1]) + ATTRIBUTES[number(1)][1][at : at + MTU - 1]
    if op == 0x12:  # Write
        log.write(f"write {number(1)} {request[3:].hex()}\n")
        if number(1) == 9 and request[3:] == b"\x01\x00":
            threading.Thread(target=type_keys, args=(state,), daemon=True).start()
        return bytes([0x13])
    return att_error(op, 0, 0x06)


def acl(pdu, cid=4):
    data = struct.pack("<HH", len(pdu), cid) + pdu
    return bytes([0x02]) + struct.pack("<HH", HANDLE | 0x2000, len(data)) + data


def key_report(number):
    key = 4 + number // 2 % 26 if number % 2 == 0 else 0
    return acl(bytes([0x1B]) + uuid(8) + bytes([0, 0, key, 0, 0, 0, 0, number & 0xFF]))


def type_keys(state):
    """A keyboard someone types on: a report every 15 ms, every tenth time two
    at once, as after a radio retry. They are numbered in the last byte so that
    the host can tell a lost one."""
    number = 0
    while number < REPORTS and state["connected"]:
        time.sleep(0.015)
        count = 2 if number % 10 == 0 else 1
        send(b"".join(key_report(n) for n in range(number, number + count)))
        number += count
    log.write(f"typed {number} reports\n")


def data_packet(packet, state):
    """Takes an ACL packet of the host, starts and continuations."""
    if packet[2] & 0x30 == 0x10:
        state["pdu"] += packet[5:]
    else:
        state["pdu"] = packet[5:]
    out = event(0x13, bytes([1]) + struct.pack("<HH", HANDLE, 1))
    pdu = state["pdu"]
    length, cid = struct.unpack_from("<HH", pdu)
    if len(pdu) >= 4 + length and cid == 4 and length:
        log.write(f"att {pdu[4]:02x}\n")
        out += acl(att(pdu[4:], state))
    return out


def le_answer(opcode, params, state):
    """Commands of a host stack; None if this is not one."""
    if opcode in (0x2001, 0x2005, 0x2010, 0x2011, 0x200E, 0x2022):
        return complete(opcode, b"\x00" + (uuid(HANDLE) if opcode == 0x2022 else b""))
    if opcode == 0x200F:
        return complete(opcode, b"\x00\x08")
    if opcode == 0x2002:
        return complete(opcode, b"\x00" + struct.pack("<HB", 251, 8))
    if opcode == 0x2003:
        return complete(opcode, b"\x00" + bytes(8))
    if opcode == 0x200D:
        state["connected"] = True
        peer = bytes([0x01]) + KEYBOARD
        return status(opcode) + event(0x3E, struct.pack("<BBHB", 1, 0, HANDLE, 0) + peer + struct.pack("<HHHB", 24, 0, 400, 0))
    if opcode == 0x2016:
        return status(opcode) + event(0x3E, struct.pack("<BBH", 4, 0, HANDLE) + bytes(8))
    if opcode == 0x0406:
        state["connected"] = False
        return status(opcode) + event(0x05, struct.pack("<BHB", 0, HANDLE, 0x16))
    return None


def answer(opcode, params, state):
    if with_keyboard and (out := le_answer(opcode, params, state)) is not None:
        return out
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
    if opcode == 0x1001:
        # HCI 7 (4.1), revision = build, LMP 7, Broadcom, subversion 0x6119
        return complete(opcode, b"\x00" + struct.pack("<BHBHH", 7, state["build"], 7, 15, 0x6119))
    if opcode == 0x1009:
        return complete(opcode, b"\x00" + ADDR)
    if opcode == 0x0C14:
        return complete(opcode, b"\x00" + b"BCM4345C0".ljust(248, b"\x00"))
    if opcode in (0x0C01, 0x0C6D, 0x200B):
        return complete(opcode, b"\x00")
    if opcode == 0x200C:
        out = complete(opcode, b"\x00")
        if params[:1] == b"\x01":
            name = b"redox-beacon"
            out += adv_report(BEACON, bytes([2, 0x01, 0x06, len(name) + 1, 0x09]) + name, -42)
            out += adv_report(PHONE, bytes([2, 0x01, 0x1A, 7, 0x09]) + b"a\x1b[2\0\0", -70)
            if with_keyboard:
                data = bytes([2, 0x01, 0x06, 3, 0x03]) + uuid(0x1812)
                out += adv_report(KEYBOARD, data, -50, kind=1)
            cut = adv_report(PC, bytes([2, 0x01, 0x06]), -80)
            out, state["rest"] = out + cut[:7], cut[7:]
            return out
        return out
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
conn.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
log.write("connected\n")
state = {"minidriver": False, "records": 0, "build": 0, "connected": False, "pdu": b""}
sending = threading.Lock()


def send(data):
    with sending:
        conn.sendall(data)


buf = b""
while True:
    data = conn.recv(4096)
    if not data:
        break
    buf += data
    while buf:
        if buf[0] == 0x02:
            if len(buf) < 5 or len(buf) < 5 + (size := buf[3] | buf[4] << 8):
                break
            packet, buf = buf[: 5 + size], buf[5 + size :]
            send(data_packet(packet, state))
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
        send(state.pop("rest", b"") + answer(opcode, params, state))
log.write(f"closed, {state['records']} firmware records\n")
