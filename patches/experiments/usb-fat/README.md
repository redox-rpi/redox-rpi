# USB sticks with FAT (experiment `usb-fat`)

[#25](https://github.com/redox-rpi/redox-rpi/issues/25), the filesystem
side. `dwc2d` serves a stick as the disk scheme `disk.usb-dwc2+<ports>-scsi`
(base `0265`); this experiment mounts its FAT partitions:

```bash
scripts/build-image.sh --experiment usb-fat
```

It has no patches, only the packages `usbmountd` and `redox-fatfs2`
(`fatfsd`) and the service that starts `usbmountd` at boot.

## Use

Plug a stick in; after about 2 seconds its files are in `/scheme/usb0`:

```bash
ls /scheme/usb0
cp /scheme/usb0/photo.jpg /home/user/
usbmountd eject usb0      # before pulling it out
```

- **`usbmountd`** ([`tools/usbmountd`](../../../tools/usbmountd)) looks at
  `/scheme` once a second for `disk.usb*` schemes. It reads the first block
  of each partition (`0p0`, `0p1`, …, or of the whole disk without a
  partition table) and starts `fatfsd <partition> usbN` for FAT12, FAT16 and
  FAT32, with the lowest free N. exFAT (most sticks over 32 GB) is reported
  in the log and left alone, and so is the EFI partition that macOS puts on
  a stick with GPT.
- **`usbmountd eject usb0`**, as root: fatfsd marks the volume clean, has the
  stick write out its cache and ends; the stick's other partitions are
  unmounted with it. The command says `the stick can be
  removed` only when that worked. The stick is mounted again after it is
  unplugged and plugged in again. `usbmountd list` shows the mounted sticks.
- Pulled out without `eject`: `/scheme/usb0` goes away and the name is free
  again. Files that were closed are on the stick (fatfsd writes through),
  but the volume stays marked as not cleanly unmounted, as on other systems.
- After a restart of the USB controller
  ([#835](https://github.com/redox-rpi/redox-rpi/issues/835)) the stick is
  mounted again. Files that were open give errors.
- `fatfsd` is the same FAT driver as for the SD card's boot partition, see
  [redox-fatfs2](../redox-fatfs2/README.md).

## Limits

- FAT only. RedoxFS on a stick: start `redoxfs` by hand.
- `eject` and `/scheme/usb0` are for root.
- The Pi 400 and other xHCI boards have no USB disk scheme yet: upstream's
  `usbscsid` is switched off in `xhcid`. `usbmountd` takes its disks as well
  once it runs (same scheme names).

## Test

`scripts/test-usb-fat.sh` in QEMU, with a stick made on the host with mtools:
read, write, rename, move a directory, eject, check on the host (files, clean
flag), plug in again, controller restart, unplug without eject. On the Pi:
Test 104, with a person and a stick.
