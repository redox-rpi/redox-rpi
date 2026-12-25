# Experiment mesa-vc4

Pi 3 family graphics (#664, Mesa stage a): the upstream `mesa` recipe with
the `vc4` Gallium driver (VideoCore IV, V3D 2.1) next to `swrast`, built
as shared libraries with EGL, plus `gles-probe` (`tools/gles-probe`).

Mesa's vc4 driver talks DRM: it finds the render node
`/dev/dri/renderD128`, asks its driver name (`vc4`, from `v3d21d`) and
sends Linux's vc4 ioctls. They reach `v3d21d` (vc4d) through relibc
(experiment `vc4-ioctl`).

Stage a builds Mesa and finds out what `v3d21d` still refuses: today it
accepts only the jobs of its own test programs (flat colour,
pass-through shaders, a linear RGBA8888 target). The plan is on #664.
For the first rows, turn on `v3d21d`'s debug mode before the test; it
logs each refused call, and the refused payloads as hex:

```bash
touch /etc/v3d21d.debug
gles-probe 1
```

`relibc/0027` is mesa-v3d's `relibc/0026`: `dlclose` keeps the object
loaded, as musl does. Every EGL program needs it (Mesa's drivers register
an `atexit` handler, and relibc unmapped the object without running it).
It is copied here because mesa-v3d needs the Pi 400 chain; the two
experiments never go on one card. A shared experiment for it can follow
once the relibc bump (#790) has landed.

Mesa is built without LLVM (`swrast` is softpipe), as in mesa-v3d. Only
`vc4_dri.so` and `swrast_dri.so` stay of the kmsro driver names.

```bash
scripts/build-image.sh --experiment v3d-vc4 --experiment v3d21d --experiment vc4-ioctl --experiment mesa-vc4 ...
```
