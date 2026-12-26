# Experiment: bash-sed, bash and sed as packages

For [#1231](https://github.com/redox-rpi/redox-rpi/issues/1231). Programs
that start with `#!/bin/sh` need `/usr/bin/sh`, and many of them call `sed`;
`wcurl` is one. Redox's login shell is Ion, which is not a POSIX `sh`.

bash and sed are packages, not part of an image (standard image plus
packages, [#1344](https://github.com/redox-rpi/redox-rpi/issues/1344)):

```sh
pkg install bash sed
```

- The `bash` package brings `/usr/bin/sh -> bash`. Ion stays the login
  shell.
- `bash` needs `ncursesw`, `readline` and `terminfo`; `pkg` installs them
  with it. About 9.5 MB with them.
- `ncursesw` also has `clear` and `reset`, and `sed` has
  `usr/lib/charset.alias`. `coreutils` and `diffutils` on the card already
  have them; `pkg` keeps the card's files and prints "Some transactions are
  ignored ... (modified locally)" for those three. The same happens on a
  reinstall.

**Building the packages:** give the experiment with `--pkg-only`, so the
packages are built but the image stays without them, and publish them with
`--closure bash --closure sed` ([docs/packages.md](../../../docs/packages.md),
"The release's package set").

**QEMU check:** `qemu-bash-sed-pkg-check.sh <card> <repo>` takes a card
without bash and sed and a flat repository with them. It installs both,
checks `/usr/bin/sh`, runs a `#!/bin/sh` script with `sed` and `wcurl`
against a local web server, checks that `clear`, `reset` and
`charset.alias` are still the card's, then removes and installs bash and
sed again and checks the same once more.
