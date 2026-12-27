# Experiment wgpu-probe: wgpu on OpenGL ES, without a window

First step of [#1215](https://github.com/redox-rpi/redox-rpi/issues/1215):
[`tools/wgpu-probe`](../../../tools/wgpu-probe) prints the adapter wgpu
finds, its limits and features, then draws a triangle into a texture, reads
it back and checks every pixel.

wgpu 28.0, the version iced uses. Its OpenGL ES backend is off on Redox,
because Redox is missing in wgpu's platform lists;
[`wgpu-28-redox.patch`](../../../tools/wgpu-probe/wgpu-28-redox.patch) adds
it. `fetch-wgpu.sh` downloads the three changed crates (fixed versions and
checksums) and applies the patch; the recipe runs it.

wgpu needs OpenGL ES 3.0: the V3D of the Pi 4 and 400, or softpipe (the CPU)
anywhere. The V3D of the Pi 3 family has 2.0 only.

```bash
scripts/build-image.sh --experiment pi400 --experiment v3d-power \
    --experiment v3dd --experiment v3d-ioctl --experiment scanf-pipe \
    --experiment mesa-v3d --experiment wgpu-probe
```

On the target:

```text
wgpu-probe                             # the V3D, if there is one
wgpu-probe -v                          # with wgpu's own log
LIBGL_ALWAYS_SOFTWARE=1 wgpu-probe     # softpipe
```

Expected: the adapter, then `wgpu-probe: PASS: ...` and exit code 0.
