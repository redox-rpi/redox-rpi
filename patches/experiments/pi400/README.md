# Experiment pi400: first test version on the Pi 400 (BCM2711)

Work package #299, plan in [docs/topics/pi400.md](../../../docs/topics/pi400.md).
Ran on a real Pi 400 on 2026-11-10: network boot to the login prompt.

- `kernel/0001`: the GIC-400 of the BCM2711 names itself as its interrupt
  parent in the devicetree; without the fix no interrupt controller is
  initialized (no serial interrupt, one CPU only).
- `kernel/0002`: a GIC interrupt that goes to a user space driver is
  masked and ended on the CPU that took it, and unmasked when the driver
  acknowledges it. Before, the EOI came with the acknowledgement, maybe
  on another CPU, where it does not end the interrupt: the CPU that took
  it lost its timer and IPIs, and the Pi 400 hung (row 411, #306). Also
  fixes `irq_disable`, which disabled every enabled line of the word.
- `base/0001`: `dwc2d` and `bcm2835-sdhostd` exit on the BCM2711, where
  the card is on EMMC2 and USB is behind PCIe. The sound driver
  `bcm2835-audiohwd` needs nothing here: on the BCM2711 it offers HDMI
  only (#617).
- `base/0002`: `bcmgenetd`, the Ethernet port (GENET v5 with the BCM54213PE
  PHY) as `network.genet` (step e, #306), and a `mac` line (firmware
  mailbox) in rpi-firmwared's board file.
- `base/0021`: a control transfer in `xhcid` times out after 5 s (as in
  Linux), stops endpoint 0 and returns `ETIMEDOUT`. Before, a mouse whose
  request never completed held up every other USB device, the built-in
  keyboard included, because `xhcid` serves control transfers one after
  the other (#710, pi-tests row 620). The trigger, `SET_IDLE` sent to a
  mouse that stalls it, is gone in `patches/base/0124`.
- `base/0022`: `usbhubd` tries a port status request again on the next
  pass instead of ending when one fails (pi-tests row 623).
- `base/0030`: `hwd` starts from the root filesystem (#866). Base 0156
  took it out of the initfs, and on the BCM2711 it is what starts `pcid`;
  without it there was no `xhcid`, so no keyboard and no USB network.
- The external-abort fix (#311) is on main as `patches/kernel/0051`.

The root filesystem runs from RAM (`bootloader-live.efi`), as with network
boot, because there is no EMMC2 driver yet (step f, #307).

## QEMU

`raspi4b` in QEMU 10.2 (the build server): no PCIe, no GENET.
