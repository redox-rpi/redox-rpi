# Boot

## State

- Pi firmware → U-Boot → Redox bootloader (UEFI) → kernel, from the SD card
  or over the network (TFTP and HTTP from the build host, see
  [netboot.md](../netboot.md)).
- Network boot without an SD card, or with a card that has no
  `bootcode.bin`, tested on a Pi 3B+ on 2026-10-28.
- U-Boot boot menu ([#243](https://github.com/redox-rpi/redox-rpi/issues/243)):
  this SD card, network `redox/`, network `stable/`; the default boots
  after 3 s.
- `pcid` and `audiod` are left out of the Pi images (base `0030`,
  [#18](https://github.com/redox-rpi/redox-rpi/issues/18)).
- Direct boot from the Pi firmware without U-Boot and the Redox bootloader
  ([#15](https://github.com/redox-rpi/redox-rpi/issues/15), PR
  [#183](https://github.com/redox-rpi/redox-rpi/pull/183)):
  `tools/rpi-boot-stub` as `kernel8.img` wraps the unchanged kernel;
  `make-sdcard.sh --direct` writes the card. With `--card-root` the root
  stays on the card (partition 2,
  [#786](https://github.com/redox-rpi/redox-rpi/issues/786)), and the data
  partition comes last and grows to the end of the card on the first boot
  ([#24](https://github.com/redox-rpi/redox-rpi/issues/24)); `rpi-update`
  then replaces only the kernel and the initfs.
- Shorter boot after the bootloader: bootloader wait 1 s and parallel init
  (PR [#85](https://github.com/redox-rpi/redox-rpi/pull/85)), shorter dwc2d
  start (PR #69).
- Packages ([#44](https://github.com/redox-rpi/redox-rpi/issues/44)):
  experiments `pkg-hold` (PR [#66](https://github.com/redox-rpi/redox-rpi/pull/66)),
  `pkg-repo` with our own repository and pkgutils `0003`/`0004`
  (PR [#75](https://github.com/redox-rpi/redox-rpi/pull/75)) and
  `pkg-persist` (PR [#106](https://github.com/redox-rpi/redox-rpi/pull/106)):
  packages installed onto the SD data partition and copied into the root
  at every boot. The nightly publishes the repository after a passing
  stable build (PR #193). Publish every build that goes onto Pis: `pkg
  update` compares checksums, so an older repository wins over a newer
  image.

## In progress

- [#47](https://github.com/redox-rpi/redox-rpi/issues/47) boot time, QEMU timeline of a direct boot and a
  one-app initfs (2026-11-12, [boot-time.md](../boot-time.md)): login 10–11 s after kernel start
  in QEMU, an app with the SD driver 2.4–2.9 s. The kernel's aarch64 debug lines (16.8 KB
  before userspace, written byte by byte) cost about 1.4 s at 115200 baud on the Pi; not
  yet confirmed on the Pi.
- [#47](https://github.com/redox-rpi/redox-rpi/issues/47) boot time before Redox: PR
  [#198](https://github.com/redox-rpi/redox-rpi/pull/198) removes U-Boot's 2 s countdown
  and moves U-Boot's settings to `mmc 2` (no more `Bad device
  specification mmc 0`); Pi test 134 had login 29.3–29.6 s instead of
  33.5 s, Test 782 checks it on main's config. Left as they are: U-Boot's
  USB start (2.8 s), the LAN7800 link (1.7 s) and the 43 MB image download
  (3.8 s; gzip is at its best, U-Boot has no zstd command).

- FAT boot partition from Redox (#15): `redox-fatfs2` on branch
  `fw-direct-boot` replaces the unmaintained `redox-fatfs`. Its daemon
  `fatfsd` serves a FAT partition as a scheme, built on the `fatfs` crate
  (MIT), e.g. `fatfsd /scheme/disk.mmc/0p0 boot`. In QEMU (2026-10-28) it
  lists, reads, writes, creates directories and removes files on the
  direct-boot card; the host sees the changes with mtools. Open: file dates
  are 0, no rename. On branch `rpi-update` it keeps files open per handle
  (sequential writes ~370 KB/s in QEMU instead of slowing down with every
  MiB) and runs as a service at boot.
- `rpi-update` (two slots on the direct-boot FAT, tryboot and a watchdog
  fallback, branch `rpi-update`) is not pursued: it never reached main,
  and its slots hold the whole system in the initramfs, which does not fit
  the card-root cards. Pi test 72 is marked obsolete.

## Next

- Packages (#44): the stable image is built without
  `pkg-repo`/`pkg-hold`, so it does not ask our repository yet. Whether
  Redox's prebuilt programs run is #40 (relibc topic, PR #152).
