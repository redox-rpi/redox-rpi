# Experiment: tuxpaint, Tux Paint for children

For [#1228](https://github.com/redox-rpi/redox-rpi/issues/1228).
[Tux Paint](https://tuxpaint.org/) (GPL-2.0) is a drawing program for
children. This experiment builds version 0.9.24 from source
(`recipes/games/tuxpaint`) as a package; it is not part of an image.

```sh
pkg install tuxpaint            # SD-card image
pkg-persist install tuxpaint    # network or direct boot (experiment pkg-persist)
```

**Why 0.9.24:** it is the last version on SDL 1.2. It uses the SDL 1.2 of
experiment [`sdl1-orbital`](../sdl1-orbital/README.md), whose Orbital driver
opens the full screen and passes typed characters, and needs only libraries that have
recipes: SDL_image, SDL_ttf, SDL_mixer, libpng, zlib, fribidi and gettext.
Version 0.9.25 and later need SDL 2 with SDL2_Pango, Pango, cairo, librsvg
and libimagequant, which have no recipes here (SDL2_Pango, librsvg,
libimagequant) or need X11 libraries (cairo, Pango).

**Building the packages:** this experiment needs `tuxtype` (for its SDL
1.2 libraries; `tuxtype` in turn needs `sdl1-orbital`). With `--pkg-only` the packages are built but not put into the image.
`--closure` publishes Tux Paint with every library it needs:

```bash
scripts/build-image.sh --release-netboot --no-test-experiments --experiment rpi-fb \
    --pkg-only orbital --pkg-only desktop --pkg-only sdl1-orbital --pkg-only tuxtype --pkg-only tuxpaint \
    --experiment sound --experiment pkg-hold --experiment pkg-repo
scripts/publish-pkg-repo.sh --flat --out <dir> --closure rpi-desktop --closure tuxpaint
```

- The package brings the launcher entry `73_tuxpaint`, which starts
  `/usr/bin/tuxpaint-de`: Tux Paint in German. The script sets
  `LANG=de_DE.UTF-8`: relibc's `setlocale` knows only `C`, so gettext takes
  the language from `LANG` (Tux Paint itself sets only `LANGUAGE`).
- `/etc/tuxpaint/tuxpaint.conf` turns on the full screen at the display's
  size (`fullscreen`, `native`), turns off printing (`noprint`) and Tux
  Paint's own colour cursors (`nofancycursors`: SDL 1.2 on Orbital draws
  them in software, and they leave copies on the screen).
- Pictures go to `~/.tuxpaint/saved`.
- `label-utf8.patch` ([#1793](https://github.com/redox-rpi/redox-rpi/issues/1793)):
  Tux Paint reads a saved text label with one `fscanf("%lc")` per character,
  and relibc before patch 0103 read one byte per `%lc`. With a non-ASCII
  character in the label, Tux Paint then hung at start on the last drawing.
  The patch reads the label as UTF-8 itself, and opens a drawing whose label
  data do not parse without its labels. The saved format stays the same. The
  reader part goes once the images carry relibc patch 0103
  ([#1795](https://github.com/redox-rpi/redox-rpi/pull/1795)); the checks stay.
- `new-dialog-dirs.patch` ([#1803](https://github.com/redox-rpi/redox-rpi/issues/1803)):
  for a picture without a thumbnail, the New dialog made sure its folder
  and `.thumbs` exist, but passed the full path to `make_directory()`, which
  puts `~/.tuxpaint/` in front. Every system template and starter gave an
  error line. The folders are now made only for the personal places, with
  their names below `~/.tuxpaint`.
- The SDL 1.2 recipe of experiment `sdl1-orbital` keeps SDL's `loadso`
  (upstream builds with `--disable-loadso`): Tux Paint loads its Magic
  tools (`/usr/lib/tuxpaint/plugins`, 46 of them) with `SDL_LoadObject`.

Left out:

- **Printing:** no printers on Redox. A stub libpaper (A4) in the recipe
  lets `postscript_print.c` build; `noprint=yes` hides the print button.
- **SVG stamps** (librsvg) and **SDL_Pango** (text in complex scripts).
- `fmemopen` and `open_memstream` are missing in relibc; Tux Paint's own
  alternative through a temporary file is used, as on macOS and Windows.

**Size:** 47 MB to download and as much installed, with all its libraries
(`tuxpaint` itself 17 MB). `pkg` keeps its downloads in `/tmp/pkg_download`
until the next boot, so the install needs 87 MB free (QEMU, v0.10.0 card: 104 MB
free after the desktop, 18 MB after Tux Paint). Next to Ri-li, which leaves
67 MB after a restart, it does not fit on the v0.10.0 card. If
other packages were installed in the same boot, restart first or delete that
folder.

**QEMU check:** `qemu-tuxpaint-pkg-check.sh <card> <dir>` takes a card
without the desktop and the packages from above. It installs `rpi-desktop` and
then `tuxpaint`, starts Tux Paint with a click in the launcher bar, draws a
stroke with the mouse, saves, starts again, opens the picture and compares
the pixels, and removes the package.
