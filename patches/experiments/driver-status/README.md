# Experiment `driver-status`

**Now default** ([#1689](https://github.com/redox-rpi/redox-rpi/issues/1689)): the
patches are base `0304`–`0306` (were `0001`–`0003` here) and in every image.
`--experiment driver-status` is still accepted and adds nothing; this page
keeps the description.

Drivers offer a read-only `status` file in their scheme, per
`docs/process/coding-standards.md` ("Drivers: a status file in the
scheme"). The first ones:

- **driver-block:** the `Disk` trait gets `status()`, which returns `None` by default.
  `DiskScheme` serves `/scheme/<disk scheme>/status` with the text of every
  disk that has one. It is not in the directory list, because tools that list
  a disk scheme open every entry as a disk.
- **bcm2835-sdhostd** (`/scheme/disk.mmc/status`, Pi 0-3 SD card):
  - card type, size, bus width and high speed mode;
  - SD clock and the highest core clock;
  - SDCMD, SDCDIV, SDHSTS, SDHCFG and SDEDM, with the state machine and FIFO fill;
  - counters since start: requests, blocks and time per direction, write busy
    time, errors by kind and SDHSTS bit, retries, recoveries, re-inits,
    failed requests, and the last error with its age.

- **driver-network:** the `NetworkAdapter` trait gets `status()`, which
  returns `None` by default. `NetworkScheme` serves `/scheme/network.*/status`.
- **dwc2d** (`/scheme/network.usb_*/status`, Pi 0-3 USB and network,
  patch `0002`):
  - the controller: GSNPSID, channels, GAHBCFG, GINTSTS, GINTMSK, HPRT0
    (connected, enabled, power, speed) and HFNUM;
  - channel results since start by HCINT bit (complete, stall, NAK, NYET,
    transaction error, babble, AHB error, data toggle), timeouts and
    interrupts taken;
  - the network: MAC, the adapter in use, every adapter with link and
    rank, multicast, and frames and bytes each way;
  - the devices on the bus (address, vendor:product, class, speed, hub).

Reading the file reads registers only. It doesn't write, wait or log.

## Test

- QEMU `raspi3b`: `cat /scheme/disk.mmc/status` and the network scheme's
  `status` after boot.
- Pi 3B+: read it at idle and after a large read from the card, and check
  that the counters grow and the clock matches the boot line.
