# dwc2d bus settings (experiment `dwc2d-bus`, test only)

Issue: [#1305](https://github.com/redox-rpi/redox-rpi/issues/1305). On the
HomeNode Zero 2 W the USB Ethernet drops when a network load starts. In every
drop of Pi test 1192 GRSTCTL read `0x40000000`: a DMA request in progress and
the AHB master not idle. The controller DMA was stuck on the bus. `late` stayed
0, so a busy CPU was not the cause.

- **base `0001`:** the patch of closed PR #1375. A timeout counts only when the
  channel is still busy after a last look. `stop()` waits 100 ms. A new counter,
  `late`, sits at the end of the `usb` line in `/tmp/dwc2d-wakeups`: timeout
  checks that came more than 50 ms late.
- **base `0002`:** the DMA uses INCR4 bursts (GAHBCFG `0x27` with interrupts on,
  was `0x21`, single transfers), as U-Boot sets it for this core. Linux uses
  `ahbcfg = 0x10` for bcm2835. A restart with the DMA stuck counts in a new
  `dma-stuck` counter after `late`.

Not combined with `usb-hub-drop` (its 0083 touches the same lines).

How to read a run: `restarts` 0 under load → the burst setting helps.
Restarts with `dma-stuck` equal to `restarts` → the DMA still gets stuck, try
the next setting. Restarts with `dma-stuck` 0 → a different drop.

Hardware: a Zero 2 W with a USB Ethernet adapter on its single port (as the
HomeNode Zero), under repeated full-speed network loads (the 1117 bursts).
QEMU cannot show it: its DWC2 model has no AHB bus timing.

Build: `--experiment dwc2d-bus` on main.
