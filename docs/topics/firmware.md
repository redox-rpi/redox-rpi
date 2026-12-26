# Firmware interface

## State

- `rpi-firmwared` (base patch `0018`) talks to the VideoCore firmware over
  the mailbox and serves `/scheme/rpi-firmware`: model, memory, clocks,
  temperature, throttling. See [rpi-firmware.md](../rpi-firmware.md).
- The ARM clock runs at its maximum (1400 MHz on the 3B+, twice as fast as
  600 MHz), and undervoltage or overheating is logged (base patch `0021`,
  [#20](https://github.com/redox-rpi/redox-rpi/issues/20), Pi tests #13 and
  #19: 0 of 7000 starts failed at 1400 MHz with the x18 fix).
- The ARM clock follows the load (ondemand governor in `rpi-firmwared`,
  base patch `0040`, kernel patch `0040` for exact CPU times;
  [#23](https://github.com/redox-rpi/redox-rpi/issues/23), Pi test #93):
  600 MHz at idle 96 % of the time, 1400 MHz under load, program starts as
  fast as with the fixed maximum. `/scheme/rpi-firmware/governor` shows
  the mode and the time at each rate; `performance` and `powersave` fix
  the clock. See [the experiment notes](../../patches/experiments/cpu-ondemand/README.md).
- The mode at boot comes from `/etc/rpi-firmware/governor` if it exists
  (`ondemand`, `performance`, `powersave`, or a rate in Hz, `max`, `min`
  for a fixed clock), set by `15_rpi-governor.service` with
  `/usr/lib/rpi-firmware/governor.ion` (`config/raspi3bp-sdcard.toml`,
  Pi test #161). Without the file the clock follows the load.
- `reboot` through the watchdog (kernel patch `0002`).
- `cputop` CPU time per thread with wakeups (kernel experiment `cputop`,
  `sys:cputime`, PR [#210](https://github.com/redox-rpi/redox-rpi/pull/210)):
  a `WAKE/s` column, `-w`, interrupts per second. Pi test #239, 5 min idle:
  `dwc2d` 2.5 % and 76 wakeups/s, `netstack` 27/s.
- Ethernet speed and firmware clocks (PR
  [#203](https://github.com/redox-rpi/redox-rpi/pull/203)): experiment
  `eth-speed` (`echo 100 > /tmp/dwc2d-link`, `/etc/eth-speed` at boot;
  100 Mbit/s saves about 0.35 W at idle, Pi test #228) and `clock-states`
  (which firmware clocks run). PR
  [#215](https://github.com/redox-rpi/redox-rpi/pull/215): eth-speed looks
  at the link file every 5 s (about 6 fewer `dwc2d` wakeups/s).
- `dwc2d` at idle (PR [#212](https://github.com/redox-rpi/redox-rpi/pull/212),
  base `0121`): hotplug rescan every 3 s, link read every 5 s, wakeups by
  source in `/tmp/dwc2d-wakeups`. A keyboard poll that waits on the
  controller interrupt failed (Pi test #243: split transactions behind the
  hub need about 7 interrupts per poll), so with the low-speed keyboard in,
  idle stays at about 2.2 % of a core.
- LAN7800 multicast hash filter with netstack's groups as default (PR
  [#218](https://github.com/redox-rpi/redox-rpi/pull/218), base `0085`):
  before it the adapter accepted all multicast, and every mDNS, SSDP and
  IPv6 frame woke `dwc2d` and `netstack`. Pi test #247: `dwc2d` 108 to 81
  wakeups/s, `netstack` 60 to 30.

## In progress

- Bluetooth, [#54](https://github.com/redox-rpi/redox-rpi/issues/54),
  see below.
- `cputop` ([#58](https://github.com/redox-rpi/redox-rpi/issues/58)): CPU
  time per core and per thread over an interval, to find what keeps a core
  busy; the per-thread wakeups are in State.
- Power-saving mode ([#126](https://github.com/redox-rpi/redox-rpi/issues/126)),
  experiment `power-save`: `rpi-firmwared` `display` (HDMI power off/on,
  blank) and `power_domains`. Pi test 147: idle 3.23 W on the stable image,
  2.99 W with the ondemand governor; blanking, HDMI off, LEDs off, unused
  power domains and `powersave` each changed less than 0.1 W. Idle cores
  already sleep (`wfi`). What still wakes them most is `dwc2d` (#104).
  Ethernet speed, `dwc2d` idle and the multicast filter are in State.
  Next: EEE on the LAN7800 and gating clocks that run for nothing.

- `socdump` ([#224](https://github.com/redox-rpi/redox-rpi/issues/224),
  [tools/socdump](../../tools/socdump/README.md)): a
  read-only tool that decodes the PLLs, clock manager clocks and GPIO pins
  (BCM2837 table; chip, address and crystal come from the devicetree) and
  compares the rates with `/scheme/rpi-firmware/clocks` (`socdump check`).
  Real Pi (test #261): ARM, EMMC and UART match the firmware exactly; the
  HDMI pixel clock reads 148.5 MHz (1080p60), the first reference value for
  HDMI. `vpu`, `h264`, `isp` and `sdram` are driven by the firmware outside
  the clock manager (`fw`). Reference dump in `tools/socdump/reference/`.
  Steps 3 and 5 (branch `socdump-display`): `socdump display` decodes the
  HVS channels and planes, the pixel valves and HDMI; `socdump diff`
  compares two register dumps. Pi test row 337 took the 1080p display
  reference; 720p waits for a card visit (`hdmi_mode` in the card's
  `config.txt`).

## Bluetooth

[#54](https://github.com/redox-rpi/redox-rpi/issues/54), epic
[#1027](https://github.com/redox-rpi/redox-rpi/issues/1027), experiment
[`bluetooth`](../../patches/experiments/bluetooth/README.md): the Bluetooth
half of the Pi 3B+ Wi-Fi/Bluetooth chip (CYW43455) over the mini UART.

- `rpi-firmwared` has `bt_power` (BT_ON) and `core_clock` (the measured core
  clock, which the baud rate follows), in every image (base patch `0275`).
  While `bt_power` is on, the governor `ondemand` keeps the maximum clock;
  the line `held` in `/scheme/rpi-firmware/governor` shows it.
- Driver `bcm2835-btuartd` serves `/scheme/btuart`. Its source is in base
  (`0276`), but base neither builds nor starts it; the package `bluetooth`
  does. So Bluetooth needs no image of its own.
- Tool `bt`: firmware upload, chip info, LE scan, classic inquiry, raw HCI
  commands.
- The chip needs BT_ON and the Wi-Fi half's WL_ON, and its flow control
  lines asserted low.

It has no Bluetooth stack (L2CAP, pairing, GATT, HID), runs at 115200 baud
and covers the 3B+; the Pi 400 has the code but is not tested yet
([#1330](https://github.com/redox-rpi/redox-rpi/issues/1330)).

## Later

- Throttle watch: fewer lines for the soft temperature limit (59 in 30
  minutes under load); show the measured ARM clock (tag `0x30047`) next to
  the requested one.
- [#21](https://github.com/redox-rpi/redox-rpi/issues/21) a common DMA plan for the Pi, including the BCM2835 DMA
  controller and the firmware's channel mask (milestone v0.4.0). Draft:
  [topics/dma.md](dma.md) on branch `dma-plan`.
- [#7](https://github.com/redox-rpi/redox-rpi/issues/7) power off, v0.5.0 or later (not needed for now).
- Power domains, GPIO expander, DMA channel mask, display, VCHIQ
  ([wish list](../../ROADMAP.md#wish-list-help-wanted)).
