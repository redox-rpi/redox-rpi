# Experiment uboot-r8152-diag: why RTL8152 reads fail in U-Boot (#778)

Diagnostic build for the Zero 2 W with the USB Ethernet HAT. It goes on top
of `uboot-r8152`:

    scripts/build-uboot.sh rpi --experiment uboot-r8152 --experiment uboot-r8152-diag

## Background

On the HAT Zero, U-Boot loads the Redox image only over TFTP with 512-byte
blocks. HTTP and TFTP with 1468-byte blocks stop with
`Rx: failed to receive: -5` (Test 698). The 16 KB receive buffer of
`uboot-r8152` did not change that.

`-5` is only `usb_bulk_msg()` saying the read failed. In the DWC2 host
driver (`drivers/usb/host/dwc2.c`) three different cases end there:

- `-110`: the channel did not halt within 2 s, so no complete transfer came;
- `-11`: the channel halted on a NAK or a frame overrun (bulk reads are not
  retried);
- `-22`: a transaction, babble or data toggle error.

After a timeout the channel is left enabled, and the next read programs it
again while it is still running.

## What the patch adds

- `r8152: tcr <tcr> version <n>` once at probe, to name the chip.
- For every failed bulk IN read on DWC2, one line
  `dwc2 rx: ret <err> hcint <HCINT> ch <on|off> got <bytes>/<asked> x<count>`.
  The same reason in a row is printed at the 1st, 2nd, 4th, 8th, …
  time only, so the screen stays readable without a serial console.
- With the U-Boot variable `dwc2_halt=1`, a channel that is still enabled
  after a failed read is halted, and the data toggle is taken from it.
  Without the variable the driver behaves as before, so one card tests both.

HCINT bits: 0 transfer complete, 1 channel halted, 3 stall, 4 NAK, 5 ACK,
7 transaction error, 8 babble, 9 frame overrun, 10 data toggle error.

This is a diagnostic build, not meant for cards in use.
