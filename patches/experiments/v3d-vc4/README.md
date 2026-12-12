# Experiment v3d-vc4

Step 1 of 3D on the Pi 3 family (#664): the VideoCore IV 3D block of the
BCM2837 (V3D 2.1), under the Broadcom firmware. Test only; the design for
the later daemon with validated jobs is on #664.

- `recipes/other/vc4d`: vc4d pinned to a commit with `v3d21probe`
  (redox-rpi/vc4d branch `v3d21-probe`). vc4d is GPL-2.0-only and lives in
  its own repository.
- `base/0001`: rpi-firmwared's `/scheme/rpi-firmware/v3d_power` (experiment
  v3d-power) also answers on the BCM2837, as Linux uses the firmware's
  `RPI_POWER_DOMAIN_V3D` there too.

Nothing starts at boot. As root:

```
v3d21probe                 # power, V3D_IDENT0..2
v3d21probe --clear         # one render job: a 256x256 BO cleared to a colour, read back
v3d21probe --clear --width 1920 --height 1080 --colour 0xff00ff00
v3d21probe --triangle      # step 2: bin + render job, one flat-shaded triangle, checked job
v3d21probe --check-only    # the job checker's cases only, no V3D access (QEMU)
```

`v3d21probe` powers V3D through `v3d_power` if it is off, arms the SoC
watchdog for 10 s around the V3D accesses (a hang resets the Pi), checks
`V3D_IDENT0` against Linux's expected value and, with `--clear`, builds a
render control list as Linux's `vc4_create_rcl()` does for a clear without
a bin job, starts it on the render thread and checks every pixel of the BO.

It needs experiments pi400 and v3d-power (which carry rpi-firmwared's
`v3d_power`) and conflicts with vc4d, rpi-fb and v3dd, which pin an older
vc4d:

```
scripts/build-image.sh --experiment pi400 --experiment v3d-power --experiment v3d-vc4 ...
```
