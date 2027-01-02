# Experiment: Bluetooth

Issue [#54](https://github.com/redox-rpi/redox-rpi/issues/54), epic
[#1027](https://github.com/redox-rpi/redox-rpi/issues/1027). The first steps
to Bluetooth on the Pi 3B+: a daemon that starts the Bluetooth half of the
Wi-Fi/Bluetooth chip (CYW43455, Bluetooth part BCM4345C0), loads its
firmware, scans for devices and pairs with keyboards, mice and game
controllers over Bluetooth LE. What a paired device sends is not used: there
is no input over Bluetooth. Bluetooth Classic is not covered.

```bash
scripts/build-image.sh --experiment bluetooth
scripts/build-image.sh --experiment wifi --experiment bluetooth   # both
scripts/build-image.sh --experiment pi400 --experiment pi400-mem --experiment wifi --experiment bluetooth   # Pi 400
scripts/build-image.sh --zero2w --experiment bluetooth   # Pi Zero 2 W
```

**Pi 400** ([#1330](https://github.com/redox-rpi/redox-rpi/issues/1330)):
the same pins, mini UART and BT_ON line (pin 0 of the firmware GPIO
expander). Its chip is a CYW43456 (Bluetooth part BCM4345C5) with the file
`BCM4345C5.hcd`; `bt up` and btd pick the file by the chip's subversion
(Read Local Version: `6119` BCM4345C0, `6606` BCM4345C5). GPIO 43 is the
SPI flash's chip select there, not a sleep clock; the driver only reads the
clock manager, so it is never touched. Not yet tested on a Pi 400.

**Pi Zero 2 W** ([#1329](https://github.com/redox-rpi/redox-rpi/issues/1329)):
the same pins and mini UART (its `config.txt` has `dtoverlay=disable-bt`
too), and GPCLK2 on GPIO 43 as the sleep clock, which the firmware starts
(Pi test 713: 32768 Hz from the oscillator). The power lines are SoC pins,
not the firmware expander: BT_ON is GPIO 42 (`shutdown-gpios` of the
bluetooth node in `bcm2710-rpi-zero-2-w.dtb`) and WL_ON GPIO 41. `bt` and
btd switch them through `bcm2835-gpiod` (`/scheme/gpio/42/value`); WL_ON is
only raised, never cycled, so Wi-Fi keeps its chip. The file follows the
chip's subversion as in Linux, then the board, as Raspberry Pi OS links it
for the Zero 2 W: subversion `410c` (BCM43430B0) takes `BCM43430B0.hcd`,
subversion `2209` (BCM43430A1) takes Synaptics' `SYN43430A1.hcd`, and
`2310` (BCM4343A2) takes `BCM4343A2.hcd`. The lab Zero (Wi-Fi chip
`0xa9a6`, `43436s` files) answers `2209` (Pi test 1293). Its devicetree
node has no `brcm,requires-autobaud-mode`, so the chip answers at 115200
baud as on the 3B+; an unknown subversion takes the board's file (type
`0x12`). `zero-qemu-check.sh` plays the `410c` chip in QEMU (the file pick
only; QEMU's board is a 3B and has no Zero power lines).

## Hardware

- **UART:** the chip sits on GPIO 30 (CTS), 31 (RTS), 32 (TX) and 33 (RX).
  The serial console keeps the PL011 on GPIO 14/15 (`dtoverlay=disable-bt`
  in `config.txt`), so Bluetooth gets the mini UART (AUX) on ALT5 of those
  pins. This is the split of Linux's `miniuart-bt` overlay.
- **Flow control:** RTS and CTS, asserted low. With the reset levels
  (`auto`) the chip never answers.
- **Power:** BT_ON is pin 0 of the firmware's GPIO expander, WL_ON (the
  Wi-Fi half) pin 1. The chip answers only with both on, and needs about a
  second after power-on before the first Reset.
  - `bt up` empties the UART's send FIFO while the chip is off. A command
    sent earlier would wait there and reach the chip as it starts.
  - If Reset fails, `bt up` starts the chip again, up to three times. Once
    a garbled byte has put the chip out of step, only a new start helps.
- **Baud rate:** derived from the VPU core clock, which moves between 250
  and 400 MHz with the ARM clock. The firmware's `clocks` file can say
  250 MHz while it *measures* 400, so the driver uses the measured rate.
  - While `bt_power` is on, the governor `ondemand` keeps the ARM clock at
    its maximum, so the core clock stays put. This costs some idle power.
  - `bt` gives the driver the measured clock again before each command.
  - If the firmware throttles the clock (undervoltage, heat), HCI gets
    garbled; then `/scheme/rpi-firmware/throttled` is not 0.

How each of these was found is in the comments of #54 (Pi test 109).

## Together with Wi-Fi

Both halves share the chip and WL_ON:

- `bt up` switches WL_ON on if it is off and never switches it off, so
  Wi-Fi that is already running keeps running.
- The Wi-Fi driver switches WL_ON off and on when Wi-Fi is turned on, and
  off when it is turned off. That resets the Bluetooth half too (firmware
  build 0). `btd` starts the chip again: within seconds while a device is
  paired, otherwise at the next request or during a scan.

## What is in it

The parts in base are default patches, so an image without this experiment
has them too and Bluetooth can come as packages
([#1339](https://github.com/redox-rpi/redox-rpi/issues/1339)).

- **Default base patch `0275`, `rpi-firmwared`** (module `bluetooth.rs`):
  `/scheme/rpi-firmware/bt_power` (`1`/`0`), `bt_power_config` and
  `core_clock` (the measured core clock). Pi 3B+ and, with base `0286`,
  Pi 400, except `core_clock`. `wifi_power` is base `0187`.
- **Default base patch `0276`, `bcm2835-btuartd`:** the source of the mini UART
  driver. Base neither builds nor starts it.
- **Default base patch `0285`, `bcm2835-gpiod`:** pulls on the BCM2711,
  which has other pull registers; before it, the pulls of GPIO 30 and 33
  were lost on the Pi 400.
- **Package `bluetooth`** ([recipe](recipes/other/bluetooth/recipe.toml)):
  builds the driver from base's source and starts it with
  `50_bcm2835-btuartd.service`. It serves the scheme `btuart`:

  | Path | Read | Write |
  |---|---|---|
  | `data` | received bytes; see below | sends the bytes |
  | `baud` | baud rate (115200 at start) | sets it |
  | `clock` | core clock in Hz, then `firmware` or `hand` | a rate sets it by hand; `firmware <rate>` only without one; `firmware` alone gives control back |
  | `flow` | `auto-low` (start setting), `auto` or `none` | sets it |
  | `status` | CTS, RTS, FIFO levels, registers, `lost` bytes, read `events`, `empty_reads` | – |
  | `lpo` | the 32 kHz sleep clock on GPIO 43 | – |

  The receive FIFO has 8 bytes and fills in 0.7 ms at 115200 baud, in
  87 µs at 921600 (flow control stops the chip before it overflows). The
  receive thread therefore only yields while the port is in use (half a
  second after a write or a waiting read, 10 ms after a received byte) and
  sleeps otherwise.

  Only one program can have `data` open; the next one gets `EBUSY`. Opened
  with `O_NONBLOCK`, a read without data gives `EAGAIN` at once, and a read
  event comes when the first byte arrives in the empty buffer. A program
  reads until `EAGAIN` and then waits for the event (`poll`, or an event
  queue). Without `O_NONBLOCK` a read waits up to 100 ms and then returns 0
  bytes; nothing else gets through to the driver in that time.
- **Adapter `bcm-hcid`** (`tools/bt`, started by `51_bcm-hcid.service`,
  [#1497](https://github.com/redox-rpi/redox-rpi/issues/1497) decision 5):
  everything that is Pi and Broadcom. It switches the chip on and off,
  sets the UART's clock, loads the firmware and raises the rate (above),
  and serves the chip as a Bluetooth adapter: the first free scheme
  `hci<n>`, on a Pi `hci0`, for root only. Other transports (a USB
  adapter later, `hci-tcpd` for tests) serve `hci1` and on.

  | Path | Read | Write |
  |---|---|---|
  | `data` | one H4 packet (type byte, then the packet) per read, or `EAGAIN`; a read event when one comes | one H4 packet |
  | `ctl` | `key value` lines: `transport` (`bcm-uart`), `ready` (`yes`/`no`), `starts`, `speed` (baud, `-` when off), `firmware` build, `error` | `power on`, `power off`, `reset [baud]` |
  | `log` | the steps of the last start | – |

  `data` is for one program at a time (`EBUSY`). Opening it asks the chip
  its version first: a chip that was reset (switching Wi-Fi does that) or
  does not answer gets its firmware again, and a `data` opened before
  then gives `EIO`, so its program opens it again. BT_ON alone does not
  reset the chip while WL_ON stays on (Pi test 1279), so `power off` first
  sets the chip back to 115200 baud, and a start whose Reset gets no
  answer tries the fast rates too. When WL_ON goes off (Wi-Fi switched off)
  the whole chip loses its power: `bcm-hcid` watches WL_ON and starts the
  chip again without sending it anything at the fast rate. The chip is off until
  a program writes `power on` or `reset`; `power off` also lets go of the
  UART. The keys of `ctl` are only ever added, never renamed.
- **Daemon `btd`** (`tools/bt`, started by `51_btd.service`): talks
  standard HCI to an adapter, the first `hci<n>` that is ready, else the
  first one, which it switches on; it knows no chip and no board. It serves
  the scheme `bt`, for root only:

  | Path | Use |
  |---|---|
  | `status` | `chip` (`off`, `starting`, `on` or `failed`), `firmware` build, the `adapter` and its `baud` rate, `connected` devices, adapter `starts` |
  | `control` | one session at a time, others get `EBUSY`: write a request, read the answer lines up to `done` or `error <text>` |

  | Request | Answer lines |
  |---|---|
  | `scan <seconds>` (1 to 60) | the devices and the counts |
  | `pair` | `device <number> <kind> <name>` per device, then `choose`; after `choose <number>`: `passkey <six digits>` if the device asks for one |
  | `list` | `<number> <kind> <name> (passkey)` or `(no passkey)` per paired device, with `, connected` in the brackets if it is |
  | `forget <number>` | none |

  A read of `control` without an answer gives `EAGAIN`; a read event comes
  with the answer. Closing the file cancels the request within a second.
  While a device is paired, the chip is on and `btd` holds the adapter's
  `data` ([below](#connecting-again)). Otherwise the chip is off until the
  first request and goes off again a minute after the last one (`power
  off`), and `btd` holds `data` only during a request. It logs no names, addresses, keys or
  passkeys.
- **Classic next to LE** ([#1497](https://github.com/redox-rpi/redox-rpi/issues/1497)
  step 2b, `tools/bt/src/classic.rs`): TrouBLE is an LE host only, so
  `btd` splits the adapter's packets below it. Classic events, the ACL data
  of classic links (by handle), SCO and the answers to classic commands go
  to the classic side; Number Of Completed Packets is split by handle;
  everything else goes to TrouBLE. Both write whole packets only, and the
  classic events are added to TrouBLE's event mask. After TrouBLE's own
  setup, `btd` switches on extended inquiry results, Secure Simple Pairing,
  the class of device (Computer, Desktop) and page scan, and logs
  `classic: …` with the ACL and LE buffer sizes (an LE size of 0 would mean
  LE shares the ACL buffers). `bt inquiry` and `bt scan --classic` go
  through `btd` when it runs.
- **Classic pairing** ([#1497](https://github.com/redox-rpi/redox-rpi/issues/1497)
  step 3): `bt pair` runs an inquiry next to the LE scan and also lists
  classic audio devices (headphones, headsets, loudspeakers). Secure Simple
  Pairing: Just Works for a device without a display; for one with a
  display, `bt pair` shows the number and asks `1 = yes, 0 = no`. The link
  key goes into the key file (version 2, address kind 2, with the class of
  device; version 1 files are still read). `btd` pages a paired device
  that is missing with its stored key, accepts connections only from paired
  devices, and gives no new key to a paired device that lost its own.
  `classic-qemu-check.sh` checks pairing, connecting again (after the device
  was away and after a restart) and `bt forget` against Bumble headphones.
- **L2CAP on classic links** ([#1497](https://github.com/redox-rpi/redox-rpi/issues/1497)
  step 4, `tools/bt/src/l2cap.rs`): the signaling channel, channels in
  basic mode with the MTU agreed (we take 1021), ACL fragments split to the
  chip's packet length and joined. Fragments go out only as the chip has
  buffers free (Number Of Completed Packets). A channel other than SDP's
  needs an encrypted link. The other side may open none yet (step 5 adds
  SDP). Test: `bt l2cap <number> [psm] [times] [bytes]` opens and closes a
  channel to a paired device `times` times and reports the channels left.
- **SDP** ([#1497](https://github.com/redox-rpi/redox-rpi/issues/1497)
  step 5, `tools/bt/src/sdp.rs`): a server with our A2DP Source record
  (A2DP 1.4, AVDTP 1.3 on PSM 0x0019) on SDP's PSM, which the other side may
  open without encryption, and a client: `bt info <number>` lists a paired
  classic device's services (classes, profiles, protocols, features; no
  names the device chose).
- **AVDTP** ([#1497](https://github.com/redox-rpi/redox-rpi/issues/1497)
  step 7, `tools/bt/src/avdtp.rs`): `bt audio <number>` sets an SBC stream
  to paired headphones up (the best settings they take at 44.1 kHz, bitpool
  up to 53) and hands it to btaudio
  ([`patches/experiments/btaudio`](../btaudio/)); `audio-output bt` then
  plays there, `bt audio off` ends it. The QEMU check plays a tone to
  Bumble's A2DP sink and decodes what it heard with libsbc.
- **API** ([#1497](https://github.com/redox-rpi/redox-rpi/issues/1497)
  step 9, [`tools/bt/API.md`](../../../tools/bt/API.md)): any user reads
  `/scheme/bt/status`, `devices` and `events`; root and the group
  `bluetooth` (with `user` in it) use `control`, which adds `connect` and
  `disconnect` (held until `connect`). btd starts the stream by itself when
  paired headphones connect. `api-qemu-check.sh` runs the cycle as `user`
  through the API only.
- **Tool `bt`** (`tools/bt`), HCI in the UART framing (H4). The first four
  commands ask `btd`; the others talk to the adapter themselves (the first
  ready one; the UART itself when no adapter runs), for debugging. `bt up`
  asks the adapter for `reset` and prints its `log`; `bt diag` switches
  it off and uses the UART:

  ```
  bt pair               pair a keyboard, mouse or game controller
  bt list               the paired devices
  bt forget <number>    delete a paired device and its key
  bt scan [seconds]     LE scan, active (default 5 s), through btd if it runs
  bt up [baud]          power cycle, reset, load the firmware, reset, then
                        the fastest UART rate that works (or the one given)
  bt info               version, firmware build, address, name, UART rate
  bt loopback [KiB]     HCI local loopback, 1024 KiB by default
  bt inquiry [seconds]  classic inquiry (default 5 s)
  bt cmd 1001 [bytes]   any HCI command (hex), prints the answer
  bt diag               pins, lines, clocks, Reset with each flow setting
  ```

  `bt up` loads the firmware as Linux's btbcm does: Download Minidriver
  (fc2e), the file's Write RAM records (fc4c), Launch RAM (fc4e), a pause,
  Reset. The firmware build goes from 0 (ROM) to the file's build.

  Then it raises the UART rate ([#1497](https://github.com/redox-rpi/redox-rpi/issues/1497)
  step 1): Update UART Baud Rate (fc18) with 921600, then the mini UART,
  then three Read Local Version at the new rate. If the chip refuses the
  command, it stays at 115200. If it does not answer at the new rate, the
  chip is started again and 460800 is tried, then 115200. A power cycle sets
  the mini UART back to 115200, the chip's rate after power-on. `btd`
  starts the chip the same way. `bt up 115200` keeps the start rate.

  `bt loopback` checks the UART in both directions at its rate: in the
  chip's local loopback mode (1802) every ACL packet comes back. It sends
  the packets (1021 bytes, up to 8 ahead), compares what comes back, and
  prints lost and wrong packets, the rate, and the driver's `lost` count.
  Run it after `bt up` while `btd` holds no device; it resets the chip
  at the end.
- **Package `bt-firmware`** (`tools/bt-firmware`): `BCM4345C0.hcd`,
  `BCM4345C5.hcd` (Pi 400), `BCM43430B0.hcd`, `BCM4343A2.hcd` and
  `SYN43430A1.hcd` (Zero 2 W) and the Cypress licence, downloaded at build
  time from
  [RPi-Distro/bluez-firmware](https://github.com/RPi-Distro/bluez-firmware)
  (pinned commit, checked by SHA-256) and never kept in this repository
  (Cypress licence; `SYN43430A1.hcd` under Synaptics' end-user licence,
  text in that package's `debian/copyright`).

- **Tool `legotrain`** (`tools/bt/src/bin/legotrain.rs`): drives a LEGO
  train through `btd` ([below](#lego-train)).

`bt scan` and `bt info` print names and addresses of real devices. Keep
them out of reports; `bt scan 10 | grep ^scan:` prints only the count.

## Pairing

```
# bt pair
Put the device in pairing mode. Looking for devices ...
  1 keyboard <name>
  2 gamepad <name>
Number: 1
Connecting ...
Type 123456 on the keyboard, then Enter.
Paired. It connects by itself from now on.
```

- **The host is [TrouBLE](https://github.com/embassy-rs/trouble)**, a
  Bluetooth LE stack in Rust (`tools/bt/src/pair.rs`). Only LE Secure
  Connections is built in; a device that knows only the older method is
  refused.
- **The list** has the devices that offer the HID service or say they are an
  input device, the one with the strongest signal first.
- **When:** only while `bt pair` runs. `btd` never advertises, so no device
  can connect to the Pi or start a pairing.

Anyone nearby can answer a pairing without a passkey, or pass it on. So
(`rules.rs`):

1. A keyboard is paired only with a passkey. One that does not ask for it is
   refused and nothing is stored.
2. A device paired without a passkey may be a game controller or a mouse,
   never a keyboard, also when its report map has a keyboard in it. The key
   store keeps how it was paired.

**Keys** (`store.rs`) are in `/scheme/data/bluetooth/devices` if the image has
a data partition, else in `/etc/bluetooth/devices`. The folder has mode
`0700` and the file `0600`; `btd` refuses a file that other users can read.
A change writes a new file, syncs it and renames it. The card is not
encrypted: whoever has the card can read the keys.

## Connecting again

`btd` connects the paired devices whenever they show up
(`tools/bt/src/session.rs`): after a reboot, after they slept, and after a
reset of the chip. Their reports are not used yet.

- **Looking for them:** a passive scan while one is missing, with a quarter
  of the radio's time, because Wi-Fi uses the same antenna. Devices that
  change their address are recognized by their identity key.
- **Encryption:** with the stored key only. A device that lost its key is not
  paired again by itself: `bt forget`, then `bt pair`.
- **Who starts it:** many devices ask for the encryption right after the
  connection. If that comes while ours has started, TrouBLE gives up the
  connection ([its issue 689](https://github.com/embassy-rs/trouble/issues/689)).
  So `btd` leaves the first 0.3 s to the device, and 2 s at the next try if
  that failed. It keeps the longer time for a device that needs it.
- **Failures:** the next try comes after 1 s, then 2 s, and so on up to a
  minute. The log has only the first one.
- **The chip:** `btd` asks it every 5 s whether its firmware still runs, and
  starts it again if not.
- **Requests** go on in the same session, so a keyboard stays connected while
  another device is paired or `bt scan` runs.
- **Cost:** the ARM clock stays at its maximum while a device is paired, see
  *Baud rate* above.

`bt`'s debug commands (`up`, `info`, `cmd`, `inquiry`, `diag`) do not work
while a device is paired: `btd` has the chip.

## LEGO train

`legotrain` drives a LEGO Powered Up train (#1331): the train hub 88009 with a
train motor, or a Duplo train. It talks LEGO's published
[LEGO Wireless Protocol 3.0](https://lego.github.io/lego-ble-wireless-protocol-docs/)
over GATT (`tools/bt/src/lego.rs`, `train.rs`). The hub needs no pairing.

```
legotrain scan [seconds]          the train hubs nearby, by kind and signal
legotrain                         connect, then type a speed (-100 to 100),
                                  s (stop), b (battery) or q (quit)
legotrain run <speed> <seconds>   drive this long, then brake
legotrain battery                 the hub's battery in per cent
```

- **Finding the hub:** press its button so that its light flashes. `btd`
  takes the strongest hub that advertises with LEGO's company identifier and
  the system type of a train hub (0x41) or a Duplo train (0x20).
- **Motors:** the hub says what is plugged in. Every port with a train
  motor, a simple motor or the Duplo train's motor gets the speed. If the hub
  says nothing, port A does.
- **Stop:** `s`, `0` and `stop` brake. When `legotrain` ends, also with
  Ctrl-C, `btd` brakes the motors and lets go of the hub: the program's
  `control` is closed.
- **Lost connection:** `legotrain` says so and ends. What the motor does then
  is up to the hub.
- **btd:** requests `hubs <seconds>` and `train`, then `speed <n>`, `stop` and
  `battery` while the train is driven. Paired devices stay connected
  meanwhile. Names and addresses are never shown, only the kind of hub.

`train-check.sh` drives a hub that `partner.py` plays (kind `legohub`) through
the same code that `btd` runs: scan, speed, battery, stop, the brake at the
end, and a hub that goes away.

## Pairing checks

Both need the source of [Bumble](https://github.com/google/bumble)
(Apache-2.0) and no installation. Its pairing code is independent of
TrouBLE's. [`partner/partner.py`](partner/partner.py) plays the chip and the
devices with it.

```bash
export BUMBLE=<folder>
patches/experiments/bluetooth/pair-check.sh               # build host, 4 min
patches/experiments/bluetooth/train-check.sh              # LEGO train, build host, 1 min
patches/experiments/bluetooth/pair-qemu-check.sh [image]  # btd and bt in QEMU
```

Both also let a paired device sleep and reset the chip. The QEMU check boots
the same card a second time. The played devices can ask for the encryption
early or at the worst moment (`--ask`).

## QEMU

```bash
patches/experiments/bluetooth/qemu-check.sh [image]
```

QEMU has the mini UART but no Bluetooth chip.
[`fake-hci.py`](fake-hci.py) plays the chip on a TCP port, and
[`qemu-check.sh`](qemu-check.sh) connects the mini UART to it
(`qemu-raspi3b.sh --mini-uart`) and runs every `bt` command. QEMU's board
is a 3B without `bt_power`, so the power lines, flow control and the baud
rate can only be tested on a Pi.

```bash
BUMBLE=<bumble source> patches/experiments/bluetooth/transport-qemu-check.sh [image]
```

[`transport-qemu-check.sh`](transport-qemu-check.sh) checks the adapter seam:
`hci-tcpd` connects over QEMU's user network to Bumble's chip
([`partner.py`](partner/partner.py), firmware already running) and serves
`hci1`, while `bcm-hcid`'s `hci0` stays off; `bt info`, `bt scan` and
`btd` work through `hci1`.

## On the Pi

Serial console only, no wiring:

```
bt up
bt info
bt scan 10 | grep ^scan:
grep lost /scheme/btuart/status
cat /scheme/rpi-firmware/throttled
```

`bt up` shows `firmware build 0`, the record count, a non-zero build and
`up`. The scan counts the devices that advertise nearby. `lost` and
`throttled` stay 0. If `bt up` reports "no answer to HCI command 0c03", the
chip is not talking; `bt diag` shows the lines and clocks.
