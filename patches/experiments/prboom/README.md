# Experiment: prboom, PrBoom with Freedoom

PrBoom 2.5.0 (GPL-2.0, upstream's recipe) with
[Freedoom](https://freedoom.github.io/) Phase 1 and 2 as its game data
([#1265](https://github.com/redox-rpi/redox-rpi/issues/1265)). The package
`freedoom` depends on `prboom` and brings two launcher entries,
`73_freedoom1` and `74_freedoom2`, which start PrBoom with that WAD in an
800x600 window.

`recipes/games/prboom/recipe.toml` is upstream's with our `sdl1-mixer` link line (libmodplug).
`recipes/games/freedoom/recipe.toml` differs from upstream's: it pins the
source, leaves out the non-free shareware `doom1.wad`, and its entries have
no category, so they show on the launcher bar.
