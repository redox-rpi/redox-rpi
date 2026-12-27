# Experiments: overview and dependencies

An experiment is a directory under
[`patches/experiments/<name>/`](../patches/experiments/), applied only with
`scripts/build-image.sh --experiment <name>`. What an experiment may contain
and how build IDs count them is in [versioning.md](versioning.md); each
experiment's README has the details and its results. This page lists them
all, with what they change and what they need.

**Kept up to date at every release** (step in
[release-process.md](release-process.md#release)): the release column, new
experiments, and experiments that became default patches.

State: v0.10.0 (2026-12-19), 133 experiments.

## Legend

**Type**, what the experiment changes:

| Code | Meaning | Install later with `pkg`? |
|---|---|---|
| K | kernel patches | no, needs a new card |
| B | base patches (drivers, init, services) | no, needs a new card |
| L | relibc patches | no, needs a new card |
| F | RedoxFS patches | no, needs a new card |
| P | packages, recipes or files only (`config.toml`, `recipes/`) | yes, once the packages are in a repository ([packages.md](packages.md)) |

**Needs**: experiments that must be given before it, in this order. They
are in the experiment's `needs` file, one per line in build order, and the
column names them. The file may list only the direct needs: the build and
the recipe-list CI resolve the rest transitively with
`scripts/experiment-needs.sh` and refuse a cycle (#1476), so a chain such
as `desktop-autologin` needs `desktop` needs `orbital` works without
`desktop-autologin` repeating `orbital`. `build-image.sh` still refuses a
build where a needed experiment is missing or comes later and names the
fix; `check-patches.sh` reads the same file (#1018). A test experiment that
a chosen one needs is put right before it. Text in brackets is not checked:
what it is usually built with, or a choice (a display: `rpi-fb` or `vc4d`).
`scripts/check-experiments.py` (CI, every pull request) fails when a
directory under `patches/experiments/` has no row here, a row names one
that is gone, or a `needs` file names a missing experiment or forms a cycle.

**Sets that must apply together**: two experiments can each apply alone
and still change the same lines, so their patches fail in `cook` when an
image has both (#999, #687). The sets images are built with are listed in
[`config/experiment-combos.conf`](../config/experiment-combos.conf), and
`check-patches.sh` (CI) applies each set too. An experiment that adds to a
shared list or line (a Makefile line, a file list) puts its change in a
block of its own instead, as `quiet-boot` and `wifi` (#937) do.

**Test only**: has a `test-only` file or is in
[`config/test-experiments.conf`](../config/test-experiments.conf);
`--release` leaves it out or refuses it.

## In the release v0.10.0

The eleven release options (`--release v0.10.0 --experiment ...`, see
[releases/v0.10.0-checklist.md](releases/v0.10.0-checklist.md)), in build
order. `orbital`, `orbital-apps`, `cosmic-apps-source` and `desktop` are
given with `--pkg-only`: packages to install, not on the card:

| Experiment | Type | Needs | What it adds |
|---|---|---|---|
| [`rpi-fb`](../patches/experiments/rpi-fb/) | K B P | – | display through the Pi firmware (`rpi-fbd`), text console on HDMI; `vc4d` instead with `DISPLAY_DRIVER=vc4d` at boot |
| [`orbital`](../patches/experiments/orbital/) | P | – (a display: `rpi-fb` or `vc4d`) | Orbital, orbterm, launcher |
| [`orbital-apps`](../patches/experiments/orbital-apps/) | P | `orbital` | COSMIC Files, Sopwith, Ri-li, SDL |
| [`cosmic-apps-source`](../patches/experiments/cosmic-apps-source/) | P | `orbital-apps` | COSMIC apps from source with faster icon lookups |
| [`desktop`](../patches/experiments/desktop/) | P | `orbital` (usually with `orbital-apps`, `cosmic-apps-source`) | the `desktop` command: Orbital started from the console, not at boot |
| [`desktop-autologin`](../patches/experiments/desktop-autologin/) | P | `desktop` | the desktop at boot, logged in as `user` without a login window (Pi 400 daily card) |
| [`desktop-via-pkg`](../patches/experiments/desktop-via-pkg/) | P | – | login text: install the desktop and games with `pkg` (release card without them, #1134) |
| [`devshd-check`](../patches/experiments/devshd-check/) | P | a card image (e.g. `--sdcard`) | adds devshd (TCP 2323) so `check-pkg-install.py` can drive a big-root card over devsh (#1652); test only, never a release card |
| [`tcc`](../patches/experiments/tcc/) | P | – | TinyCC, a C compiler on the Pi |
| [`sound`](../patches/experiments/sound/) | P | – | audio driver service, `audiod`, `tone`, `volume`, `audiotop`, startup sound |
| [`wifi`](../patches/experiments/wifi/) | B P | – | Wi-Fi over SDIO, switched in `/etc/net/config.toml` |
| [`pkg-hold`](../patches/experiments/pkg-hold/) | P | – | `pkg update` keeps our patched packages |
| [`pkg-repo`](../patches/experiments/pkg-repo/) | P | `pkg-hold` | redox-rpi's own package repository, on a release card the GitHub release of redox-rpi/pkg |

A card built with `--release-netboot` and none of these has the text
console, Ethernet, `ssh` and `pkg`, but no display driver, desktop, sound,
Wi-Fi or compiler.

## Active experiments

### Desktop and graphics

| Experiment | Type | Needs | What it does |
|---|---|---|---|
| [`quiet-boot`](../patches/experiments/quiet-boot/) | K B P | – | HDMI shows only the login, no boot messages |
| [`video-plane`](../patches/experiments/video-plane/) | P | `vc4d` | video frames on an overlay plane: the HVS converts YUV and scales (#1261); test only |
| [`video-player`](../patches/experiments/video-player/) | P | – (the window with `orbital` `desktop`, the console with a `vc4d` that has YUV planes, sound with `sound`) | the package `video-player`: `vidplay` in a desktop window with a file list and a bar, or on the console (#1261) |
| [`vc4d`](../patches/experiments/vc4d/) | K B P | – (on the Pi 4 and 400 with `pi400`) | VideoCore display driver instead of `rpi-fbd` (Pi 4 and 400) |
| [`ddc`](../patches/experiments/ddc/) | P | – (not with `rpi-fb`, which has it) | only the DDC/CI tool `ddc` and `ddcd` from `rpi-fb`, for images without it (nightly stable image, #1257) |
| [`gamepad-test`](../patches/experiments/gamepad-test/) | P | – (after the desktop experiments when built with them) | a window that shows a gamepad live |
| [`iced-demo`](../patches/experiments/iced-demo/) | P | `orbital` | a small iced app drawn with tiny-skia (counter and text field), the example for iced apps (#1180) |
| [`sdl1-orbital`](../patches/experiments/sdl1-orbital/) | P | – | SDL 1.2 with fixes to its Orbital video driver (full screen, typed characters, small windows, pointer), for the SDL 1.2 programs below |
| [`tuxtype`](../patches/experiments/tuxtype/) | P | `orbital` `desktop` `sdl1-orbital` (sound with `sound`) | Tux Typing with German lessons |
| [`tuxpaint`](../patches/experiments/tuxpaint/) | P | `orbital` `desktop` `tuxtype` | Tux Paint 0.9.24 in German, as a package (#1228) |
| [`netsurf`](../patches/experiments/netsurf/) | P | `orbital` `desktop` `sdl1-orbital` | the NetSurf web browser as a package (#1230) |
| [`pointer-bench`](../patches/experiments/pointer-bench/) | P | – (built with `cputop`, `orbital` and a display) | measures pointer and window moves |
| [`orbital-planes`](../patches/experiments/orbital-planes/) | P | `orbital` `desktop` and vc4d (`rpi-fb` with `DISPLAY_DRIVER=vc4d`, or `vc4d`) | a dragged window moves on a vc4d overlay plane, not by compositing |
| [`orbital-skip`](../patches/experiments/orbital-skip/) | P | `orbital` `desktop` | Orbital draws no background or window hidden behind an opaque window that holds the whole redraw rectangle (#1549) |
| [`vc4d-trace`](../patches/experiments/vc4d-trace/) | P | vc4d (`rpi-fb` or `vc4d`) | vc4d's trace for `desktop-check.py --trace`; test only |

### Pi 400 and V3D

| Experiment | Type | Needs | What it does |
|---|---|---|---|
| [`pi400`](../patches/experiments/pi400/) | K B | – | first test version on the Pi 400 (BCM2711) |
| [`pi400-mem`](../patches/experiments/pi400-mem/) | K | – | all RAM on the Pi 4 and 400 |
| [`v3d-power`](../patches/experiments/v3d-power/) | B | `pi400` | powers the V3D on the BCM2711; test only (with `v3dd`, #693) |
| [`v3d-vc4`](../patches/experiments/v3d-vc4/) | P | – | V3D 2.1 probe on the Pi 3 family (#664); test only |
| [`v3d21d`](../patches/experiments/v3d21d/) | P | `v3d-vc4` | V3D 2.1 daemon behind `/scheme/v3d` with the vc4 ioctls (#664); test only |
| [`vc4-ioctl`](../patches/experiments/vc4-ioctl/) | L P | `v3d21d` | relibc passes the vc4 ioctls on to `v3d21d`; C test `vc4tri` (#1104); test only |
| [`mesa-vc4`](../patches/experiments/mesa-vc4/) | L P | `vc4-ioctl` | Mesa's vc4 driver, `gles-probe` and `gles-tex` on the Pi 3 family (#664); test only |
| [`drm-prime`](../patches/experiments/drm-prime/) | L | – | relibc: `PRIME_FD_TO_HANDLE` of another driver's buffer, for `v3d-prime` and `vc4-prime` (#1113); test only |
| [`vc4-prime`](../patches/experiments/vc4-prime/) | K B P | `mesa-vc4` `drm-prime` | Pi 3 family: `vc4d` display next to `v3d21d`, Mesa vc4 renders into the display buffer (#1113); test only |
| [`vc4-orbital`](../patches/experiments/vc4-orbital/) | P | `vc4-prime` `desktop` | Pi 3 family: Orbital composites with OpenGL ES on V3D 2.1 (#1113); test only |
| [`v3dd`](../patches/experiments/v3dd/) | P | `pi400` `v3d-power` | V3D daemon; test only |
| [`v3d-ioctl`](../patches/experiments/v3d-ioctl/) | L P | `v3dd` | relibc passes V3D ioctls on |
| [`mesa-v3d`](../patches/experiments/mesa-v3d/) | L P | `v3dd` `v3d-ioctl` (usually with `scanf-pipe`) | OpenGL ES through Mesa's v3d driver |
| [`sdl2-gles`](../patches/experiments/sdl2-gles/) | P | `mesa-v3d` `orbital-apps` | SDL2 with OpenGL ES |
| [`wgpu-probe`](../patches/experiments/wgpu-probe/) | P | `mesa-v3d` `scanf-pipe` | prints wgpu's OpenGL ES adapter and draws a triangle off-screen (#1215) |
| [`glmark2`](../patches/experiments/glmark2/) | P | `scanf-pipe` (and a Mesa: `mesa-v3d` on the Pi 400 or `mesa-vc4` on the Pi 3 family) | the glmark2-es2 benchmark, off-screen (#1549) |
| [`v3d-prime`](../patches/experiments/v3d-prime/) | L P | `vc4d` `v3dd` `v3d-ioctl` `mesa-v3d` `drm-prime` | V3D renders into the display buffer; test only |
| [`orbital-gl`](../patches/experiments/orbital-gl/) | P | `v3d-prime` and its needs | Orbital composites with OpenGL ES; test only |

### Network

| Experiment | Type | Needs | What it does |
|---|---|---|---|
| [`ipv6`](../patches/experiments/ipv6/) | P | – | patches are default; adds only `net6` |
| [`multicast`](../patches/experiments/multicast/) | P | – | patches are default; adds only the test tool `mcast` |
| [`mdns`](../patches/experiments/mdns/) | P | – | mDNS responder, `redox-rpi.local` |
| [`sshd`](../patches/experiments/sshd/) | P | – | OpenSSH server instead of devshd; its relibc, ptyd and ion fixes are default (#1366) |
| [`eth-speed`](../patches/experiments/eth-speed/) | B P | – | Ethernet speed setting at boot |
| [`eth-speed-test`](../patches/experiments/eth-speed-test/) | P | `eth-speed` | sets 100 Mbit/s, for the Pi test |
| [`dwc2d-netstats`](../patches/experiments/dwc2d-netstats/) | B | – | network adapter counters (diagnosis) |
| [`netstack-watch`](../patches/experiments/netstack-watch/) | B | – | watchdog for a stuck netstack; test only |
| [`netdiag`](../patches/experiments/netdiag/) | B P | `dwc2d-netstats` `netstack-watch` | `netdiag`: driver or netstack? |
| [`genet-coalesce`](../patches/experiments/genet-coalesce/) | B | `pi400` | fewer interrupts from the Pi 400 Ethernet (`bcmgenetd`) |
| [`genet-stats`](../patches/experiments/genet-stats/) | B | `pi400` `netdiag` | Pi 400 Ethernet counters in `/scheme/network.genet/stats` |
| [`late-dhcp`](../patches/experiments/late-dhcp/) | P | – | starts dhcpd 90 s late; test |

### Tools and services

| Experiment | Type | Needs | What it does |
|---|---|---|---|
| [`cproc-qbe`](../patches/experiments/cproc-qbe/) | P | `tcc` | a second, optimising C compiler; work in progress |
| [`timerd`](../patches/experiments/timerd/) | P | – | runs commands at set times |
| [`timerd-test`](../patches/experiments/timerd-test/) | P | `timerd` | two test timers |
| [`welcome`](../patches/experiments/welcome/) | B P | – | first-boot setup |
| [`bugreport`](../patches/experiments/bugreport/) | P | – | bug report file from inside the image (release variant) |
| [`bugreport-upload`](../patches/experiments/bugreport-upload/) | P | – | instead of `bugreport`: also sends it to the build host; test only |
| [`homesync`](../patches/experiments/homesync/) | P | `sshd` `timerd` | backs up the home directory over SSH, optional daily push |
| [`bluetooth`](../patches/experiments/bluetooth/) | P | – | first step to Bluetooth on the Pi 3B+: firmware upload, chip info and scans with the tool `bt`, no pairing yet (#54) |
| [`serverfs`](../patches/experiments/serverfs/) | P | – | a WebDAV directory as a scheme (read-only) |
| [`assistant`](../patches/experiments/assistant/) | P | – | local language model runtime and assistant |
| [`assistant-model`](../patches/experiments/assistant-model/) | P | `assistant` | the model file (SD card image only) |
| [`assistant-netboot`](../patches/experiments/assistant-netboot/) | P | `assistant` | network-boot image with room for the model |
| [`prebuilt-programs`](../patches/experiments/prebuilt-programs/) | P | – | bash, nano, vim, curl and others from upstream binaries |
| [`redox-fatfs2`](../patches/experiments/redox-fatfs2/) | P | – | the FAT boot partition from Redox |
| [`cputop`](../patches/experiments/cputop/) | K P | – | shows who uses the CPU |
| [`mkcard`](../patches/experiments/mkcard/) | P | – | `mkcard`: writes a card image on Redox (boot FAT, RedoxFS) |
| [`no-growfs`](../patches/experiments/no-growfs/) | B | – | the SD card keeps its partition sizes: no growfs, no restart on the first boot (#1262); for the firmware release card |

### Packages

| Experiment | Type | Needs | What it does |
|---|---|---|---|
| [`pkg-hold`](../patches/experiments/pkg-hold/) | P | – | `pkg update` keeps our patched packages |
| [`pkg-repo`](../patches/experiments/pkg-repo/) | P | `pkg-hold` | redox-rpi's own package repository |
| [`pkg-persist`](../patches/experiments/pkg-persist/) | P | `pkg-hold` `pkg-repo` | installed packages survive a reset |
| [`bash-sed`](../patches/experiments/bash-sed/) | P | – (built with `--pkg-only`) | bash and sed as packages (bash without the `/usr/bin/sh` link, which is the image's `sh-hint`), for `#!/bin/sh` scripts such as wcurl (#1231) |

### Drivers, kernel and relibc: fixes and diagnosis

| Experiment | Type | Needs | What it does |
|---|---|---|---|
| [`dwc2d-restart`](../patches/experiments/dwc2d-restart/) | – | – | no patches left: base `0234` restarts a stuck USB controller in every image (#835) |
| [`usb-hub-drop`](../patches/experiments/usb-hub-drop/) | B | `dwc2d-netstats` | USB hub drop: diagnosis and recovery |
| [`sdhost-stats`](../patches/experiments/sdhost-stats/) | B | – | transfer statistics of the SD driver |
| [`irq-stats`](../patches/experiments/irq-stats/) | K | – | interrupt and timer counters |
| [`clock-states`](../patches/experiments/clock-states/) | B | – | which firmware clocks run at idle |
| [`serial-rx2`](../patches/experiments/serial-rx2/) | K | – | fewer lost characters on fast serial input |
| [`pty-sigint`](../patches/experiments/pty-sigint/) | B L P | – | Ctrl-C while a program starts |
| [`pty-sigint-debug`](../patches/experiments/pty-sigint-debug/) | B | `pty-sigint` | ptyd logs each Ctrl-C; QEMU only |
| [`scanf-pipe`](../patches/experiments/scanf-pipe/) | P | – (its check needs `tcc`) | check that scanf keeps its look-ahead character on a pipe (the fix is relibc 0089) |
| [`kernel-borrow-populate`](../patches/experiments/kernel-borrow-populate/) | K | – | result: no effect |
| [`kernel-tlb-debug`](../patches/experiments/kernel-tlb-debug/) | K | – | diagnosis: stalled TLB shootdowns |
| [`scheme-dead-reply`](../patches/experiments/scheme-dead-reply/) | K | – | debug: replies to callers that are gone |
| [`t1-memmap`](../patches/experiments/t1-memmap/) | K | – | memory map on an unhandled exception |
| [`proc-maps`](../patches/experiments/proc-maps/) | K | – | `/scheme/sys/maps`: every grant of every process with its resident pages (#853, RFC 0007); test only |
| [`ldso-diagnostics`](../patches/experiments/ldso-diagnostics/) | L | – | ld.so checks; result: nothing found |
| [`sigentry-x1x2-revert`](../patches/experiments/sigentry-x1x2-revert/) | L | – | negative control for `sigregs-test`; never in an image |
| [`boot-no-errors`](../patches/experiments/boot-no-errors/) | – | – | README only: inventory of avoidable boot errors |

### Tests

| Experiment | Type | Needs | What it does |
|---|---|---|---|
| [`relibc-tests`](../patches/experiments/relibc-tests/) | L P | – | relibc's test suite on Redox |
| [`chaos`](../patches/experiments/chaos/) | P | – | fault injection and recovery checks |
| [`os-test`](../patches/experiments/os-test/) | P | – | the os-test POSIX suite in the image, iconv and libintl tests linked (#1395); test only |
| [`sigregs-test`](../patches/experiments/sigregs-test/) | P | – | register test for the signal entry |
| [`icachetest`](../patches/experiments/icachetest/) | P | – | instruction cache stress test |
| [`oom-test`](../patches/experiments/oom-test/) | P | – | uses up all memory; test only |
| [`ffmpeg-bench`](../patches/experiments/ffmpeg-bench/) | P | – | H.264 decoding speed with ffmpeg (#1261); needs ffmpeg with libx264 on the build host; test only |
| [`sbc-bench`](../patches/experiments/sbc-bench/) | P | – | our SBC encoder (`tools/sbc`) and its speed benchmark `sbc-encode --bench` (#1497); test only |
| [`service-sleep`](../patches/experiments/service-sleep/) | P | – | a service that sleeps while it answers a request; test only |
| [`mmap-stop`](../patches/experiments/mmap-stop/) | P | – | repro for scheme mmap; test tool only |
| [`kerncheck`](../patches/experiments/kerncheck/) | P | – | calls that once panicked the kernel; test only |
| [`governor-test`](../patches/experiments/governor-test/) | P | – | sets the `performance` governor at boot |
| [`kill-time`](../patches/experiments/kill-time/) | P | `tcc` | how fast signals end a process; test only |
| [`debug-ring-test`](../patches/experiments/debug-ring-test/) | K | `tcc` | timed and numbered writes to `/scheme/debug`, `/scheme/sys/panic_test`; test only |
| [`sig-pipe`](../patches/experiments/sig-pipe/) | P | `tcc` | fix is default; only the check |
| [`sigcont-restart`](../patches/experiments/sigcont-restart/) | P | `tcc` | fix is default; only the check |
| [`waitpid-signal`](../patches/experiments/waitpid-signal/) | P | `tcc` | fix is default; only the check |
| [`rof-test-autologin`](../patches/experiments/rof-test-autologin/) | P | – | root logged in on HDMI; rpi-open-firmware test card only, test only |

### Parked

Listed in [`patches/experiments/parked.txt`](../patches/experiments/parked.txt):
they knowingly do not apply on the pinned upstream commits.

| Experiment | Type | What it does |
|---|---|---|
| [`boot-time`](../patches/experiments/boot-time/) | B | shorter boot |
| [`driver-status`](../patches/experiments/driver-status/) | B | a `status` file in driver schemes |

## Now default patches

These are in every image. The name is still accepted and adds nothing, so
old build commands keep working; the README keeps the history.

`cpu-clock`, `cpu-ondemand`, `ctx-leak-fix`, `dwc2-interrupts`,
`dwc2d-boottime`, `dwc2d-short-reply`, `gpio`, `i2c`, `spi`, `icache-sync`,
`ifconfig-mac`, `keyboard-de`, `lan78xx-multicast`, `netstack-multi`,
`no-backtrace`, `pi-clean-boot`, `pipe-write-all`, `redoxfs-coalesce-1m`,
`redoxfs-rename`, `redoxfs-truncate`, `redoxfs-write-coalesce`, `rtl8152`,
`scheme-reregister`, `sdhost-boot`, `sdhost-driver`, `serial-rx`, `sigdelivery-x0`,
`sigentry-thread-signals`, `sigentry-x18`, `sigreturn-svc`, `sigsegv`,
`timesync`, `timezone`, `usb-fat`, `usb-hotplug`, `usb-mouse`, `usb-port-power`.

Now part of `sound`: `hdmi-audio`, `pwm-audio`.

Retired (no longer applies, kept in history): `sigentry-by-name`.
