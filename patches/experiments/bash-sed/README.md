# Experiment: bash-sed, bash and sed as packages

For [#1231](https://github.com/redox-rpi/redox-rpi/issues/1231). Programs
that start with `#!/bin/sh` need `/usr/bin/sh`, and many of them call `sed`;
`wcurl` is one. Redox's login shell is Ion, which is not a POSIX `sh`.

bash and sed are packages, not part of an image (standard image plus
packages, [#1344](https://github.com/redox-rpi/redox-rpi/issues/1344)):

```sh
pkg install bash sed
```

- Every image has package `sh-hint` ([tools/sh-hint](../../../tools/sh-hint/README.md)):
  its `/usr/bin/sh` runs bash as `sh` once bash is installed, and until then
  says `Install it with: pkg install bash sed` (exit 127). Typed `sh`,
  `bash` or `sed` say the same through ion's `COMMAND_NOT_FOUND`.
- So this experiment's `bash` recipe (`recipes/terminal/bash`) is
  upstream's without the `/usr/bin/sh -> bash` link: bash and sh-hint share
  no file, and `pkg` installs and removes bash without asking which
  package's `sh` to keep. Removing bash brings the hint back.
- `bash` needs `ncursesw`, `readline` and `terminfo`; `pkg` installs them
  with it. About 9.5 MB with them.
- Upstream's `ncursesw` also has `clear` and `reset`, and upstream's `sed`
  has `usr/lib/charset.alias`. `coreutils` and `diffutils` on every card
  already have them, and with two owners `pkg` prints "Some transactions are
  ignored ... (modified locally)" for those three. So this experiment's
  `ncursesw` (`recipes/libs/ncursesw`) and `sed` (`recipes/tools/sed`) are
  upstream's without these files: each has one owner, the card's
  ([#1618](https://github.com/redox-rpi/redox-rpi/issues/1618)).

**Building the packages:** give the experiment with `--pkg-only`, so the
packages are built but the image stays without them, and publish them with
`--closure bash --closure sed` ([docs/packages.md](../../../docs/packages.md),
"The release's package set").

**QEMU check:** `qemu-bash-sed-pkg-check.sh <card> <repo>` takes a card
with sh-hint and without bash and sed, and a flat repository with them.
Typed `sed` and `bash` and the `#!/bin/sh` script wcurl show the hint; it
installs both, runs a `#!/bin/sh` script with `sed` and `wcurl` against a
local web server, checks that `/usr/bin/sh` is still sh-hint's and that
`clear`, `reset` and `charset.alias` are still the card's and that `pkg`
lists no file with two owners; removes and
installs them again; and removes bash alone, after which the hint is back.
