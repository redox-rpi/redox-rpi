# Experiment iced-demo: an iced app with the software renderer

For [#1180](https://github.com/redox-rpi/redox-rpi/issues/1180): a small
[iced](https://github.com/pop-os/iced) app as a package, as a desktop test
and as a reference for people who build iced apps for the Pi. Adds
[`tools/iced-demo`](../../../tools/iced-demo/README.md) with its launcher
entry ("iced demo").

```bash
scripts/build-image.sh --experiment rpi-fb --experiment orbital \
    --experiment desktop --experiment iced-demo
```

On the desktop: the launcher entry, or `iced-demo` in a terminal. Without
the experiment, `pkg install iced-demo` adds it to a desktop card.
