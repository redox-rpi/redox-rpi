# Experiment: netsurf, the NetSurf web browser

For [#1230](https://github.com/redox-rpi/redox-rpi/issues/1230).
[NetSurf](https://www.netsurf-browser.org/) 3.11 (GPL-2.0), its framebuffer
frontend `netsurf-fb` on SDL 1.2 and Orbital, built from source against
this project's relibc. No JavaScript. It is a package, not part of an image:

```sh
pkg install netsurf            # SD-card image
pkg-persist install netsurf    # network or direct boot (experiment pkg-persist)
```

The package brings the launcher entry `00_netsurf` (upstream's), which
starts `/usr/bin/netsurf-fb` and opens `*.html` files.

**Building the packages:** this experiment installs NetSurf into the
build's image, so that the cookbook builds it. Then publish it:

```bash
scripts/build-image.sh --experiment timesync --experiment rpi-fb --experiment orbital \
    --experiment desktop --experiment sound --experiment netsurf
scripts/publish-pkg-repo.sh netsurf sdl1
```

Its other dependencies (curl, openssl3, nghttp2, expat, libjpeg, libpng,
freetype2, libiconv, zlib, liborbital, ca-certificates) are upstream binary
packages.

Changes to upstream's recipe `web/netsurf` (`recipes/web/netsurf` here):

- The components' build folders are made before the parallel build: flex
  sometimes ran before the folder's `mkdir` (libnslog, nsgenbind) and the
  build stopped with "filter-lexer.h: No such file or directory".
- `path-argument.patch`: a path on the command line (`netsurf-fb
  /home/user/page.html`, as the launcher passes it) opens as a local file.
  Before, NetSurf stopped with "The given URL was not able to be parsed".
  `file:///...` on the command line does not help in Redox's shell, which
  turns that word into `///...`; in NetSurf's address bar it works.
- `schedule-wait.patch`: NetSurf lays a page out in steps of ten elements
  and goes back to its event loop between them. The loop took its waiting
  time from a clock read before the step, so after every step of more than
  1 ms it slept 10 to 20 ms. In QEMU that was nearly every step (a long text
  page took 4 s, now 0.6 s); on a Pi 3B+ a step takes about 0.4 ms, so there
  the gain is small (0.14 s, now 0.13 s).

**Size:** the package is 3.8 MB; with its dependencies about 57 MB
installed (openssl3 24.5, liborbital 9.7, libjpeg 4.3, curl 3.5 MB; see
[orbital-apps](../orbital-apps/README.md)). One https page open: about
31 MB private memory (`ps`).

**QEMU check:** `qemu-netsurf-check.sh [image] [https URL]` starts the
desktop and NetSurf with a local page given as a path, then with an https
page (default https://www.redox-os.org/), and again with the local page;
it takes screenshots (`images/netsurf.ppm` to `.3`) and checks for a relibc
panic or a crash.

**QEMU check as a user meets it:** `qemu-netsurf-pkg-check.sh <card> <repo>
[https URL]` takes a card without the desktop and a flat package set
(`publish-pkg-repo.sh --flat --closure rpi-desktop --closure netsurf`):
`pkg install rpi-desktop netsurf`, a click on NetSurf's icon in the launcher
bar, an address typed into the address bar, a click on a link, Page Down
and the mouse wheel, and an https address. The script's web server log shows
which pages NetSurf fetched; screendumps (`images/netsurf-pkg-*.ppm`) show
the rest. The launcher start needs SDL 1.2's fix for a window larger than
the display (#1245; the window is 800x600 on QEMU's 640x480). That fix is a
patch of experiment [`sdl1-orbital`](../sdl1-orbital/README.md)
(`orbital-small-window.patch`), so `netsurf` needs it: give `--pkg-only
sdl1-orbital` (or `--experiment sdl1-orbital`) before `netsurf`.

Limits:

- **Window larger than the display:** NetSurf opens an 800x600 window by
  default (`-w`, `-h` change it). Orbital fits it into a smaller display
  (QEMU's 640x480, the lab 3B+'s 656x416 in pi-tests Test 1113), and the
  upstream SDL 1.2 Orbital driver then draws past the smaller window: a
  crash. PR #1245 fixes the driver in experiment `tuxtype`'s sdl1 recipe;
  with it NetSurf draws into a buffer and follows Orbital's resize to the
  window size. Without it the check uses 600x400.
- The relibc panic of the upstream package in November
  (`pthread_getspecific`, `RefCell already borrowed`) did not occur with
  this build.
