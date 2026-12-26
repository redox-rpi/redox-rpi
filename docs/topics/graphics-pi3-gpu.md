# Graphics: the GPU stack of the Pi 3 family

OpenGL ES 2.0 on the V3D 2.1 of the BCM2837 (Pi 3, 3B+, Zero 2 W): the
software from a GL call to the picture on HDMI. Part of the topic
[graphics](graphics.md); issues
[#664](https://github.com/redox-rpi/redox-rpi/issues/664) (V3D, daemon,
Mesa) and [#1113](https://github.com/redox-rpi/redox-rpi/issues/1113)
(rendering into the display, Orbital). The Pi 400 has its own stack with
the V3D 4.2 (`v3dd`, Mesa `v3d`), described in [graphics.md](graphics.md).

## Components

| Component | Where | What it does |
|---|---|---|
| `vc4d` | [redox-rpi/vc4d](https://github.com/redox-rpi/vc4d) (GPL-2.0-only) | The display driver: the HVS, its planes and flips, `/scheme/display.vc4`. Dumb buffers are physically contiguous memory, and a client can export one as a PRIME fd. |
| `v3d21d` | vc4d, `src/bin/v3d21d.rs` and `src/bin/v3d21/` | The V3D daemon: powers V3D up, serves `/scheme/v3d` with the vc4 ioctls of Linux, checks every job, builds the render control list and runs the job. |
| `v3d21probe` | vc4d, `src/bin/v3d21probe.rs` | A test tool: power-up, ident, a clear, a checked triangle, the checker's cases without hardware (`--check-only`). |
| relibc vc4 ioctls | relibc patch `0026` (experiment `vc4-ioctl`) | Turns Linux's vc4 DRM ioctls on `/dev/dri/renderD128` into calls on `/scheme/v3d`: the arrays (control lists, shader records, uniforms, BO handles, shader code) go inline after the fixed part, without pointers. |
| relibc PRIME | relibc patch `0028` (experiment `drm-prime`) | `PRIME_FD_TO_HANDLE` of another driver's buffer: the kernel refuses one call on fds of two schemes (`EXDEV`), so relibc sends a clone of the fd to `v3d21d`, which imports it; a second call without a payload returns the handle. Shared with the Pi 400's stack. |
| Mesa `vc4` | the `mesa` recipe with the `vc4` Gallium driver next to `swrast` (experiment `mesa-vc4`) | OpenGL ES 2.0 and EGL. It finds the render node, reads the driver name `vc4` from `v3d21d`, compiles shaders to QPU code and sends the vc4 ioctls. EGL offers `EGL_EXT_image_dma_buf_import` because Mesa's `PIPE_CAP_DMABUF` check also covers Redox (a `sed` in the recipe). |
| Orbital with GL | Orbital with patch `orbital-gl.patch` and `0003` (experiment `vc4-orbital`) | Orbital composites its screen with OpenGL ES into its display buffer, imported through EGL as a linear render target. On any failure it draws with the CPU, as before. `0003` falls back to an OpenGL ES 2 context: Mesa's `vc4` has no ES 3. |
| Kernel | patch `0049` (blocks of up to 16 MiB, experiment `vc4-prime`) and `0079` (runs of top-order blocks, [#1091](https://github.com/redox-rpi/redox-rpi/issues/1091); a default kernel patch) | Physically contiguous memory for 1920x1080 buffers (8 MiB each). |

Test programs: `vc4tri` (a triangle through relibc's vc4 ioctls and `v3d21d`), `gles-probe`
(a triangle through Mesa), `gles-tex` (texture, depth test, colour and
depth kept between jobs), `prime-probe` (a cube rendered into vc4d's
display buffers), `gles-demo` (a cube in an Orbital window). Each prints
`PASS` or `FAIL` and a hash that must equal the software renderer's
(`LIBGL_ALWAYS_SOFTWARE=1`).

## From a GL call to HDMI

1. **Display buffer.** Orbital (or `prime-probe`) creates a dumb buffer on
   `/scheme/display.vc4`. vc4d places it in physically contiguous memory
   and logs `vc4d: dumb buffer 1920x1080 in contiguous memory at …`. The
   client exports it as a PRIME fd and hands it to EGL
   (`EGL_LINUX_DMA_BUF_EXT`, linear ARGB8888).
2. **Import.** Mesa asks for a handle of that fd (`PRIME_FD_TO_HANDLE`).
   relibc sends the fd to `v3d21d`. `v3d21d` checks that it is a vc4d
   buffer (it asks `/scheme/display.vc4` to import the same fd), maps it,
   looks up its physical pages, and makes it a BO if the pages are
   contiguous and below 1 GiB. It logs `v3d21d: client N: PRIME import:
   BO 1, 8294400 bytes at 0x9000000`: the address of vc4d's buffer.
3. **Drawing.** Mesa turns the GL calls into a bin control list, shader
   records and uniforms with BO indices instead of addresses, and sends
   its compiled shaders through `CREATE_SHADER_BO`. `glFinish` (or a full
   batch) sends `SUBMIT_CL`.
4. **The job.** `v3d21d` checks and copies the lists (next section),
   writes the real bus addresses (`0xC0000000 | physical`) into its own
   copies, builds the render control list for the job's colour and
   depth/stencil surfaces, and runs the bin job, then the render job. It
   waits for each on the V3D interrupt. Before and after a job that uses
   an imported BO it cleans and invalidates the CPU caches over it: vc4d's
   buffers are normal cached memory.
5. **The tile buffer to memory.** The render job stores each 64x64 tile
   into the display buffer, linear, in the format the HVS reads.
6. **Scanout.** With `/etc/vc4d-gpu-direct` vc4d scans every client
   buffer out directly and offers no shadow buffers, so the buffer the GPU
   wrote is the one the HVS reads. Orbital marks the screen dirty after
   `glFinish`; vc4d points the primary plane at the buffer on the next
   vertical blank, and the HVS sends it through the pixel valve to HDMI.

Without `/etc/vc4d-gpu-direct` vc4d keeps its copy path: screen-sized dumb
buffers are normal memory that vc4d copies into its own scanout buffers.
V3D 2.1 cannot render into such buffers. Orbital sees the shadow buffer
and composites with the CPU. The same happens where there is no V3D (QEMU):
EGL has no `EGL_EXT_image_dma_buf_import`, and Orbital logs `GL
compositing not available, using the CPU` with the reason.

## What `v3d21d` checks, and why

V3D 2.1 has no MMU. Whatever address a control list, a shader record or a
texture parameter holds, the GPU reads or writes it, anywhere in the
first GiB of RAM. So `v3d21d` follows the rules of Linux's vc4 driver
(`vc4_validate.c`, `vc4_validate_shaders.c`, `vc4_render_cl.c`); a
client never writes an address:

- **Access:** only root opens `/scheme/v3d`. BO handles belong to the open
  file and mean nothing in another one.
- **Memory:** every BO is physically contiguous. A client maps its BOs
  with `fmap`, `MAP_SHARED`. Imported buffers must be contiguous and lie
  below 1 GiB, and must belong to vc4d.
- **Shaders** come only through `CREATE_SHADER_BO`. The daemon copies the
  code into its own BO and checks it as a fragment and as a vertex or
  coordinate shader. Allowed: the register files, uniforms, varyings, the
  SFU, the tile buffer (fragment shaders only), VPM reads and writes
  (vertex and coordinate shaders), texture sampling with parameters from
  the uniforms, thread switches as in Linux. Refused: VPM DMA
  (`VPM_ADDR`), direct TMU reads (uniform buffers), the uniforms address,
  branches, host interrupts. A shader BO can be mapped only for reading
  and is never a render target or an import.
- **Bin control list:** copied packet by packet against a table of allowed
  packets and their sizes. Every index read lies in its BO and is at most
  the packet's maximum index; the vertices up to that index lie in every
  attribute array; a shader record names checked shaders with exactly as
  many uniforms as they read. Branches, a second `START_TILE_BINNING` and
  unknown packets are refused; the list ends with a flush. A job without
  a bin list (a blit, as Mesa's `glReadPixels` sends) may name no shader
  records or uniforms.
- **Textures:** each texture's BO, format, size, mip levels and cube map
  layout are checked as Linux's `reloc_tex()` before its address goes into
  the uniforms.
- **Render control list:** built by the daemon from the surfaces the job
  names (colour RGBA8888 or BGR565, linear, T or LT; depth/stencil), each
  checked to lie in its BO, over the job's tile range.
- **Refused as a whole:** full-resolution tile loads, multisampling, sync
  objects, performance counters.
- **Hangs:** a job that does not end within a second resets V3D (the GRAFX
  power domain off and on, as Linux's `vc4_reset()`) and answers `EIO`.

Each client gets one summary line when its file is closed: jobs, bin and
render min/median/max, wakeups, the slowest job, `V3D_ERRSTAT` values and
refusals by errno. A line per job and the refused payloads as hex come
only in debug mode (`/etc/v3d21d.debug`, checked at every open): on the
serial console, a line per job costs more than the job.

### Power-up

V3D gets its power as in mainline Linux on the BCM2835 family
(`PM_GRAFX`, the V3D reset, the asynchronous bridges), not through the
firmware's V3D power domain. During the power-up the V3D clock runs from
the 19.2 MHz crystal: while the ARM runs at its maximum clock, the
firmware also raises the V3D clock, and `PM_GRAFX` then never reports
power (Tests 969 to 971). After the power-up the clock goes back to the
firmware's.

## Measured job times

Lab Pi 3B+, 1920x1080 on HDMI where a display buffer is used.

| What | Time | Test |
|---|---|---|
| `v3d21d` jobs, waiting by sleep (one scheduler tick) | bin about 9.4 ms, render about 9.99 ms | [982](https://github.com/redox-rpi/pi-tests/blob/main/reports/982.md) |
| `v3d21d` jobs on the V3D interrupt, 256x256 | bin 12 µs, render 113 µs (median of 23) | [985](https://github.com/redox-rpi/pi-tests/blob/main/reports/985.md) |
| the same, 640x480 | bin 19 µs, render 500 µs (median of 22) | [985](https://github.com/redox-rpi/pi-tests/blob/main/reports/985.md) |
| `gles-probe`, Mesa `vc4` | 1.86 ms per frame (softpipe 1.02 ms) | [992](https://github.com/redox-rpi/pi-tests/blob/main/reports/992.md) |
| `gles-tex`, Mesa `vc4` | 3.90 ms per frame (softpipe 3.46 ms) | [994](https://github.com/redox-rpi/pi-tests/blob/main/reports/994.md) |
| `prime-probe`, a cube into a 1920x1080 display buffer, shown | 9.26 ms per frame over 3000 frames (render and `glFinish` 9.01 ms, flip 0.25 ms) | [1002](https://github.com/redox-rpi/pi-tests/blob/main/reports/1002.md) |
| Orbital compositing at 1920x1080, 1378 jobs | bin 6 / 35 / 900 µs, render 192 / 228 / 333 µs (min / median / max) | [1007](https://github.com/redox-rpi/pi-tests/blob/main/reports/1007.md) |
| `gles-demo` in an Orbital window, 256x256 | 10.12 ms per frame (softpipe 13.58 ms) | [1007](https://github.com/redox-rpi/pi-tests/blob/main/reports/1007.md) |

The small probes are faster on softpipe: their frames are tiny, and each
GPU frame costs a round trip through relibc, the scheme and the
interrupt. The gain shows at screen size and in Orbital, whose
compositing jobs render in about a quarter of a millisecond.

## Building it

The experiments, in this order (`scripts/build-image.sh --experiment …`):

| Experiment | Needs | Adds |
|---|---|---|
| `v3d-vc4` | – | vc4d with `v3d21probe` |
| `v3d21d` | `v3d-vc4` | `v3d21d` at boot |
| `vc4-ioctl` | `v3d21d` | relibc's vc4 ioctls and `vc4tri` (conflicts with the Pi 400's `v3d-ioctl`) |
| `mesa-vc4` | `vc4-ioctl` | Mesa with `vc4`, `gles-probe`, `gles-tex` |
| `drm-prime` | – | relibc's PRIME import of another driver's buffer |
| `vc4-prime` | `mesa-vc4`, `drm-prime` | vc4d as the display driver from the same commit as `v3d21d`, kernel `0049`, `prime-probe` |
| `orbital`, `desktop` | – | Orbital and the `desktop` command |
| `vc4-orbital` | `vc4-prime`, `desktop` | Orbital with GL compositing, `/etc/vc4d-gpu-direct`, `gles-demo` |

```bash
scripts/build-image.sh --experiment v3d-vc4 --experiment v3d21d \
    --experiment vc4-ioctl --experiment mesa-vc4 --experiment drm-prime \
    --experiment vc4-prime --experiment orbital --experiment desktop \
    --experiment vc4-orbital
```

All of them are test-only experiments. The vc4d recipe pins one vc4d
commit; `v3d-vc4` and `vc4-prime` each pin their own, and the later one
in the list wins.

## Tests that show each step

| Step | Tests | What they showed |
|---|---|---|
| V3D power, ident, a clear | [960](https://github.com/redox-rpi/pi-tests/blob/main/reports/960.md), [964](https://github.com/redox-rpi/pi-tests/blob/main/reports/964.md) to [970](https://github.com/redox-rpi/pi-tests/blob/main/reports/970.md), [971](https://github.com/redox-rpi/pi-tests/blob/main/reports/971.md), [972](https://github.com/redox-rpi/pi-tests/blob/main/reports/972.md) | register reads of `0xdeadbeef` at first; the cause was the V3D clock during the power-up (970); with the crystal, power-up and clears pass |
| A checked triangle (NV shader state) | [971](https://github.com/redox-rpi/pi-tests/blob/main/reports/971.md), [972](https://github.com/redox-rpi/pi-tests/blob/main/reports/972.md) | bin and render job, every pixel right, the checker refuses its bad cases |
| GL shader state (coordinate and vertex shaders) | [976](https://github.com/redox-rpi/pi-tests/blob/main/reports/976.md) | the same triangle through three checked shaders |
| `v3d21d` at boot | [982](https://github.com/redox-rpi/pi-tests/blob/main/reports/982.md) | jobs through `/scheme/v3d` |
| V3D interrupts | [984](https://github.com/redox-rpi/pi-tests/blob/main/reports/984.md), [985](https://github.com/redox-rpi/pi-tests/blob/main/reports/985.md) | no phase of 2 ms or more, every render ends on its interrupt |
| Mesa `vc4` | [991](https://github.com/redox-rpi/pi-tests/blob/main/reports/991.md), [992](https://github.com/redox-rpi/pi-tests/blob/main/reports/992.md) | `GL_RENDERER VC4 V3D 2.1`, the hash of softpipe |
| Textures, depth, loads and stores | [994](https://github.com/redox-rpi/pi-tests/blob/main/reports/994.md) | `gles-tex` with softpipe's hash |
| Rendering into vc4d's display buffers | [995](https://github.com/redox-rpi/pi-tests/blob/main/reports/995.md), [996](https://github.com/redox-rpi/pi-tests/blob/main/reports/996.md), [998](https://github.com/redox-rpi/pi-tests/blob/main/reports/998.md), [1000](https://github.com/redox-rpi/pi-tests/blob/main/reports/1000.md), [1001](https://github.com/redox-rpi/pi-tests/blob/main/reports/1001.md), [1002](https://github.com/redox-rpi/pi-tests/blob/main/reports/1002.md) | EGL's dma-buf import (995), the 4 MiB contiguity limit (996), vc4d's normal-memory buffers with flip on and Mesa's bin-less blit (998, 1000); then imports at vc4d's addresses and the cube on HDMI (1001, 1002) |
| Orbital composites on V3D | [1004](https://github.com/redox-rpi/pi-tests/blob/main/reports/1004.md), [1007](https://github.com/redox-rpi/pi-tests/blob/main/reports/1007.md) | ES 3 context refused (1004); with ES 2, Orbital's display buffer imported, desktop, terminal and `gles-demo` on screen (1007) |

## Limits

- OpenGL ES 2.0 only; no ES 3.
- `v3d21d` refuses multisampling, uniform buffers, shader branches, sync
  objects and performance counters (on the [#664](https://github.com/redox-rpi/redox-rpi/issues/664)
  list).
- Mesa asks for a buffer's tiling with an ioctl relibc does not pass on;
  it then takes the buffer as linear, which is what vc4d's buffers are,
  and logs a `TODO: unimplemented DRM ioctl` line.
- With `/etc/vc4d-gpu-direct` (experiment `vc4-orbital`) Orbital draws
  into the buffer the HVS shows, so a frame can be seen half drawn. With
  GL compositing the GPU draws a frame quickly; Orbital on the CPU was
  slow enough that pictures caught grey background rows (Test 1325), so
  only `vc4-orbital` sets the file.
- `vc4shot`'s register line can describe an older display list than the
  picture it saved (Tests 1002, 1007).
