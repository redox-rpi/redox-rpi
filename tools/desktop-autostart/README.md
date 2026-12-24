# desktop-autostart

`pkg install desktop-autostart`, then restart: the desktop comes up without
a login, as the session of `user`, and starts again when it ends. The
launcher gets two entries, restart and power off, each asking first in a
terminal window. `pkg remove desktop-autostart`, then restart: the login is
back. Any card with `rpi-desktop` (Pi 3B+, Pi 400).

## How it takes over boot

`init` reads `/usr/lib/init.d` and then `/etc/init.d`. A file in
`/etc/init.d` replaces the file of the same name in `/usr/lib/init.d`
(`config_for_dirs` in base's `config` crate). The package brings:

- `/etc/init.d/20_orbital`: runs `desktop-boot` instead of the image's entry.
- `/etc/init.d/30_console_switch`: empty, so the screen stays on Orbital's VT.
- `/etc/desktop/no-welcome`: `desktop-session` of `rpi-desktop` then opens no
  welcome window, also when the desktop is started by hand with `desktop`.

The image's files are not touched. `pkg remove` deletes the two files, and
at the next boot `init` uses the image's entries again. A package for the
image's services should do the same: its own file in `/etc/init.d`, never
a changed file in `/usr/lib/init.d`.

## Language

The texts are English or German. `desktop-boot` takes `LANG` (for example
`LANG=de_DE.UTF-8` in a file in `/etc/environment.d`). Without `LANG`, it
takes German when `/etc/keymap` is `de`. It passes `LANG` on to the
session, so the COSMIC apps follow it. The launcher entries carry
`name[de]=` next to `name=`; the launcher shows it when `LANG` is German
(orbutils patch 0005 of the experiment `orbital`; an older launcher shows
the English name).

The package never changes its own files: `pkg remove` keeps a file that
was changed after the install ("modified locally").

## Files

- `/usr/bin/desktop-boot`: Orbital with `desktop-ready` as the session, up to
  20 times; then the text console.
- `/usr/bin/desktop-ready`: the session, the launcher itself.
- `/usr/bin/desktop-restart`, `desktop-poweroff`: the two launcher entries.
  They ask with the dialog `confirm` (package from redox-rpi/apps; exit 0
  means yes) and, if it is missing, with `desktop-ask` in a terminal window.
  `confirm` is not a dependency, as its recipe is not in this repository:
  `pkg install desktop-autostart confirm`.

COSMIC Edit is a package of its own: `pkg install cosmic-edit`.
