# Experiment: tuxtype, Tux Typing with German lessons

For [#529](https://github.com/redox-rpi/redox-rpi/issues/529).
[Tux Typing](https://github.com/tux4kids/tuxtype) 1.8.3 (GPL-2.0) is a
typing tutor for children. It comes with its German theme: German menus,
lessons (`basis_lektion_01` to `08`) and word lists. It is built from
source with SDL 1.2 and [t4kcommon](https://github.com/tux4kids/t4kcommon),
Tux4Kids' shared library. The recipes are in `recipes/games/tuxtype` and
`recipes/wip/games/math/t4kcommon` here.

Tux Typing is not part of an image. It is a package in our package
repository (group "ported software", #439), and people install it on a
running Pi:

```sh
pkg install tuxtype            # SD-card image
pkg-persist install tuxtype    # network or direct boot (experiment pkg-persist)
```

The image needs the desktop (experiments `rpi-fb`, `orbital`, `desktop`),
relibc patch 0030 (on main with this PR) and, for German keyboards,
experiment [`keyboard-de`](../keyboard-de/README.md) (PR #581): the full
de map, AltGr and dead keys. `pkg` needs the network and experiment
`pkg-repo`.

**On a release card** (#1265) it installs alone, like the other games:
`pkg install rpi-desktop tuxtype`. The release build adds
`--pkg-only tuxtype` after `orbital-apps` and `--closure tuxtype`
([docs/packages.md](../../../docs/packages.md), "The release's package
set"). Both experiments have a recipe for `sdl1-mixer`; the one listed last
counts, and this one plays Ri-li's music as well. `rpi-games` does not
contain Tux Typing.
[`qemu-pkg-games-check.sh`](../desktop-via-pkg/qemu-pkg-games-check.sh)
`alone` and `size` check the package on such a card.

**Building the packages:** this experiment adds the recipes and installs
Tux Typing into the build's image, so that the cookbook builds it and its
libraries. Then publish them:

```bash
scripts/build-image.sh --experiment timesync --experiment rpi-fb --experiment orbital \
    --experiment desktop --experiment sound --experiment keyboard-de \
    --experiment tuxtype
scripts/publish-pkg-repo.sh tuxtype sdl1 sdl1-image sdl1-mixer sdl1-ttf freetype2 \
    gettext libiconv libjpeg libogg libpng libvorbis libxml2 xz zlib
```

- The package brings the launcher entry `72_tuxtype`, which starts
  `/usr/bin/tuxtype-de`. On the first start, that script writes
  `lang=deutsch` into `~/.config/tuxtype/settings.txt`, so Tux Typing
  starts in German. Tux Typing saves its settings, the language too, in
  that file. By hand: `tuxtype --theme deutsch`, or with `--window` for a
  window instead of full screen.
- SDL 1.2 comes from this experiment's `recipes/libs/sdl1`, with
  patches to its Orbital video driver: it reports the display size, so
  Tux Typing's full screen opens at the screen size (a window without
  border at 0,0, as Orbital has no full screen mode;
  [#920](https://github.com/redox-rpi/redox-rpi/issues/920)), and it
  passes on the typed character, which Orbital sends as a separate
  TextInput event. Without it every key in a lesson counted as a mistake.
  A third patch keeps programs from writing past a window that Orbital
  made smaller than asked for: Orbital fits resizable windows into the
  screen, and NetSurf's 800x600 window crashed on a 640x480 display
  ([#1230](https://github.com/redox-rpi/redox-rpi/issues/1230)). The
  program then draws into a buffer of its own, and SDL copies the
  visible part into the window.
  A fourth gives `ORBITAL_ShowWMCursor` its missing return value.
- `free-bkgd-once.patch`: leaving the lesson menu freed the background
  image twice when it already had the screen size
  ([#921](https://github.com/redox-rpi/redox-rpi/issues/921)).
- A menu entry without a description (the levels of Fish Cascade) shows
  none (`t4k-empty-desc.patch`). In German it crashed Tux Typing: the
  translation of an empty text is the header of `de.po`, longer than the
  menu's buffer.
- t4kcommon is built without speech (there is no espeak on Redox, so
  `t4k_tts.c` is a stub) and without SDL_Pango, librsvg and SDL_net. It is
  static and linked into `tuxtype`. The other libraries are shared and
  come as dependencies of the `tuxtype` package.
- It needs relibc patch 0030 in the image's libc. Tux Typing reads its
  files line by line with `fscanf(f, "%[^\n]\n", ...)`. relibc's scanf
  skipped white space only for a space in the format, so it read the first
  line forever.
- **Size:** the `tuxtype` package is 21 MB (`/usr/share/tuxtype`: images
  12 MB, sounds 4.6 MB, themes 4.4 MB, fonts 2.8 MB), plus its libraries.
  On network boot it goes into RAM with the root filesystem. That is fine
  on the Pi 400 and the 3B+. On the Zero 2 W (512 MB) watch the free
  memory. The build above keeps the default 256 MiB filesystem, the most the
  Pi 3B+ network boot can unpack. Leave out `orbital-apps` and
  `cosmic-apps-source`: both bring cosmic-files (22 MB), and with them
  the image needs 384 MiB, which U-Boot cannot unpack over the network.
  `pkg install tuxtype` on such an image needs about 100 MB free (download
  plus install).

[`qemu-tuxtype-check.sh`](qemu-tuxtype-check.sh) types the German layout
test at the console. Then it starts the desktop and Tux Typing (from an
image built with this experiment) and walks to
lesson 1 with the keyboard, taking screenshots.
