# Experiment: desktop-via-pkg, the desktop and games come with pkg

From v0.10.0 the release card has no desktop and no games
([#1134](https://github.com/redox-rpi/redox-rpi/issues/1134)). The
release build gives the desktop experiments with `--pkg-only`
(`scripts/build-image.sh`): their packages are built and published in the
redox-rpi/pkg release, but not installed on the card. This experiment
only writes `/etc/motd`, shown after login:

    Desktop and games: `pkg install rpi-desktop rpi-games`, then type `desktop`.

Experiment `desktop` writes `/etc/motd` too ("Type `desktop` ..."); with
`--pkg-only desktop` its files stay off the card, so this text is the one
shown. No conflicts file: that would refuse `--pkg-only desktop` too.

What a user installs (see [desktop](../desktop/README.md), "As a package"):

- `rpi-desktop`: Orbital, orbterm, orbutils, orbdata, the `desktop`
  command;
- `rpi-games`: Sopwith and Ri-li with their SDL libraries;
- COSMIC Files: `cosmic-files cosmic-icons hicolor-icon-theme`.

The card needs the experiments these packages rely on at run time:
`rpi-fb` (display), `sound` (Ri-li's music, the startup sound) and
`pkg-hold` with `pkg-repo` (the repository).
