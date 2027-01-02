# Experiment vc4-ioctl

Pi 3 family graphics (#1104): relibc passes Linux's vc4 driver ioctls on
to `v3d21d` (experiment `v3d21d`, #664), so a program that uses `ioctl()`
on a DRM device the way Mesa's vc4 driver does through libdrm reaches the
daemon.

The relibc patch `0026`:

- `DRM_IOCTL_GEM_CLOSE` (0x09) and the vc4 ioctls `SUBMIT_CL`,
  `WAIT_SEQNO`, `WAIT_BO`, `CREATE_BO`, `MMAP_BO`, `CREATE_SHADER_BO` and
  `GET_PARAM` (DRM_COMMAND_BASE 0x40 + nr) become scheme calls with the
  function number as metadata, like relibc's other DRM ioctls. The
  structs follow Linux's `include/uapi/drm/vc4_drm.h`.
- `SUBMIT_CL` and `CREATE_SHADER_BO` send their arrays (control lists,
  shader records, uniforms, BO handles, shader code) inline after the
  fixed part, without the pointers. Only the fixed part comes back
  (`seqno`, `handle`), so a caller's read-only lists are never written.
- The daemon's errno reaches the caller unchanged. relibc itself answers
  EINVAL for a request whose size is not the struct's and for numbers it
  does not pass on (`GET_HANG_STATE`, tiling, labels, madvise, perfmon).

Function numbers from 0x40 up are per driver: the V3D 4.2 ioctls of
experiment `v3d-ioctl` (Pi 4/400) use the same numbers with other structs,
and for 0x41 to 0x44 even the sizes are the same. So the two experiments
conflict, and this one is test only. An upstream form would pick the table
per device by the driver name (#1104).

`config.toml` links the render node `/dev/dri/renderD128` to
`/scheme/v3d`, where libdrm and Mesa look for DRM devices. It adds the
recipe `vc4tri`, vc4d's C test program `c/vc4tri.c`, built with the
cookbook's C cross compiler against this relibc.

```
scripts/build-image.sh --experiment v3d-vc4 --experiment v3d21d --experiment vc4-ioctl ...
```

Check, as root, on a Pi 3B+:

```
vc4tri                                       # 256x256, then the refusals
vc4tri --width 640 --height 480 --loops 10
```

The last line is `vc4tri: PASS: all`. In QEMU (no V3D) use
`vc4tri --check-only`: `v3d21d` checks the jobs but cannot run them.
Without this experiment every vc4 ioctl answers EINVAL in relibc.
