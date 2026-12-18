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
experiment [`tuxtype`](../tuxtype/README.md), whose Orbital driver opens the
full screen and passes typed characters, and needs only libraries that have
recipes: SDL_image, SDL_ttf, SDL_mixer, libpng, zlib, fribidi and gettext.
Version 0.9.25 and later need SDL 2 with SDL2_Pango, Pango, cairo, librsvg
and libimagequant, which have no recipes here (SDL2_Pango, librsvg,
libimagequant) or need X11 libraries (cairo, Pango).

**Building the packages:** this experiment needs `tuxtype` (for its SDL 1.2)
and installs Tux Paint into the build's image, so that the cookbook builds
it. Then publish them:

```bash
scripts/build-image.sh --experiment timesync --experiment rpi-fb --experiment orbital \
    --experiment desktop --experiment sound --experiment keyboard-de \
    --experiment tuxtype --experiment tuxpaint
scripts/publish-pkg-repo.sh tuxpaint fribidi sdl1 sdl1-image sdl1-mixer sdl1-ttf \
    freetype2 gettext libiconv libjpeg libmodplug1 libogg liborbital libpng libvorbis zlib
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
- The SDL 1.2 recipe of experiment `tuxtype` keeps SDL's `loadso`
  (upstream builds with `--disable-loadso`): Tux Paint loads its Magic
  tools (`/usr/lib/tuxpaint/plugins`, 46 of them) with `SDL_LoadObject`.

Left out:

- **Printing:** no printers on Redox. A stub libpaper (A4) in the recipe
  lets `postscript_print.c` build; `noprint=yes` hides the print button.
- **SVG stamps** (librsvg) and **SDL_Pango** (text in complex scripts).
- `fmemopen` and `open_memstream` are missing in relibc; Tux Paint's own
  alternative through a temporary file is used, as on macOS and Windows.

**QEMU check:** `qemu-tuxpaint-check.sh` starts the desktop and
`tuxpaint-de` with a USB mouse, draws a stroke, saves with Ctrl-S, opens the
Open dialog with Ctrl-O and the picture with Return, and takes screenshots
(`images/tuxpaint.ppm` to `.5`).
