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
```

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

- **Base patch `0001`, `rpi-firmwared`** (module `bluetooth.rs`):
  `/scheme/rpi-firmware/bt_power` (`1`/`0`), `bt_power_config` and
  `core_clock` (the measured core clock). Pi 3B+ only, except `core_clock`.
  `wifi_power` is a default patch (base `0187`).
- **Base patch `0002`, `bcm2835-btuartd`:** the source of the mini UART
  driver. Base neither builds nor starts it.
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

  The receive FIFO has 8 bytes and fills in 0.7 ms at 115200 baud. The
  receive thread therefore only yields while the port is in use (half a
  second after a write or a waiting read, 10 ms after a received byte) and
  sleeps otherwise.

  Only one program can have `data` open; the next one gets `EBUSY`. Opened
  with `O_NONBLOCK`, a read without data gives `EAGAIN` at once, and a read
  event comes when the first byte arrives in the empty buffer. A program
  reads until `EAGAIN` and then waits for the event (`poll`, or an event
  queue). Without `O_NONBLOCK` a read waits up to 100 ms and then returns 0
  bytes; nothing else gets through to the driver in that time.
- **Daemon `btd`** (`tools/bt`, started by `51_btd.service`): owns the chip
  and serves the scheme `bt`, for root only:

  | Path | Use |
  |---|---|
  | `status` | `chip` (`off`, `starting`, `on` or `failed`), `firmware` build, `connected` devices, chip `starts` |
  | `control` | one session at a time, others get `EBUSY`: write a request, read the answer lines up to `done` or `error <text>` |

  | Request | Answer lines |
  |---|---|
  | `scan <seconds>` (1 to 60) | the devices and the counts |
  | `pair` | `device <number> <kind> <name>` per device, then `choose`; after `choose <number>`: `passkey <six digits>` if the device asks for one |
  | `list` | `<number> <kind> <name> (passkey)` or `(no passkey, cannot type)` per paired device, with `, connected` in the brackets if it is |
  | `forget <number>` | none |

  A read of `control` without an answer gives `EAGAIN`; a read event comes
  with the answer. Closing the file cancels the request within a second.
  While a device is paired, the chip is on and `btd` holds the UART
  ([below](#connecting-again)). Otherwise the chip is off until the first
  request and goes off again a minute after the last one, and `btd` holds
  the UART only during a request. It logs no names, addresses, keys or
  passkeys.
- **Tool `bt`** (`tools/bt`), HCI in the UART framing (H4). The first four
  commands ask `btd`; the others talk to the chip themselves, for debugging:

  ```
  bt pair [-v]          pair a keyboard, mouse or game controller
  bt list               the paired devices
  bt forget <number>    delete a paired device and its key
  bt scan [seconds]     LE scan, active (default 5 s), through btd if it runs
  bt up                 power cycle, reset, load the firmware, reset
  bt info               version, firmware build, address, name
  bt inquiry [seconds]  classic inquiry (default 5 s)
  bt cmd 1001 [bytes]   any HCI command (hex), prints the answer
  bt diag               pins, lines, clocks, Reset with each flow setting
  ```

  `bt up` loads the firmware as Linux's btbcm does: Download Minidriver
  (fc2e), the file's Write RAM records (fc4c), Launch RAM (fc4e), a pause,
  Reset. The firmware build goes from 0 (ROM) to the file's build.
- **Package `bt-firmware`** (`tools/bt-firmware`): `BCM4345C0.hcd` and its
  licence, downloaded at build time from
  [RPi-Distro/bluez-firmware](https://github.com/RPi-Distro/bluez-firmware)
  (pinned commit, checked by SHA-256) and never kept in this repository
  (Cypress licence).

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
  Bluetooth LE stack in Rust (`tools/bt/src/pair.rs`). LE Secure
  Connections is used whenever the device offers it.
- **The list** has the devices that offer the HID service or say they are an
  input device, the one with the strongest signal first.
- **The older pairing** (Bluetooth 4.0 and 4.1) is allowed for devices that
  offer nothing else, with the same rules below. `bt pair` says so before the
  passkey: somebody who records the radio during this pairing can calculate
  the key, also with a passkey, and read what the device sends later. At any
  other time nobody nearby can. `bt list` shows `older pairing`. A key of
  fewer than 16 bytes is refused, and a paired device that comes back can
  never start this pairing.
- **Which devices:** Bluetooth LE. If the scan finds nothing, `bt pair` also looks for input devices
  that have only classic Bluetooth, for about 5 s, and says so if there is
  one. They cannot be paired.
- **If it fails:** `bt pair` says whether the device refused. `btd` logs one line for each try, without names and
  addresses: what the device offers (`io`, `secure-connections`, `mitm`,
  `bonding`, `key-size`) and who ended it, with the reason.
- **Each step:** `bt pair -v` shows them on the screen and logs them: what the
  scan found (address type, appearance, services, signal), the pairing
  request and response of both sides with their flags, each packet of the
  pairing by its name, and which side ended it. No names, addresses, keys or
  passkeys.
- **When:** only while `bt pair` runs. `btd` never advertises, so no device
  can connect to the Pi or start a pairing.

Anyone nearby can answer a pairing without a passkey, or pass it on. So
(`rules.rs`):

1. A device that is only a keyboard is paired only with a passkey. Without
   one it is refused and nothing is stored.
2. A device paired without a passkey may be a game controller or a mouse,
   never a keyboard, whatever it says it is. If it has a keyboard too, such as
   a remote control with a mouse, `bt pair` says that it cannot type, and
   `btd` drops all its keys, also after it came back or changed its report
   map. The key store keeps this; only pairing again with a passkey lifts it.

Volume and other media keys are not passed on from any device yet.

**Keys** (`store.rs`) are in `/scheme/data/bluetooth/devices` if the image has
a data partition, else in `/etc/bluetooth/devices`. The folder has mode
`0700` and the file `0600`; `btd` refuses a file that other users can read.
Version 2 of the file also has what the older pairing needs (EDIV and Rand).
`btd` reads version 1 too and writes version 2 at the next change; an older
`btd` refuses version 2 and says so.
A change writes a new file, syncs it and renames it. The card is not
encrypted: whoever has the card can read the keys.

## Connecting again

`btd` connects the paired devices whenever they show up
(`tools/bt/src/session.rs`): after a reboot, after they slept, and after a
reset of the chip.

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

## Typing

`btd` reads the reports of a connected keyboard (`tools/bt/src/keys.rs`) and
gives the keys to `inputd`, as the USB driver does. Layout, consoles and
programs work as with a USB keyboard.

- **Reports:** `btd` reads them as the keyboard's report map describes them,
  with a slot per pressed key or a bit per key. The fixed boot format is
  optional over Bluetooth LE, so it is not used. Media keys and the Caps Lock
  light are not supported.
- **Device without a passkey:** it cannot type, whatever it sends and whatever
  its report map says. Keys can only come out of `Keyboard::report`, which
  knows how the device was paired. The log says once per connection that keys
  were ignored.
- **Key repeat:** after 0.5 s, 30 times a second, as for USB.
- **Lost connection:** all keys are let go. If the keyboard goes out of reach
  with a key down, `btd` notices after 3 s, or after the time the keyboard
  asked for.
- **Busy computer:** packets that wait are taken one at a time, so no key is
  lost and none stays down.
- **Timing:** `btd` connects with 30 to 50 ms between two reports and accepts
  the timing a device asks for.
- **After a wake-up:** `btd` remembers where the reports are, so the keyboard
  works at once. After a reboot it asks the keyboard again, which takes a
  moment.
- Nothing that is typed gets into the log.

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
  `battery` while the train is driven. Paired keyboards stay connected
  meanwhile. Names and addresses are never shown, only the kind of hub.

`train-check.sh` drives a hub that `partner.py` plays (kind `legohub`) through
the same code that `btd` runs: scan, speed, battery, stop, the brake at the
end, and a hub that goes away.

## Pairing checks

They need the source of [Bumble](https://github.com/google/bumble)
(Apache-2.0) and no installation. Its pairing code is independent of
TrouBLE's. [`partner/partner.py`](partner/partner.py) plays the chip and the
devices with it.

```bash
export BUMBLE=<folder>
patches/experiments/bluetooth/pair-check.sh               # build host, 6 min
patches/experiments/bluetooth/train-check.sh              # LEGO train, build host, 1 min
patches/experiments/bluetooth/pair-qemu-check.sh [image]  # btd and bt in QEMU
patches/experiments/bluetooth/keyboard-qemu-check.sh [image]  # typing in QEMU
```

They also let a paired device sleep and reset the chip. The QEMU checks boot
the same card a second time. In the last one the keyboard logs in on the
screen console. The played devices can ask for the encryption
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
