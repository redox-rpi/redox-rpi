# Experiment glmark2: the glmark2-es2 benchmark (#1549)

[glmark2](https://github.com/glmark2/glmark2) draws a fixed set of scenes
(build, texture, shading, bump, effect2d, pulsar, desktop, buffer, ideas,
jellyfish, terrain, shadow, refract, conditionals, function, loop) and
prints frames per second for each and a score at the end.

This experiment builds the flavour `null-glesv2` only: EGL on Mesa's
surfaceless platform with OpenGL ES 2.0, drawn off-screen. It needs no
window system, so it runs from the serial console and in automated
pi-tests rows. On the Pi 400 it runs on Mesa's v3d driver (experiment
`mesa-v3d`); `LIBGL_ALWAYS_SOFTWARE=1` runs it on softpipe.

```
glmark2-es2-null                 # all default scenes, 800x600
glmark2-es2-null -s 640x480      # another size
glmark2-es2-null -b texture -b shading:shading=phong
glmark2-es2-null --list-scenes
```

Data (models, textures, shaders) is in `/usr/share/glmark2`, about 9 MB.

A flavour that shows the scenes on the screen (an Orbital window, Mesa's
`redox` EGL platform) is a later step of #1549.

Build (Pi 400 network boot):

```
scripts/build-image.sh --experiment pi400 --experiment v3d-power \
  --experiment v3dd --experiment v3d-ioctl --experiment scanf-pipe \
  --experiment mesa-v3d --experiment glmark2
```
