# Experiment orbital-skip

Orbital redraws a changed rectangle back to front: first the background
colour, then every window from the back to the front. A GL client in a
window (glmark2, #1549) changes its whole window every frame, so each
frame Orbital filled the window's area with the background and then
copied the window over it. That work runs while the client waits in
`orb_window_sync` (about 8 ms per 800x600 frame on the Pi 3B+, Tests 1329
and 1330).

Patch `0003` finds the front-most opaque window (not transparent, not
hidden) whose content area holds the whole rectangle, and starts there:
no background, no window behind it. `ORBITAL_SKIP_HIDDEN=0` draws
everything, as before.

- Orbital from the commit of experiment `desktop`, with its patches
  `0001` and `0002` (links to theirs) and `0003`.
- Conflicts with `vc4-orbital`, `orbital-gl` and `orbital-planes`, which
  replace the same recipe.

```bash
scripts/build-image.sh --experiment orbital --experiment desktop \
    --experiment orbital-skip ...
```
