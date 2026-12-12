# Experiment drm-prime

Shared DRM PRIME support in relibc, for every GPU experiment that renders
into another driver's buffer (#1113, from #670): the Pi 400's `v3d-prime`
(V3D 4.2, `v3dd`) and the Pi 3 family's `vc4-prime` (V3D 2.1, `v3d21d`).
Test only.

[`relibc/0028`](relibc/0028-ioctl-PRIME_FD_TO_HANDLE-of-another-driver-s-buffer-.patch)
(formerly `v3d-prime`'s `relibc/0027`):

- redox-rt's `sys_call_ro/wo/rw` pass the fd type's extra flags, so a call
  on two fds (`PRIME_FD_TO_HANDLE` on the display) reaches the kernel as
  one.
- `PRIME_FD_TO_HANDLE` of another driver's buffer: the kernel refuses a
  call on fds of two schemes (`EXDEV`), so relibc sends a clone of the fd
  to the render device's scheme, which imports it; a second call without
  a payload asks for the new handle.

The patch is generic DRM and applies with both ioctl mappings,
`v3d-ioctl` (Pi 400) and `vc4-ioctl` (Pi 3 family). The experiment has no
packages of its own.
