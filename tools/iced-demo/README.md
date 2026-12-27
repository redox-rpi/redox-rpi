# iced-demo: an iced app drawn in software

A counter with two buttons and a text field, built with
[iced](https://github.com/pop-os/iced) as COSMIC uses it (pop-os/iced
`229186b5`, the `iced` submodule of libcosmic `430f3d48`, which
cosmic-files locks), with `default-features = false` and the features
`tiny-skia`, `web-colors`, `smol` and `winit` (#1180).

iced draws with **tiny-skia**, its software renderer, and shows the picture
through winit and softbuffer in an Orbital window. Redox on the Pi has no
GPU backend for wgpu yet (#664), so an iced app built with `wgpu` alone
stops at start.

With wgpu compiled in as well (this crate's `wgpu` feature), the app
panics at start unless it runs with `ICED_BACKEND=tiny-skia`: iced tries
wgpu first, and wgpu panics (`No wgpu backend feature that is implemented
for the target platform`) instead of returning an error iced could fall
back from. With the variable set, the app works the same.

The app prints each step on stdout, so a test can follow it without a
picture:

```text
iced-demo: started
iced-demo: first view after 412 ms
iced-demo: text "hello"
iced-demo: submitted "hello"
iced-demo: count 1
```

The text field has the keyboard focus from the start.

`qemu-check.sh` starts the desktop in QEMU, starts `iced-demo`, types
`hello` and Enter, optionally clicks "+" (`PLUS_X`, `PLUS_Y`) and takes
screenshots. The `wgpu` feature of this crate compiles the wgpu renderer
in as well, for the check of `ICED_BACKEND=tiny-skia`.
