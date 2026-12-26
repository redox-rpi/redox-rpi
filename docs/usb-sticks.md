# USB sticks

How to use a USB stick on the Pi 3B+, the Zero 2 W and the Pi 400.

## Use

Plug the stick in, at any time. After about two seconds its files are in
`/scheme/usb0`:

```sh
ls /scheme/usb0
cp /scheme/usb0/photo.jpg /home/user/
cp /home/user/notes.txt /scheme/usb0/
```

A second stick, or a second partition, is `/scheme/usb1`, and so on.
`usbmountd list` shows what is mounted.

Before you pull the stick out:

```sh
sudo usbmountd eject usb0      # as root without sudo
```

Wait for `usb0 unmounted, the stick can be removed`. To use the same stick
again, pull it out and plug it in again.

If you pull it out without `eject`, files that were closed are on the stick,
but your computer may offer to check it.

## Which sticks work

| Format | |
|---|---|
| FAT32, FAT16, FAT12 | yes |
| exFAT (most sticks over 32 GB as sold) | read only: files can be read and copied from it, not written; `fatfsd` serves it ([#1422](https://github.com/redox-rpi/redox-rpi/issues/1422)). To write, format it as FAT32 ("MS-DOS (FAT)" on a Mac) |
| NTFS, ext4, APFS | no |

If nothing shows up, look at the log on the screen or the serial console:
lines that start with `dwc2d: mass storage` (Pi 3B+, Zero 2 W) or `usbscsid`
(Pi 400) and `usbmountd` say what was found.

## Who may do what

- **Every logged-in user** may read and write the files. FAT stores no
  owners, and the stick belongs to the person who plugged it in.
- **Programs on the stick do not start:** files on it have no execute
  permission, and `chmod` does not change that. Copy a program to the card
  first if you trust it. This guards against mistakes; a shell still runs a
  script from the stick when you give it the file (`ion /scheme/usb0/x.ion`).
- **Nothing is read or started by itself** when a stick is plugged in.
- **Only root** may `eject`, and use the stick's raw blocks
  (`/scheme/disk.usb-...`).

## How it works

`dwc2d`, the USB driver of the Pi 3B+ and the Zero 2 W, serves a stick as the
disk scheme `disk.usb-dwc2+<ports>-scsi`; on the Pi 400, `usbscsid` serves it
behind `xhcid` as `disk.usb-<controller>+<port>-scsi`. `usbmountd`
([`tools/usbmountd`](../tools/usbmountd)) looks at `/scheme` once a second
and starts one `fatfsd` ([`tools/redox-fatfs2`](../tools/redox-fatfs2)) for
each FAT partition; without a stick no `fatfsd` runs. The EFI partition that
macOS puts on a stick with GPT is left out. After a restart of the USB
controller ([#835](https://github.com/redox-rpi/redox-rpi/issues/835)) the
stick is mounted again; files that were open give errors.

The packages and the service are in
[`config/usb-sticks.toml`](../config/usb-sticks.toml). Tests in QEMU:
`scripts/test-usb-fat.sh`, `scripts/test-usb-exfat.sh` (with an exFAT stick image made on another system) and `scripts/test-usb-storage.sh`.
