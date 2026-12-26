# sh-hint

For [#1231](https://github.com/redox-rpi/redox-rpi/issues/1231). Every image
has this package; bash and sed are packages that `pkg` installs
(experiment [`bash-sed`](../../patches/experiments/bash-sed/README.md)).

- `/usr/bin/sh`: with `/usr/bin/bash` installed it runs bash as `sh`
  (argv[0], bash's POSIX mode) with the same arguments, so `#!/bin/sh` scripts such as `wcurl` run. Without bash it
  prints `Install it with: pkg install bash sed` and exits 127.
- `/etc/xdg/ion/initrc`: ion's `COMMAND_NOT_FOUND` prints the same hint
  when `sh`, `bash` or `sed` is typed and not installed. Ion reads it only
  when the user has no `~/.config/ion/initrc`.

Our `bash` package has no `/usr/bin/sh` link, so `pkg` never has to choose
between two packages' files: installing bash makes `sh` work, removing bash
brings the hint back.
