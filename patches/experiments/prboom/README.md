# Experiment: prboom, PrBoom with Freedoom

PrBoom 2.5.0 (GPL-2.0) with
[Freedoom](https://freedoom.github.io/) Phase 1 and 2 as its game data
([#1265](https://github.com/redox-rpi/redox-rpi/issues/1265)). The package
`freedoom` depends on `prboom` and brings two launcher entries,
`73_freedoom1` and `74_freedoom2`, which start PrBoom with that WAD in an
800x600 window. It also depends on `freepats` (upstream's recipe, GPL-2.0,
33 MB), the MIDI instruments SDL_mixer needs for the game's music.

`recipes/games/prboom/recipe.toml` is upstream's with the link line of our
`sdl1-mixer`, which is built with libmodplug.
`recipes/games/freedoom/recipe.toml` differs from upstream's: it pins the
source, leaves out the non-free shareware `doom1.wad`, and its entries have
no category, so they show on the launcher bar.

Gamepads ([#1417](https://github.com/redox-rpi/redox-rpi/issues/1417)): `02_joystick.patch` turns
`use_joystick` on by default and lets the D-pad move like the stick. It
needs the joystick driver in experiment `sdl1-orbital`'s `sdl1` (`orbital-joystick.patch`, PR #1429). A
`~/.prboom/prboom.cfg` written before keeps its `use_joystick 0`.
