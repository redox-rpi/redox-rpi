# Experiment: rpi-fb, display through the Pi firmware (#33)

Step 1 of the [graphics topic](../../../docs/topics/graphics.md): a display
driver that gets its framebuffer from the Pi firmware itself, instead of
only inheriting the boot framebuffer.

```bash
scripts/build-image.sh --experiment timesync --experiment rtl8152 --experiment rpi-fb
```

- The display driver chosen at boot ([#967](https://github.com/redox-rpi/redox-rpi/issues/967)):
  the image has `rpi-fbd` and `vc4d` (package `vc4d`,
  [`recipes/other/vc4d/`](recipes/other/vc4d/recipe.toml), only `vc4d`
  and its screenshot tool `vc4shot`, from the same vc4d commit as package
  `ddc`). Without the key the board decides
  ([#667](https://github.com/redox-rpi/redox-rpi/issues/667),
  [`0079`](base/0079-rpi-fbd-vc4d-is-the-default-display-driver-on-the-BCM2711.patch)):
  `vc4d` on the Pi 4 and 400 (BCM2711) when a monitor is there at boot
  (the firmware reads its EDID), else `rpi-fbd`, which draws the console
  anyway and follows a monitor plugged in later; `rpi-fbd` on the Pi 3,
  3B+ and Zero 2 W. `DISPLAY_DRIVER=rpi-fb` keeps `rpi-fbd` on a Pi 400. To try
  `vc4d` on a Pi 3, add
  `DISPLAY_DRIVER=vc4d` to `cmdline.txt` (on the card's first partition,
  or next to the image on the boot server) or to the boot environment
  (`e` in the Redox bootloader)
  and reboot; remove it (or set `DISPLAY_DRIVER=rpi-fb`) to go back.
  `rpi-fbd` reads the key from the environment or the firmware's command
  line ([`0076`](base/0076-rpi-fbd-off-when-DISPLAY_DRIVER-vc4d-is-chosen-at-boot.patch))
  and stays off for `vc4d`; `vesad` shows the boot framebuffer until
  `vc4d` starts (`/usr/lib/init.d/15_vc4d.service`, with `VC4D_OPT_IN=1`,
  so it ends at once when it is not chosen). `ddcd` ends when `vc4d` is
  chosen, since `vc4d` then serves `/scheme/ddc`. An unknown value means
  `rpi-fbd`, with a log line. No switch at run time: fbcond, Orbital and
  the boot log hold the display.
- DDC/CI without vc4d ([#958](https://github.com/redox-rpi/redox-rpi/issues/958)):
  package `ddc` ([`tools/ddc/`](../../../tools/ddc/recipe.toml), in every image since #693; a
  pinned commit of [redox-rpi/vc4d](https://github.com/redox-rpi/vc4d),
  GPL-2.0-only) brings `ddcd`, the `ddc` tool and `ddcd`'s init service.
  `ddcd` serves `/scheme/ddc` as vc4d does (RFC 0008: address 0x37 only,
  root and the group `display`), so `ddc detect` works after boot and the
  monitor app and the hot key service work next to `rpi-fbd`. It ends at
  once when `/scheme/ddc` is already there (vc4d). The firmware still
  reads the EDID on the same bus (on a hot plug, and when `rpi-fbd` asks):
  `ddcd` opens the bus only at the first open of `/scheme/ddc`, waits
  while another transfer runs and tries a failed transfer twice more. On
  the Pi 4/400 the first open takes the bus from the firmware's auto-i2c
  engine. The image's `config.toml` adds the group `display` (with
  `user`) and `ddc` to the user's schemes in `/etc/login_schemes.toml`;
  `pkg install ddc` alone starts `ddcd`, but only root may use it then.
  `DDCD=off` keeps it from starting.
- [`0060`](base/0060-rpi-firmwared-raw-property-file-for-other-drivers.patch):
  `rpi-firmwared` gets a `property` file (root only, not listed): a driver
  writes a whole property message, reads back the firmware's answer. So
  only `rpi-firmwared` uses the mailbox.
- [`0061`](base/0061-rpi-fbd-Raspberry-Pi-display-through-the-firmware.patch):
  the new driver `rpi-fbd` (initfs, after `rpi-firmwared`).
- [`0062`](base/0062-rpi-fbd-EDID-polling-double-buffering-screen-blankin.patch)
  (branch `graphics-fb2`): EDID polling, double buffering, screen blanking.
- [`0063`](base/0063-rpi-fbd-blits-with-the-DMA-controller-prototype.patch)
  (branch `graphics-fb3`, prototype for step 2): blits with the DMA
  controller.
- [`0064`](base/0064-rpi-fbd-remember-only-the-frame-s-own-damage-for-the.patch),
  [`0065`](base/0065-rpi-fbd-shadow-buffers-when-dumb-buffers-are-uncache.patch)
  (branch `graphics-gui`): double buffering copied the whole screen after
  a while (damage union that only grew), shadow buffers for clients when
  dumb buffers are uncached, `drawbench`; see
  [experiment `orbital`](../orbital/README.md).
- [`0066`](base/0066-rpi-fbd-wait-for-the-vertical-blank-after-a-page-fli.patch)
  (branch `graphics-vsync`, step 1b): waits for the vertical blank after a
  page flip; see [below](#branch-graphics-vsync-patch-0066).
- [`0067`](base/0067-rpi-fbd-RPI_FB-settings-also-from-the-firmware-comma.patch)
  (branch `graphics-vsync`): the `RPI_FB*` settings also from the
  firmware's command line (`cmdline.txt`), so a test can set them without
  typing at the bootloader menu.
- [`0068`](base/0068-rpi-fbd-DMA-test-blit-into-a-buffer-it-clears-itself.patch):
  the DMA test blit at start clears its target buffer itself and counts
  only rows that hold the test pattern. On the Pi, "zeroed" DMA memory
  was not always zero (test 130: `test blit of 2 rows moved 4`, while
  #116 got 3 with the same code), probably because the kernel clears it
  through a cached mapping; the log now says `DMA test buffer had N of 64
  words not zero` when that happens. Test 138: no such line, and the test
  blit passed (`YLENGTH+1 rows`).
- [`0069`](base/0069-rpi-fbd-DMA-test-of-a-whole-screen-into-the-framebuf.patch):
  before clients come, a full-screen DMA buffer and a blit of 1, 64 and
  then all rows into the framebuffer, each step logged (`rpi-fbd: DMA
  test: …`) and checked. In test 138 the boot stopped right after DMA
  started, with nothing in the log, on the first client frames; QEMU
  with the Pi's memory layout does not stop. The test runs in a thread
  with a 3 s deadline: an error, a wrong row or a hang leaves CPU blits
  (`blits with the CPU: DMA test …`). If the whole machine stops, the
  last `DMA test:` line shows which step it was. QEMU: whole screen
  1824x984 in 50 ms. Test 145: the 1-row blit worked, the 64-row blit
  (2D mode, YLENGTH 63) into the framebuffer stopped the whole Pi, which
  the deadline cannot catch. The same boot had `DMA test buffer had 34
  of 64 words not zero`, so `0068` was needed.
- [`0070`](base/0070-rpi-fbd-DMA-blits-only-with-RPI_FB_DMA-on.patch):
  because of test 145, DMA blits are off unless `RPI_FB_DMA=on`; the
  default copies with the CPU, as #116 and #130 did on the Pi.
- [`0071`](base/0071-rpi-fbd-an-interrupted-event-wait-is-not-fatal.patch):
  with `RPI_FB_DMA=on`, one QEMU run had `rpi-fbd` panic with
  `Interrupted system call` from its event queue after the DMA test
  thread ended; that error is now skipped.
- [`0072`](base/0072-rpi-fbd-DMA-control-block-as-the-Pi-Linux-framebuffer.patch):
  the control block as the Pi's Linux framebuffer driver (`bcm2708_fb`)
  has it for the same full-height 2D blits into the framebuffer: AXI
  priority 0, no `WAIT_RESP`, bursts of 2 (it uses 8 only on channel 0).
  `rpi-fbd` had priority 8 with panic priority 15, `WAIT_RESP` and bursts
  of 4, taken from the SD card driver, whose transfers the card paces. An
  unpaced copy at the highest priority fits test 145: 7 KB (1 row) went
  through, 467 KB (64 rows) stopped the Pi. Stride (0), the bus addresses
  (`0xc0000000` alias) and the row count (`height - 1` in YLENGTH) were
  already the same as in Linux. QEMU does not model bus priority, so only
  the Pi can show it; QEMU still passes the DMA test and the bench.
- [`0073`](base/0073-rpi-fbd-screenshots-on-request-fbshot.patch)
  (branch `pi400-fbshot`): screenshots on request. `fbshot [file.ppm]`
  (a copy of `rpi-fbd` in `/usr/bin`, see `0075`) asks the
  running `rpi-fbd` for the buffer on screen as a PPM file (default
  `/tmp/fbshot.ppm`) and prints one line: size, the share of the most
  common colour and the number of colours. The Pi 400 and QEMU's `raspi4b`
  have no network to fetch the file over, so a test reads the line on the
  serial console. `rpi-fbd` looks for `/tmp/fbshot.request` every 500 ms;
  the EDID is still read every 5 s.
- [`kernel/0049`](kernel/0049-memory-blocks-of-up-to-16-MiB.patch)
  (branch `graphics-dma-order`): the kernel hands out physically
  contiguous blocks of up to 16 MiB instead of 4 MiB (13 orders in its
  buddy allocator instead of 11). Without it, dumb buffers above 4 MiB
  (1824x984 is 7 MiB, 1920x1200 9 MiB) never get DMA memory, however much
  is free, and fall back to CPU blits (`dumb buffer … in normal memory:
  Out of memory`).
- [`0074`](base/0074-rpi-fbd-under-QUIET-keep-the-firmware-s-picture-unti.patch)
  (quiet boot I5, #517): with `QUIET` set, a new framebuffer is not
  cleared when the console sets its mode, and the first frame covers the
  whole screen, so the login replaces the firmware picture without a black
  frame. See [experiment `quiet-boot`](../quiet-boot/README.md).
- [`0075`](base/0075-rpi-fbd-fbshot-as-a-copy-in-the-root-filesystem.patch)
  (#883): `fbshot` is a copy of `rpi-fbd` in `/usr/bin`. It used to be a
  script in `config.toml` that ran `/scheme/initfs/bin/rpi-fbd shot`, but
  since base 0150 the initfs gives its file data back once the root
  filesystem runs, so that path is gone after boot.
- [`0081`](base/0081-rpi-fbd-read-only-status-file-in-its-scheme-redox-rpi-1711.patch)
  (#1711, part of #1689): `/scheme/display.rpi/status`, read-only, one
  `name: value` per line under `## framebuffer`, `## display`,
  `## settings` and `## counters`: size, pitch, depth, buffers and address
  from the firmware; display size, requested size, EDID length, monitor
  name, blanking; DMA or CPU blits, vsync; frames, blit bytes and time,
  vsync waits, flips, mode switches, blanking and EDID changes, DMA
  failures, the last error. It uses only values `rpi-fbd` keeps, with no
  firmware call, so reading it never waits for the VPU.
  `driver-graphics` gets an optional `status()` in `GraphicsAdapter`
  (default none, so `vesad`, `ihdgd` and `virtio-gpud` have no status
  file), served as `status` in the scheme root.
- [`0082`](base/0082-rpi-fbd-the-HDMI-mode-follows-a-monitor-plugged-in-after-boot.patch)
  (#824 step 2): a monitor plugged in after boot gets its preferred mode.
  When the EDID poll sees a monitor, `rpi-fbd` takes the EDID's first
  detailed timing and asks the firmware for it with the display timing tag
  `0x00048017` (the one Raspberry Pi's firmware display interface uses).
  Only when the firmware then reports that mode (`0x00040017`) is the size
  offered first, so `fbcond` and Orbital switch to it through the hotplug
  event; otherwise the size stays and the log says why. `RPI_FB=WxH` still
  wins. At start the log has the HDMI timing (`rpi-fbd: HDMI 1920x1080 60
  Hz, 148.500 MHz`).
- [`0083`](base/0083-rpi-fbd-unplug-and-re-plug-a-monitor-also-a-different-one.patch)
  (#824 step 3): unplug and re-plug. The EDID poll tells apart a monitor
  that came, one that was replaced (another EDID) and one that went (no
  EDID), in `hotplug.rs` (host tests). A monitor that comes back, or a
  different one, gets its preferred mode as in `0082`. When the monitor
  goes, the log says `monitor gone (no EDID), the mode stays WxH`; the
  mode, the framebuffer and the connected connector stay, so `fbcond` and
  Orbital keep running and a monitor plugged in again shows the same
  picture.

## What `rpi-fbd` does

- At start it reads the monitor's EDID (tag `0x00030020`, base block and
  up to 3 extensions, checked for header and checksum) and the display
  size the firmware chose at power-on.
- It keeps the boot framebuffer (`FRAMEBUFFER_*` from the Redox bootloader
  or `rpi-boot-stub`) when the firmware still shows it at that size, so the
  handover from `vesad` does not flicker. Without one it asks the firmware
  for a new framebuffer of the display size (fallback 1024x768).
- It registers `display.rpi` as a regular display, so `fbcond` and
  `fbbootlogd` hand the console over from `vesad` (an early display), the
  same way `virtio-gpud` takes over on x86.
- Modes: first the display size (or `RPI_FB=WIDTHxHEIGHT`), then the EDID's
  detailed timings, then common sizes up to 1920x1200 (16 MiB of GPU
  memory with `gpu_mem=16`). A mode set by a client allocates a new
  framebuffer of that size; **the firmware scales it to the monitor's mode,
  which stays the one it chose at power-on**.
- `RPI_FB=off` leaves the display to `vesad`. Since `0067` every
  `RPI_FB*` setting can also go into `cmdline.txt` (as `RPI_FB=1280x720`
  among the other words); the environment wins when both have it. The stub reads the same
  variable from `cmdline.txt`; on the U-Boot path it goes in with `e` at
  the bootloader menu.

### Without a monitor

The connector is always reported as connected. Without a monitor the
firmware still has a mode (its fallback, 640x480 seen once on the test
Pi; composite video on the 3B+), `rpi-fbd` logs `no EDID` and uses that
size, and the boot goes on as before. A monitor plugged in later is seen
by the EDID poll and gets its preferred mode when the firmware takes the
timing (`0082`, see below).

### Branch `graphics-fb2` (patch `0062`)

- **EDID polling:** every 5 seconds (timer from `/scheme/time`) the EDID is
  read again. When it changes, the log says `rpi-fbd: monitor connected:
  NAME` or `monitor gone`, the connector gets the new EDID and modes, and
  clients get a hotplug event (`fbcond` then sets up its display again).
  With this patch alone the HDMI mode stays the one from power-on: in
  pi-tests Test 742 (Zero 2 W) a monitor plugged in after boot showed the
  console at 640x480 (`hdmi_force_hotplug=1`) until a reboot. `0082`
  switches the mode, if the firmware reads the new monitor's EDID.
- **Double buffering:** the framebuffer gets two screens one below the
  other (virtual height twice the height). `set_plane` copies the changed
  rectangle, plus what the last frame changed in the other screen, into
  the hidden screen and moves the visible window there (tag
  `0x00048009`). Used only when both screens take at most half of the GPU
  memory: with `gpu_mem=16` that is up to about 1280x800; at 1920x1200
  (9 MiB per screen) it stays single buffered and keeps the boot
  framebuffer. A failed request for two screens falls back to one.
  The firmware applies the offset at its next frame; `rpi-fbd` does not
  wait for that, so a frame drawn right after a flip can still tear.
- **Screen blanking:** a client that sets no mode on the display (the KMS
  way to turn it off) blanks the screen through the firmware (tag
  `0x00040002`), the next mode turns it on. `fbcond` never does that, so
  nothing triggers it yet; the DPMS property of driver-graphics is
  read-only.

### Branch `graphics-fb3` (patch `0063`, prototype)

Step 2 of the graphics topic starts with the copy from the client's dumb
buffer to the screen, done by the DMA controller instead of the CPU. It
follows the DMA plan of #21 (`docs/topics/dma.md` on branch `dma-plan`):

- **Channel 5**, the framebuffer's in the plan's channel table, checked
  against `brcm,dma-channel-mask` in the devicetree. `rpi-fbd` sets only
  its own bit in the shared ENABLE register and resets only its own
  channel.
- **One control block in 2D mode** per frame: the damaged rectangle as
  rows of the same length, with the gap to the next row in the source and
  in the screen (STRIDE). 128-bit accesses when everything is on 16 bytes.
  No DREQ (memory to memory); `rpi-fbd` polls for the end, 500 ms timeout.
- **Row count:** at start a test blit of two rows between two small
  buffers shows whether the controller moves YLENGTH rows or one more;
  the log says `2D mode moves YLENGTH rows` or `YLENGTH+1 rows`. QEMU
  moves one more. The datasheet is not clear and the errata page was not
  reachable, so the Pi test answers it.
- **Dumb buffers** are DMA memory (`common::dma::Dma`, physically
  contiguous, uncached on aarch64), so the controller has a bus address
  for them (physical address plus the offset from `/soc`'s
  `dma-ranges`). A buffer larger than the largest free contiguous block
  falls back to normal memory and the CPU copy.
- A controller error or timeout logs it and goes back to the CPU for good.
- The register code is a copy of `bcm2835-sdhostd`'s `dma.rs` (branch
  `sdhost-dma`); the SD session agreed. Both move into a common crate once
  both drivers work on the Pi.
- DMA blits only with `RPI_FB_DMA=on` (`0070`); the default copies with
  the CPU. `RPI_FB_BENCH=1` measures at
  start (full screen, 10 rounds): drawing (fill, a console scroll) in
  normal and in uncached memory, the blit with the CPU from both, and the
  blit with DMA; then it logs the blits every 5 seconds.

The open question is the trade: uncached dumb buffers make the client's
drawing slower (every read goes to RAM), DMA makes the blit cheaper for
the CPU. Only the Pi can say which wins; QEMU models neither caches nor
the controller's speed. Cached dumb buffers need cache maintenance before
each blit, which user space cannot do today (DMA plan step 2, a kernel
change).

### Branch `graphics-vsync` (patch `0066`)

The firmware moves the visible window (tag `0x00048009`) at its next
vertical blank, not at once. A frame that comes within that time used to
be drawn into the buffer still on screen and could tear.

- After a flip, `set_plane` remembers the time. The next frame, if it
  comes less than 20 ms later (one 60 Hz frame plus a margin), first
  waits for the vertical blank with tag `0x0004800e` (value 0). The tag is
  not in the firmware's published tag list; Raspberry Pi's Linux fbdev
  driver uses it for `FBIO_WAITFORVSYNC`. Frames that come later do not
  wait.
- If the firmware does not answer the tag (QEMU answers it with no
  value), the log says `rpi-fbd: no vsync from the firmware, frames may
  tear` and it is not asked again. `RPI_FB_VSYNC=off` turns it off.
- With `RPI_FB_BENCH=1`, the 5 s report adds `… vsync waits, … ms on
  average`: on the Pi up to about 16.7 ms each at 60 Hz.
- Only double-buffered modes flip, so at 1920x1200 or 1920x1080 with
  `gpu_mem=16` nothing changes.

### Not done

- Waiting for the vertical blank on the real firmware: tested only in
  QEMU, which does not have the tag (patch `0066` falls back there).
- DMA blits that run while the client draws on (interrupt or a later
  check instead of polling), and cached dumb buffers.
- A new HDMI mode for a monitor turned on later (needs the display
  hardware itself, step 2).
- `vesad` keeps writing to the old buffer until the handover; after a
  mode change the firmware may have moved it.

## Results

- QEMU `raspi3b`, `v0.3.0-dev-132-gae30bad+xb2e2` (`--experiment timesync
  --experiment rtl8152 --experiment rpi-fb`), 2026-10-29:
  - U-Boot path: `rpi-fbd: no EDID` (QEMU has no EDID tag), `rpi-fbd: boot
    framebuffer 640x480 stride 640 at 0x3c100000`, `fbbootlogd: handoff
    requested`, `fbcond: Performing handoff`, login prompt.
  - U-Boot path with `RPI_FB=1280x720` typed into the bootloader's
    environment editor: after the handover `rpi-fbd: 1280x720 stride 1280
    at 0x3c100000`; the screen is 1280x720 and shows the console.
  - Direct boot (`scripts/fw-direct-boot.sh` with this image, the stub
    from branch `graphics-fb`): the stub's 640x480 framebuffer is kept,
    handover, login prompt.
  - Red and blue were swapped on every path. This was first taken for an
    error of QEMU's model; it was ours, the Pi showed it too (#1313, fixed
    in base 0080).
- QEMU, branch `graphics-fb2`, `v0.3.0-dev-178-gaddaafc+xb2e2`
  (2026-10-29): `rpi-fbd: 640x480 stride 640 at 0x3c100000, double
  buffered` (QEMU's GPU memory is 64 MiB), handover, login; the boot log
  scrolls through hundreds of small updates and the screen shows it
  without gaps. With `RPI_FB=1280x720`: `rpi-fbd: 1280x720 stride 1280 at
  0x3c100000, double buffered`, screen correct. QEMU has no EDID tag, so
  only the "no change" side of the polling runs; blanking has no trigger.
  Keys on QEMU's USB keyboard did not show on any console (not checked
  further).
- QEMU, branch `graphics-fb3`, `v0.3.0-dev-189-gb7fe574+xb2e2`
  (2026-10-29): `rpi-fbd: DMA channel 5 at 0x3f007000, 2D mode moves
  YLENGTH+1 rows`, handover, login; with `RPI_FB=1280x720` the screen is
  correct, every frame blitted by DMA. `RPI_FB_DMA=off`: CPU blits, login,
  screen correct. `RPI_FB_BENCH=1` at 640x480 (QEMU, so only a check that
  it runs): fill 717 / 700 MB/s (normal / uncached), CPU blit 521 / 1089
  MB/s, DMA blit 53 MB/s. QEMU runs the controller byte by byte and
  treats uncached memory as normal, so none of this says anything about
  the Pi.
- QEMU, branch `graphics-vsync`, `v0.3.0-dev-200-gd73095c+xced2`
  (2026-10-30), `RPI_FB=1280x720 RPI_FB_BENCH=1`: after the mode change
  `rpi-fbd: no vsync from the firmware, frames may tear` once (QEMU has no
  such tag), then frames by DMA as before, login. The wait itself only
  runs on the Pi.
- QEMU, branch `graphics-dma-order`, `v0.3.0-dev-205-g6b46fc0+xced2`
  (2026-10-31), `RPI_FB=1824x984` (the NanoKVM's mode): without kernel
  `0049` both dumb buffers logged `in normal memory: Out of memory` with
  785 MB free; with it none does, every frame is blitted by DMA (7.1 MB
  each), login, 154 MiB used.
- The image above was built at commit `ae30bad`, when the patches were
  still numbered `0023` and `0024` (same content as `0060`, `0061`).
- Real Pi: queued in [docs/test-plan.md](../../../docs/test-plan.md).
