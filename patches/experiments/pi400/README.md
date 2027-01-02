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
- `base/0035`: `bcmgenetd` brings the GENET up from its power-up state
  as Linux does: port power and RGMII mode, `RBUF_FLUSH_CTRL` cleared
  (its power-up value holds the UniMAC in reset), UniMAC soft reset as
  the first UniMAC access, the DMA engines last. Without U-Boot (direct
  boot, #1378) the old order ended in an SError right after the MAC line
  (pi-tests Tests 1196 and 1250).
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
- `base/0036`: `bcmgenetd` starts from the root filesystem, like the
  other Pi drivers (#642); netstack waits for it. A fault in it no longer
  stops the early boot.
- `base/0038`: `bcmgenetd` reads its event queue again when a signal
  interrupts the read (#1728); before, it panicked and Ethernet was gone.
- The external-abort fix (#311) is on main as `patches/kernel/0051`.
- SD card slot through EMMC2 (#307):
  - `base/0003`: `bcm2835-sdhcid` drives EMMC2; on the Pi 3 it exits and
    `bcm2835-sdhostd` keeps the card.
  - `base/0004`, `0017`: `rpi-firmwared` power-cycles the card slot at
    3.3 V on the Pi 4 and 400 (GPIO expander pins 6 and 4, set as outputs
    first), as Linux does; nothing else in Redox powers the slot.
  - `base/0005`, `0006`: `rpi-firmwared` lists the EMMC2 clock and
    `bcm2835-sdhcid` divides the SD clock from it.
  - `base/0007`: no `disk.mmc` disk without a usable card.
  - `base/0008`, `0009`: card init retries with a longer slot power cycle;
    ACMD41 with HCS and 3.3 V only.
  - `base/0032`: every wait has a limit (1 s for power up and for data),
    and a missing or broken card gives one line and no disk.
  - `base/0033`: an error the card reports on a read or write command is an
    I/O error, and a write is done only when the card has stored it (CMD13
    until it is ready again).
  - `base/0034`: the card runs at 25 MHz; before, at half of that. After
    repeated transfer errors the clock is halved.

With network boot the root filesystem runs from RAM
(`bootloader-live.efi`). The second partition of a card in the slot is
mounted as `/scheme/data`.

## QEMU

`raspi4b` in QEMU 10.2 (the build server): no PCIe, no GENET.

QEMU's own SD card sits on the Arasan controller, not on EMMC2.
`scripts/qemu-raspi4b.sh --emmc2 <image>` attaches a second card to EMMC2,
so `bcm2835-sdhcid` can be tested with a card, for example the #307 test
card: `/scheme/data` is then mounted from its second partition.
