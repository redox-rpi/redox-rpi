# Experiment vc4-orbital

Pi 3 family graphics (#1113 step 4): Orbital composites its screen with
OpenGL ES on the V3D 2.1 instead of the CPU, as experiment `orbital-gl`
does on the Pi 400 (#670). Test only.

- Orbital from source with experiment `desktop`'s patches (`0001`, `0002`)
  and `orbital-gl`'s patch, on the same Orbital commit. The patch files
  are links to theirs, so the two stay one source. `0003` lets Orbital fall
  back to an OpenGL ES 2 context: Mesa's vc4 driver has no ES 3, and
  `eglCreateContext` for ES 3 failed with EGL_BAD_MATCH (Test 1004).
- vc4d runs with `/etc/vc4d-gpu-direct` (experiment `vc4-prime`): flip off
  and no shadow buffers, so Orbital's display buffer is the contiguous
  buffer the HVS shows and Mesa's vc4 driver renders into it. Without the
  file vc4d keeps its copy path (flip on), as on boards or images without
  a GPU driver; Orbital then finds a shadow buffer and draws with the CPU.
- `gles-demo` (`tools/gles-demo`): a GL client in an Orbital window, a
  rotating cube drawn through EGL surfaceless and copied into the window.
  (`prime-probe --show` takes a VT of its own, so it cannot be seen next
  to Orbital.)

```bash
scripts/build-image.sh --experiment v3d-vc4 --experiment v3d21d \
    --experiment vc4-ioctl --experiment mesa-vc4 --experiment drm-prime \
    --experiment vc4-prime --experiment orbital --experiment desktop \
    --experiment vc4-orbital --experiment pointer-bench ...
```

Conflicts with `orbital-gl` (the Pi 400's, with the V3D 4.2 chain) and
`orbital-planes`, which replace the same Orbital recipe.
