# Experiment vc4-prime

Pi 3 family graphics (#1113, after #664): Mesa's vc4 driver renders into a
buffer of the display driver, which shows it on HDMI, with no copy by the
CPU. The Pi 3 counterpart of the Pi 400's `v3d-prime` (#670). Test only.

Parts:

- `vc4d` as the display driver (`/usr/lib/init.d/15_vc4d.service`, as
  experiment `vc4d`), from one vc4d commit with `v3d21d`. Its recipe pins
  vc4d's branch `v3d21-prime` (on `v3d21-tex`, which `v3d-vc4` pins), where
  `v3d21d` imports vc4d's buffers, and replaces `v3d-vc4`'s recipe: list
  this experiment after `v3d-vc4`. That is why it conflicts with `rpi-fb`
  and `vc4d`, which pin older vc4d commits; once #664's steps are merged
  into vc4d main, the pins meet.
- `base/0001`: `rpi-firmwared`'s raw property file, as experiment `vc4d`
  has it; vc4d reads the firmware's HDMI settings through it.
- `kernel/0049`: memory blocks of up to 16 MiB for contiguous buffers (a
  link to `rpi-fb`'s patch, as `vc4d` has it).
- `/etc/vc4d-gpu-direct`: vc4d scans the clients' buffers out directly and
  offers no shadow buffers. With flip on it puts screen-sized dumb buffers
  in normal memory and copies from them, and V3D 2.1 cannot render into
  normal memory (Test 1000). Without the file vc4d keeps the copy path.
- `kernel/0079`: a copy of PR #1098's kernel patch (#1091), physically
  contiguous allocations above one top-order block, for vc4d's 1920x1080
  buffers (8 MiB each). Test images only; it goes from here once #1098 is
  merged.
- `prime-probe` (`tools/prime-probe`): renders into two vc4d buffers
  through EGL dma-buf import and shows them in turn; it compares the
  CPU's view of the buffer with what the GPU drew.
- Needs `drm-prime` (relibc's `PRIME_FD_TO_HANDLE` of another driver's
  buffer).

Steps (#1113): 1. one image with the display driver and `v3d21d`; 2.
`v3d21d` imports vc4d's buffers (PRIME), `prime-probe` passes; 3.
`prime-probe --show` on the screen. Until #1091's kernel fix is merged, a
contiguous buffer is at most 4 MiB, so the screen runs at 1280x720
(`hdmi_group=1`, `hdmi_mode=4` in `config.txt`, which on a Pi that
starts the firmware from a card is read from the card). At 1920x1080,
vc4d's buffers end up in normal memory and `v3d21d` refuses them (Test
996); `prime-probe --size 1024x1024` checks the import with smaller
buffers that are not shown.

```bash
scripts/build-image.sh --experiment v3d-vc4 --experiment v3d21d \
    --experiment vc4-ioctl --experiment mesa-vc4 --experiment drm-prime \
    --experiment vc4-prime ...
```
