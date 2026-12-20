# Experiment: Bluetooth

Issue [#54](https://github.com/redox-rpi/redox-rpi/issues/54), epic
[#1027](https://github.com/redox-rpi/redox-rpi/issues/1027). The first steps
to Bluetooth on the Pi 3B+: a daemon that starts the Bluetooth half of the
Wi-Fi/Bluetooth chip (CYW43455, Bluetooth part BCM4345C0), loads its
firmware and scans for devices. There is no Bluetooth stack: no pairing, no
L2CAP, no keyboards or gamepads.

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
  build 0). `btd` notices it at the next request, or during a scan, and
  starts the chip again.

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
  | `control` | one session at a time, others get `EBUSY`: write `scan <seconds>` (1 to 60), read the answer lines up to `done` or `error <text>` |

  A read of `control` without an answer gives `EAGAIN`; a read event comes
  with the answer. Closing the file cancels the scan within a second.
  The chip is off until the first request and goes off again a minute after
  the last one. `btd` holds the UART only during a request. It logs no
  names and no addresses.
- **Tool `bt`** (`tools/bt`), HCI in the UART framing (H4). `bt scan` asks
  `btd`; the other commands talk to the chip themselves, for debugging:

  ```
  bt up                 power cycle, reset, load the firmware, reset
  bt info               version, firmware build, address, name
  bt scan [seconds]     LE scan, active (default 5 s), through btd if it runs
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

`bt scan` and `bt info` print names and addresses of real devices. Keep
them out of reports; `bt scan 10 | grep ^scan:` prints only the count.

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
