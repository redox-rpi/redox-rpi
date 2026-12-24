# Experiment v3d-vc4

Step 1 of 3D on the Pi 3 family (#664): the VideoCore IV 3D block of the
BCM2837 (V3D 2.1), under the Broadcom firmware. Test only; the design for
the later daemon with validated jobs is on #664.

- `recipes/other/vc4d`: vc4d pinned to a commit with `v3d21probe`
  (redox-rpi/vc4d branch `v3d21-probe`). vc4d is GPL-2.0-only and lives in
  its own repository.

V3D gets its power as in mainline Linux on the BCM2835 family
(`bcm2835-power`: `PM_GRAFX`, the V3D reset, the async bridges), not
through the firmware's V3D power domain. During the power-up the V3D
clock runs from the 19.2 MHz crystal: at the firmware's turbo V3D clock
(about 60 s after boot, and whenever the ARM clock is at its maximum)
`PM_GRAFX` never reports power (Pi tests 969 to 971).

Nothing starts at boot. As root:

```
v3d21probe                 # power, V3D_IDENT0..2
v3d21probe --clear         # one render job: a 256x256 BO cleared to a colour, read back
v3d21probe --clear --width 1920 --height 1080 --colour 0xff00ff00
v3d21probe --triangle      # step 2: bin + render job, one flat-shaded triangle, checked job
v3d21probe --gl-triangle   # step 3a: the same triangle through coordinate and vertex shaders (GL shader state)
v3d21probe --check-only    # the job checker's cases only (NV and GL), no V3D access (QEMU)
```

`v3d21probe` powers V3D if `V3D_IDENT0` does not answer, arms the SoC
watchdog for 10 s around the V3D accesses (a hang resets the Pi), checks
`V3D_IDENT0` against Linux's expected value and, with `--clear`, builds a
render control list as Linux's `vc4_create_rcl()` does for a clear without
a bin job, starts it on the render thread and checks every pixel of the BO.

The package also holds `v3d21d`, the daemon behind `/scheme/v3d` with
the vc4 ioctls, and its test client `v3d21client` (step 3b); experiment
`v3d21d` starts the daemon at boot.

It needs no other experiment and conflicts with vc4d, rpi-fb and v3dd,
which pin an older vc4d:

```
scripts/build-image.sh --experiment v3d-vc4 ...
```
