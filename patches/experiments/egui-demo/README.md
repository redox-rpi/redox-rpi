# Experiment egui-demo: an egui window on OpenGL ES 2.0

For [#1217](https://github.com/redox-rpi/redox-rpi/issues/1217): a small
[egui](https://github.com/emilk/egui) window with a button, a text field and
a slider, drawn with `egui_glow`. The GPU of the Pi 3 family has OpenGL ES
2.0 only, so iced and COSMIC apps cannot use it; egui can.

![egui-demo in QEMU, drawn by Mesa's software renderer](../../../docs/images/egui-demo-qemu.png)

- [`tools/egui-demo`](../../../tools/egui-demo/) asks Mesa for OpenGL ES 2.0
  even where it has more, so that it runs the same shaders everywhere.
- It opens its own Orbital window with `orbclient`. `eframe` and winit are
  not used.
- [`gl-readback`](../../../tools/egui-demo/gl-readback/) is the part other
  programs can use: Mesa draws into Orbital windows only with its software
  renderer, so the frame is drawn off-screen and read back into the window.
  `Readback` needs just a `glow` context (0.16, as `wgpu-hal` 28) and a
  slice of pixels. With Mesa's `GL_EXT_read_format_bgra` and
  `GL_ANGLE_pack_reverse_row_order`, GL writes the window's pixels itself;
  without them, a second copy turns colours and rows round.

Needs Mesa in the image, for example from `mesa-v3d`:

```bash
scripts/build-image.sh --experiment pi400 --experiment v3d-power \
    --experiment v3dd --experiment v3d-ioctl --experiment mesa-v3d \
    --experiment scanf-pipe --experiment rpi-fb --experiment pointer-bench \
    --experiment orbital --experiment desktop --experiment egui-demo
tools/egui-demo/qemu-check.sh
```

On the target, with the desktop running:

```text
egui-demo 800x600                      # the window; default 640x480
egui-demo 480x320 100 100              # the same at a given place
egui-demo --bench 640x480 1280x720     # time of each part of a frame
```

`--bench` reads every frame back both ways, checks that they give the same
picture, and ends with `egui-demo: PASS`.
