# Build a program as a redox-rpi package

How to build a Rust program that lives outside this repository for Redox
on the Pi, publish it in the redox-rpi package repository, and install it
on a Pi with `pkg install`. For the lab: building and publishing happen on
the build host (see [build-host.md](build-host.md)).

**Not in the lab?** [own-package.md](own-package.md) shows the same on your
own PC, with your own key and repository, for a normal release card.

## What you need

- A clone of redox-rpi of your own on the build host. Never build in a
  clone another session uses.
- An image built on the build host. Every image has the experiment
  `pkg-repo` ([#1746](https://github.com/redox-rpi/redox-rpi/issues/1746)),
  so `/etc/pkg.d/40_redox-rpi` names the redox-rpi repository, and `pkg`
  asks it before the upstream one.
- The program's source in a git repository the build host can reach, at a
  fixed commit.

## 1. A recipe in an experiment

A program from another repository gets a whole recipe in an experiment
folder. `scripts/build-image.sh --experiment <name>` copies every
`patches/experiments/<name>/recipes/<path>/recipe.toml` into the cookbook.

```
patches/experiments/myprog/
  README.md                      what it is, how to test it
  config.toml                    [packages] myprog = "source"
  recipes/other/myprog/
    recipe.toml
    redox.patch                  only if the program needs changes for Redox
```

`recipe.toml`:

```toml
[source]
git = "https://example.org/you/myprog.git"
rev = "<full commit hash>"
# patches = ["redox.patch"]

[build]
template = "custom"
dependencies = ["relibc"]
script = """
COOKBOOK_CARGO_PATH=. cookbook_cargo
mkdir -p "${COOKBOOK_STAGE}/usr/lib/init.d"
cp "${COOKBOOK_SOURCE}/91_myprog.service" "${COOKBOOK_STAGE}/usr/lib/init.d/"
"""
```

- For a workspace, set `COOKBOOK_CARGO_PATH` to the member crate's folder.
- A service file (optional, starts the program at boot, [below](#3-service-file))
  belongs into the program's own repository. `build-image.sh` copies only
  `recipe.toml` and the `*.patch` files from the recipe folder. Without a
  service file, leave out the last two lines of the script.
- Examples: `patches/experiments/assistant/recipes/rinfer/` (a git source
  with patches) and `tools/mdnsd/` (a program from this repository with a
  service file).
- A program that lives in this repository goes into `tools/<name>/` with
  only the `[build]` part; `build-image.sh` adds the `[source]`.

## 2. Static linking

Build statically, which is what the cookbook does for Rust on Redox:

- the package is one binary and does not depend on the relibc version of
  the image it is installed on;
- the cookbook rebuilds a static program when relibc changes. A program
  built outside the cookbook keeps the relibc it was linked with.

Dynamic linking (ld.so) works for some upstream packages, but it ties the
package to the image's relibc and adds a source of errors. Use it only if
there is a reason.

## 3. Service file

A program that runs as a daemon brings its own unit, so `pkg install` is
enough. The format is the same as `tools/mdnsd/91_mdnsd.service`:

```toml
[unit]
description = "My daemon"
requires_weak = ["10_net.target"]

[service]
cmd = "myprog"
args = []
type = "oneshot_async"
```

## 4. Build and test

```bash
scripts/build-image.sh --sdcard --experiment pkg-repo --experiment myprog
```

- QEMU first: `scripts/qemu-raspi3b.sh` (one QEMU per clone at a time).
- On a Pi: a Pi test row in the pi-tests queue, or a card the maintainer
  writes.

## 5. Publish

```bash
scripts/publish-pkg-repo.sh myprog
```

- It signs the package with the repository key on the build host and adds
  it to the repository index. Packages published earlier stay.
- Nothing from a build with a test-only experiment is published.
- On the Pi:

  ```
  pkg install myprog
  ```

- On a card root the package stays after a reboot. On an image with its
  root in RAM it needs the `pkg-persist` experiment.

### Flat repository (GitHub release)

From v0.9.0 the packages of a release are the assets of the GitHub release
of [redox-rpi/pkg](https://github.com/redox-rpi/pkg) with the same tag
([#1020](https://github.com/redox-rpi/redox-rpi/issues/1020)). Release
assets sit side by side, with no `aarch64-unknown-redox/` directory, so:

- `scripts/publish-pkg-repo.sh --flat --out <dir>` writes all files straight
  into `<dir>`: `id_ed25519.pub.toml`, `repo.toml`, `<name>.pkgar` and
  `<name>.toml`. These files are the release assets.
- On the Pi a line in `/etc/pkg.d` starting with `flat ` names such a
  repository (patch `patches/pkgutils/0001`):

  ```
  flat https://github.com/redox-rpi/pkg/releases/download/v0.10.0
  ```

  `pkg` then fetches `<url>/<file>` and the key from the same place, and
  follows GitHub's download redirect.
- `pkg` names a repository by its host: for a GitHub release that is
  `github.com`, also in `/etc/pkg/hold`.
- A second line on the same host (another port or path) is used too, under
  a name made of its host and path (patch `0005`). A package comes from the
  first repository in `/etc/pkg.d` order that has it, so the flat line goes
  before `50_redox` (for example `/etc/pkg.d/30_flat`).

### The channel file

From v0.11.0 a release card finds the patch releases of its own minor
version with `pkg update` alone
([#1295](https://github.com/redox-rpi/redox-rpi/issues/1295)). Its line also
names a small file in redox-rpi/pkg, one per minor version, that holds one
line: the newest patch release, such as `v0.11.1`.

```
flat https://github.com/redox-rpi/pkg/releases/download/v0.11.0 channel https://raw.githubusercontent.com/redox-rpi/pkg/main/channel/v0.11
```

`pkg` (patch `patches/pkgutils/0012`) replaces only the last part of the
first address, the release:

- The file must name one release of the same minor version, and its number
  must not be lower than the card's. So the file can neither send a card to
  another place nor to the next minor version.
- If the file is missing, not reachable or wrong, `pkg` prints a warning and
  uses the release in the line. Packages that are newer already stay.
- `pkg` reads the file once per run, at the first download. `pkg list` and
  `pkg remove` do not ask for it.
- The name of the repository stays `github.com`, so `/etc/pkg/hold` and the
  stored key work as before.

A release card also holds the public key of our package releases from the
start, in `/etc/pkg/packages.toml`
(`patches/experiments/pkg-repo/id_ed25519.pub.toml`), so `pkg` does not take
the key from the first download. `build-image.sh --release` stops if the
image lacks the line or the key.

A card older than v0.11.0 does not get the line by an update. Who changes the
file and when: [release process](release-process.md#release), steps 5 and 7.

**Protection of redox-rpi/pkg.** Every card with the line follows the branch
`main` there, so that branch needs these settings. The maintainer sets them,
in this order:

1. The workflow below goes into redox-rpi/pkg as
   `.github/workflows/channel.yml`, by a pull request. It runs
   [`scripts/check-pkg-channel.py`](../scripts/check-pkg-channel.py) from
   this repository: the release exists and is no pre-release, has the same
   minor version and the key that the cards hold, and the number goes up.

   ```yaml
   name: channel
   on:
     pull_request:
       branches: [main]
   permissions:
     contents: read
   jobs:
     channel:
       runs-on: ubuntu-24.04
       timeout-minutes: 5
       steps:
         - uses: actions/checkout@v4
           with:
             fetch-depth: 0
             path: pkg
         - uses: actions/checkout@v4
           with:
             repository: redox-rpi/redox-rpi
             path: redox-rpi
         - name: channel files
           env:
             GH_TOKEN: ${{ github.token }}
           run: redox-rpi/scripts/check-pkg-channel.py pkg HEAD^1 HEAD
   ```

   It has no `paths` filter on purpose: a required check that does not run
   blocks the pull request. `HEAD` is GitHub's merge of the pull request,
   `HEAD^1` is `main` before it.
2. In redox-rpi/pkg, Settings → Rules → Rulesets → New ruleset → New branch
   ruleset:

   | Setting | Value |
   |---|---|
   | Ruleset name | `main` |
   | Enforcement status | Active |
   | Bypass list | empty |
   | Target branches | Include default branch |
   | Restrict deletions | on |
   | Block force pushes | on |
   | Require a pull request before merging | on, required approvals 0 |
   | Require status checks to pass | on, with the check `channel` from GitHub Actions |
   | all other rules | off |

   Required approvals stay at 0: nobody can approve their own pull request.

Not covered: a pull request can change the workflow itself, so its diff still
has to be read before the merge. Nor do these rules protect the files of a
release that is already published; `pkg` checks every package's signature.

### The release's package set

The package release holds every package of the release card, and the
packages a card installs later: the desktop and the games
([#1134](https://github.com/redox-rpi/redox-rpi/issues/1134)). From
v0.10.0 the release build gives the desktop experiments with `--pkg-only`
(`orbital`, `orbital-apps`, `cosmic-apps-source`, `desktop`, `tuxtype`,
`tuxpaint`, and `bash-sed` for bash and sed,
[#1231](https://github.com/redox-rpi/redox-rpi/issues/1231)), and from v0.11.0
Bluetooth too (`--pkg-only bluetooth`,
[#1594](https://github.com/redox-rpi/redox-rpi/issues/1594)): their
packages are built, but the card has neither them nor their files. Right
after the build, from the same build:

```
scripts/publish-pkg-repo.sh --flat --out <dir> --image upstream/redox/build/aarch64/release-netboot/harddrive.img
scripts/publish-pkg-repo.sh --flat --out <dir> --closure rpi-desktop --closure rpi-games --closure tuxtype --closure tuxpaint \
    --closure cosmic-files --closure cosmic-icons --closure hicolor-icon-theme --closure bash --closure sed \
    --closure bluetooth
```

`--image` publishes the packages installed in the image and checks that
each hash in `repo.toml` is the image's, so `pkg update` on a new card
replaces nothing ([#1135](https://github.com/redox-rpi/redox-rpi/issues/1135)).
`--closure` adds a package with everything it depends on. On the card:

```
pkg install rpi-desktop sopwith
desktop
```

Each game is one package that brings its launcher entry
(`/usr/share/ui/apps/<number>_<name>`) and installs alone
([#1265](https://github.com/redox-rpi/redox-rpi/issues/1265)):

| Package | Content | Size with its libraries |
|---|---|---|
| `sopwith` | Sopwith | 7 MB (0.2 MB, the rest is SDL2 and liborbital) |
| `tuxtype` | Tux Typing | 68 MB (22 MB, the rest is SDL 1.2, gettext, libxml2 and smaller libraries) |
| `ri-li` | Ri-li | 140 MB |
| `tuxpaint` | Tux Paint | 47 MB (17 MB, the rest is SDL 1.2, gettext and smaller libraries) |
| `rpi-games` | no files, depends on both games | 144 MB |

A new game follows the same pattern: its recipe writes the launcher entry,
and no second package or image config owns that file. Moving a file from one
package to another under the same name loses it on `pkg update`: `pkg` leaves
out a file that exists already, and the old owner's update then removes it.
Give the file a new name in its new package.

RedoxFS compresses the files, so they take less than these sizes. Free on
the release card (242 MB root, 128.5 MB free when fresh), measured in QEMU:

| Installed with `rpi-desktop` | Right after the install | After a reboot |
|---|---|---|
| `sopwith` | 93 MB | 110 MB |
| `ri-li` | 15 MB | 70 MB |
| `tuxtype` | 3 MB | 58 MB |

`pkg` keeps its downloads in `/tmp/pkg_download` on the root partition. A
reboot empties `/tmp`; `rm -rf /tmp/pkg_download` frees the space at once.
Do one of the two before the next game: after Tux Typing nothing else fits
otherwise. With the desktop, Sopwith and Ri-li together about 8 MB are free
right after the install and 66 MB without the downloads.

`pkg update` also writes all new files next to the old ones. An update that
needs more space than is free stops with "No space left on device" and
leaves the installed packages as they were. The root partition is to grow
with the card from v0.11.0
([#1252](https://github.com/redox-rpi/redox-rpi/issues/1252)).

### Bluetooth

`bluetooth` holds the UART driver and the init entries of the driver,
`bcm-hcid` and `btd`; it pulls in `bt` (the tools and the daemons) and
`bt-firmware` (the chips' firmware files). On the card:

```
pkg install bluetooth
reboot
```

The services start at the next boot. A newer version is `pkg update
bluetooth bt bt-firmware` and a reboot, with no new card
([#1594](https://github.com/redox-rpi/redox-rpi/issues/1594)); until the
reboot the running driver and daemons stay, while `bt` and the firmware
files are new already. On a network boot the root is in RAM, and only init
can start the driver (it hands its scheme to init), so a fresh `pkg install
bluetooth` there waits for a way to start services without a reboot
([#1344](https://github.com/redox-rpi/redox-rpi/issues/1344)); `pkg update`
works on an image that has Bluetooth.

### OpenSSH

`pkg install openssh` brings the OpenSSH client (`ssh`, `scp`, `sftp`,
`ssh-keygen`) and the server `sshd`, with the libraries they need (libedit,
libldns, openssl3, terminfo, zlib, zstd). The user `sshd` and
`/var/empty`, which the server's privilege separation needs, are on every
image.

The package starts the server itself, with no steps by hand
([#1365](https://github.com/redox-rpi/redox-rpi/issues/1365)):

- Right after `pkg install`, a package trigger makes the ed25519 host key
  and starts `sshd`.
- At every boot, `/usr/lib/init.d/92_sshd.service` (from the package) makes
  the key if it is missing and runs `/usr/bin/sshd -D -e` on port 22.
- On v0.10.0 and older cards, `pkg` runs no triggers. There `sshd` starts
  at the next boot.
- Only the ed25519 key is made, because RSA takes minutes on a Pi Zero.
  `ssh-keygen -A` adds the other types, and `sshd` uses every key that
  exists.
- `pkg remove openssh` keeps the host keys in `/etc/ssh`.

Root logs in with a key only (`PermitRootLogin prohibit-password`, the
OpenSSH default). Put the public key of the machine you connect from into
root's `authorized_keys`:

```
mkdir -p /home/root/.ssh
echo 'ssh-ed25519 AAAA... you@laptop' > /home/root/.ssh/authorized_keys
```

Other users with a password can log in with it.

From another machine: `ssh root@<address of the Pi>`; `scp` and `sftp`
work the same way. The login shell is Ion, so stderr is redirected with
`^>`, not `2>`.

- The host keys and `authorized_keys` live on the root partition. A
  network-boot image has its root in memory, so there they are gone
  after a reset. The `sshd` experiment keeps the keys on the SD
  card's data partition instead.
- No `chroot` on Redox: the server's pre-authentication part runs as user
  `sshd` in `/var/empty`, but sees the whole file system.

### An image you built yourself

Every build gets the experiments `pkg-hold` and `pkg-repo`
(`config/default-experiments.conf`,
[#1746](https://github.com/redox-rpi/redox-rpi/issues/1746)): our patched
`pkg`, which reads `flat` lines, and `/etc/pkg.d` lines for our
repositories, ahead of upstream's `50_redox`:

| Build | `/etc/pkg.d` | `/etc/pkg/hold` |
|---|---|---|
| `--release vX.Y.Z` | `40_redox-rpi`: the GitHub release `vX.Y.Z` and the [channel file](#the-channel-file) `vX.Y` | the names alone |
| on the build host (lab, internal) | `40_redox-rpi`: the build server's repository; `45_redox-rpi-release`: the GitHub release of the newest release tag at the commit | the names alone |
| no `REDOX_BUILD_SERVER` and no `--release` (CI, your PC) | only `50_redox`, with a note in the build log | the names alone |
| `--no-pkg-repo` | only `50_redox` | the names alone |

- "The names alone" means `base`, `base-initfs`, `bootloader`, `kernel`,
  `relibc` and `pkgutils` without a host: `pkg install` and `pkg update`
  never replace them. `pkg` compares checksums, not versions, so an image
  newer than the repository would otherwise get an older kernel or relibc.
- A build that names `--experiment pkg-repo` itself keeps the old hold list
  (`kernel <host>`): `pkg update` takes those packages from our repository.
- Images from before #1746 have only `50_redox`; `pkg install rpi-desktop`
  then says `Package PackageName("rpi-desktop") not found`. If the image has
  our `pkg`, a `flat` line by hand helps (as in
  [docs/topics/tcc.md](topics/tcc.md)); upstream's `pkg` cannot read one.

To build a card yourself, from the tag whose packages you want:

```
git checkout v0.10.0
scripts/build-image.sh --release-netboot --release v0.10.0 \
    --experiment rpi-fb --experiment desktop-via-pkg --experiment sound \
    --experiment wifi --experiment pkg-hold --experiment pkg-repo
scripts/make-sdcard.sh --direct upstream/redox/build/aarch64/release-netboot/harddrive.img \
    --card-root --root-free 1024 --out my-card.img
```

- The tag and the name after `--release` belong together: the packages of
  v0.10.0 are built for the system of v0.10.0.
- `rpi-fb` (display) and `sound` are what the desktop and the games need.
- `--root-free 1024` leaves 1 GB for packages. Without it the card has 128 MB
  free like the release card: the desktop and the games fit, but not after
  a `pkg update` in the same session, whose downloads stay until the next
  start ([#1282](https://github.com/redox-rpi/redox-rpi/issues/1282)).
- **`pkg update` replaces your own builds** with the release's packages when
  those are newer builds, also the kernel and the drivers. An older build in
  a repository is left out with a note (`has an older build ... keeping it`,
  [#1751](https://github.com/redox-rpi/redox-rpi/issues/1751)). To keep yours
  in any case, write the package's name alone into `/etc/pkg/hold`: `relibc`
  instead of `relibc github.com`. `pkg` then says `relibc is held` and
  leaves it.
- Without `--release`, `pkg-repo` names the build server of the lab
  instead and needs its address.
- With changes of your own, commit them first, and do not pass the card on
  as a redox-rpi release: its banner says `v0.10.0`.

To check the card: `cat /etc/pkg.d/40_redox-rpi` shows the `flat` line, and
`pkg search rpi` lists `rpi-desktop` and `rpi-games`. Tried in QEMU on
2026-12-20 with these commands: both packages install.

## Things to check for a port

- **Crypto:** prefer pure-Rust backends (RustCrypto, rustls with a
  pure-Rust provider). C libraries such as OpenSSL need their own recipe.
- **async:** tokio and mio on Redox are not proven in this project. Test a
  small program first.
- **Unix sockets:** support on Redox is limited. Prefer TCP on localhost,
  or one process.
- **mDNS:** port 5353 belongs to `mdnsd`. Announce services through
  `mdnsd`'s arguments instead of a second responder.
- **IPv6:** needs the `ipv6` experiment (#27).
- **GUI apps with iced: use tiny-skia, not wgpu, until
  [#664](https://github.com/redox-rpi/redox-rpi/issues/664).** Redox on
  the Pi has no GPU backend for wgpu, so an iced app that uses wgpu
  panics at start (`No wgpu backend feature that is implemented for the
  target platform`). Build iced with `default-features = false` and
  `features = ["tiny-skia", "winit", ...]`, as
  [`tools/iced-demo`](../tools/iced-demo/README.md) and COSMIC Files do.
  With both renderers compiled in, start the app with
  `ICED_BACKEND=tiny-skia`: iced then skips wgpu, and the app works (the
  default order tries wgpu first, and wgpu panics instead of failing over).
- **Files:** write data below `/scheme/data` or `/var`. `/` is in RAM
  on network-boot and direct-boot images.
