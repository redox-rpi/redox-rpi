# rpi-boot-stub

A `kernel8.img` that the Raspberry Pi firmware starts directly. It starts the
unchanged Redox kernel without U-Boot and without the Redox bootloader
([#15](https://github.com/redox-rpi/redox-rpi/issues/15)).

```
today:   Pi firmware → U-Boot (UEFI) → Redox bootloader → kernel
stub:    Pi firmware → rpi-boot-stub → kernel
```

## What it does

The firmware loads `kernel8.img` at `0x80000` and the initramfs, and starts
the stub at EL2 with the MMU off and `x0` pointing to the devicetree. The
stub does what the Redox bootloader does on aarch64 before the jump:

1. EL2 (or EL3) to EL1, the same register values as the bootloader.
   The peripherals (UART, mailbox, system timer) are at the ARM address
   that `/soc` `ranges` gives for bus address `0x7E000000`: `0x3F000000` on
   the BCM2837 (Pi 3, 3B+, Zero 2 W), `0xFE000000` on the BCM2711 (Pi 4,
   Pi 400), so one stub serves both
   ([#1372](https://github.com/redox-rpi/redox-rpi/issues/1372)). Without
   that entry it takes the BCM2837 one.
2. The devicetree: copied into the stub image (page-aligned, reserved
   with the image), its size padded with zeros to a multiple of 8. The
   kernel reads it as `u32` words, `hwdesc_size / 4` of them. The firmware's
   `totalsize` need not be a multiple of 4, and then the end of the strings
   block was cut off: "failed to parse DTB: encountered end of data" on the
   Zero 2 W ([#324](https://github.com/redox-rpi/redox-rpi/issues/324)).
3. Memory areas for the kernel: `/memory` from the devicetree as free
   memory, minus everything below the end of the stub (firmware spin
   tables, stub, kernel, page tables, stack), the devicetree, the
   initramfs and `/memreserve/` entries.
4. The initramfs from `/chosen` (`linux,initrd-start`, `-end`): the Redox
   initfs, then, at the next 4 KiB boundary, an optional RedoxFS image. With
   one, it becomes the live disk (`DISK_LIVE_ADDR`, `DISK_LIVE_SIZE`,
   `REDOXFS_UUID` in the environment), as with `bootloader-live.efi`.
   Without one, the root filesystem stays on the card: `cmdline.txt` then
   names it with `REDOXFS_UUID=` and `REDOXFS_BLOCK=` (step 5), and
   `redoxfs` in the initfs finds it through `bcm2835-sdhostd`
   (`scripts/make-sdcard.sh --direct --card-root`,
   [#786](https://github.com/redox-rpi/redox-rpi/issues/786)). The live
   disk takes its whole size in RAM, 222 MiB with the release image: half
   of a Zero 2 W.
5. The command line from `/chosen` `bootargs` (`cmdline.txt` on a Pi):
   words `NAME=value` with an upper-case `NAME` go into the environment,
   the firmware's own lower-case Linux options do not. The word `quiet`
   becomes `QUIET=1`: with experiment `quiet-boot`, the kernel and init
   then keep the boot messages off the screen until the login
   ([#518](https://github.com/redox-rpi/redox-rpi/issues/518)). The serial
   console still gets everything. No card of ours writes `quiet`, but a
   `cmdline.txt` copied from Raspberry Pi OS (`quiet splash`) has it, so
   such a card boots quietly once the experiment's patches are default.
   `SERIAL=quiet` or `SERIAL=off`
   ([#619](https://github.com/redox-rpi/redox-rpi/issues/619)) keeps the
   stub's own lines off the serial console; a panic still prints. With
   `quiet` the stub prints one line, `[  2950 ms] redox: boot stub,
   starting the kernel`, in the firmware's format. The stub always adds
   `BOOT_TIME_US` (the firmware's system timer, us since power-on) and
   `BOOT_CNTPCT` (the ARM counter at the same moment, both hex), so the
   kernel's milestones count from power-on too.
6. A framebuffer from the firmware through the mailbox property interface
   ([#33](https://github.com/redox-rpi/redox-rpi/issues/33), `src/fb.rs`):
   the size the firmware chose for the display (from the monitor's EDID, or
   its fallback without one), 32 bits per pixel, pixel order "BGR" (blue in
   the lowest byte, as Redox draws), alpha ignored. It goes into `FRAMEBUFFER_ADDR`, `_VIRT`, `_WIDTH`, `_HEIGHT`
   and `_STRIDE` like the bootloader's, so `vesad`, `fbcond` and the
   kernel's boot messages use it unchanged. `RPI_FB=1280x720` in
   `cmdline.txt` asks for another size, `RPI_FB=off` for none. Without an
   answer from the firmware the boot goes on without a screen.
7. Page tables in the bootloader's layout: the first 8 GiB identity-mapped
   and at `PHYS_OFFSET`, the kernel at `KERNEL_OFFSET`.
8. MMU on and the jump to the kernel's entry point with `KernelArgs`.

The kernel ELF is built into the stub (`REDOX_KERNEL` at build time); the
kernel's linker script makes the file a flat image, so it runs in place.
It prints its steps on the PL011 UART (`rpi-boot-stub: …`).

## Build and test

```sh
rustup target add aarch64-unknown-none
scripts/fw-direct-boot.sh --image <harddrive.img> --test
scripts/fw-direct-boot.sh --board pi4 --image <pi400 harddrive.img> --test
```

`--board pi4` boots QEMU `raspi4b` with the Pi 4 devicetree; the image must
be built with `--experiment pi400`.

`scripts/fw-direct-boot.sh` takes the kernel, the initfs and the RedoxFS
partition from an image of `scripts/build-image.sh`, writes
`build/fw-direct/kernel8.img` and `build/fw-direct/initramfs` and, with
`--qemu` or `--test`, boots them in QEMU `raspi3b` with `-kernel`, `-initrd`
and `-dtb`.

## State

- QEMU `raspi3b`: boots to the login prompt (2026-10-28). Four CPUs come
  up through the spin table, the root filesystem comes from the live disk.
- Real Pi: not tried yet. Needs `config.txt` with `kernel=kernel8.img`,
  `initramfs initramfs followkernel` and the same overlays as today.
- Command line: `NAME=value` words reach the environment (QEMU
  `--append`).
- Framebuffer (2026-10-29, QEMU): 640x480 by default (QEMU's display
  size), 1280x720 with `RPI_FB=1280x720`; `vesad` and `fbcond` show the
  boot log and the login prompt on it. `RPI_FB=off` boots without one
  (`vesad: No boot framebuffer`).
- Not done yet: the Ethernet MAC address without U-Boot (see #15), a
  `make-sdcard.sh` mode.

## As a package

`recipe.toml` builds the same `kernel8.img` as a package, `rpi-boot-stub`,
for the system update ([#1512](https://github.com/redox-rpi/redox-rpi/issues/1512),
[#1514](https://github.com/redox-rpi/redox-rpi/issues/1514),
`docs/topics/system-update.md`). It installs
`/usr/lib/boot/rpi/kernel8.img`, the stub with the kernel of the `kernel`
package built in. The update copies it, with `/usr/lib/boot/initfs` of
`base`, into the free boot slot on the card, so a new kernel reaches the card
through `pkg`.

The recipe builds in the cookbook, with its own toolchain: `core` for
`aarch64-unknown-none` comes from the toolchain's `rust-src`
(`-Z build-std`), and the cookbook's cross settings for
`aarch64-unknown-redox` are unset for the build. `scripts/fw-direct-boot.sh`
still builds the stub on the host for cards made from an image without the
package.
