# Experiment: pkg-repo, redox-rpi's own package repository

Every build gets this experiment and `pkg-hold` by default
(`config/default-experiments.conf`, [#1746](https://github.com/redox-rpi/redox-rpi/issues/1746)).
Then the image keeps `pkg-hold`'s plain hold list, so `pkg` never replaces
our patched packages, and a build on the build host also gets
`/etc/pkg.d/45_redox-rpi-release`, the GitHub release of the newest release
tag. `--no-pkg-repo` leaves it out; a build without `REDOX_BUILD_SERVER` and
without `--release` leaves it out by itself. Naming `--experiment pkg-repo`
keeps the hold list described below.

`pkg` normally knows only `static.redox-os.org`, which has the upstream
builds. Our builds of `kernel`, `relibc`, `base`, `bootloader` and
`pkgutils` (with the Pi patches) and our own tools (`redox-fatfs2`,
`timesync`, `reboot`) are not there
([#44](https://github.com/redox-rpi/redox-rpi/issues/44)).

`scripts/publish-pkg-repo.sh` publishes them from the last
`scripts/build-image.sh` run on the build host:

- `http://<build-server>:8080/pkg/id_ed25519.pub.toml`: the public key.
- `http://<build-server>:8080/pkg/aarch64-unknown-redox/`: `repo.toml`,
  `<name>.pkgar`, `<name>.toml`.

The packages are signed again with a fixed key (the cookbook's key differs
in every clone). The secret key is in `~/.config/redox-rpi/pkg-key/` on
the build host. `devshd` is never published.

This experiment adds `/etc/pkg.d/40_redox-rpi` with
`http://<build-server>:8080/pkg`. On a release build (`--release`) the
line is `flat https://github.com/redox-rpi/pkg/releases/download/<tag>`
instead, the assets of the GitHub release with the release's tag (a
candidate's `-rcN` dropped), and the hold list names `github.com`: a
release image never names the build server (#1020). The release line goes on
with `channel https://raw.githubusercontent.com/redox-rpi/pkg/main/channel/<minor version>`,
the file that names the newest patch release, and the image holds the public
key of our package releases, `id_ed25519.pub.toml` in this folder
([#1295](https://github.com/redox-rpi/redox-rpi/issues/1295),
[packages.md](../../../docs/packages.md#the-channel-file)). With
`--pkg-repo <name>` the line is `flat http://<build-server>:8080/pkg/<name>`,
a card family's own repository on the build host (the Pi 400 min cards
take `pi400-min`, Pi test 1353); `--pkg-repo test/<name>` names a
[test repository](../../../docs/build-host.md#test-repositories). `pkg` reads the files in
`/etc/pkg.d` in name order, so it asks our repository before
`50_redox`:

- `pkg install <name>` takes our build if we publish one, else the
  upstream one.
- `pkg update` compares each installed package against the first
  repository that has it (pkg-hold patch 0004; upstream pkgutils reads
  only the first repository's index): our packages against ours,
  everything else against `static.redox-os.org`.

It also replaces the hold list of `pkg-hold` with entries like
`kernel <build-server>`: our patched packages are updated from our
repository and never from `static.redox-os.org`.

Use it together with `pkg-hold`, listed after it:

```bash
scripts/build-image.sh --experiment timesync --experiment pkg-hold --experiment pkg-repo
scripts/publish-pkg-repo.sh
```

The experiment also takes `zlib` as a binary package. Built from source it
has only the static library, and packages from our repository would install
but not start ([#1319](https://github.com/redox-rpi/redox-rpi/issues/1319)).
`scripts/check-pkg-libs.py --image <image> <repository>` checks that every
shared library our packages need is on such an image or comes with them.

Publish again after each build that should reach the Pis; the index keeps
packages published earlier. `pkg update` compares checksums, not versions
or dates: a Pi with a newer build than the repository gets the
repository's older packages. So publish every build that goes onto Pis.

`qemu-channel-check.sh <release card>` checks the channel file in QEMU, with
a small test repository of its own.

## QEMU test (2026-10-30)

Image E `v0.3.0-dev-195-gb17a05f+xb43c` (`timesync`, `pkg-hold` with
0004, `pkg-repo`); the repository still had build D (2026-10-29).

- `pkg search reboot` lists packages of both repositories.
- `pkg update --yes` updates 17 packages: the 15 upstream ones that differ
  from our pin (coreutils, ion, redoxfs, uutils, …) from
  `static.redox-os.org`, and `base` and `pkgutils` from our repository,
  which allows them (`base <build-server>` in the hold list). Nothing is
  ignored, no "already exists".
- Kernel and `libc.so` unchanged, `reboot` stays 0.1.2 (same in both).
  `/usr/bin/pkg` changed to build D's, which lacks 0004: the older
  repository won, see above.
- `ls --version` (uutils 0.11.0 from upstream) works; a second
  `pkg update --yes` has nothing to do.

## Pi test (2026-10-30)

Test 115 on a Pi 3B+, image `v0.3.0-dev-456-gfe96015+x204a` (this branch
plus `sigreturn-svc` from PR #61, so that Redox's prebuilt programs keep
x18 over signals), repository published from the same build: `pkg update
--yes` updated the 15 upstream packages and none of ours; kernel,
`libc.so`, `pkg` and `reboot` unchanged; afterwards 0 of 300 starts
failed, `pkg install nano` and `pkg install bash` work, and bash ran 200
child processes. Pass.
