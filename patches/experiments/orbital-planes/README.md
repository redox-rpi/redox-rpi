# Experiment orbital-planes

Refs [#563](https://github.com/redox-rpi/redox-rpi/issues/563) (graphics
stalls and stripes while moving windows).

Orbital composites a moved window into its screen buffer on every mouse
move. With vc4d that means copying the damaged rectangles into the
scan-out buffer, which shows as stalls and stripes on the Pi 3B+ and the
Zero 2 W.

`drag-plane.patch` lifts the window onto a KMS overlay plane at the first
move of a title drag. Orbital draws the window once into a buffer of its
own, composites the screen without it, and then only moves the plane. When
the drag ends, the next redraw composites the window in its new place and
hides the plane. The plane buffer is opaque, and a lifted window whose
content changes during the drag is drawn into it again (games, video).

- Needs a driver with overlay planes: vc4d has three (experiment `rpi-fb`
  with `DISPLAY_DRIVER=vc4d` at boot, or experiment `vc4d`).
  Without one, or when the driver refuses the buffer (vc4d: not in
  contiguous memory, or as large as the screen), Orbital keeps the old
  path.
- A window that is not on top shows above the others while it moves.
- The recipe also applies experiment `desktop`'s `0001` (Orbital ends with
  its session) and `0002` (Orbital switches to the VT inputd gave it),
  because both experiments replace
  `recipes/gui/orbital/recipe.toml` and the later one wins. Build it after
  `desktop`.
- It does not combine with `orbital-gl` (GPU compositing) or the Orbital
  recipe of [#456](https://github.com/redox-rpi/redox-rpi/pull/456): each
  replaces the same recipe. Combining them means merging the patches into
  one recipe.

```bash
scripts/build-image.sh --experiment rpi-fb --experiment pointer-bench \
    --experiment orbital --experiment desktop --experiment orbital-planes
```

Then boot with `DISPLAY_DRIVER=vc4d` in `cmdline.txt` (see experiment
`rpi-fb`). With `--experiment vc4d` instead of `rpi-fb`, vc4d is always the
driver.

Check: `patches/experiments/vc4d/desktop-check.py --host <pi>` (console,
desktop, cursor) and a window drag with `pointer-bench --super-drag`; with
`desktop-check.py --trace` (needs vc4d's trace) the copy count during the
drag drops to near zero and `overlay` events appear instead. Earlier result
on the 3B+: pi-tests Test 525 and a person test with far fewer stripes and
no tearing while dragging.
