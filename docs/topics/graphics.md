# Graphics

Display and GPU drivers for the Pi. The page started as the effort analysis
of 2026-10-29 ([#33](https://github.com/redox-rpi/redox-rpi/issues/33)).
That analysis, the first build steps and their measurements follow below
the current state. Updated 2026-12-03.

## State

Three display paths exist; each image uses one of them:

| Path | What drives the screen | Boards | Where |
|---|---|---|---|
| `vesad` | the boot framebuffer that U-Boot (UEFI GOP) or the boot stub hands over, one fixed mode, software drawing | every board | default in every image |
| `rpi-fbd` | the firmware framebuffer through the mailbox (`rpi-firmwared`'s `property` file): EDID, mode list, double buffering, DMA blits, blanking | Pi 3B+, Zero 2 W, Pi 400 | experiment [`rpi-fb`](../../patches/experiments/rpi-fb/README.md); the desktop of the release options |
| `vc4d` | the HVS itself ([redox-rpi/vc4d](https://github.com/redox-rpi/vc4d), GPL-2.0-only): primary, overlay and cursor planes, flips on the vertical blank | HVS4: Pi 3, 3B+, Zero 2 W; HVS5: Pi 4, 400 | experiment [`vc4d`](../../patches/experiments/vc4d/README.md), a recipe that pins a vc4d commit; in `rpi-fb` images chosen at boot with `DISPLAY_DRIVER=vc4d` in `cmdline.txt` or the boot environment ([#967](https://github.com/redox-rpi/redox-rpi/issues/967)) |

The desktop is Orbital (experiments `orbital`, `orbital-apps`, `desktop`).
It boots to the console; `desktop` on a logged-in console starts Orbital on
a new VT for that user and switches to it, and "Exit" in the launcher's menu ends the session and
returns to the console ([#805](https://github.com/redox-rpi/redox-rpi/issues/805),
[#943](https://github.com/redox-rpi/redox-rpi/issues/943)).

On the Pi 400 the V3D 4.2 GPU renders too (G2 to G4 below): `v3dd` is the
V3D daemon, Mesa's `v3d` driver gives OpenGL ES 3.0, and Orbital can
composite its screen on the GPU into vc4d's buffers.
Vulkan on the Pi 400 through Mesa's `v3dv` is planned in
[graphics-vulkan.md](graphics-vulkan.md).

On the Pi 3 family the V3D 2.1 renders too: `v3d21d`, Mesa's `vc4`
driver (OpenGL ES 2.0) and Orbital compositing on the GPU, described in
[graphics-pi3-gpu.md](graphics-pi3-gpu.md).

### Modes and monitors

- **The firmware chooses the mode at power-on** from the monitor's EDID and
  sets up HDMI. `vesad`, `rpi-fbd` and `vc4d` keep that mode; `rpi-fbd` and
  `vc4d` scale smaller client modes to it. vc4d on the BCM2711 can set
  1280x720 itself (G5 step 4, opt-in).
- **`hdmi_force_hotplug=1`** is in `config/config.txt` for every image
  ([#824](https://github.com/redox-rpi/redox-rpi/issues/824)). Without a
  monitor that answers at power-on, HDMI still comes up and Redox gets a
  framebuffer: 640x480 on the Zero 2 W and the Pi 400. Without the line the
  firmware left HDMI off, and a monitor plugged in later stayed black.
- **Hotplug:** a monitor plugged in after power-on shows the console, and
  `rpi-fbd` notices it by polling the EDID every 5 s ("monitor connected"
  with its name), but the mode stays the one from power-on (640x480 when
  nothing answered) until a reboot. Changing the mode then is
  [#876](https://github.com/redox-rpi/redox-rpi/issues/876).
- **Memory:** `gpu_mem=16` leaves the VideoCore 16 MiB, enough for one
  1920x1080 or 1920x1200 framebuffer of `rpi-fbd`; double buffering at that
  size needs `gpu_mem=32`. vc4d's buffers are dumb buffers in Redox memory,
  physically contiguous (kernel contiguous blocks up to 16 MiB), so vc4d
  does not need GPU memory.

### Monitor control (DDC/CI)

[#913](https://github.com/redox-rpi/redox-rpi/issues/913): with experiment
`vc4d`, the `ddc` tool sets the monitor's brightness, contrast, input,
volume and power mode over DDC/CI (VESA MCCS on the HDMI DDC lines, I2C
address 0x37).

- vc4d owns the DDC bus for the EDID and offers `/scheme/ddc`: raw
  transfers to 0x37 only (root), so the EDID EEPROM at 0x50 cannot be
  written. The `ddc` tool builds the MCCS messages: `ddc detect`,
  `ddc get brightness`, `ddc set brightness 30`, `ddc set power standby`,
  `ddc set input 15`, `ddc caps`.
- Without vc4d, next to `rpi-fbd` (experiment `rpi-fb`), `ddcd` serves the
  same `/scheme/ddc` from the same code (package `ddc`,
  [#958](https://github.com/redox-rpi/redox-rpi/issues/958)): it opens the
  bus at the first use, waits while the firmware reads the EDID and tries
  a failed transfer again.
- Our own small tool instead of a ddcutil port: Redox has no i2c-dev, and
  ddcutil needs GLib.
- On the Pi 4 and 400, vc4d reads the EDID only with `/etc/vc4d-edid-on`,
  which takes the bus from the firmware at start. Without that file it
  serves `/scheme/ddc` too and, as `ddcd`, takes the bus at the first use
  ([#1648](https://github.com/redox-rpi/redox-rpi/issues/1648)). The
  monitor needs DDC/CI switched on in its menu.
- Input codes are the monitor's own: the lab's HP 27 uses 15 for DVI,
  17 for HDMI and 19 for USB, not the MCCS table (`/etc/ddc-inputs`
  names them for the `monitor` app, [#917](https://github.com/redox-rpi/redox-rpi/issues/917)).
  It answers DDC/CI on HDMI in standby and while it shows another input,
  so the Pi can switch it away and back. Some monitors take DDC/CI only
  on the input they show: after switching away, the way back is the
  monitor's buttons or the other computer.
- The NanoKVM on the lab 3B+ does not pass DDC/CI through (no answer at
  0x37).

### Known limits

- Window drags on the CPU path cost about 90 % of a core (Orbital redraws
  the window and what it uncovers). On the Pi 400 the GPU path brings this
  to about 17 % for Orbital.
- Short display stalls on the Zero 2 W with vc4d
  ([#563](https://github.com/redox-rpi/redox-rpi/issues/563)).
- Button and key lag while Orbital holds a window read
  ([#456](https://github.com/redox-rpi/redox-rpi/pull/456)).
- iced apps (COSMIC Files, [`iced-demo`](../../tools/iced-demo/README.md))
  draw on the CPU with tiny-skia: wgpu has no GPU backend here until
  [#664](https://github.com/redox-rpi/redox-rpi/issues/664). See
  [Things to check for a port](../packages.md#things-to-check-for-a-port).
- `orbterm` draws about 4 ms per output line (no glyph cache); a faster
  terminal is upstream work.

## Upstream Redox

Redox has a real graphics driver interface: `driver-graphics`
speaks the **Linux DRM/KMS interface** (the ioctls `MODE_GET_CONNECTOR`,
`MODE_SET_CRTC`, `MODE_CREATE_DUMB`, `MODE_DIRTYFB`, planes, cursor, gamma,
hotplug events). Display servers use it through `graphics-ipc`, the same way
Linux programs use `/dev/dri/card0`. Since base `59a2abbe` it also exports
dumb buffers as PRIME fds (`PRIME_HANDLE_TO_FD`).

| Driver | What | Size |
|---|---|---|
| `vesad` | the boot framebuffer, one fixed mode | 400 lines |
| `virtio-gpud` | QEMU's virtio GPU, 2D only (modes, EDID, hotplug) | 1200 lines |
| `ihdgd` | Intel display engine: modes, outputs, no 3D | 4800 lines |
| `driver-graphics` | the shared DRM/KMS layer | 2900 lines |

Upstream has no 3D driver; Mesa runs there only as the software renderer.
The V3D path of this project (`v3dd`, the render node
`/dev/dri/renderD128`, relibc passing the V3D and syncobj ioctls on) is the
first one on Redox.

## Steps

From the firmware's framebuffer to the GPU. "Before" is the estimate of
2026-10-29, before any code.

| Step | What | Before | Where it is |
|---|---|---|---|
| 1a | Firmware framebuffer: `rpi-fbd` with buffer, modes and EDID through the mailbox; boot stub framebuffer for direct boot | 1–2 weeks | experiment `rpi-fb` |
| 1b | Double buffering by the mailbox's virtual offset (tag `0x00048009`), wait for the vertical blank (tag `0x0004800e`), EDID polling, blanking | part of 1a | experiment `rpi-fb` |
| 2a | DMA blits: the copy to the screen by the DMA controller | 2–4 weeks | experiment `rpi-fb` |
| – | Desktop: Orbital, keyboard, mouse, terminal, apps | – | experiments `orbital`, `orbital-apps`, `desktop` |
| 2b | Own display driver `vc4d`: HVS planes and cursor, flips on the vertical blank, EDID over DDC, mode registers ([#188](https://github.com/redox-rpi/redox-rpi/issues/188)) | 2–3 months | experiment `vc4d`, on HVS4 and HVS5 |
| 3 | 3D: on the Pi 3 the V3D 2.x (OpenGL ES 2.0, Mesa `vc4`); on the Pi 4 and 400 the V3D 4.2 (Mesa `v3d`) | 6+ months | Pi 400: G2 to G4 below; Pi 3: [graphics-pi3-gpu.md](graphics-pi3-gpu.md) |

Steps 1 and 2a went fast because Redox had a template for every part and
the firmware does the HDMI work (see Effort below).

## Pi 400 plan, G1 to G5

Maintainer decision, 2026-11-24: the Pi 400 graphics drivers come first,
next to bug fixes. Five work packages, each an issue under
[redox-rpi/vc4d#8](https://github.com/redox-rpi/vc4d/issues/8):

| Package | What | Where it is |
|---|---|---|
| G1, [#667](https://github.com/redox-rpi/redox-rpi/issues/667) | vc4d (HVS5) as the Pi 400's display driver: flips on pixel valve 2's vertical blank, cursor plane, desktop fixes #449 and #599 | experiment `vc4d` |
| G2, [#668](https://github.com/redox-rpi/redox-rpi/issues/668) | asynchronous `v3dd`: job queue with fences, one GPU address space per client, a binary interface after Linux's V3D ioctls, MMU faults back to the client, reset after a hung job | vc4d `v3dd`; experiment `v3dd` |
| G3, [#669](https://github.com/redox-rpi/redox-rpi/issues/669) | OpenGL ES through Mesa's v3d driver: relibc passes the DRM ioctls on, `v3dd` answers libdrm (render node, sync objects), Mesa 24.0 without LLVM, `gles-probe`, `gles-demo`, SDL2 with GLES | experiments `v3d-ioctl`, `mesa-v3d`, `sdl2-gles` |
| G4, [#670](https://github.com/redox-rpi/redox-rpi/issues/670) | Orbital composites on the GPU: `v3dd` imports vc4d's dumb buffers as PRIME fds and renders into them with no CPU copy | experiments `v3d-prime`, `orbital-gl`; vc4d branch `g4-prime` ([vc4d#32](https://github.com/redox-rpi/vc4d/pull/32)) |
| G5, [#671](https://github.com/redox-rpi/redox-rpi/issues/671) | display modes set by vc4d on the BCM2711 | steps below |

**G4 numbers** (Pi 400 at 1080p): `prime-probe --compose` composites four
half-screen windows in 5.7 ms on the V3D and 14.6 ms on the CPU, with the
same pixels. In Orbital a window drag costs, as shares of one core,
Orbital 17 %, `v3dd` 15 % and vc4d 6 % on the GPU path, against Orbital
81 % and vc4d 3 % on the CPU path. Opening a terminal takes 0.5 s instead
of 5.3 s.

**G5 steps** (vc4d `ddc.rs`, `mode.rs` and the `mode` crate; each one opt-in
by a file in `/etc`, the default keeps the firmware's mode):

1. EDID over HDMI0's own I2C controller (`bsc` at `0x7ef04500`), parsed
   with `vc4-edid` (`/etc/vc4d-edid-on`). On vc4d main.
2. Pixel valve 2 and HDMI0 timing computed for the BCM2711 and logged next
   to the firmware's, read only. The valve takes two pixels per clock, so
   horizontal values are halved. All twelve registers equal the firmware's
   at 1080p. [vc4d#34](https://github.com/redox-rpi/vc4d/pull/34).
3. vc4d writes the firmware's own mode itself, in Linux's order (video off,
   valve off, FIFO emptied, HDMI timing, valve timing, on), and reads it
   back (`/etc/vc4d-mode-write`). [vc4d#35](https://github.com/redox-rpi/vc4d/pull/35).
4. The first real mode change: HDMI0 to 1280x720 at 60 Hz, with the HDMI
   PHY programmed for 74.25 MHz after Linux `vc5_hdmi_phy_init()`, and a
   black-screen check without a person (read-back, encoder frame counter,
   FIFO, EDID, SCDC); `restore` goes back to 1080p after a few seconds
   (`/etc/vc4d-mode-720p`). [vc4d#36](https://github.com/redox-rpi/vc4d/pull/36).

What G5 still needs after step 4: a mode list from the EDID, other pixel
clocks, a client's `set_crtc` choosing the mode, and the second HDMI port.

Elsewhere: vc4d's host tests (`hvs`, `edid`, `mode`) run in vc4d's own CI
([#271](https://github.com/redox-rpi/redox-rpi/issues/271)).

## The analysis of 2026-10-29

Written before any code; kept as the reasoning behind the steps.

### Step 1: a firmware framebuffer driver

A new driver (or a second scheme inside `rpi-firmwared`, which already owns
the mailbox) that sets up the framebuffer itself through the firmware's
property tags, instead of inheriting U-Boot's:

| Tag | Use |
|---|---|
| `0x00030020` get EDID block | the monitor's modes, block by block |
| `0x00048003` / `0x00048004` set physical / virtual size | the resolution |
| `0x00048005` set depth, `0x00048006` pixel order | 32 bits, RGB or BGR |
| `0x00040001` allocate buffer, `0x00040008` get pitch | the buffer and its line length |
| `0x00048009` set virtual offset | double buffering by moving the visible window |
| `0x00040002` blank screen | screen off and on |

It implements `GraphicsAdapter` from `driver-graphics`, like `vesad`, but
with a connector whose modes come from the EDID and a `set_crtc` that asks
the firmware for a new size. `fbcond` and Orbital work on it unchanged.

- **What it gives:** the resolution can be chosen and changed at runtime;
  the EDID is readable; double buffering without tearing; the screen can be
  blanked. It works without U-Boot, so **#15 direct boot gets a picture**.
- **What it does not give:** real hotplug. The firmware sends no event; the
  driver could only poll the EDID every few seconds and re-allocate when a
  monitor appears. The firmware still owns the display hardware.
- **Size: 1 to 2 weeks**, including Pi tests with a person at the screen.
  About 600 to 900 lines, most of it like `vesad` and `virtio-gpud`.
- **Smaller first step for #15: 1 to 2 days.** `rpi-boot-stub` asks the
  firmware for a framebuffer (the same tags, before the kernel starts) and
  writes the `FRAMEBUFFER_*` variables like the Redox bootloader does.
  `vesad` stays as it is. Fixed resolution, but direct boot has a screen.

### Step 2: faster 2D

The CPU copies every changed pixel today. Two ways to take work off it:

- **DMA blits: 2 to 4 weeks**, after the common DMA plan (#21). The BCM2835
  DMA engine copies and fills 2D rectangles. Useful for `MODE_DIRTYFB`
  copies, scrolling in `fbcond` and Orbital's damage copies. Gain: maybe
  half of the copy time and a free CPU core; the memory bandwidth stays
  the same. Worth measuring the CPU cost first (a full 1920x1200 frame is
  9 MiB).
- **Taking the display over from the firmware: 2 to 3 months.** Linux's
  `vc4` KMS driver programs the display hardware itself: the HVS (hardware
  video scaler, which composes several planes with scaling), the pixel
  valves (timing) and the HDMI encoder with its clocks and hotplug pin.
  That brings real hotplug, hardware planes and a hardware cursor, and
  frees the screen from the firmware's choices. It is the part of the Linux
  driver that has the most code and the most Pi-model differences; the
  firmware path of step 1 covers most needs.

### Step 3: 3D with the V3D GPU

The VideoCore IV's 3D block (V3D) does OpenGL ES 2.0 (no Vulkan; Mesa's
`v3dv` is for the Pi 4 and later). Broadcom published its register and
architecture guide in 2014, and Linux and Mesa have open drivers:

- **Kernel side (Linux `vc4`):** allocates GPU buffers as physically
  contiguous memory (CMA), because the V3D has **no MMU**; takes command
  lists for the binner (sorts triangles into tiles) and writes the render
  command lists itself; **checks every command list and shader** before it
  runs, because without an MMU a bad one could read or write any memory;
  waits for the GPU's interrupts and keeps fences.
- **User side (Mesa `vc4`):** a Gallium driver that compiles shaders and
  builds command lists, talking to the kernel through `vc4` ioctls of
  libdrm, plus EGL and GBM to bring buffers to the screen.

What Redox would need:

1. A V3D driver daemon with the `vc4` ioctls (create buffer, map, submit,
   wait), including the command list and shader checks, ported from Linux:
   the checks are the hard and security-critical part.
2. Extensions to `driver-graphics`: render nodes, GEM handles and buffer
   sharing between processes (PRIME), sync objects.
3. Mesa's `vc4` driver built for Redox, with a Redox platform for EGL/GBM.
4. Orbital (or a newer compositor) using EGL instead of copying in software.
5. Much more GPU memory: `gpu_mem` and a CMA-like pool, taken from the
   1 GiB (512 MiB on the Zero 2 W).

- **Size: 6 months or more**, and it touches upstream Redox interfaces that
  do not exist yet (no other Redox driver needs render nodes so far).
- **Benefit on a Pi 3: small.** GLES 2.0 with little memory; the Redox
  desktop is 2D. It makes sense only once upstream Redox has a 3D path for
  some other GPU that this could follow.
- **The other way, the firmware's own GL (VCHIQ): not recommended.**
  Circle and Ultibo get OpenGL ES 1.1/2.0 and OpenVG by porting the Pi's old
  closed "userland" libraries, which hand the GL calls to a driver running
  on the VideoCore. It needs VCHIQ (on the wish list, large) and the full
  firmware (`gpu_mem` above 16, not the cut-down `start_cd.elf`). Raspberry
  Pi itself dropped that driver, and in Circle it works only for 32-bit
  ARM.

### Other systems on the Pi

| System | Display | 3D |
|---|---|---|
| Linux | `vc4` KMS driver (step 2), formerly firmware KMS | Mesa `vc4` (step 3) |
| Circle (C++ bare metal) | firmware framebuffer (step 1) | firmware GL over VCHIQ, 32-bit only |
| Ultibo (Pascal) | firmware framebuffer | firmware GL over VCHIQ |
| NetBSD | firmware framebuffer | firmware GL over VCHIQ (pkgsrc) |
| FreeBSD, Plan 9 | firmware framebuffer | none |

Every hobby system stopped at step 1 or took the closed firmware GL path.
Only Linux has an open display and 3D driver, written with Broadcom's help.

## How step 1 was built (2026-10-29 and 30)

The work started on branch [`graphics-fb`](https://github.com/redox-rpi/redox-rpi/tree/graphics-fb)
(on `fw-direct-boot`), started 2026-10-29:

- **Boot stub framebuffer (small step, done in QEMU):** `rpi-boot-stub`
  asks the firmware for a 32-bit framebuffer of the display size it chose
  (pixel order "BGR", alpha ignored; #1313) and passes it in the
  `FRAMEBUFFER_*` variables. `vesad`, `fbcond` and the kernel's boot
  messages use it unchanged, so direct boot (#15) has a screen.
  `RPI_FB=1280x720` in `cmdline.txt` picks another size, `RPI_FB=off`
  none. QEMU: login prompt on screen at 640x480 and 1280x720.
- **`rpi-fbd`, step 1 driver (first version, works in QEMU):** experiment
  [`rpi-fb`](https://github.com/redox-rpi/redox-rpi/tree/graphics-fb/patches/experiments/rpi-fb).
  It talks to the firmware through a new `property` file of
  `rpi-firmwared` (only one process uses the mailbox), reads the EDID,
  offers the display size, the EDID modes and common sizes, and takes the
  console over from `vesad`. A mode change allocates a new framebuffer;
  the firmware scales it to the monitor's mode from power-on. QEMU:
  handover and a switch from 640x480 to 1280x720 at runtime work.
- **Without a monitor:** the display counts as connected at the firmware's
  fallback size, `rpi-fbd` logs `no EDID`, and the boot goes on.
- **Monitor turned on after power-on (user finding 2026-10-29):** no
  picture. The firmware switches HDMI on only when a monitor answers at
  power-on, and nothing in Redox can switch it on later: the documented
  property interface has no HDMI or hotplug tag, only the EDID. Fix on the
  branch: `hdmi_force_hotplug=1` in `config/config.txt` (netboot and SD
  images), so HDMI is always on; a monitor on at power-on still gets its
  own mode, one turned on later gets the firmware's fallback mode. A fixed
  mode (`hdmi_group`/`hdmi_mode`, commented out there) would give every
  monitor that size, but loses the native 1920x1200 of the test monitor.
  Pi check in #34. Real hotplug (new mode for a new monitor) needs the
  display hardware itself (step 2); `rpi-fbd` could at most notice a new
  monitor by polling the EDID.
- **Pi test #34** in the [queue](../test-plan.md), image built. The screen
  checks need a person and wait for another visit.
- **Branch [`graphics-fb2`](https://github.com/redox-rpi/redox-rpi/tree/graphics-fb2)**
  (on `graphics-fb`, so #34 stays as queued), patch `0026`, works in QEMU
  (`v0.3.0-dev-179-gc7d38dd+xb2e2`, the build server
  `~/redox-rpi-graphics/keep/`):
  - **EDID polling** every 5 seconds: a monitor that comes or goes is
    logged and clients get a hotplug event. It does not give the monitor a
    new HDMI mode (the firmware keeps the one from power-on), and whether
    the firmware reads the EDID again later is only known after a Pi test.
  - **Double buffering** with the firmware's virtual offset, when two
    screens fit into half of the GPU memory: with `gpu_mem=16` up to about
    1280x800, so **not at the test monitor's 1920x1200** (that needs
    `gpu_mem=32`, 16 MiB less RAM for Redox).
  - **Screen blanking** when a client sets no mode; nothing in Redox does
    that yet.
- **Branch [`graphics-fb3`](https://github.com/redox-rpi/redox-rpi/tree/graphics-fb3)**
  (on `graphics-fb2`), patch `0027`, **step 2 prototype: DMA blits**, works
  in QEMU (`v0.3.0-dev-189-gb7fe574+xb2e2`). Built on the DMA plan of #21:
  channel 5, one 2D control block per frame, dumb buffers in uncached DMA
  memory, the register code copied from `bcm2835-sdhostd` (to move into a
  common crate later, agreed with the SD session). A test blit at start
  finds out whether the controller moves YLENGTH rows or one more (QEMU:
  one more). `RPI_FB_DMA=off` copies with the CPU, `RPI_FB_BENCH=1`
  measures drawing and blits both ways. QEMU cannot say whether it pays
  off: uncached dumb buffers make drawing slower, DMA makes the blit
  cheaper; Pi test #44.
- **Branch [`graphics-gui`](https://github.com/redox-rpi/redox-rpi/tree/graphics-gui)**
  (on `graphics-fb3`), **effort probe: Orbital, Redox's desktop**, works in
  QEMU at 1280x720 (`v0.3.0-dev-193-g2983d13+xdf3e`, experiment
  [`orbital`](https://github.com/redox-rpi/redox-rpi/tree/graphics-gui/patches/experiments/orbital)):
  - **It runs unchanged.** Orbital, its login window, launcher and
    terminal come as binary packages (upstream's `desktop-minimal`
    config); `rpi-fbd` is a normal Redox display to it, with DMA blits.
  - **Two `rpi-fbd` fixes it showed:** double buffering copied the whole
    screen every frame after a while (the damage of both buffers was kept
    as a union that only grew; in `graphics-fb2` too, costs speed only),
    and Orbital composes in the buffer it gets, which with DMA is uncached
    memory, slow to read; clients now draw into a shadow buffer in normal
    memory and only copy the changed part over.
  - **Input:** the USB keyboard works (`dwc2d`, one keyboard in the boot
    protocol), but **there is no mouse driver**, so Orbital is keyboard
    only. `dwc2-interrupts` (a default patch on main) is needed; without
    it `dwc2d` polls on a whole core.
  - **Memory:** 140 MiB used without Orbital, about 160 MiB with the
    desktop, of 932 MiB (QEMU, `free`). Fits the Pi's 1 GB easily.
  - **Frame rate:** QEMU's DMA model is slow (30 to 57 frames per second
    for 512x512 in `drawbench`), so the real number comes from the Pi
    test #54. The login to desktop takes under 90 s in QEMU (earlier runs
    measured minutes, but the test helper caused that; see Mouse), to be
    timed on the Pi.
  - **Keyboard and terminal** (`v0.3.0-dev-195-g671b427+xdf3e`):
    `dwc2d`'s existing keyboard events reach Orbital and the terminal
    window without changes (`echo Hi` typed in `orbterm` ran; Super-F12
    shows Orbital's FPS counter). The launcher's Super-T asks for
    `cosmic-term`, which is not packaged; the image links it to `orbterm`.
    Without a mouse, Super-Numpad-0 turns on Orbital's mouse keys.
  - **Terminal speed:** about 4 ms per output line for drawing (`ls -R
    /usr`, 679 lines: 5.6 s in `orbterm`, 2.7–3.0 s to `/dev/null`).
    `orbterm` renders each character with `rusttype` without a glyph
    cache and sends its whole window (1024x600, 2.4 MB) on every update;
    the DMA blits are not the limit. A faster terminal is upstream work in
    `orbterm`/`orbfont` (glyph cache, only the changed rows as damage).
  - **Memory with a terminal:** 194 MiB used (login window plus
    `orbterm`); the biggest part is the decoded background picture (84
    MB in `background`).
  - **Mouse** (branch `graphics-gui-mouse`, this work merged with the
    USB session's `usb-mouse`, #48; image
    `v0.3.0-dev-222-g67cef7a+xd99d`): in QEMU the pointer moves, hovering
    shows the launcher's tooltips and the buttons arrive, with no change
    in Orbital or `rpi-fbd`. **The whole desktop works by keyboard and
    mouse** (2026-10-30): Enter at the login window, the desktop within 90
    s, a click on the launcher's terminal icon opens `orbterm` within 90
    s, and `echo hi` typed there prints `hi`. Earlier runs showed late
    moves, logins of minutes, a click that opened nothing and `getty` and
    `bcm2835-sdhci` at 12 minutes of CPU; all of that came from the test
    helper, which did not read QEMU's serial output while sending input,
    so programs writing to the console blocked.
  - **Memory for the desktop with `gpu_mem=16`:** in QEMU (`free`, 932 MiB
    for Redox) 194 MiB used at the login window and 270 MiB with the
    desktop and a terminal: `background` 82 MB (the decoded picture),
    `orbital` 25 MB, `launcher` 9 MB, `orbterm` 6 MB. On the Pi,
    `gpu_mem=16` leaves Redox about 1008 MiB, more than QEMU's 932, so
    the desktop uses about a quarter of it. The framebuffer itself is in
    the GPU's 16 MiB (1280x720 double buffered 7 MiB, 1920x1080 single 8
    MiB); the clients' buffers and shadow copies are in Redox's memory
    and are part of the 270 MiB. The biggest single saving would be a
    smaller background picture.
  - **NanoKVM:** the Pi's HDMI now goes to a NanoKVM. Its EDID will set
    the display size (probably 1920x1080, then single buffered with
    `gpu_mem=16`), and its USB side can be the Pi's keyboard (and later
    mouse) for #54. Once the user has signed in, screenshots from it can
    replace the person for the screen checks of #34, #43, #44 and #54
    (see the test plan rows).


## Effort: estimate and what it took

The estimates above were made before any code. What step 1 really took,
in agent time on 2026-10-29 (from the commit times; one session, builds
on the build server about 3 to 20 minutes each, QEMU runs 2 to 5 minutes):

| Piece | Estimate | Took, to working in QEMU | Lines |
|---|---|---|---|
| Boot stub framebuffer (#15 small step) | 1–2 days | 20 minutes | 210 (stub) |
| `rpi-fbd` first version: firmware calls, EDID, mode change, handover from `vesad`; `rpi-firmwared` property file | part of 1–2 weeks | 1 hour, with a QEMU test that types into the bootloader | 650 (driver), 70 (`rpi-firmwared`) |
| Monitor turned on later: diagnosis and `config.txt` fix | not planned | 10 minutes | 14 |
| EDID polling, double buffering, blanking (`graphics-fb2`) | part of 1–2 weeks | 40 minutes, half of it build and QEMU | 220 |
| Step 2 prototype: DMA blits (`graphics-fb3`), with a benchmark | 2–4 weeks | 35 minutes, half of it three builds and QEMU | 350 (`dma.rs`, 200 of them copied from `bcm2835-sdhostd`), 240 (driver) |
| Orbital on `rpi-fbd` (`graphics-gui`): login window on screen | not estimated | 20 minutes (a config file, binary packages) | 25 (config) |
| … then input, memory, frame rate, two `rpi-fbd` fixes, `drawbench` | not estimated | 1 hour more, most of it QEMU runs (each 5 to 15 minutes, the emulated desktop is slow) | 20 (driver), 3 (Makefile) |
| … keyboard in Orbital, terminal window, its speed and memory | not estimated | 1.5 hours, almost all QEMU runs (keys get lost while the emulated desktop is busy) | 5 (config: `cosmic-term` link) |
| … mouse in Orbital (the USB session's `usb-mouse` merged in) | a few hours | 1 hour, one build and two QEMU runs; the driver was the USB session's | 0 |
| Waiting for the vertical blank after a flip (`graphics-vsync`) | part of 1–3 days | 40 minutes, with one build and a QEMU run; the tag is undocumented, so the Pi test decides | 55 |

So the code of step 1 took about **2 hours instead of 1–2 weeks**. Why
it went fast: every part had a template in Redox (`vesad` for the
adapter, `virtio-gpud` for modes and hotplug, `rpi-firmwared` for the
mailbox, the stub for the boot side), the firmware does the hard part
(HDMI timing), and QEMU emulates the framebuffer tags.

What is **not** in that time, and where the rest of the estimate goes:

- **The Pi tests.** Nothing of this has run on a real Pi yet. #34 waits
  behind the v0.3.0 tests in the queue, and its screen checks need a
  person at the Pi (the user travels). Calendar time until step 1 is
  tested: days to weeks, set by the queue and visits, not by the code.
- **What QEMU cannot show:** QEMU has no EDID tag, swaps red and blue,
  scales nothing, and never tears. The EDID on the real firmware
  (`start_cd.elf` with `gpu_mem=16`), the colours, the scaling and the
  flip timing are unknown until the Pi test; each surprise costs a
  build-and-test round (about an hour with the queue free, plus a
  person for anything on the screen).

What this says about the other steps: the time of step 1 came from
reusing templates and letting the firmware do the hardware.

The DMA blit prototype checked the first estimate of step 2. It had a
template too (the SD session's DMA code for #21, same controller), and
QEMU emulates the 2D mode, so the code took 35 minutes instead of 2–4
weeks. What is still open is not code: whether DMA pays off at all (only
the Pi's numbers say), the real controller's row count in 2D mode, and,
if it pays off, cached dumb buffers, which need cache maintenance from
user space (a kernel change, DMA plan step 2, shared with #21). New
estimate for DMA blits: **a few days** of calendar time, set by the Pi
test and that kernel change, not by the driver.

The desktop probe went the same way: Orbital needed no code, because
`rpi-fbd` speaks the same display interface as every Redox display
driver, and the hour after the first picture went into measuring and
into two `rpi-fbd` fixes that only a real client showed. What a usable
Pi desktop still needs is a mouse driver (hours) and the Pi's own
numbers (frame rate, login time), which wait for the visit.

The other two estimates stay as they are, unchecked: own display driver
2–3 months, V3D 6+ months. Neither has a template in Redox, and their
main work is debugging registers on the real Pi with someone watching
the screen.

## Later, and vc4d's first runs on the 3B+ (2026-11)

- DMA blits beyond the prototype once #21's common DMA code and cache
  maintenance exist.
- **`vc4d`, a VideoCore IV display and 3D driver ported from Linux `vc4`
  ([#188](https://github.com/redox-rpi/redox-rpi/issues/188)).** Stage
  (a) runs on the 3B+ and Zero 2 W (below); (b) and (c) have no code
  for the V3D 2.x of the Pi 3, while the Pi 400 has them on its V3D 4.2
  (G2 to G4). It replaces steps 2b and 3 above, in three stages:
  - (a) display only: `vc4d` programs the HVS and replaces `rpi-fbd`;
    pointer and windows as hardware planes, so moving them copies
    nothing. The first and smallest stage, and most of the gain for a 2D
    desktop.
  - (b) 3D jobs on the V3D with the command list and shader checks, plus
    Mesa `vc4` (MIT) with a Redox winsys: OpenGL ES 2.0 in hardware.
    Needs render nodes and buffer sharing in `driver-graphics`.
  - (c) Orbital composes on the GPU.

  Prerequisites: physically contiguous memory (kernel `0049`, `0050`,
  later a larger pool), and either `start.elf` with more GPU memory or
  `vc4d` taking buffers from Redox memory like Linux's KMS driver
  (`start_cd.elf` with `gpu_mem=16` has no room for 3D).

  **Stage (a) started 2026-11-04:** draft
  [redox-rpi/vc4d#1](https://github.com/redox-rpi/vc4d/pull/1) keeps the
  firmware's HDMI mode and takes over its HVS channel with vc4d's own
  display list: the client's dumb buffer is scanned out directly, and a
  64x64 cursor plane is Orbital's pointer. Branch `graphics-vc4d`,
  experiment `vc4d` (a recipe that pins a vc4d commit, instead of
  `rpi-fb`). QEMU has no HVS: it checks the start, the fallback and, with
  `VC4D_FAKE`, the handover and the lists, not the picture. `rpi-fbd`
  (#113) stays the fallback.

  **On the Pi, 2026-11-05 (row 220a, HDMI on the NanoKVM, no person):**
  the firmware leaves HVS channel 1 running at 1920x1080 with one scaled
  plane. vc4d's check without a screen (colour bars, a cursor plane
  moved once, read back from the HVS) passed: the channel takes vc4d's
  lists, the active word moves into them, frames go on, the cursor's
  position word is the new one, and no underrun or other error bits are
  set. Over two minutes with fbcond and then Orbital on vc4d's lists,
  frames kept going and no errors appeared. The only failures were in the
  read-back check, and they were the check's own fault: the HVS fills in
  the context words of each plane while it scans it out (fixed in vc4d
  `0f87698`). Without HDMI at power-on the firmware may not enable a
  channel (not tested). Still open: the picture itself (colours, pointer
  tip), Pi test #220 with a screen check by the user.

  **Screen check, 2026-11-06 (row 220, the user on the NanoKVM):** the
  Orbital desktop and taskbar show through vc4d at 1920x1080, the pointer
  is visible and the keyboard works (that image had no USB mouse driver).
  Black bars at the left and right and a dark bar at the top are still
  to be explained. vc4d's plane is exactly the channel's width, so the
  side bars are more likely the NanoKVM's capture or the HDMI timing.

  **Pointer moves, 2026-11-06 (row 256, no person):** `pointer-bench`
  (experiment `pointer-bench`) moves Orbital's pointer at 60 moves/s
  through inputd while `cputop` measures, with Orbital's login window
  open:

  | Display | orblogin | orbital | display daemon | busiest core |
  |---|---|---|---|---|
  | vesad (software cursor) | 54.5 % | 28.8 % | vesad 16.2 % | 100 % |
  | vc4d (cursor plane) | 53.5 % | 45.8 % | vc4d 0.5 % | 92 % |

  The cursor plane takes the display daemon's share from 16 % to 0.5 %.
  But in both cases one core is full: orblogin redraws its window on
  every pointer move (upstream behaviour), and orblogin, Orbital and the
  display daemon all run on the same core. So the Orbital numbers are
  shares of a full core, not the cost of a move. The next measurement
  is on the desktop after login (no orblogin), and dragging a window.
  The rpi-fbd boot failed twice: right after `pointer-bench` started,
  `cputop` returned at once and `pointer-bench` wrote nothing (explained
  by row 259, below). `vc4shot` could not map the buffers (Redox allows no
  physical mapping of RAM); since vc4d `5ec9079` vc4d writes the
  picture itself on request.

  **Desktop and window drag, 2026-11-06 (row 259, no person):** logged
  in as `user` (pointer-bench types Enter), a terminal open (Super+t),
  then 60 pointer moves/s, then a drag of the terminal window with Super
  held. Share of one core:

  | | vc4d | rpi-fbd | vesad |
  |---|---|---|---|
  | idle, orbital | 0.3 % | 0.2 % | 0.2 % |
  | moving, orbital | 1.7 % | (failed sample) | 1.5 % |
  | moving, display daemon | vc4d 0.3 % | – | vesad 0.4 % |
  | drag, orbital | (failed sample) | 90.9 % | 89.4 % |
  | drag, display daemon | – | rpi-fbd 7.6 % | vesad 10.2 % |

  So pointer moves on the desktop are cheap with every driver. The 92–100 %
  core of row 256 was orblogin alone: Orbital passes every move to the
  window under the pointer, and orblogin repaints its whole window
  (with its full-screen background) for each one. With a hardware cursor
  Orbital itself only moves the cursor plane (vc4d builds one display
  list per move). A window drag is the expensive case: Orbital redraws
  the window and what it uncovers in software, about 90 % of a core.
  The cursor plane does not help there; a plane per window (step 2)
  would. Two samples (vc4d drag, rpi-fbd moving) failed as in row 256:
  `cputop` printed `0.0 s`, because `sleep` came back early right after
  `pointer-bench` started in the background. It is not a display driver
  failure: rpi-fbd ran `pointer-bench 5` cleanly (`300 moves in 5.0 s`).
  cputop now sleeps until the round time has passed (branch
  `cputop-full-sleep`). `vc4shot` worked on the Pi (both planes, cursor
  with alpha) and shows no side bars and no top bar, so the bars seen in
  row 220 come from the HDMI or NanoKVM side, not from vc4d's planes.

  **Noise bands, 2026-11-07 (rows 275 and 276):** at the desktop visit
  (#275) the lower half of the HDMI picture showed bands of noise, with
  the desktop faintly showing through, on the NanoKVM and on a monitor.
  A normal boot and the firmware framebuffer (no vc4d) do not show them,
  so they come with vc4d, while vc4shot of the same buffer was clean. So
  the black bars of row 220 may also not be the NanoKVM's. Row 276
  (experiment `vc4d-diag`: HVS errors every second, buffer contiguity,
  display list checks) found the HVS side clean while typing and
  dragging: no underrun, all buffers contiguous, the channel always on
  vc4d's list. Nobody watched the screen in that run, so it is open
  whether the bands showed; the next step is the same run with someone
  at the screen.

## Pi 4 and Pi 400 (BCM2711): what `vc4d` would need

Written 2026-11-17 for the Pi 400 desktop target (December), from Linux v6.12
`drivers/gpu/drm/vc4/` (`vc4_hvs.c`, `vc4_regs.h`, `vc4_hdmi_regs.h`) and
the BCM2711 devicetree. 

Written before G1; the Pi 400 has since vc4d on HVS5, `v3dd` and the GPU path of Orbital (see the Pi 400 plan above). The table stays as the reference for the differences.

The BCM2711 has VideoCore VI. Linux drives it with the same `vc4` driver, marked "vc5" (`is_vc5`, `brcm,bcm2711-*` compatibles). The differences that matter for `vc4d`:

| Part | BCM2835/7 (3B+, today) | BCM2711 (Pi 4/400) | What `vc4d` needs |
|---|---|---|---|
| HVS | `brcm,bcm2835-hvs`, display list memory at 0x2000 | `brcm,bcm2711-hvs` (HVS5), display list memory at 0x4000 (`SCALER5_DLIST_START`) | a second register layout (`SCALER5_*`): `DISPCTRLX` width/height fields, background, interrupt bits |
| Plane words | `CTL0`, `POS0`, `POS2` (vc4 layout) | `SCALER5_CTL0` (pixel format in bits 4:0, alpha and RGB expand, unity), `SCALER5_POS2` (width 12:0, height 28:16), alpha in `CTL2` | `vc4-hvs::display_list` gets a vc5 variant; the host tests cover both |
| Channels → outputs | 3 HVS channels, PV0–2, HDMI on PV2 | 3 HVS channels muxed to 5 pixel valves (`DISPECTRL` / `DISPCTRL` mux bits), HDMI 0 on PV2 and HDMI 1 on PV4 in Linux's tables | read the firmware's mux at takeover, like stage 1 reads its channel |
| HVS clock | fixed by the firmware | Linux raises the core clock through the firmware for big modes (4K needs at least 550 MHz) | keep the firmware's mode first, so no clock change |
| HDMI | one block plus PLLH | two HDMI controllers (`brcm,bcm2711-hdmi0/1`), each with its registers split over HDMI, DVP, PHY, RM, RAM, CSC and CEC blocks; a different PHY; pixel and HDMI clocks come from the firmware clock driver, not from PLLH writes | stage 3 (mode writing) needs a new HDMI part; the clocks through `rpi-firmwared` (mailbox clock tags) are simpler than PLLH on the 3B+ |
| Addresses | peripherals at 0x3f000000, RAM bus alias 0xc0000000 | peripherals at 0xfe000000 (low peripheral mode), up to 8 GB RAM; the HVS reads only through `/soc` `dma-ranges` (the first 1 GB) | `soc_phys()` and `ram_bus_offset()` already read the devicetree; dumb buffers must come from below 1 GB |
| V3D | V3D 2.x, OpenGL ES 2.0 (Mesa `vc4`) | V3D 4.2, a different GPU (Mesa `v3d`, OpenGL ES 3.1, Vulkan through `v3dv`) | stage b for the Pi 4 is a different driver (Linux `v3d`, Mesa `v3d`), not `vc4` |

**Steps, as on the 3B+:**

1. **HVS5 takeover with the firmware's mode** (the stage 1 equivalent): find the enabled channel and its pixel valve, write vc5 display lists with a primary and a cursor plane, and keep the screen-free self check and `vc4shot`. About the size of stage 1 again, mostly the vc5 list encoding and the register layout, with host tests first. QEMU `raspi4b` has no HVS, so `VC4D_FAKE` covers everything but the picture.
2. Windows as planes, page flips and vertical blank: the same code as on the 3B+, once it exists there.
3. Modes and HDMI (the stage 3 equivalent): a new HDMI part for the vc5 controllers; clocks through the firmware.

**One gain the Pi 4 has over the 3B+:** V3D 4.2 does OpenGL ES 3.1, which is what wgpu's GL backend needs. With a `v3d` driver and Mesa `v3d`, COSMIC apps could draw on the GPU. That isn't possible on the 3B+ (OpenGL ES 2.0). That's months of work, after display step 1.

## License rule for `vc4d`

Upstream Redox takes no AI-written code, so `vc4d` may be GPL; the user
approved that for this driver only.

- `vc4d` lives in its own repo,
  [redox-rpi/vc4d](https://github.com/redox-rpi/vc4d).
- It is **GPL-2.0-only**, because Linux `vc4` is GPL-2.0-only. The repo
  has the GPL-2.0 `LICENSE`; every file gets an SPDX header
  (`SPDX-License-Identifier: GPL-2.0-only`) and a note naming the Linux
  files and the kernel version it was translated from.
- redox-rpi stays MIT completely and holds no `vc4d` source. The
  experiments `vc4d`, `v3dd` and `v3d-prime` each have a recipe,
  `recipes/other/vc4d/recipe.toml`, that builds a fixed commit of
  redox-rpi/vc4d.
- Images that contain `vc4d` distribute GPL code. The image manifest
  names the recipe's commit, which covers the source.

## Sources

- [Mailbox property interface](https://github.com/raspberrypi/firmware/wiki/Mailbox-property-interface) (framebuffer and EDID tags)
- [drm/vc4 Broadcom VC4 Graphics Driver](https://docs.kernel.org/gpu/vc4.html) (no MMU, CMA, command list and shader checks)
- [vc4_validate.c](https://lxr.missinglinkelectronics.com/linux+v4.16/drivers/gpu/drm/vc4/vc4_validate.c)
- [Circle VC4 subsystem](https://circle-rpi.readthedocs.io/en/latest/subsystems/vc4.html), [Ultibo VC4 unit](https://ultibo.org/wiki/Unit_VC4), [NetBSD vchiq(4)](https://man.netbsd.org/evbarm/vchiq.4)
- Upstream Redox `base`: `drivers/graphics/` (sizes counted 2026-10-29)
