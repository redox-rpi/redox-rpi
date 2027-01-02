#!/usr/bin/env python3
"""The other side for the pairing checks (redox-rpi #54): a Bluetooth chip for
the program under test, and devices near it that can pair.

Both come from Bumble (https://github.com/google/bumble), which has its own
pairing code and shares none with TrouBLE. BUMBLE names its source folder.
The chip listens on TCP, as H4 (the UART framing).

  partner.py [--port 12500] [--kinds keyboard,...] [--passkey FILE]
             [--keys FOLDER] [--private] [--running] [--ask MS] [--do FILE]

--kinds, one device each, named "Test <kind>":
  keyboard   asks for a passkey
  quiet      a keyboard that leaves it to the host to ask for a passkey
  nopasskey  a keyboard that claims it cannot
  gamepad    a game controller, no passkey
  both       the same, with a keyboard in its report map
  headset    classic headphones (#1497 step 3): found by an inquiry, Secure
             Simple Pairing without a display (Just Works), named "Test headset";
             L2CAP channels (step 4) on PSM 0x0019 (AVDTP's, nothing behind it
             yet) and 0x1001 (sends back what comes), SDP on 0x0001 with an
             A2DP Sink record (step 5)
  xboxpad    an LE game controller (#1551 step 5): an Xbox Series controller's
             report map (report 1, 16 bytes, notify) and its PnP ID 045E:0B13
             in Device Information, no passkey, named "Test xboxpad"
  classicpad a classic game controller (#1551): an Xbox One S's class of
             device, HID record (its real report descriptor) and PnP record,
             Just Works, named "Test classicpad"
--passkey: what a person types: the digits are read from FILE once it exists,
and FILE is deleted. --keys: where the devices keep their keys, to be found
again at the next start. --private: the devices advertise with an address
that changes at every start. --running: the chip has its firmware already.
--ask: a device that is paired asks for the encryption itself, this long after
it was connected, or at the very moment the other side starts it, if that is
earlier. --do: a command is read from FILE once it exists, and FILE is
deleted: `sleep 3` (the devices disconnect and are silent for 3 s, as a
keyboard that saves power), `reset` (the chip loses its firmware and its
connections, as when Wi-Fi is switched), `sdp` (the headphones read the
other side's Audio Source records and stay connected), `press` (the
controllers send a few reports: A, then the right stick left and LT, then
nothing held; `burst`: the LE controller notifies A pressed and let go
four times, eight reports back to back), `wake` (the controller drops its link, then connects to the
host by itself and opens its HID channels, as one that wakes up). Prints one line per event, no keys.
"""
import argparse
import asyncio
import os
import sys

sys.path[:0] = [os.path.dirname(os.path.abspath(__file__)), os.environ["BUMBLE"]]

from bumble import a2dp, avdtp, hid, ll, lmp, sdp  # noqa: E402
from bumble.controller import Controller  # noqa: E402
from bumble.core import UUID, AdvertisingData, PhysicalTransport  # noqa: E402
from bumble.device import Device, DeviceConfiguration  # noqa: E402
from bumble.gatt import Characteristic, Descriptor, Service  # noqa: E402
from bumble.hci import (  # noqa: E402
    Address,
    HCI_AclDataPacket,
    HCI_Command_Complete_Event,
    HCI_Encryption_Change_Event,
    HCI_Extended_Inquiry_Result_Event,
    HCI_Inquiry_Complete_Event,
    HCI_Link_Key_Request_Event,
    HCI_StatusReturnParameters,
    LeFeatureMask,
)
from bumble.keys import JsonKeyStore  # noqa: E402
from bumble.l2cap import ClassicChannelSpec  # noqa: E402
from bumble.link import LocalLink  # noqa: E402
from bumble.pairing import PairingConfig, PairingDelegate  # noqa: E402
from bumble.transport import open_transport  # noqa: E402

HID = 0x1812
KEYBOARD_MAP = bytes.fromhex(
    "05010906a101850105071 9e029e71500250175019508810295017508810195067508150025650507190029658100c0".replace(" ", "")
)
# The Xbox Series controller's report map over LE (045E:0B13).
XBOX_SERIES_MAP = bytes.fromhex("05010905a10185010901a10009300931150027ffff0000950275108102c00901a10009320935150027ffff0000950275108102c0050209c5150026ff039501750a810215002500750695018103050209c4150026ff039501750a81021500250075069501810305010939150125083500463b016614007504950181427504950115002500350045006500810305091901290f150025017501950f810215002500750195018103050c0ab2001500250195017501810215002500750795018103050f09218503a102099715002501750495019102150025007504950191030970150025647508950491020950660110550e150026ff0075089501910209a7150026ff0075089501910265005500097c150026ff00750895019102c0c0")
GAMEPAD_MAP = bytes.fromhex(
    "05010905a1018502 0509190129081500250175019508 8102 05010930 0931 150026ff00 7508 9502 8102 c0".replace(" ", "")
)


def say(text):
    print(text, flush=True)


# The pieces the chip brings classic data to the host in: Bumble's default
# buffer size, so btd joins fragments.
PIECE = 27


def sink_capabilities():
    """What the headphones take: every SBC setting, bitpool 2..=53."""
    info = a2dp.SbcMediaCodecInformation
    return avdtp.MediaCodecCapabilities(
        media_type=avdtp.AVDTP_AUDIO_MEDIA_TYPE,
        media_codec_type=a2dp.A2DP_SBC_CODEC_TYPE,
        media_codec_information=info(
            sampling_frequency=info.SamplingFrequency.SF_48000 | info.SamplingFrequency.SF_44100
            | info.SamplingFrequency.SF_32000 | info.SamplingFrequency.SF_16000,
            channel_mode=info.ChannelMode.MONO | info.ChannelMode.DUAL_CHANNEL
            | info.ChannelMode.STEREO | info.ChannelMode.JOINT_STEREO,
            block_length=info.BlockLength.BL_4 | info.BlockLength.BL_8 | info.BlockLength.BL_12 | info.BlockLength.BL_16,
            subbands=info.Subbands.S_4 | info.Subbands.S_8,
            allocation_method=info.AllocationMethod.LOUDNESS | info.AllocationMethod.SNR,
            minimum_bitpool_value=2,
            maximum_bitpool_value=53,
        ),
    )


class Chip(Controller):
    """A chip with the LE features of Bluetooth 4.1, as the one on the Pi. It
    takes the firmware (Broadcom's commands) and then reports its build. LE
    commands newer than 4.1 are unknown to it: the one on the Pi refused such
    a command in Pi test 1150, and Bumble's own chip accepts them all."""

    def __init__(self, *args, **kwargs):
        super().__init__(*args, **kwargs)
        self.le_features = LeFeatureMask.LE_ENCRYPTION
        # The BCM4345C0 of the 3B+ in ROM: btd loads the firmware file that
        # this subversion names.
        self.lmp_subversion = 0x6119

    def on_hci_command_packet(self, command):
        if command.op_code >> 10 == 8 and command.op_code & 0x3FF > 0x21:
            return self.answer(command, 1)
        if command.op_code >> 10 != 0x3F:
            return super().on_hci_command_packet(command)
        if command.op_code == 0xFC4E:
            self.hci_revision = 0x1158
            say("firmware started")
        self.answer(command, 0)

    # Classic, as the chip on the Pi does it where Bumble's own chip does not
    # (#1497 step 3).
    headsets = []

    def on_hci_inquiry_command(self, command):
        """Bumble's chip has no inquiry: the headsets that are discoverable
        answer with their name (extended inquiry result)."""
        self._send_hci_command_status(0, command.op_code)
        loop = asyncio.get_running_loop()
        found = [h for h in self.headsets if h.chip.classic_scan_enable & 1]
        for i, headset in enumerate(found):
            name = headset.name.encode()
            eir = (bytes([len(name) + 1, 0x09]) + name).ljust(240, b"\0")
            loop.call_later(0.2 * (i + 1), self.send_hci_packet, HCI_Extended_Inquiry_Result_Event(
                num_responses=1, bd_addr=headset.chip.public_address, page_scan_repetition_mode=1, reserved=0,
                class_of_device=headset.class_of_device, clock_offset=0, rssi=-60, extended_inquiry_response=eir))
        loop.call_later(1.0, self.send_hci_packet, HCI_Inquiry_Complete_Event(status=0))
        say(f"inquiry: {len(found)} found")

    def on_hci_authentication_requested_command(self, command):
        """A chip asks the host for the stored key first; Bumble's own goes
        straight to a new pairing."""
        connection = self.find_classic_connection_by_handle(command.connection_handle)
        if connection is None:
            return super().on_hci_authentication_requested_command(command)
        self._send_hci_command_status(0, command.op_code)
        connection.ssp_state.is_initiator = True
        self.send_hci_packet(HCI_Link_Key_Request_Event(bd_addr=connection.peer_address))

    def on_hci_link_key_request_reply_command(self, command):
        say("chip: stored key given")
        return super().on_hci_link_key_request_reply_command(command)

    def on_hci_set_connection_encryption_command(self, command):
        connection = self.find_classic_connection_by_handle(command.connection_handle)
        self._send_hci_command_status(0 if connection else 2, command.op_code)
        if connection:
            self.send_hci_packet(HCI_Encryption_Change_Event(
                status=0, connection_handle=command.connection_handle, encryption_enabled=command.encryption_enable))
            say("chip: classic link encrypted")

    def on_link_acl_data(self, sender_address, receiver_address, transport, data):
        """A chip brings data to the host in pieces of its buffer size;
        Bumble's sends it whole."""
        connection = self.classic_connections.get(sender_address)
        if transport != PhysicalTransport.BR_EDR or receiver_address != self.public_address or connection is None:
            return super().on_link_acl_data(sender_address, receiver_address, transport, data)
        size = PIECE
        for at in range(0, len(data), size):
            piece = data[at:at + size]
            self.send_hci_packet(HCI_AclDataPacket(connection.handle, 2 if at == 0 else 1, 0, len(piece), piece))

    def on_hci_reset_command(self, command):
        """Bumble's chip goes on scanning and keeps its connections."""
        for connection in self.le_connections.values():
            connection.send_ll_control_pdu(ll.TerminateInd(8))
        self.le_connections.clear()
        # The classic links end too: the headset is told.
        for address in list(self.classic_connections):
            self.send_lmp_packet(address, lmp.LmpDetach(8))
        self.classic_connections.clear()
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
        return True

    async def confirm(self, auto=False):
        say(f"{self.kind}: pairing asked for")
        return True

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


HEADSET_CLASS = 0x240418  # audio, headphones

# Class of device: peripheral, gamepad.
CLASSIC_PAD_CLASS = 0x002508
# The Xbox One S (045e:02fd) over Bluetooth classic, as xpadneo dumped it.
XBOX_ONE_S_MAP = bytes.fromhex(
    "05010905a10185010901a10009300931150027ffff0000950275108102c00901a100093209351500"
    "27ffff0000950275108102c0050209c5150026ff039501750a810215002500750695018103050209"
    "c4150026ff039501750a81021500250075069501810305010939150125083500463b016614007504"
    "950181427504950115002500350045006500810305091901290f150025017501950f810215002500"
    "750195018103050c0a24021500250195017501810215002500750795018103050c09018502a10105"
    "0c0a23021500250195017501810215002500750795018103c0050f09218503a10209971500250175"
    "0495019102150025007504950191030970150025647508950491020950660110550e150026ff0075"
    "089501910209a7150026ff0075089501910265005500097c150026ff00750895019102c005060920"
    "8504150026ff00750895018102c000"
)


def pnp_record(handle, vendor, product):
    """The Device ID record (PnP Information), vendor IDs from USB."""
    attr, element = sdp.ServiceAttribute, sdp.DataElement
    return [
        attr(sdp.SDP_SERVICE_RECORD_HANDLE_ATTRIBUTE_ID, element.unsigned_integer_32(handle)),
        attr(sdp.SDP_SERVICE_CLASS_ID_LIST_ATTRIBUTE_ID, element.sequence([element.uuid(UUID.from_16_bits(0x1200))])),
        attr(0x0200, element.unsigned_integer_16(0x0103)),
        attr(0x0201, element.unsigned_integer_16(vendor)),
        attr(0x0202, element.unsigned_integer_16(product)),
        attr(0x0203, element.unsigned_integer_16(0x0903)),
        attr(0x0204, element.boolean(True)),
        attr(0x0205, element.unsigned_integer_16(0x0002)),
    ]


def xbox_report(sticks=(0x8000,) * 4, triggers=(0, 0), hat=0, buttons=0, consumer=0):
    """Report 1 of the Xbox One S: sticks, triggers, hat, buttons, Back."""
    data = bytes([0x01])
    for v in (*sticks, *triggers):
        data += v.to_bytes(2, "little")
    return data + bytes([hat]) + buttons.to_bytes(2, "little") + bytes([consumer])


async def start_classic_pad(link, index, args):
    """A classic game controller: HID on PSM 0x11 and 0x13."""
    kind = "classicpad"
    chip = Controller(kind, link=link, public_address=f"F0:F1:F2:F3:F4:{0xF0 + index:02X}")
    config = DeviceConfiguration(name="Test classicpad", classic_enabled=True, class_of_device=CLASSIC_PAD_CLASS)
    device = Device.from_config_with_hci(config, chip, chip)
    if args.keys:
        device.keystore = JsonKeyStore(kind, os.path.join(args.keys, kind + ".json"))
    io = PairingDelegate.IoCapability.NO_OUTPUT_NO_INPUT
    device.pairing_config_factory = lambda connection: PairingConfig(sc=True, mitm=False, bonding=True, delegate=Person(kind, None, io))

    def connected(connection):
        say(f"{kind}: connected")
        connection.on("disconnection", lambda reason: say(f"{kind}: disconnected {reason}"))
        connection.on("classic_pairing", lambda: say(f"{kind}: paired"))
        connection.on("classic_pairing_failure", lambda status: say(f"{kind}: pairing failed {status}"))

    pad = hid.Device(device)
    pad.on(pad.EVENT_CONNECTION, lambda: say(f"{kind}: hid open"))
    pad.on(pad.EVENT_DISCONNECTION, lambda: say(f"{kind}: hid closed"))
    record = hid.DeviceSdpRecord(0x00010001, XBOX_ONE_S_MAP, device_subclass=0x08, boot_device=False, service_name=b"Test classicpad")
    device.sdp_service_records = {
        0x00010001: record.to_service_attributes(),
        0x00010002: pnp_record(0x00010002, 0x045E, 0x02FD),
    }
    device.on("connection", connected)
    await device.power_on()
    await device.set_discoverable(True)
    await device.set_connectable(True)
    device.chip = chip
    device.pad = pad
    return device


async def burst(devices):
    """Eight reports with no pause: all must reach the program."""
    for device in devices:
        report = getattr(device, "report", None)
        if report is None or not device.connections:
            continue
        for i in range(8):
            await device.notify_subscribers(report, xbox_report(buttons=0x0001 if i % 2 == 0 else 0)[1:])
        say("xboxpad: burst")


async def press(devices):
    for device in devices:
        report = getattr(device, "report", None)
        if report is None or not device.connections:
            continue
        # The same reports, notified without the report ID.
        for value in (
            xbox_report(),
            xbox_report(buttons=0x0001),
            xbox_report(sticks=(0x8000, 0x8000, 0, 0x8000), triggers=(0x3FF, 0)),
            xbox_report(),
        ):
            await device.notify_subscribers(report, value[1:])
            await asyncio.sleep(0.3)
        say("xboxpad: pressed")
    for device in devices:
        pad = getattr(device, "pad", None)
        if pad is None or pad.interrupt_channel is None:
            continue
        for report in (
            xbox_report(),
            xbox_report(buttons=0x0001),
            xbox_report(sticks=(0x8000, 0x8000, 0, 0x8000), triggers=(0x3FF, 0)),
            xbox_report(),
        ):
            pad.send_interrupt_data(report)
            await asyncio.sleep(0.3)
        say("classicpad: pressed")


async def wake(chip, devices):
    """The controller wakes: it connects to the host and opens HID itself."""
    for device in devices:
        pad = getattr(device, "pad", None)
        if pad is None:
            continue
        for connection in list(device.connections.values()):
            await connection.disconnect()
        await device.set_connectable(False)
        await asyncio.sleep(2)
        try:
            connection = await device.connect(chip.public_address, transport=PhysicalTransport.BR_EDR)
            # It opens HID at once; the host refuses until it has encrypted
            # the link with the stored key, so it tries again.
            for _ in range(30):
                try:
                    await pad.connect(connection)
                    break
                except Exception:  # noqa: BLE001
                    await asyncio.sleep(0.5)
            else:
                raise RuntimeError("HID did not open")
            say("classicpad: woke and opened hid")
        except Exception as err:  # noqa: BLE001
            say(f"classicpad: wake failed {type(err).__name__} {err}")
        await device.set_connectable(True)


async def start_headset(link, index, args):
    """Classic only: connectable and discoverable, keeps its link key."""
    kind = "headset"
    chip = Controller(kind, link=link, public_address=f"F0:F1:F2:F3:F4:{0xF0 + index:02X}")
    config = DeviceConfiguration(name="Test headset", classic_enabled=True, class_of_device=HEADSET_CLASS)
    device = Device.from_config_with_hci(config, chip, chip)
    if args.keys:
        device.keystore = JsonKeyStore(kind, os.path.join(args.keys, kind + ".json"))
    io = PairingDelegate.IoCapability.NO_OUTPUT_NO_INPUT
    device.pairing_config_factory = lambda connection: PairingConfig(sc=True, mitm=False, bonding=True, delegate=Person(kind, None, io))

    def connected(connection):
        say(f"{kind}: connected")
        connection.on("disconnection", lambda reason: say(f"{kind}: disconnected {reason}"))
        connection.on("classic_pairing", lambda: say(f"{kind}: paired"))
        connection.on("classic_pairing_failure", lambda status: say(f"{kind}: pairing failed {status}"))

    # AVDTP (step 7): an A2DP sink that takes SBC and keeps the frames.
    listener = avdtp.Listener()
    heard = {"packets": 0, "gaps": 0, "last": None}

    def media(packet):
        heard["packets"] += 1
        if heard["last"] is not None and packet.sequence_number != (heard["last"] + 1) & 0xFFFF:
            heard["gaps"] += 1
        heard["last"] = packet.sequence_number
        if args.audio:
            with open(args.audio, "ab") as out:
                out.write(packet.payload[1:])

    def endpoint(server):
        sink = server.add_sink(sink_capabilities())

        def configured():
            # Counted per stream: each starts its sequence numbers anew.
            heard.update(packets=0, gaps=0, last=None)
            for capability in sink.configuration:
                info = getattr(capability, "media_codec_information", None)
                if info is not None:
                    say(f"{kind}: a2dp configured, bitpool {info.maximum_bitpool_value}")

        def closed():
            say(f"{kind}: a2dp closed after {heard['packets']} packets, {heard['gaps']} gaps")

        sink.on("configuration", configured)
        sink.on("start", lambda: say(f"{kind}: a2dp started"))
        sink.on("suspend", lambda: say(f"{kind}: a2dp suspended"))
        sink.on("close", closed)
        sink.on("abort", lambda: say(f"{kind}: a2dp aborted"))
        sink.on("rtp_packet", media)

    listener.on("connection", endpoint)

    def serve(psm, echo):
        def channel(ch):
            ch.on("open", lambda: say(f"{kind}: channel {psm:04x} open"))
            ch.on("close", lambda: say(f"{kind}: channel {psm:04x} closed"))
            if echo:
                ch.sink = ch.send_pdu
            if psm == avdtp.AVDTP_PSM:
                listener.on_l2cap_connection(ch)
        device.create_l2cap_server(ClassicChannelSpec(psm=psm, mtu=1021), channel)

    serve(avdtp.AVDTP_PSM, False)
    serve(0x1001, True)
    device.sdp_service_records = {0x00010001: a2dp.make_audio_sink_service_sdp_records(0x00010001)}
    device.on("connection", connected)
    await device.power_on()
    await device.set_discoverable(True)
    await device.set_connectable(True)
    device.chip = chip
    return device


async def start_device(link, index, kind, args):
    if kind == "headset":
        return await start_headset(link, index, args)
    if kind == "classicpad":
        return await start_classic_pad(link, index, args)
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
    types = kind in ("keyboard", "quiet")
    io = PairingDelegate.IoCapability.KEYBOARD_INPUT_ONLY if types else PairingDelegate.IoCapability.NO_OUTPUT_NO_INPUT
    device.pairing_config_factory = lambda connection: PairingConfig(
        sc=True,
        mitm=kind == "keyboard",
        bonding=True,
        delegate=Person(kind, args.passkey, io),
        identity_address_type=PairingConfig.AddressType.RANDOM,
    )

    looks_like, report_id, report_map = {
        "keyboard": (0x03C1, 1, KEYBOARD_MAP),
        "quiet": (0x03C1, 1, KEYBOARD_MAP),
        "nopasskey": (0x03C1, 1, KEYBOARD_MAP),
        "gamepad": (0x03C4, 2, GAMEPAD_MAP),
        "both": (0x03C4, 2, GAMEPAD_MAP + KEYBOARD_MAP),
        "xboxpad": (0x03C4, 1, XBOX_SERIES_MAP),
    }[kind]
    read = Characteristic.Properties.READ
    secret = Characteristic.READABLE | Characteristic.READ_REQUIRES_ENCRYPTION
    uuid = UUID.from_16_bits
    reference = Descriptor(uuid(0x2908), Descriptor.READABLE, bytes([report_id, 1]))
    report = Characteristic(uuid(0x2A4D), read | Characteristic.Properties.NOTIFY, secret, bytes(16 if kind == "xboxpad" else 8), [reference])
    services = [Service(uuid(HID), [
        Characteristic(uuid(0x2A4A), read, Characteristic.READABLE, bytes([0x11, 1, 0, 3])),
        Characteristic(uuid(0x2A4B), read, secret, report_map),
        report,
    ])]
    if kind == "xboxpad":
        # Device Information: PnP ID, USB vendor 045E, product 0B13, version 0509.
        pnp = bytes([2, 0x5E, 0x04, 0x13, 0x0B, 0x09, 0x05])
        services.append(Service(uuid(0x180A), [Characteristic(uuid(0x2A50), read, Characteristic.READABLE, pnp)]))
        device.report = report
    device.add_services(services)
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
        if args.ask is not None:
            connection.on("disconnection", lambda _: asked.clear())
            asyncio.get_running_loop().call_later(args.ask / 1000, ask, connection)

    asked = set()

    def ask(connection):
        if connection.handle not in asked and connection in device.connections.values() and not connection.encryption:
            asked.add(connection.handle)
            say(f"{kind}: asks for encryption")
            device.request_pairing(connection)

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


async def advertise(device):
    await device.start_advertising(auto_restart=True, advertising_interval_min=200, advertising_interval_max=200)


# `hold <kind> <control> <seconds>`: one controller holds one control, then
# lets go (#1551, games): a stick direction (left, right, up, down) or a
# button (a, b, x, y). The game check drives LTris and PrBoom with it.
HOLD = {
    "left": dict(sticks=(0, 0x8000, 0x8000, 0x8000)),
    "right": dict(sticks=(0xFFFF, 0x8000, 0x8000, 0x8000)),
    "up": dict(sticks=(0x8000, 0, 0x8000, 0x8000)),
    "down": dict(sticks=(0x8000, 0xFFFF, 0x8000, 0x8000)),
    "a": dict(buttons=0x0001),
    "b": dict(buttons=0x0002),
    "x": dict(buttons=0x0008),
    "y": dict(buttons=0x0010),
}


async def hold(devices, kind, control, seconds):
    for device in devices:
        report = getattr(device, "report", None)
        pad = getattr(device, "pad", None)
        if device.name != f"Test {kind}" or not device.connections:
            continue
        for value, wait in ((xbox_report(**HOLD[control]), seconds), (xbox_report(), 0)):
            if report is not None:
                await device.notify_subscribers(report, value[1:])
            elif pad is not None and pad.interrupt_channel is not None:
                pad.send_interrupt_data(value)
            await asyncio.sleep(wait)
        say(f"{kind}: held {control} {seconds} s")


async def obey(path, chip, devices):
    while True:
        await asyncio.sleep(0.1)
        if not os.path.exists(path):
            continue
        word, *rest = open(path).read().split() or [""]
        if not word:
            continue
        os.remove(path)
        say(f"now: {word}")
        if word == "sdp":
            await read_sources(devices)
            continue
        if word == "press":
            await press(devices)
            continue
        if word == "burst":
            await burst(devices)
            continue
        if word == "hold" and len(rest) == 3 and rest[1] in HOLD:
            await hold(devices, rest[0], rest[1], float(rest[2]))
            continue
        if word == "wake":
            await wake(chip, devices)
            continue
        if word == "reset":
            chip.hci_revision = 0
        for device in devices:
            for connection in list(device.connections.values()):
                await connection.disconnect()
        # A device advertises again by itself after a connection.
        await asyncio.sleep(0.1)
        for device in devices:
            if device.classic_enabled:
                await device.set_connectable(False)
                await device.set_discoverable(False)
            else:
                await device.stop_advertising()
        if word == "sleep":
            await asyncio.sleep(float(rest[0]))
        for device in devices:
            if device.classic_enabled:
                await device.set_connectable(True)
                await device.set_discoverable(True)
            else:
                await advertise(device)


async def read_sources(devices):
    """The headphones ask the other side for Audio Source records, as real
    ones do before they stream."""
    for device in devices:
        for connection in list(device.connections.values()):
            if not device.classic_enabled:
                continue
            try:
                async with sdp.Client(connection) as client:
                    found = await client.search_attributes([UUID.from_16_bits(0x110A)], [(0x0000, 0xFFFF)])
            except Exception as err:  # noqa: BLE001
                say(f"headset: sdp failed {type(err).__name__}")
                continue
            for record in found:
                attributes = {a.id: a.value for a in record}
                profile = attributes[0x0009].value[0].value
                psm = attributes[0x0004].value[0].value[1].value
                say(f"headset: sdp Audio Source, A2DP {profile[1].value >> 8}.{profile[1].value & 0xff}, psm {psm:04x}")
            say(f"headset: sdp {len(found)} records")


def fresh_on_connect(transport):
    """Each new connection starts the H4 parser fresh, as a chip's UART does
    after BT_ON switched it off and on (redox-rpi #1563). Bumble's tcp-server
    keeps one parser for all connections: when a QEMU run ended in the middle
    of a packet, the next run's first bytes completed that packet, and every
    packet after it was read out of frame."""
    sink, parser = transport.sink, transport.source.parser

    class Fresh(type(sink)):
        @property
        def transport(self):
            return self.__dict__.get("_transport")

        @transport.setter
        def transport(self, value):
            if value is not None:
                if parser.state != type(parser).NEED_TYPE:
                    say(f"chip: new connection, {len(parser.packet)} bytes of an unfinished packet dropped ({parser.bytes_needed} missing)")
                parser.reset()
            self.__dict__["_transport"] = value

    current = sink.transport
    sink.__class__ = Fresh
    sink.transport = current


async def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--port", type=int, default=12500)
    parser.add_argument("--kinds", default="keyboard")
    parser.add_argument("--passkey")
    parser.add_argument("--keys")
    parser.add_argument("--audio", help="the headphones append the SBC frames they hear to this file")
    parser.add_argument("--private", action="store_true")
    parser.add_argument("--running", action="store_true")
    parser.add_argument("--ask", type=int)
    parser.add_argument("--do")
    args = parser.parse_args()
    if args.keys:
        os.makedirs(args.keys, exist_ok=True)

    link = LocalLink()
    # Kept here, or Python would drop them.
    devices = [await start_device(link, i, kind, args) for i, kind in enumerate(args.kinds.split(","))]

    # A program that connects again finds the same chip.
    async with await open_transport(f"tcp-server:127.0.0.1:{args.port}") as transport:
        fresh_on_connect(transport)
        chip = Chip("chip", host_source=transport.source, host_sink=transport.sink, link=link, public_address="C0:C1:C2:C3:C4:C5")
        chip.headsets = [d for d in devices if d.classic_enabled]
        # The Pi 400's classic buffers: a media packet goes in one piece.
        chip.acl_data_packet_length, chip.total_num_acl_data_packets = 1021, 8
        if args.running:
            chip.hci_revision = 0x1158
        say(f"ready, {len(devices)} devices")
        if args.do:
            await obey(args.do, chip, devices)
        await asyncio.get_running_loop().create_future()


asyncio.run(main())
