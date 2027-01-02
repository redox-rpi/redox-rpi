# Experiment: desktop-via-pkg, the desktop and games come with pkg

From v0.10.0 the release card has no desktop and no games
([#1134](https://github.com/redox-rpi/redox-rpi/issues/1134)). The
release build gives the desktop experiments with `--pkg-only`
(`scripts/build-image.sh`): their packages are built and published in the
redox-rpi/pkg release, but not installed on the card. This experiment
only writes `/etc/motd`, shown after login:

    Desktop: `pkg install rpi-desktop`, then type `desktop`.
    Games for it: `pkg install sopwith` (7 MB) or `pkg install ri-li` (140 MB).

Experiment `desktop` writes `/etc/motd` too ("Type `desktop` ..."); with
`--pkg-only desktop` its files stay off the card, so this text is the one
shown. No conflicts file: that would refuse `--pkg-only desktop` too.

What a user installs (see [desktop](../desktop/README.md), "As a package"):

- `rpi-desktop`: Orbital, orbterm, orbutils, orbdata, the `desktop`
  command;
- `sopwith`, `ri-li`: one game each, with its libraries and its launcher
  entry ([#1265](https://github.com/redox-rpi/redox-rpi/issues/1265));
  `rpi-games` depends on both and has no files;
- COSMIC Files: `cosmic-files cosmic-icons hicolor-icon-theme`.

The card needs the experiments these packages rely on at run time:
`rpi-fb` (display), `sound` (Ri-li's music, the startup sound) and
`pkg-hold` with `pkg-repo` (the repository).

## Checks in QEMU

- `qemu-pkg-desktop-check.sh`: desktop and both games from the release's
  package set.
- `qemu-pkg-games-check.sh alone <card> <repo> sopwith` (and `ri-li`): each
  game alone, then next to the other, then removed again.
- `qemu-pkg-games-check.sh update <old card> <old repo> <new repo>`: the
  update from the `rpi-games` of v0.10.0, which owned the launcher entries.
