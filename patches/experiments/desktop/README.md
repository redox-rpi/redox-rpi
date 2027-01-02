# Experiment: desktop, an optional desktop started from the console

For the release image (v0.4.0-rc2, [#33](https://github.com/redox-rpi/redox-rpi/issues/33)):
Redox's desktop, Orbital, with COSMIC Files and the game SDL Sopwith is
in the image but does not start at boot. The Pi boots to the text console
as without it. Logged in on the console, as any user:

    desktop

prints what the desktop is, how to get back and its main limits
(`/usr/share/desktop/info.txt`, see Beta limits below) and starts
Orbital on a new VT for that user, with no second login
([#805](https://github.com/redox-rpi/redox-rpi/issues/805)):

- Orbital needs root, so a user's `desktop` runs itself again through
  `sudo` with `--user <name>`;
- Orbital (from source with `recipes/gui/orbital/0001`) starts the session
  through `desktop-runas` (`tools/desktop-runas`). That helper is not setuid
  on disk and refuses to run for anyone but root; it drops the group, the
  supplementary groups and then the user, checks the drop, and execs
  `desktop-session` as the user;
- `desktop-session` starts the launcher, then the same text in a window
  (`desktop-welcome` in orbterm), since the console cannot be seen from the
  desktop;
- inputd gives each new Orbital the next VT number (3, then 4, 5, ...) and
  never reuses one. Orbital (`recipes/gui/orbital/0002`) asks inputd for
  the VT it got, switches there and writes the number to `/tmp/desktop.vt`
  (`ORBITAL_VT_FILE`); `desktop` prints it and switches there when Orbital
  already runs (Test 855: a second `desktop`
  after Exit opened on VT 4 while the display stayed on the console).
- after 10 minutes without a key press or mouse move, Orbital
  (`recipes/gui/orbital/0003`, `ORBITAL_IDLE_BLANK` in seconds, set by
  `desktop`) turns the screen off: it sets the display's CRTC without a
  mode, which vc4d shows as an empty, black picture (older vc4d without
  redox-rpi/vc4d#81 shows the boot logo instead). The next key press or
  mouse move turns it on again and is not passed on to the window.
  `/etc/desktop-idle-blank` holds another time in seconds, `0` for never.
  `desktop-screen-off` turns the screen off at once, as any user who may
  open windows; a hot key can run it, for example
  `"Super+L" = "desktop-screen-off"` in `/etc/hotkeys.toml`. It writes `off`
  to `/scheme/orbital/screen`. Letting go of the keys does not wake the
  screen, the next key press or mouse move does.
  Orbital logs each step (`orbital: the screen turns off after …`,
  `… the screen is off`, `… on again`) as a warning, as its log shows
  nothing below that: in `/tmp/desktop.log`, or on serial when
  `desktop-autologin` starts it at boot (Test 1287).

When Orbital already runs, `desktop` just switches to it. `--yes` is still
accepted and changes nothing. Keys and menu:

- **Super+F2**: back to the text console (Orbital keeps running);
- **`desktop`** on the console, or Super+F*n* with the VT number it
  printed: to the desktop again;
- **Exit** in the launcher's menu (upstream calls it Logout; the session
  sets `LAUNCHER_EXIT_LABEL=Exit`, orbutils patch 0004 in experiment
  `orbital`, #943): the launcher ends, and `desktop-session` runs
  `desktop-quit`: it ends the desktop's other programs. The session
  ends, and Orbital ends with it (`ORBITAL_EXIT_WITH_SESSION`); inputd
  then switches back to the VT that was active before the desktop (base
  patch 0179, #974), the console where the shell that ran `desktop` is
  still open. `desktop-quit` runs as the user, who may not switch VTs
  with `inputd -A`. There is no separate
  "Quit desktop" entry any more; `desktop-quit` typed in a terminal does
  the same.

Orbital's log goes to `/tmp/desktop.log`. After each login on the console
`/etc/motd` points to it: "Type `desktop` to start the graphical desktop
(beta)". `orblogin` stays in the image for a later direct graphical boot.

Build it after the experiments it configures:

    --experiment rpi-fb --experiment orbital --experiment orbital-apps \
    --experiment cosmic-apps-source --experiment desktop

- `rpi-fb`: the display through the firmware (`rpi-fbd`), double
  buffered; not `vc4d`, which is still an experiment (noise bands on HDMI
  at Pi test #275);
- `orbital`: Orbital, orbterm, the light desktop; this experiment leaves
  out its start at boot (package `orbital-boot`, `20_orbital`) and puts
  the switch to the console (`30_console_switch`) back;
- `orbital-apps`: COSMIC Files with its icons, and SDL Sopwith (a
  biplane game, keyboard: arrows, space fires, b bombs; GPL-2.0, an
  upstream recipe) in place of COSMIC Text Editor (since v0.4.1);
  Sopwith needs SDL2, which this experiment builds without OpenGL, see
  its `recipes/libs/sdl2/recipe.toml`;
  and Ri-li (#528, a toy train game: steer the locomotive with the arrow
  keys and collect every wagon; GPL-2.0, its own recipe in
  `orbital-apps/recipes/games/ri-li`, with upstream's SDL 1.2 and an
  SDL_mixer recipe that plays its MOD/XM music through libmodplug,
  #533). Its window is 800x600, so it is cut off on a smaller
  screen (QEMU's 640x480);
- `cosmic-apps-source`: both apps built from source with the icon lookup
  fix (Pi test #274: the editor no longer keeps redoxfs busy, the save
  dialog appears);
- USB mouse and keyboard are default patches.

`app-log` (app stderr and exit status on serial) stays a test experiment.

## As a package: rpi-desktop (#1019)

The desktop is one package, `rpi-desktop` (`tools/rpi-desktop/`). It
holds the `desktop` command and its scripts (`desktop-quit`,
`desktop-session`, `desktop-welcome`), `/usr/share/desktop/info.txt`
and the `cosmic-term` link to orbterm. `/etc/motd` stays with the experiment: userutils ships that
file, and a second package owning it would be a pkg file conflict. It depends on Orbital, orbdata, orbterm,
orbutils and desktop-runas: a minimal desktop. Apps are optional
packages that each user adds:
- `sopwith` and `ri-li`: one game each, with its launcher entry (#1265).
  Ri-li alone is about 135 MB. `rpi-games` (`tools/rpi-games/`) has no files
  and depends on both.
- COSMIC Files: `cosmic-files cosmic-icons hicolor-icon-theme`.

Experiment `orbital-apps` still puts these apps into the image. This experiment puts the package into the image. On
a card built with `rpi-fb` and `pkg-repo` but without the desktop
experiments, the same comes later with

    pkg install rpi-desktop
    desktop

and apps, if wanted, with for example `pkg install sopwith`.

The light desktop's `orbital.toml` and the no-op `background` are part of
orbdata and orbutils (experiment `orbital`), so no two packages own the
same file. `config.toml` here leaves out `orbital-boot` (no Orbital at
boot) and writes two files of the image config: `/etc/motd` and the switch
to the console (`30_console_switch`, upstream's config file, which pkg
cannot replace, #1487).

The packages are published together, from one build, so that the
dependencies match the card's relibc:
`scripts/publish-pkg-repo.sh --closure rpi-desktop`, then the same with
`--closure` for each optional package (`rpi-games`, `cosmic-files`, and
`cosmic-icons` and `hicolor-icon-theme` by name).

## Size

The SD card image stays 1054 MiB (the partition size is fixed), but it
compresses less well: v0.4.0-rc1 is 20.9 MiB as `.img.xz`, the same
build with the desktop experiments 48.6 MiB (+28 MiB, about 2.3 times).
Most of it is the COSMIC editor and files apps and their icons and fonts.

## Beta limits (for the release notes)

- No text editor since v0.4.1: COSMIC Text Editor took 40 s to start
  on early builds (about 7 s on v0.4.0-rc2), half a core or more while
  typing (it redraws its whole window
  per key), and its save dialog did not open (#275, and the person test
  of 2026-11-08). SDL Sopwith takes its place.
- COSMIC Files is slow to open (up to 30 s).
- Sopwith draws in software (SDL2 without OpenGL); its window is about
  half the screen, Alt+Enter switches to full screen.
- Dragging a window costs about 90 % of a core: Orbital redraws in
  software.
- No browser and no cosmic-term (orbterm is the terminal, Super+T).
- One resolution: the firmware's mode at power-on. No HDMI hotplug.
- Exit in the launcher's menu ends Orbital and frees its memory (#805).

## Results

- 2026-11-08, v0.4.0-dev-756-g5697fc1d+xce4c-dirty (QEMU, `--allow-dirty`
  for the known base 0083 fuzz, PR #254): boots to the text console;
  `desktop` starts Orbital on VT 3, login works; Super+F2 goes back to the
  console, `desktop` again switches to the same Orbital (one process in
  `ps`). SD image 48.6 MiB as `.img.xz` (rc1: 20.9 MiB). Pi test: row 287.
- 2026-11-08, Pi rows 287 A and 288 (same build): boots to the console,
  `pi-test.py` passes, `desktop` starts Orbital (rc 0, empty log), login
  with one Enter starts `launcher` as `user`, Super+F2 and `desktop` again
  keep one Orbital. Memory used went up by 40 to 80 MB. Not checked on
  screen (no screenshot tool for `rpi-fbd` yet).
- 2026-11-08, v0.4.0-dev-783-g0f83d540+xce4c (QEMU, clean build: main
  merged, no `--allow-dirty`), the warning: answer `n` starts nothing;
  `echo y | desktop` and `desktop < /dev/null` refuse (no terminal);
  `yes` starts Orbital; `desktop` again switches without asking, one
  Orbital; `desktop --yes < /dev/null` starts it; `desktop --bogus`
  prints the usage (rc 2). Ion's builtin `test -t` calls a pipe a
  terminal, so the script uses uutils' `/usr/bin/test`.
- 2026-11-08, Pi row 290, clean build v0.4.0-dev-785-gf0a43752+xce4c: no
  Orbital at boot; the login hint after the serial root login; pi-test 6/6
  with manifest match; on the serial console the warning, `n` starts
  nothing; `desktop < /dev/null` refuses (rc 1); `desktop --yes` starts
  one Orbital (rc 0, used memory 179 to 220 MB); `desktop` again switches
  without asking; pointer-bench login starts `launcher` as `user`,
  Super+F2 and back keep one Orbital; no panic. Over devsh `desktop`
  asked and waited (devsh gives a pty), and Orbital never started without
  `y` or `--yes` (3 of 3).
- 2026-11-08, desktop-game v0.4.0-dev-791-ga790a9d0+xce4c (QEMU): SDL2
  without OpenGL, Mesa and llvm21 left out, the netboot image fits in
  256 MiB again; `sopwith` opens its title screen in an Orbital window
  (320x200 at QEMU's 640x480).
- 2026-11-09, Pi rows 291 and 294 (desktop-game): #291 on 796-g20ce9139
  found a Sopwith crash (data abort) at 656x416 without a screen: Orbital
  shrinks a resizable window that does not fit, and SDL wrote its full
  640x400 frame into it. #294 on 799-g754b864c, SDL drawing into its own
  buffer: `desktop` starts without a question, the info window opens
  after the login, Sopwith keeps running (a quarter of a core on the
  title screen), no exception, pi-test 6/6.
