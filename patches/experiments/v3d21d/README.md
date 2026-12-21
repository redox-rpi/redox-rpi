# Experiment v3d21d

The V3D daemon on the Pi 3 family (#664 step 3b): vc4d's `v3d21d` starts
at boot. It powers V3D 2.1 up as `v3d21probe` does and serves
`/scheme/v3d` with the vc4 ioctls of Linux: `CREATE_BO`,
`CREATE_SHADER_BO`, `MMAP_BO`, `SUBMIT_CL`, `WAIT_SEQNO`, `WAIT_BO`,
`GET_PARAM`, `GEM_CLOSE`. The protocol and its rules are described at the
top of vc4d's `src/bin/v3d21d.rs`.

V3D 2.1 has no MMU, so the daemon keeps the rules of Linux's vc4 driver:
- only root opens the scheme;
- BO handles belong to the open file;
- shaders come only through `CREATE_SHADER_BO`, are checked and stay
  read only;
- every bin control list, shader record and uniform stream goes through
  the checker, and the daemon builds the render control list itself.

Each client's file logs one summary line when it is closed: jobs run,
bin and render min/median/max, what woke the daemon, jobs with a phase of
2 ms or more and the slowest one with the V3D clock (`CM_V3DCTL`,
`CM_V3DDIV`, the firmware's V3D and core clock), the `V3D_ERRSTAT` values
and the refused calls by errno. A line per job or per refused call
(`v3d21d --debug`, or `V3D21D_DEBUG` set) is debug only: on the serial
console it delays the daemon more than the job takes (Pi test 987).
Without V3D (QEMU) the daemon checks jobs but does not run them.

vc4d is GPL-2.0-only and lives in its own repository; experiment
`v3d-vc4` pins it. While `v3d21d` runs, do not use `v3d21probe` for jobs
or `--off`: both would drive the same V3D.

```
scripts/build-image.sh --experiment v3d-vc4 --experiment v3d21d ...
```

Check, as root:

```
v3d21client                               # triangle through the scheme, refused cases, triangle again
v3d21client --width 640 --height 480 --loops 10
v3d21client --check-only                  # QEMU: daemon without V3D, pictures not checked
```
