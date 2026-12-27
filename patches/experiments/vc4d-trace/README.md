# Experiment vc4d-trace

Turns on vc4d's trace ([#563](https://github.com/redox-rpi/redox-rpi/issues/563)):
the empty file `/etc/vc4d-trace` makes vc4d write a CSV time series of
damage, flips, display lists, cursor moves, overlay moves and HVS frames to
`/var/log/vc4d-trace.csv`. The columns are described at the top of vc4d's
`src/trace.rs`.

For measuring only, a test-only experiment: a sampler thread wakes every
millisecond, every frame and every cursor move writes a line, and the file
grows without limit. vc4d reads the file when it starts; `VC4D_TRACE` in
the bootloader's environment does not reach it (pi-tests Test 927).

```
scripts/build-image.sh --experiment rpi-fb ... --experiment vc4d-trace
```

and boot with `DISPLAY_DRIVER=vc4d`. `patches/experiments/vc4d/desktop-check.py --trace`
needs it.
