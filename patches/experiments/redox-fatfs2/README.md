# Experiment: redox-fatfs2, the FAT boot partition from Redox

With the direct firmware boot ([#15](https://github.com/redox-rpi/redox-rpi/issues/15),
`make-sdcard.sh --direct`), the boot files `kernel8.img`, `initramfs` and
`config.txt` are on the FAT partition of the SD card. Redox has no working
FAT driver today: `redox-fatfs` is unmaintained (last change 2020), uses the
old scheme interface and does not start. `redox-fatfs2`
([`tools/redox-fatfs2`](../../../tools/redox-fatfs2)) replaces it: a small
new daemon, `fatfsd`, built on the maintained `fatfs` crate. It serves a
FAT partition as a scheme, so Redox can read and write it, for example to
update the boot files.

```bash
scripts/build-image.sh --experiment redox-fatfs2
```

The experiment has no patches, only a [`config.toml`](config.toml) that adds
the `redox-fatfs2` package (binary `fatfsd`). There is no service yet,
start it by hand:

```bash
fatfsd /scheme/disk.mmc/0p0 boot &    # first partition of the SD card
ls /scheme/boot
cat /scheme/boot/config.txt
echo test > /scheme/boot/test.txt
```

## How it works

- The FAT code is the [`fatfs`](https://github.com/rafalh/rust-fatfs) crate,
  0.3.6. fatfsd only binds it to today's scheme interface (`redox-scheme`
  0.12, `SchemeSync`, as in redoxfs).
- Each open file or directory is a path. Every read or write opens the file
  in the crate again, so no crate object lives across requests.
- The disk is read and written in whole blocks of the device's block size
  (`st_blksize` from driver-block: 512 bytes on SD cards and most USB
  sticks, 4096 on some).
- When the disk goes away (`ENODEV` or `ENXIO`, e.g. an unplugged USB
  stick), fatfsd exits with status 2 and its scheme disappears.
- `SIGTERM` unmounts: fatfsd updates the FAT32 free-space info and the
  volume's dirty flag, has the device write out its cache (`fsync`), removes
  its scheme name and exits with status 0. `pkill fatfsd` is a clean unmount.
- `rename` works as in POSIX: over an existing file or an empty directory,
  and into another directory. For a moved directory fatfsd corrects `..`,
  which the crate leaves at the old parent.
- Whole blocks of a read or write go to the disk in one request, up to one
  FAT cluster.
- Any Redox disk scheme works. USB sticks are mounted with it by themselves
  on every board but the Pi 400 ([USB sticks](../../../docs/usb-sticks.md))
  ([#25](https://github.com/redox-rpi/redox-rpi/issues/25)).
- Supported: open, create, read, write, truncate, `stat`, directory
  listing, unlink, rmdir, rename and setting the modification date. FAT has no owner and no permissions: files show as 0666 (nothing is started from them),
  directories as 0777, and `chmod` and `chown` are accepted without effect,
  so that `cp -p` and `cp -a` end without an error.
- Dates are local time (`/etc/localtime`), as on other systems, in steps of
  2 seconds, rounded down. Dates before 1980 become 1980-01-01, dates after
  2107 the last one of 2107. New and written files get the current time. The
  access date is not changed, and the root directory has no date.
- FAT is case-insensitive; lookups ignore the case of ASCII letters.

## Tests

```bash
cd tools/redox-fatfs2 && RUSTC_BOOTSTRAP=1 cargo test    # on Linux
```

They set dates and rename files and directories on FAT12, FAT16 and FAT32
volumes in a temporary file.
`redox-scheme` needs unstable Rust features, hence `RUSTC_BOOTSTRAP`.

## Licences

No GPL code. fatfsd itself is MIT, like the other tools.

| Crate | Licence |
| --- | --- |
| `fatfs` 0.3.6 | MIT |
| `byteorder` (used by `fatfs`) | MIT or Unlicense |
| `bitflags` 1 (used by `fatfs`) | MIT or Apache-2.0 |
| `log` (used by `fatfs`) | MIT or Apache-2.0 |
| `redox-scheme`, `libredox`, `redox_syscall` | MIT |
| `libc`, `plain`, `bitflags` 2 (used by the Redox crates) | MIT or Apache-2.0 |

## Open

- The FAT dirty flag: `fatfs` sets it on the first write and clears it only
  at unmount. A fatfsd that is not stopped with `SIGTERM` before the power
  goes leaves it set, and Linux may report the partition as not cleanly
  unmounted (`fsck.vfat` fixes it).
- A rename that changes only the case of a name does nothing (the crate).
- One fatfsd per partition. Two programs writing the same partition, for
  example fatfsd and a second mount, break the filesystem.
- A service that mounts the boot partition at start, once the scheme name
  of the SD card is fixed on the Pi.
