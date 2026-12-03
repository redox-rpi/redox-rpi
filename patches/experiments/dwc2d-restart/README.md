# Restart a stuck USB controller (was experiment `dwc2d-restart`)

**Default since #835:** base `0154` (`patches/base/`) replaces this
experiment's `0084`. It needs neither `dwc2d-netstats` nor `usb-hub-drop`.
`--experiment dwc2d-restart` is still accepted and does nothing, so older
commands keep working.

## Base `0154` (#835)

Issue [#835](https://github.com/redox-rpi/redox-rpi/issues/835): after
hours on the Zero 2 W (PoE, a hub on the root port, an RTL815x adapter),
every transfer ended in `Timeout("channel halt")`, in an endless loop,
until a power cycle.

- **Stop and wait:** a channel whose transfer timed out is told to stop,
  and dwc2d waits up to 10 ms until it halts, so the next transfer never
  starts on a channel that is still busy. A channel that does not halt
  means the controller is stuck.
- **Counting:** every transfer that ends (data, NAK, stall or error) is an
  answer; one whose channel does not halt in time is a timeout, and so is
  a keyboard or mouse poll without a result after 100 ms.
  - 4 timeouts in a row across at least two devices, or 4 in a row with
    nothing answering for 3 s, or a channel that does not halt: the
    controller is stuck. (A working hub answers every rescan, each second.)
  - 5 timeouts in a row of one device while others answer: that device is
    stuck.
- **Controller restart:** one log line with the reason, the counts and a
  register dump (`GINTSTS`, `HPRT0`, `HFNUM`, `GRSTCTL`, the TX FIFO and
  queue space, `HAINT`, every channel's `HCCHAR`/`HCINT`/`HCTSIZ`); all
  devices are removed (the network adapter, keyboard and mouse go, so
  netstack and inputd see it), every channel is stopped, the host is set up
  as at start and the root port powered, and the next rescan enumerates
  the devices again. The first restart keeps the core (a core reset can
  lose the 3B+'s onboard hub, #576); every second one resets the core too.
- **Back-off:** while the controller stays stuck, or a restart left the
  connected root port without devices, the next restart follows after 2,
  4, 8 ... s, at most every 5 minutes. dwc2d never gives up. Between
  restarts one summary line per minute; from the second restart in a row
  on, the lines of failed enumerations are counted, not printed (one line
  per restart); timeout lines of the rescan are
  counted instead of printed while timeouts pile up, and a rescan asks
  only each hub's first port until it answers again. After 60 s without
  trouble and with devices present, one line says USB works again.
- **One device:** a stuck device behind a hub gets its hub port switched
  off and on (3 tries, counted again after 10 minutes), then it is dropped
  until it is plugged in anew. A stuck device on the root port gets a
  controller restart.
- **Counts:** line `usb` in `/tmp/dwc2d-wakeups` (every 10 s):
  `timeouts`, `halt-failures`, `restarts`, `device-resets`, `suppressed`.
- **Test hooks** in `/tmp/dwc2d-cycle`:
  - `restart`: restart the controller now.
  - `stall`: transfers to every device time out (the channel is not
    started) until the next restart.
  - `stall keep`: the same, also after restarts (back-off and log limit);
    `stall keep <seconds>` ends by itself (`dwc2d: test: stall over`), for
    tests where the network is the only way in.
  - `stall <address>`: transfers to one device time out until it is
    removed.
  - `stall off`: end every test stall.

## Experiment `0084` (#151, history)

Issue [#151](https://github.com/redox-rpi/redox-rpi/issues/151). In Pi test
189 (the long download into the SD card, with the scheduler fix), run 5
stopped at 320 MiB: first `Dropped outboud packet (failed to write to
network file)`, then `Timeout("channel halt")` on every request to hub 1
and hub 2, 542 lines, for good. No device was reported removed. dwc2d spun
on CPU 0 through one-second timeouts, and the network was gone. That image
did not have `usb-hub-drop`, but its recovery works from the hub port
status, which could no longer be read either.

Applied after [`usb-hub-drop`](../usb-hub-drop/README.md):
`--experiment dwc2d-netstats --experiment usb-hub-drop --experiment
dwc2d-restart`.

- **base `0084`:**
  - A channel whose transfer timed out was only told to stop, so the next
    transfer could start on a channel still busy. Now dwc2d waits until it
    halts; channels that do not halt are counted (`halt_failures` in
    `/tmp/dwc2d-usbstats`).
  - After four control requests in a row time out, the controller counts as
    stuck: dwc2d prints its registers (`GINTSTS`, `HPRT0`, `HFNUM`, the TX
    FIFO and queue space, and every channel's `HCCHAR`/`HCINT`/`HCTSIZ`) and
    the errors so far, forgets every device, resets and sets up the
    controller as at start, and the next rescan enumerates the devices
    again; the network comes back on its adapter with the same address.
  - `echo restart > /tmp/dwc2d-cycle` does the same, for tests.
  - A rescan stops asking hub ports once the controller is stuck, instead
    of one second per port.
  - After Pi test 190: the restart resets the core even when its AHB master
    does not get idle (`GRSTCTL` 0x40000000, a DMA request pending, two
    channels that never halted), and waits for idle after the reset, as
    Linux does. The reset switches the root port's power off on the Pi
    (`HPRT0` 0x400 after the restart, nothing found), so the restart
    switches it on again. When the devices are not back after a restart,
    dwc2d tries again every 10 s, up to 5 restarts in a row.

## Tests

- QEMU 2026-11-01, `v0.3.0-dev-974-g3cf2086+x809a` (with `netget`,
  `timesync` and `sched-vtime-clamp`, branch `t151-restart-test`): three
  `restart` requests in a row, each time the controller is reset, the hub,
  keyboard and network card are found again and devsh answers; keyboard
  test pass, `test-hotplug.sh` 15/15 without a false restart. QEMU first
  aborted on the restart (`usb_ep_get: dev != NULL`): its DWC2 goes on
  retrying a NAKed poll after the channel is halted, so the devices'
  channels are now halted as on unplugging before the reset.
- Pi test 190: the forced restart left the root port unpowered (nothing
  enumerated again); in a long download the controller got stuck and the
  restart failed with `Timeout("AHB idle")`. Fixed as above.
- Pi test 191 (`v0.3.0-dev-978-gf2e0318+x809a`): **pass**. Both forced
  restarts recover (one restart each, devsh back after 17 s and 24 s,
  `halt_failures` 0); 6 of 6 downloads of the #189 file complete without a
  stuck controller, so a restart during a real stall is not tested yet (it
  came 1 in 6 runs in #189 and #190).
