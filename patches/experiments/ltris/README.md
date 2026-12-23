# Experiment: ltris, a game of falling blocks from LGames

LTris 1.3.2 ([LGames](https://lgames.sourceforge.io/LTris/), GPL-2.0), SDL
1.2 and SDL_mixer, ported for the redox-rpi desktop
([#1265](https://github.com/redox-rpi/redox-rpi/issues/1265)). The package
`ltris` brings its launcher entry `72_ltris`.

- Patch 0001 closes the settings file after writing it: relibc's `exit()`
  flushes only stdout and stderr (#1391), so the settings were lost.
- High scores: the shared file in `/var/games` belongs to root, so LTris
  keeps them in `~/.lgames/ltris.hscr` of the player.
