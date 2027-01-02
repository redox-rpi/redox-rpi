# Standard images and packages

## Our images

These are the images we keep building. Each has one purpose, one owner and
one list of build options. Before you build or ask for an image, take its
name from this table.

| Image | Boards | Purpose | Name on the build server | Build options |
|---|---|---|---|---|
| **Release** | 3B+, Zero 2 W | The card for users, on the [releases page](https://github.com/redox-rpi/redox-rpi/releases). Small; desktop, games and tools come with `pkg install`. Also the card to use on the Zero 2 W when you want a minimal system and install the rest | `redox-rpi` | [release-process.md](release-process.md) |
| **Dev** | 3B+ | Built from main every night, booted over the network, checked on the lab Pi. Has sound and test programs, no display driver and no desktop | `stable` (network boot) | [stable-image.conf](../config/stable-image.conf) |
| **Dev Pi 400** | Pi 400 | The same for the lab Pi 400, with its board support and the framebuffer console | `stable-pi400` (network boot) | [stable-image-pi400.conf](../config/stable-image-pi400.conf) |
| **Open firmware** | 3B+, Zero 2 W | Our own firmware with a minimal Redox, for a fast boot; released in [rpi-open-firmware](https://github.com/redox-rpi/rpi-open-firmware) | `redox-rpi-rof` | that repository |
| **Pi 400 Desktop** | Pi 400 | For daily use: boots with the Redox logo and goes to the desktop without a login. German keyboard | `redox-rpi-pi400-desktop` (until 2026-12-24 `redox-rpi-pi400-daily`) | manifest of the last image |
| **Pi 400 minimal** | Pi 400 | Small card with a login; the rest comes with `pkg install`. Only until the release card runs on the Pi 400 ([#1382](https://github.com/redox-rpi/redox-rpi/issues/1382)) | `redox-rpi-pi400-min-direct` | manifest of the last image |
| **Zero 2 W with SSH** | Zero 2 W | A development system without a desktop, reached over SSH, with TinyCC | lab only | manifest of the last image |

**Which card fits which board:** the 3B+ and the Zero 2 W use the same card.
The Pi 400 needs its own: it starts from other firmware files and has
another SD controller, USB and Ethernet. The kernel is the same, and most
drivers choose by the devicetree, so one card for all of them is possible.
The design is in [#1382](https://github.com/redox-rpi/redox-rpi/issues/1382).

**Test images** are not in the table. They are built for one test, named
after it, and go when the test is done. Most tests should not need one: see
below.

**Keeping this up to date:** a new kind of image gets a row here before it is
built a second time; a kind that is no longer built loses its row. The build
options belong into a file under `config/`, as the two Dev images have it.

## Where each experiment belongs

Goal ([#1344](https://github.com/redox-rpi/redox-rpi/issues/1344)): one
standard image per board, everything else installed with `pkg`. This section
and the next ones sort every directory under `patches/experiments/` for that. What each one
does, its type and its needs are in [experiments.md](experiments.md); this
page only says how it gets onto a Pi and what is in the way.

State: main at e2f3b746, 2026-12-21, 139 experiments. A directory that is
new since then belongs into the first group that fits:

1. It adds only programs or files: **package**.
2. It adds a program or driver and also patches base, the kernel or relibc:
   **should become a package**. The patches go to the default patches first.
3. It only changes the kernel, relibc or the core of base: **image**.

## Package today

Recipes and programs only, no source patches. They can be built once and
installed on a standard image of the same commit. A service in such a
package starts at the next boot; on a network boot, where the root is in
RAM, it needs a starter (#1344).

In some of them the service or settings file is in the experiment's
`config.toml` (`[[files]]`), so it goes into the image and not into the
package: `timerd`, `v3dd` and `v3d21d` (service), `homesync` and
`bugreport-upload` (settings). In the next group it is the same with `sshd`
and `vc4d`. The file has to move into the package's recipe, as `wifi` and
`bluetooth` do it, before `pkg install` is enough.

| Area | Experiments | Note |
|---|---|---|
| Desktop and programs | `orbital`, `orbital-apps`, `cosmic-apps-source`, `desktop`, `ltris`, `netsurf`, `prboom`, `tuxtype`, `iced-demo` | need a display driver in the image: `rpi-fb` or `vc4d` |
| Desktop variants | `orbital-planes`, `orbital-gl`, `sdl2-gles` | same package names as the normal ones: only one of them can be installed |
| Tools | `assistant`, `assistant-model`, `bugreport`, `bugreport-upload`, `cproc-qbe`, `ddc`, `homesync`, `mkcard`, `redox-fatfs2`, `serverfs`, `tcc`, `timerd` | `homesync` needs `ssh` |
| Network | `bluetooth`, `mdns`, `sshd`, `wifi` | `wifi` and `bluetooth`: the driver's source is in base already, the package builds it (#915, #1594) |
| Sound | `sound` | in the standard image today, because the nightly test checks it |
| Test programs | `chaos`, `ffmpeg-bench`, `gamepad-test`, `icachetest`, `ipv6`, `kerncheck`, `mmap-stop`, `multicast`, `oom-test`, `pointer-bench`, `sbc-bench`, `service-sleep`, `sigregs-test`, `wgpu-probe` | `ipv6` and `multicast` add only their test tools `net6` and `mcast` |
| V3D daemons | `v3dd`, `v3d-vc4`, `v3d21d` | `v3dd` needs `v3d-power` in the image |

## Should become a package

| Experiment | What is in the way | Way |
|---|---|---|
| `vc4d` | one kernel and one base patch; it takes the display over at boot | patches to the default patches; the driver itself lives in its own repository |
| `netdiag` | three base patches (the drivers' `stats` files) | patches to the default patches, then a tool package |
| `cputop` | one kernel patch; the tool works without it, with coarser times | package now, decide about the patch |
| `welcome` | one base patch | patch to the default patches |
| `mesa-v3d`, `mesa-vc4`, `vc4-ioctl`, `v3d-prime` | relibc passes their ioctls on | one general relibc patch for these ioctls, then packages |
| `relibc-tests` | four relibc patches next to the test programs | the programs as a package; a patch under test needs an image |
| `sig-pipe`, `sigcont-restart`, `waitpid-signal`, `kill-time` | nothing: files of a check, the fixes are default patches | one package with all checks of the regression set |
| `timerd-test`, `vc4d-trace` | nothing: only settings | a file in the test row, or the same check package |

## Stays in the image

A change here is tested with an image of its own, then merged, and is in the
next standard image.

| Area | Experiments |
|---|---|
| Board support | `pi400`, `pi400-mem`, `v3d-power` |
| Display and boot | `rpi-fb`, `quiet-boot`, `boot-time` (parked) |
| Drivers and network | `eth-speed`, `genet-coalesce`, `genet-stats`, `dwc2d-netstats`, `netstack-watch`, `clock-states`, `driver-status` (parked) |
| Kernel | `irq-stats`, `serial-rx2`, `proc-maps`, `debug-ring-test` |
| relibc and terminals | `scanf-pipe`, `pty-sigint`, `v3d-ioctl` |
| The package tool | `pkg-hold`, `pkg-repo`, `pkg-persist` |
| Settings of one image | `desktop-via-pkg` (login text of the release card), `assistant-netboot` (image size), `rof-test-autologin` (firmware test card) |

## Open point: a display driver in the standard image

The stable image has no display driver, the release card has `rpi-fb`. So
every graphics test needs an image of its own. On a network boot the driver
cannot come as a package: the text console and Orbital open the display at
boot.

Proposal ([#1344](https://github.com/redox-rpi/redox-rpi/issues/1344)):

1. `rpi-fb` joins `config/stable-image.conf`. It brings `rpi-fbd` and
   `vc4d`, chosen at boot with `DISPLAY_DRIVER`. Desktop programs and the
   video player can then be tested as packages.
2. Later its base and kernel patches become default patches.
3. A change to a display driver itself still needs its own image.

To check first: a nightly run with and without a monitor, and the memory it
takes on the Zero 2 W and the 3B+.

## Candidates for removal

The owner of each topic decides (#693). "Last test" is the
highest test number whose report or queue row names the experiment; it can
miss a use that was not written down.

| Experiment | Why | Last test |
|---|---|---|
| `usb-hub-drop` | diagnosis for #151, closed | 343 |
| `sdhost-stats` | only sets one switch of the driver | 230 |
| `late-dhcp` | a delay for one old test (27) | none found |
| `eth-speed-test` | one setting for `eth-speed` | none found |
| `prebuilt-programs` | `pkg install` does this now; its open question is #40 | none found |
| `boot-no-errors` | only a text; belongs into docs | 582 |

**Already default patches:** 42 directories hold no patch any more, only
their README and sometimes a check script. The names are listed in
[experiments.md](experiments.md#now-default-patches). `build-image.sh`
accepts them so that old commands keep working. Proposal: move the check
scripts to `scripts/`, keep the history in git, and let `build-image.sh`
know the old names from one list.
