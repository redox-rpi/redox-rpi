# redox-rpi: Redox OS on the Raspberry Pi 3B+ and Zero 2 W

**Redox OS on real Raspberry Pi 3 Model B+ hardware, with native DWC2 USB
host and LAN7800 Ethernet drivers written in Rust.** Boots on all four
Cortex-A53 cores (aarch64) from the SD card or over the network, with USB
keyboard, Ethernet (DHCP, TCP) and a writable RedoxFS root filesystem.
An unofficial, AI-assisted fork for the Redox OS™ operating system, a Rust
microkernel OS.

Bringing [Redox OS](https://www.redox-os.org/) (server profile) to the
**Raspberry Pi 3 Model B+** and **Raspberry Pi Zero 2 W**, with one kernel for both.
The Pi 3 Model B (without +) has a different Ethernet chip (LAN9514); its
Ethernet works but is beta, tested on one board so far, see
[docs/known-issues.md](docs/known-issues.md).

The Zero 2 W is close to a Raspberry Pi 3 (BCM2710A1, 4× Cortex-A53, 512 MB
RAM, no onboard Ethernet). Redox already boots on the Pi 3 Model B+, so this
project first gets that port running again on a real Pi 3, then adds a Zero 2 W
board variant and Ethernet networking (DWC2 USB host driver, used by the Pi 3's
onboard Ethernet and by Ethernet/USB hub HATs on the Zero 2 W).

## Status

🚧 **Status: experimental (alpha). Boots on the Pi 3B+ and Zero 2 W, not for
daily use.** Redox boots from the SD card on a real **Raspberry Pi 3 Model B+**
with all four cores, a USB keyboard and Ethernet; the same card boots on a
Zero 2 W. Since
[v0.3.0](https://github.com/redox-rpi/redox-rpi/releases/tag/v0.3.0) programs
start reliably, USB devices can be plugged in at any time, the SD card has a
faster driver, the CPU clock follows the load (600 to 1400 MHz), and there
are first drivers for GPIO, I2C and SPI; v0.5.0 brought a game on the
desktop and a C compiler on the Pi (TinyCC, beta); v0.6.0 started the SD
card without U-Boot and played sound over HDMI;
[v0.7.0](https://github.com/redox-rpi/redox-rpi/releases/tag/v0.7.0)
shows local time, starts the network from one config file, and ends a
program that runs out of memory instead of the whole system; v0.7.1 put
the root filesystem on the card; v0.8.0 brought Wi-Fi, one card for both
boards and several keyboards, mice and gamepads at once; v0.9.0 brought
Wi-Fi changes without a reboot, IPv6, the keyboard layout from
`cmdline.txt` (US by default), Ethernet on the Pi 3 Model B (beta), and
our own package repository on GitHub. The current release is
[v0.10.0](https://github.com/redox-rpi/redox-rpi/releases/tag/v0.10.0):
a card of half the size, with the desktop, the games and the NetSurf web
browser (beta) as packages, memory that is given back, sleeps that wake on
time, and a `tz` tool for the time zone. New on `main`: USB sticks with FAT
are mounted when plugged in ([docs/usb-sticks.md](docs/usb-sticks.md)). See
[docs/status.md](docs/status.md),
[docs/known-issues.md](docs/known-issues.md) and [ROADMAP.md](ROADMAP.md).

**Try it on a Pi 3 Model B+ or Zero 2 W:** flash the image from the
[latest release](https://github.com/redox-rpi/redox-rpi/releases) to a microSD
card and log in as `root` / `password`
([getting started](docs/getting-started.md)).

**Or in QEMU** on macOS or Linux (needs QEMU, curl, zstd and Rust): Redox's
daily image with our kernel.

```sh
scripts/build-kernel.sh
scripts/qemu-raspi3b.sh --daily --kernel upstream/kernel/build/aarch64/kernel
```

**For developers:** boot a Pi over the network from your own build server,
no SD card swapping after each build: [docs/netboot.md](docs/netboot.md).

## Installing packages

A release card installs software with `pkg` (as root, with the network
up): `pkg install <name>`. Our own builds come from our package repository
on [redox-rpi/pkg](https://github.com/redox-rpi/pkg/releases), one release
per version; everything else comes from the Redox repository. How it works:
[wiki: Packages](https://github.com/redox-rpi/redox-rpi/wiki/Packages).

From v0.10.0 the desktop and the games are not on the card; they come
with `pkg`:

```
pkg install rpi-desktop
desktop
```

Each game is a package of its own, with its entry in the launcher:
`pkg install sopwith` (7 MB with SDL2) or `pkg install ri-li` (140 MB with
its libraries); `rpi-games` installs both.

## Repository layout

| Path | Content |
|---|---|
| [docs/](docs/README.md) | Documentation: architecture, status, testing, hardware, build host, [AI challenge draft](docs/ai-challenge.md) |
| [patches/](patches/) | Fixes for upstream components, as `git format-patch` files |
| [scripts/](scripts/) | Build kernel, image and U-Boot; boot in QEMU |
| [config/](config/) | Image and U-Boot configuration |
| [tools/redoxfs-file](tools/redoxfs-file) | Read or replace files in a Redox image without FUSE |

## Goals

- Intermediate goal: Redox boots to a serial shell on the Raspberry Pi 3
- Redox boots to a serial shell on the Zero 2 W
- Persistent root filesystem on the SD card, all 4 cores
- Ethernet on both boards (Wi-Fi later, optional)
- Prebuilt images and a beginner-friendly guide

This is an **unofficial, AI-assisted fork** and not part of the Redox OS
project. Redox does not accept LLM-generated contributions, so changes are not
submitted upstream. They are kept small and close to upstream Redox so the fork
can follow new releases. This repository holds the roadmap, build scripts,
documentation and images.

## Hardware you need

- Raspberry Pi 3 Model B+ and/or Raspberry Pi Zero 2 W (with soldered
  pin header)
- For the Zero 2 W: an Ethernet/USB hub HAT for networking
- 3.3 V USB-to-UART adapter (e.g. CP2102 or FTDI)
- microSD card and a 5.1 V, 2.5 A power supply (a weaker one makes the Pi
  slow down and warn about undervoltage)
- An x86_64 Linux machine (or VM) to build Redox

## Contributing

Help is welcome, also from your AI coding agent: [docs/tasks.md](docs/tasks.md)
lists small, self-contained tasks, and [CONTRIBUTING.md](CONTRIBUTING.md)
describes the workflow (clone, analyse, test, pull request) and how to run
the automated tests in QEMU and on a real Pi. Please report problems with
this fork here, not to the Redox OS project. To chat, join the Matrix room
[#redox-rpi:matrix.org](https://matrix.to/#/#redox-rpi:matrix.org).

## License

[MIT](LICENSE), like Redox OS itself.
