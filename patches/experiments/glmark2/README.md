# Experiment glmark2: the glmark2-es2 benchmark (#1549)

[glmark2](https://github.com/glmark2/glmark2) draws a fixed set of scenes
(build, texture, shading, bump, effect2d, pulsar, desktop, buffer, ideas,
jellyfish, terrain, shadow, refract, conditionals, function, loop) and
prints frames per second for each and a score at the end.

This experiment builds the flavour `null-glesv2` only: EGL on Mesa's
surfaceless platform with OpenGL ES 2.0, drawn off-screen (the flavour
wants `--off-screen`, else it stops at once). It needs no
window system, so it runs from the serial console and in automated
pi-tests rows. It runs on the Mesa the image has: Mesa's v3d driver on the
Pi 400 (experiment `mesa-v3d`), Mesa's vc4 driver on the Pi 3 family
(experiment `mesa-vc4`, through `v3d21d`); `LIBGL_ALWAYS_SOFTWARE=1` runs
it on softpipe. Its `needs` file names no board: give one of the two Mesa
experiments, with its needs, before it: glmark2 is built and tested only
against those two Mesa recipes.

The regression set's check `glmark2` ([testing.md](../../../docs/testing.md))
runs six short scenes on the GPU and fails on a refused job.

```
glmark2-es2-null --off-screen                # all default scenes, 800x600
glmark2-es2-null --off-screen -s 640x480     # another size
glmark2-es2-null --off-screen -b texture -b shading:shading=phong
glmark2-es2-null --list-scenes
```

`--validate` needs `--off-screen=1`: with more off-screen buffers (the
default is 3), glmark2 moves to the next buffer before it reads the
check pixel, so most scenes report Failure on every renderer (Tests 1302
and 1312; softpipe in QEMU gives Success with `--off-screen=1`).

```
glmark2-es2-null --off-screen=1 --validate
```

Data (models, textures, shaders) is in `/usr/share/glmark2`, about 9 MB.

`glmark2-es2-redox` shows the scenes in an Orbital window, through Mesa's
`redox` EGL platform. Start it from a terminal on the desktop (experiments
`orbital` and `desktop`):

```
glmark2-es2-redox                 # all default scenes, 800x600 window
glmark2-es2-redox --fullscreen    # the whole screen, borderless
```

Upstream Redox Mesa's `redox` platform draws windows with software
rendering only. With `mesa-vc4`, its patch `redox-hw-window.patch` opens
the GPU's render node first, as Mesa's surfaceless platform does: the
GPU renders the frame into a linear buffer, and each `eglSwapBuffers`
copies it into the Orbital window on the CPU. `LIBGL_ALWAYS_SOFTWARE=1`
keeps the software path. With `mesa-v3d` (Pi 400) the window flavour
still renders with software until that recipe gets the same patch.

Build, Pi 400 (network boot):

```
scripts/build-image.sh --experiment pi400 --experiment v3d-power \
  --experiment v3dd --experiment v3d-ioctl --experiment scanf-pipe \
  --experiment mesa-v3d --experiment glmark2
```

Build, Pi 3B+ (Pi tests 1314, 1315: 33 of 33 default scenes):

```
scripts/build-image.sh --experiment v3d-vc4 --experiment v3d21d \
  --experiment vc4-ioctl --experiment scanf-pipe \
  --experiment mesa-vc4 --experiment glmark2
```
