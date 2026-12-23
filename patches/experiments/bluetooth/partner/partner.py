#!/usr/bin/env python3
"""The other side for the pairing checks (redox-rpi #54): a Bluetooth chip for
the program under test, and devices near it that can pair.

Both come from Bumble (https://github.com/google/bumble), which has its own
pairing code and shares none with TrouBLE. BUMBLE names its source folder.
The chip listens on TCP, as H4 (the UART framing).

  partner.py [--port 12500] [--kinds keyboard,...] [--passkey FILE]
             [--keys FOLDER] [--private] [--running] [--ask MS] [--wish MS]
             [--do FILE] [--changed]

--kinds, one device each, named "Test <kind>":
  keyboard   asks for a passkey
  quiet      a keyboard that leaves it to the host to ask for a passkey
  nopasskey  a keyboard that claims it cannot
  gamepad    a game controller, no passkey
  both       the same, with a keyboard in its report map
  old        a keyboard that knows only the pairing of Bluetooth 4.0 and 4.1
  remote     a remote control that says it is a keyboard: keys, volume keys and
             a mouse, no passkey
  oldmouse   a mouse of that kind, no passkey
  oldnokey   a keyboard of that kind that claims it cannot
  refuses    a keyboard that refuses to pair
  classic    no LE device: a keyboard that only classic Bluetooth finds
  nobody     no device
  legohub    a LEGO train hub (redox-rpi #1331): LEGO Wireless Protocol 3.0,
             a train motor on port A, no pairing; prints the power it is given
--passkey: what a person types: the digits are read from FILE once it exists,
and FILE is deleted. --keys: where the devices keep their keys, to be found
again at the next start. --private: the devices advertise with an address
that changes at every start. --running: the chip has its firmware already.
--ask: a device that is paired asks for the encryption itself, this long after
it was connected, or at the very moment the other side starts it, if that is
earlier. --wish: each device asks for other connection timing this long after it
was connected. --changed: `remote`
says now that it is only a keyboard. --do: commands, one per line, are read from FILE once it exists,
and FILE is deleted: `sleep 3` (the devices disconnect and are silent for 3 s, as a
keyboard that saves power), `reset` (the chip loses its firmware and its
connections, as when Wi-Fi is switched), `type keyboard Hello\n` (the device
of this kind types, `\n` is Enter), `hold keyboard x 2` (a key is down for 2 s),
`down keyboard X` (and is not let go), `move oldmouse 5 -2 1 1` (X, Y, wheel,
buttons), `volume remote` (the volume key), `wait 1`. Prints one line per event, no keys.
"""
import argparse
import asyncio
import os
import sys

sys.path[:0] = [os.path.dirname(os.path.abspath(__file__)), os.environ["BUMBLE"]]

from bumble import ll  # noqa: E402
from bumble.controller import Controller  # noqa: E402
from bumble.core import UUID, AdvertisingData  # noqa: E402
from bumble.device import Device, DeviceConfiguration  # noqa: E402
from bumble.gatt import Characteristic, CharacteristicValue, Descriptor, Service  # noqa: E402
from bumble.hci import Address, HCI_Command_Complete_Event, HCI_Event, HCI_StatusReturnParameters, LeFeatureMask  # noqa: E402
from bumble.keys import JsonKeyStore  # noqa: E402
from bumble.link import LocalLink  # noqa: E402
from bumble.pairing import PairingConfig, PairingDelegate  # noqa: E402
from bumble.transport import open_transport  # noqa: E402

HID = 0x1812
# The keys of a US keyboard from number 4 on, without and with shift.
PLAIN = "abcdefghijklmnopqrstuvwxyz1234567890\n\x1b\b\t -=[]\\\0;'`,./"
SHIFT = "ABCDEFGHIJKLMNOPQRSTUVWXYZ!@#$%^&*()\0\0\0\0\0_+{}|\0:\"~<>?"
KEYBOARD_MAP = bytes.fromhex(
    "05010906a101850105071 9e029e71500250175019508810295017508810195067508150025650507190029658100c0".replace(" ", "")
)
# Buttons, X and Y of 12 bits, a wheel: as many small mice.
MOUSE_MAP = bytes.fromhex(
    "05010902a1018503 0901a100 05091901290515002501750195058102 750395018101"
    "05010930093116 01f826ff07 750c95028106 09381581257f750895018106 c0c0".replace(" ", "")
)
VOLUME_MAP = bytes.fromhex("050c0901a1018504150026ff0319002aff03751095018100c0")
GAMEPAD_MAP = bytes.fromhex(
    "05010905a1018502 0509190129081500250175019508 8102 05010930 0931 150026ff00 7508 9502 8102 c0".replace(" ", "")
)


def key_report(char):
    """The report of a keyboard with this key down."""
    shift = char not in PLAIN
    return bytes([2 if shift else 0, 0, (SHIFT if shift else PLAIN).index(char) + 4, 0, 0, 0, 0, 0])


def say(text):
    print(text, flush=True)


class Chip(Controller):
    """A chip with the LE features of Bluetooth 4.1, as the one on the Pi. It
    takes the firmware (Broadcom's commands) and then reports its build. LE
    commands newer than 4.1 are unknown to it: the one on the Pi refused such
    a command in Pi test 1150, and Bumble's own chip accepts them all."""

    def __init__(self, *args, **kwargs):
        super().__init__(*args, **kwargs)
        self.le_features = LeFeatureMask.LE_ENCRYPTION
        self.classic = False

    def on_hci_command_packet(self, command):
        if command.op_code >> 10 == 8 and command.op_code & 0x3FF > 0x21:
            return self.answer(command, 1)
        if command.op_code == 0x0401:
            return self.inquiry()
        if command.op_code >> 10 != 0x3F:
            return super().on_hci_command_packet(command)
        if command.op_code == 0xFC4E:
            self.hci_revision = 0x1158
            say("firmware started")
        self.answer(command, 0)

    def inquiry(self):
        self.send_hci_packet(HCI_Event(b"\x00\x01" + (0x0401).to_bytes(2, "little"), event_code=0x0F))
        if self.classic:
            # One keyboard: address, page scan mode, reserved, class, clock.
            self.send_hci_packet(HCI_Event(b"\x01" + bytes(9) + b"\x40\x25\x00" + bytes(2), event_code=0x02))
        self.send_hci_packet(HCI_Event(b"\x00", event_code=0x01))

    def on_hci_reset_command(self, command):
        """Bumble's chip goes on scanning and keeps its connections."""
        for connection in self.le_connections.values():
            connection.send_ll_control_pdu(ll.TerminateInd(8))
        self.le_connections.clear()
        self.le_scan_enable = False
        self.pending_le_connection = None
        return super().on_hci_reset_command(command)

    def answer(self, command, status):
        self.send_hci_packet(HCI_Command_Complete_Event(
            num_hci_command_packets=1,
            command_opcode=command.op_code,
            return_parameters=HCI_StatusReturnParameters(status),
        ))


class Person(PairingDelegate):
    def __init__(self, kind, passkey, io):
        super().__init__(io_capability=io)
        self.kind = kind
        self.passkey = passkey

    async def accept(self):
        say(f"{self.kind}: pairing asked for")
        return self.kind != "refuses"

    async def get_number(self):
        for _ in range(300):
            if self.passkey and os.path.exists(self.passkey):
                text = open(self.passkey).read().strip()
                if text:
                    os.remove(self.passkey)
                    say(f"{self.kind}: passkey typed")
                    return int(text)
            await asyncio.sleep(0.1)
        return None


async def start_device(link, index, kind, args):
    chip = Controller(kind, link=link)
    chip.le_features = LeFeatureMask.LE_ENCRYPTION
    name = "Test " + kind
    config = DeviceConfiguration(
        name=name,
        address=Address(f"F0:F1:F2:F3:F4:{0xF0 + index:02X}"),
        irk=bytes(range(index + 1, index + 17)),
        le_privacy_enabled=args.private,
    )
    device = Device.from_config_with_hci(config, chip, chip)
    if args.keys:
        device.keystore = JsonKeyStore(kind, os.path.join(args.keys, kind + ".json"))
    if kind == "legohub":
        return await lego_hub(device)
    types = kind in ("keyboard", "quiet", "old", "refuses")
    io = PairingDelegate.IoCapability.KEYBOARD_INPUT_ONLY if types else PairingDelegate.IoCapability.NO_OUTPUT_NO_INPUT
    device.pairing_config_factory = lambda connection: PairingConfig(
        sc=not kind.startswith("old"),
        mitm=kind == "keyboard",
        bonding=True,
        delegate=Person(kind, args.passkey, io),
        identity_address_type=PairingConfig.AddressType.RANDOM,
    )

    looks_like, report_ids, report_map = {
        "keyboard": (0x03C1, [1], KEYBOARD_MAP),
        "quiet": (0x03C1, [1], KEYBOARD_MAP),
        "nopasskey": (0x03C1, [1], KEYBOARD_MAP),
        "old": (0x03C1, [1], KEYBOARD_MAP),
        "oldmouse": (0x03C2, [3], MOUSE_MAP),
        "oldnokey": (0x03C1, [1], KEYBOARD_MAP),
        "refuses": (0x03C1, [1], KEYBOARD_MAP),
        "remote": (0x03C1, [1], KEYBOARD_MAP) if args.changed else (0x03C1, [1, 3, 4], KEYBOARD_MAP + MOUSE_MAP + VOLUME_MAP),
        "gamepad": (0x03C4, [2], GAMEPAD_MAP),
        "both": (0x03C4, [2, 1], GAMEPAD_MAP + KEYBOARD_MAP),
    }[kind]
    read = Characteristic.Properties.READ
    secret = Characteristic.READABLE | Characteristic.READ_REQUIRES_ENCRYPTION
    uuid = UUID.from_16_bits
    reports = {
        number: Characteristic(
            uuid(0x2A4D), read | Characteristic.Properties.NOTIFY, secret, bytes(8),
            [Descriptor(uuid(0x2908), Descriptor.READABLE, bytes([number, 1]))],
        )
        for number in report_ids
    }
    device.reports = reports
    device.kind, device.key_reports = kind, reports.get(1) or reports.get(3)
    device.add_services([Service(uuid(HID), [
        Characteristic(uuid(0x2A4A), read, Characteristic.READABLE, bytes([0x11, 1, 0, 3])),
        Characteristic(uuid(0x2A4B), read, secret, report_map),
        *reports.values(),
    ])])
    device.advertising_data = bytes(AdvertisingData([
        (AdvertisingData.FLAGS, bytes([0x05])),
        (AdvertisingData.COMPLETE_LIST_OF_16_BIT_SERVICE_CLASS_UUIDS, HID.to_bytes(2, "little")),
        (AdvertisingData.APPEARANCE, looks_like.to_bytes(2, "little")),
        (AdvertisingData.COMPLETE_LOCAL_NAME, name.encode()),
    ]))

    def connected(connection):
        say(f"{kind}: connected")
        connection.on("disconnection", lambda reason: say(f"{kind}: disconnected {reason}"))
        connection.on("pairing", lambda keys: say(f"{kind}: paired, authenticated {connection.authenticated}"))
        connection.on("pairing_failure", lambda reason: say(f"{kind}: pairing failed {reason}"))
        connection.on("connection_encryption_change", lambda: say(f"{kind}: encrypted {bool(connection.encryption)}"))
        if args.wish is not None:
            asyncio.get_running_loop().create_task(wish(connection))
        if args.ask is not None:
            connection.on("disconnection", lambda _: asked.clear())
            asyncio.get_running_loop().call_later(args.ask / 1000, ask, connection)

    async def wish(connection):
        # 15 ms between two reports, 20 of which may be left out: what many
        # keyboards ask for. Over the radio this takes a moment; TrouBLE does not
        # hear a request that comes together with the connection itself.
        await asyncio.sleep(args.wish / 1000)
        try:
            await connection.update_parameters(15, 15, 20, 3000, use_l2cap=True)
            say(f"{kind}: timing agreed")
        except Exception as err:
            say(f"{kind}: timing refused {type(err).__name__}")

    asked = set()

    def ask(connection):
        if connection.handle not in asked and connection in device.connections.values() and not connection.encryption:
            asked.add(connection.handle)
            say(f"{kind}: asks for encryption")
            device.request_pairing(connection)

    any_key = device.get_long_term_key

    async def right_key(handle, rand, ediv):
        """The older pairing as in the specification (Vol 3, Part H, 2.4.4): the
        other side finds the key this device made by its EDIV and Rand. Bumble
        makes both zero, does not check them, and as a peripheral looks for the
        key of the other side."""
        connection = device.connections[handle]
        session = device.smp_manager.sessions.get(handle)
        if session and not session.sc and not session.completed:
            key = session.get_long_term_key(rand, ediv)
            # From here on they belong to the key that is made next.
            session.ltk_ediv, session.ltk_rand = 0x1234, os.urandom(8)
            return key
        keys = await device.keystore.get(str(connection.peer_address)) if device.keystore else None
        if keys and keys.ltk_central:
            if (keys.ltk_central.rand, keys.ltk_central.ediv) == (rand, ediv):
                return keys.ltk_central.value
            say(f"{kind}: no key for these EDIV and Rand")
            return None
        return await any_key(handle, rand, ediv)

    device.get_long_term_key = device.host.long_term_key_provider = right_key

    if args.ask is not None:
        stored_key = device.get_long_term_key

        async def get_long_term_key(handle, rand, ediv):
            ask(device.connections[handle])
            # Time for the question to arrive before the answer.
            await asyncio.sleep(0.2)
            return await stored_key(handle, rand, ediv)

        device.get_long_term_key = device.host.long_term_key_provider = get_long_term_key

    device.on("connection", connected)
    await device.power_on()
    await advertise(device)
    return device


LEGO_SERVICE = UUID("00001623-1212-EFDE-1623-785FEABCD123")
LEGO_VALUE = UUID("00001624-1212-EFDE-1623-785FEABCD123")
# Hub Attached I/O: port A, attached, a train motor (0x0002), versions.
TRAIN_MOTOR = bytes([15, 0, 0x04, 0, 1, 2, 0, 0, 0, 0, 0x10, 0, 0, 0, 0x10])


async def lego_hub(device):
    """A train hub 88009 as LEGO describes it: one value that takes the
    commands and notifies the answers. It knows the power of a port, the
    battery and says what is attached when somebody listens."""
    kind = device.kind = "legohub"
    loop = asyncio.get_running_loop()

    def written(connection, data):
        data = bytes(data)
        if len(data) == 8 and data[2] == 0x81 and data[4:7] == bytes([0x11, 0x51, 0]):
            power = data[7]
            say(f"{kind}: port {data[3]} " + ("brake" if power == 127 else f"power {power - 256 if power > 127 else power}"))
            # Port Output Command Feedback: done.
            loop.create_task(device.notify_subscribers(value, bytes([5, 0, 0x82, data[3], 0x0A]), force=True))
        elif data == bytes([5, 0, 0x01, 0x06, 0x05]):
            say(f"{kind}: battery asked")
            loop.create_task(device.notify_subscribers(value, bytes([6, 0, 0x01, 0x06, 0x06, 77]), force=True))
        else:
            say(f"{kind}: unknown {data.hex()}")
            loop.create_task(device.notify_subscribers(value, bytes([5, 0, 0x05, data[2] if len(data) > 2 else 0, 0x05]), force=True))

    props = Characteristic.Properties
    value = Characteristic(
        LEGO_VALUE, props.READ | props.WRITE | props.WRITE_WITHOUT_RESPONSE | props.NOTIFY,
        Characteristic.READABLE | Characteristic.WRITEABLE, CharacteristicValue(read=lambda _: bytes(), write=written),
    )

    def subscribed(_bearer, notify, _indicate):
        say(f"{kind}: listened to {notify}")
        if notify:
            loop.create_task(device.notify_subscribers(value, TRAIN_MOTOR, force=True))

    value.on("subscription", subscribed)
    device.add_services([Service(LEGO_SERVICE, [value])])
    device.advertising_data = bytes(AdvertisingData([
        (AdvertisingData.FLAGS, bytes([0x06])),
        (AdvertisingData.COMPLETE_LIST_OF_128_BIT_SERVICE_CLASS_UUIDS, bytes(LEGO_SERVICE)),
        # LEGO, button, Hub No.4, capabilities, last network, status, option.
        (AdvertisingData.MANUFACTURER_SPECIFIC_DATA, bytes([0x97, 0x03, 0x00, 0x41, 0x07, 0x00, 0x43, 0x00])),
    ]))
    device.scan_response_data = bytes(AdvertisingData([(AdvertisingData.COMPLETE_LOCAL_NAME, b"Test hub")]))

    def connected(connection):
        say(f"{kind}: connected")
        connection.on("disconnection", lambda reason: say(f"{kind}: disconnected {reason}"))

    device.on("connection", connected)
    await device.power_on()
    await advertise(device)
    return device


async def advertise(device):
    await device.start_advertising(auto_restart=True, advertising_interval_min=200, advertising_interval_max=200)


async def use_keys(device, word, text):
    # Until the other side wants the reports.
    for _ in range(200):
        if any(values.get(device.key_reports.handle) for values in device.gatt_server.subscribers.values()):
            break
        await asyncio.sleep(0.1)
    else:
        say(f"{device.kind}: nobody wants the keys")

    async def send(report):
        number = {"move": 3, "volume": 4}.get(word, 1)
        await device.notify_subscribers(device.reports[number], report, force=True)

    if word == "move":
        x, y, wheel, buttons = map(int, text.split())
        both = (x & 0xFFF) | (y & 0xFFF) << 12
        await send(bytes([buttons]) + both.to_bytes(3, "little") + bytes([wheel & 0xFF]))
    elif word == "volume":
        await send(b"\xe9\x00")
        await send(bytes(2))
    elif word == "type":
        for char in text.replace("\\n", "\n"):
            for report in key_report(char), bytes(8):
                await send(report)
                await asyncio.sleep(0.02)
    else:
        char, *seconds = text.split()
        await send(key_report(char))
        if word == "hold":
            await asyncio.sleep(float(seconds[0]))
            await send(bytes(8))


async def obey(path, chip, devices):
    lines = []
    while True:
        if not lines:
            await asyncio.sleep(0.1)
            if os.path.exists(path):
                lines = open(path).read().splitlines()
                os.remove(path)
            continue
        word, _, rest = lines.pop(0).partition(" ")
        say(f"now: {word}")
        if word == "wait":
            await asyncio.sleep(float(rest))
            continue
        if word in ("type", "hold", "down", "move", "volume"):
            kind, _, text = rest.partition(" ")
            await use_keys(next(device for device in devices if device.kind == kind), word, text)
            continue
        if word == "reset":
            chip.hci_revision = 0
        for device in devices:
            for connection in list(device.connections.values()):
                await connection.disconnect()
        # A device advertises again by itself after a connection.
        await asyncio.sleep(0.1)
        for device in devices:
            await device.stop_advertising()
        if word == "sleep":
            await asyncio.sleep(float(rest))
        for device in devices:
            await advertise(device)


async def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--port", type=int, default=12500)
    parser.add_argument("--kinds", default="keyboard")
    parser.add_argument("--passkey")
    parser.add_argument("--keys")
    parser.add_argument("--private", action="store_true")
    parser.add_argument("--running", action="store_true")
    parser.add_argument("--ask", type=int)
    parser.add_argument("--changed", action="store_true")
    parser.add_argument("--wish", type=int)
    parser.add_argument("--do")
    args = parser.parse_args()
    if args.keys:
        os.makedirs(args.keys, exist_ok=True)

    link = LocalLink()
    # Kept here, or Python would drop them.
    kinds = [kind for kind in args.kinds.split(",") if kind not in ("classic", "nobody")]
    devices = [await start_device(link, i, kind, args) for i, kind in enumerate(kinds)]

    # A program that connects again finds the same chip.
    async with await open_transport(f"tcp-server:127.0.0.1:{args.port}") as transport:
        chip = Chip("chip", host_source=transport.source, host_sink=transport.sink, link=link, public_address="C0:C1:C2:C3:C4:C5")
        chip.classic = "classic" in args.kinds
        if args.running:
            chip.hci_revision = 0x1158
        say(f"ready, {len(devices)} devices")
        if args.do:
            await obey(args.do, chip, devices)
        await asyncio.get_running_loop().create_future()


asyncio.run(main())
