# RFC 0010: An image kit, release images put together from released packages

| | |
|---|---|
| Status | Draft |
| Created | 2026-12-07 |
| Related | [#983](https://github.com/redox-rpi/redox-rpi/issues/983) (tracking), [docs/packages.md](../packages.md) (own programs as packages), the public package repository [redox-rpi/pkg](https://github.com/redox-rpi/pkg), wiki [Build your own SD card](https://github.com/redox-rpi/redox-rpi/wiki/Build-your-own-SD-card), [#929](https://github.com/redox-rpi/redox-rpi/pull/929) (Wi-Fi switched in a config file), [#25](https://github.com/redox-rpi/redox-rpi/issues/25) and [#52](https://github.com/redox-rpi/redox-rpi/issues/52) (USB sticks and card readers), [#790](https://github.com/redox-rpi/redox-rpi/issues/790) (upstream base alignment) |
| Releases | after the decision; step 1 can land on its own |

## Summary

Today every image is built from source: `scripts/build-image.sh` patches
the upstream sources, runs the cookbook for hours, and then calls
`redox_installer`, which puts the built packages together into a RedoxFS
image in minutes. Only the first part is slow, and only the first part
needs a big x86_64 Linux machine.

This RFC splits the two parts for users:

- A **release ships its building blocks**: every package of the release,
  signed, in the package repository, plus a small set of fixed board
  blocks (kernel, base, firmware and boot files per board).
- An **image kit** (a script first, later an app) builds an image from a
  short choice of blocks: board, profile, extra packages, users, network
  settings. No compiler, no cookbook, minutes instead of hours.
- Later the kit runs **on the Pi itself**, so a Pi 400 can write a card for
  another Pi.

## Motivation

- **Users:** a community user asked for a simple way to build their own card
  with their own Rust program. The wiki guide works, but it needs an x86_64
  Linux machine, 50 GB of disk and a first build of several hours, for what
  is in the end "the release plus one package".
- **The project:** many lab images differ only in which packages and config
  files they carry (HomeNode cards, test cards, the desktop card). Each one
  is a full build today.
- **Releases:** the packages of a release are built anyway. Shipping them
  as blocks costs little and makes every release reusable.

## Today

- `build-image.sh` builds all recipes, then runs
  `build/fstools/bin/redox_installer --config=<fs config>` to write the
  image. The fs config (`config/raspi3bp*.toml` plus each experiment's
  `config.toml`) lists packages, files and users.
- The package repository holds the packages of a release
  (redox-rpi/pkg: GitHub Pages for v0.8.x, release assets from v0.9.0),
  so `pkg install` on a Pi already uses released blocks.
- Of about 120 experiments, about a third patch the sources of the kernel,
  base or relibc (`kernel/`, `base/`, `relibc/` folders). These change the
  kernel or system packages themselves. The other two thirds add recipes
  and config only.

## Proposal

### 1. Blocks in a release

| Block | What | Where |
|---|---|---|
| Packages | every package built for the release, signed (`.pkgar`) | package repository, per release tag |
| Board block | kernel, base, relibc-based system packages, firmware files, `config.txt`, U-Boot or direct-boot files, per board (Pi 3B+, Zero 2 W, Pi 400) | release assets |
| Profiles | fs config files: `server` (today's release), `homenode`, `desktop`, `minimal` | in the repository and as release assets |
| Kit | the tool and its version | release assets |

A board block is fixed for a release. Source patches to the kernel, base or
relibc do not become free blocks; they reach a board block only through
main, and where they must be optional they become switches in a config
file (as Wi-Fi in #929), not separate builds.

### 2. The kit

Input: one small TOML file, for example

```toml
release = "v0.9.0"
board = "pi3bplus"
profile = "server"
packages = ["myprog", "tcc"]
hostname = "kitchen-pi"

[[users]]
name = "admin"
groups = ["sudo"]
```

What it does:

1. Downloads the board block and the packages of the release, checks the
   signatures and checksums.
2. Adds packages from a local folder (a user's own program built with the
   wiki guide, or a package from their own repository).
3. Merges the profile with the user's file into one fs config and runs
   `redox_installer` on it.
4. Writes the boot partition (FAT) and the partition table, and puts out
   one `.img` (and `.img.xz`).

Step 1 of the steps below needs no new tool for the image itself:
`redox_installer`, `redoxfs` and the FAT tools already run on the build
host.

### 3. The kit on the Pi

What is missing for the same kit to run on Redox on a Pi:

| Part | State |
|---|---|
| Download and check packages | works (`pkg`, package repository) |
| `redox_installer` for Redox aarch64 | upstream has a recipe; not built or tested for aarch64 here |
| Create RedoxFS | `redoxfs` runs natively on Redox; `mkfs` to a file to be checked |
| FAT boot partition and GPT | no tool on Redox yet; starting point: the `redox-fatfs2` experiment |
| Write to another card or stick | needs USB mass storage (#25, #52); until then the kit writes an image file to the Pi's own card, to be fetched over the network |
| Memory | an image is about 400 MB; on a 1 GB Pi 3 it has to be written in pieces, not built in RAM; the Pi 400 with all its RAM has room |

## Not in this RFC

- Compiling on the Pi (rustc, cargo). Own programs are still built on a PC,
  or in C with `tcc` on the Pi.
- Free combination of source patches. The kernel, base and relibc of a
  board block stay as the release built them.
- A graphical app. A desktop front end can come after the script works.
- The package format and signing, which stay as upstream Redox has them.

## Open questions

1. **Board blocks as packages or as files?** Kernel and base are already
   packages in the cookbook; shipping them in the package repository would
   make the board block just a list of package versions plus firmware files.
2. **Which profiles ship with a release?** One per card we already publish,
   or only `server` and `minimal` to start?
3. **Own packages:** signed with the user's own key, or accepted unsigned
   from a local folder with a warning?
4. **Where the kit lives:** in this repository under `tools/`, or its own
   repository, so users do not need to clone redox-rpi.
5. **Experiments that patch sources:** which of today's experiments should
   become config switches in main so the kit can offer them?

## Steps

1. **Kit on the PC** (script, x86_64 Linux and macOS): release blocks plus a
   TOML file to an image, using the existing installer. First target:
   rebuild the v0.9.0 release image from its own blocks and compare the
   package list with the release manifest.
2. **Release ships blocks:** the release process publishes the board blocks
   and profiles next to the packages; the wiki guide gets a short path
   ("build your program, add it with the kit").
3. **Kit on the Pi, image file:** `redox_installer` and a FAT/GPT tool built
   for Redox aarch64; the kit writes an image file on the Pi.
4. **Kit on the Pi, direct write:** with USB mass storage (#25), the Pi
   writes a card in a USB card reader.
5. **App:** a front end on the desktop, if step 3 works.
