# Build host

## What works where

| Task | macOS (Apple Silicon) | x86_64 Linux |
|---|---|---|
| Build the kernel (`aarch64`) | yes, see below | yes |
| Replace files in an image (`tools/redoxfs-file`) | yes | yes |
| Mount a card image (`scripts/mount-image.sh`, FUSE) | with macFUSE, untested | yes |
| Run QEMU `raspi3b` / `virt` | yes | yes |
| Full image build (`make all`) | only via Podman (Linux VM), slow | **recommended** |
| Flash SD cards, serial console | yes | yes |

Redox is developed and tested on x86_64 Linux, and its prebuilt cross
toolchains target that host. Use it for full image builds.

## Look into or add files to a card image

To look into a card image, or to add or change files without building it
again, mount its RedoxFS, as `make mount` does in the upstream Redox build:

```sh
scripts/mount-image.sh build/sdcard-direct.img           # read-only, on build/mount
scripts/mount-image.sh --unmount

scripts/mount-image.sh build/sdcard-direct.img --write   # changes go into the image
cp my-program build/mount/usr/bin/
scripts/mount-image.sh --unmount                         # before writing the card
```

Without `--write` the script mounts a temporary copy of the partition, so
the image stays byte for byte the same; changes in such a mount are
dropped at `--unmount` (#1239). `redoxfs` writes to whatever it mounts,
even when nothing is changed, so a read-write mount of a release image
breaks its `SHA256SUMS`.

`make mount` and `make unmount` in the top folder do the same
(`IMAGE=`, `PART=`, `MOUNT_DIR=`, `WRITE=1` for `--write`). With no image the script takes the
most recent one from `scripts/make-sdcard.sh` or `scripts/build-image.sh`.
It mounts the first RedoxFS partition: the root filesystem of a
`--card-root` or `--local` card and of `harddrive.img`, the data partition
of a network-boot or `--direct` card. `--part 3` mounts the data partition
of a `--card-root` card that has one.

- After `--write`, unmount before the image is written to a card or used
  again: `--unmount` waits until `redoxfs` has written everything.
- New files belong to root (uid 0). For the Redox user, `chown 1000:1000`.
- It needs the `redoxfs` of the fstools, built by an image build in the
  same clone (else set `REDOXFS`), and FUSE.
- For a single file without FUSE, `tools/redoxfs-file` reads or replaces
  files in a GPT image.
- `scripts/test-mount-image.sh` is the round trip that CI runs.
- `scripts/test-redoxfs-overwrite.py` writes, shortens and overwrites files
  on a RedoxFS through FUSE and compares them with what they must hold
  (#1275, #197). CI runs it with our patches; run it after a change in
  `patches/redoxfs/`.

## What the project needs from a build server

Network boot and the image downloads need a build server on the same LAN
as the Pi. How it is set up is up to whoever runs it; the project only
relies on these services and paths. Setup steps for your own server are in
[netboot.md](netboot.md).

| Service | What for |
|---|---|
| TFTP (UDP 69), root `/srv/tftp` | Pi firmware network boot, U-Boot's `netboot.scr`, image fallback |
| Proxy DHCP | only for Pis that boot from the network with no SD card |
| HTTP on port 8080, same root | see below |
| Serial console reader | Pi tests read the Pi's serial log |

### What the HTTP server serves

| Path | Content | Read by |
|---|---|---|
| `/` | `harddrive.img.gz`, `bootloader-live.efi`, `netboot.scr` | U-Boot's `wget` (falls back to TFTP) |
| `/index.html` | start page: package repositories and the newest cards | people |
| `/stable/` | the promoted stable network-boot image | the nightly |
| `/sdcard/` | SD card images, `.sha256`, manifests, `index.json` | SwiftFlash, browsers, Raspberry Pi Imager |
| `/visit/` | images for person tests, `index.html` | people |
| `/pkg/` | our package repository | `pkg` on the Pi |

`scripts/web-index.py` writes the start page; `publish-pkg-repo.sh` and
`publish-sdcard.sh` run it after each publish, and `scripts/web-index.py page`
does it by hand. Describe a new standing repository once when you publish it,
with `--title`, `--purpose`, `--purpose-de` and `--boards`; without a purpose
it is listed as a test repository.

Port 8080 and the paths must stay as they are: U-Boot on cards already in
use has them built in.

What the server has to do:
- plain HTTP, no redirect to HTTPS (U-Boot and `pkg` follow no redirects
  and cannot do TLS)
- a `Content-Length` and no chunked or compressed replies: U-Boot's lwIP
  `wget` needs the length and cannot decode chunks; `.gz` and `.pkgar`
  files go out byte for byte, without `Content-Encoding`
- range requests (resume a broken download), `ETag` or `Last-Modified`,
  IPv4 and IPv6, directory listings for people
- read-only access to the served directory

Discussion of the server: [#436](https://github.com/redox-rpi/redox-rpi/issues/436).

### Test repositories

A package repository for one test goes to `/pkg/test/<name>`, a short word
plus the issue or test number (#1810):

```sh
scripts/publish-pkg-repo.sh --flat --out /srv/tftp/pkg/test/ns1230 <package>...
scripts/build-image.sh --experiment pkg-hold --experiment pkg-repo --pkg-repo test/ns1230
```

Name the repository, or the test card's family, in the test row or in the
pull request. What nobody names is listed by the [clean-up](#nightly-clean-up)
after 7 days and goes once removing is switched on.

## x86_64 Linux (Debian, Ubuntu, Fedora, Arch, …)

Follow the official script; it installs the packages and Rust toolchains:

```sh
curl -sf https://gitlab.redox-os.org/redox-os/redox/raw/master/native_bootstrap.sh -o native_bootstrap.sh
bash -e native_bootstrap.sh
```

Then build for the Pi 3:

```sh
cd redox
make all ARCH=aarch64 BOARD=raspi3bp CONFIG_NAME=minimal
make qemu ARCH=aarch64 BOARD=raspi3bp CONFIG_NAME=minimal
```

Notes:

- Plan for 50+ GB of free disk space and a few hours for the first build.
- `scripts/build-image.sh` takes Redox's prebuilt toolchain (gcc, rust, clang)
  from a toolchain cache, not from static.redox-os.org: Redox replaces those
  archives in place, and a new set broke fresh clones (#1624). The archives
  and their sha256 are in `config/toolchain.lock`; the cache is
  `$REDOX_TOOLCHAIN_CACHE` (default `~/redox/cache/toolchain`), with the
  files in `x86_64-unknown-linux-gnu/aarch64-unknown-redox/`. A new build host
  needs a copy of that folder.
- An x86_64 VM on x86 hardware or a cloud VM works as well.

## Shared build clones

A clone with its build output takes about 10 GB, so the sessions on a build
host share a few full clones instead of keeping one each: `build/1`,
`build/2`, … under the root (default `~/redox`; `--root` or
`REDOX_BUILD_ROOT` changes it). `scripts/build-clone.py` records who uses
which one (#1796):

```sh
cd "$(scripts/build-clone.py take kernel --for '#123')"   # holder: one word, your area
git fetch && git switch --detach origin/my-branch
scripts/build-image.sh --sdcard
scripts/build-clone.py release kernel
scripts/build-clone.py list          # holder, branch and state of every clone
```

- Edit in a work copy of your own (a `git worktree`), push the branch, and
  use the shared clone only to build and test it. The detached checkout
  above always is the pushed state and leaves no old branch behind.
- `take` prints the path of a free clone, one with a finished build first. It
  passes over a clone that nobody holds but where uncommitted or unpushed
  work or a running process was left, and says so. Ask whoever left it; the
  script never resets, cleans or switches anything.
- `release` is refused while there are uncommitted changes, commits on no
  remote, or running processes in the clone. `--force --clone N --reason …`
  releases a clone whose holder is gone; it is logged. Work left in it still
  keeps the clone back until somebody has dealt with it.
- A clone stays taken until it is released, also over a restart of the host.
  The records and a log are in `build/.clones/`, outside the clones.
- This is a record that everyone has to use, not a barrier: `build-image.sh`
  does not check it. Its own lock only keeps two builds in one clone apart.
- Images in the clone's `images/` and `upstream/redox/build/` are
  overwritten by the next holder's build. Copy what you need before release.

What a switch costs (SD card image, 6 cores, one run each, other light work
on the host):

| Build in a shared clone | No store | With the package store |
|---|---|---|
| First build in a fresh clone | 1099 s (filling the store) | 430 s |
| Nothing changed | 107 s | not measured |
| To a branch with one changed kernel patch / back to main | 158 s / 166 s | 170 s / 272 s |
| To a branch with one changed base patch / back to main | 246 s / 256 s | 314 s / 113 s |

So the store pays off for a fresh clone, and hardly in one that is already
built: even a build without changes cooks 29 recipes again, because their
files get new time stamps (#1802).

## Package store

On the build host, `scripts/build-image.sh` takes packages that main
already built from a package store instead of cooking them again (#985).
An image that differs from main only in its experiments' recipes and
config then builds in under a minute plus its own recipes.

- **On** when `REDOX_PKG_STORE` in lab.env names a folder (the admins set
  it, `scripts/lab-env.sh`). Without it (CI, other machines) nothing
  changes. `--no-store` turns it off for one build.
- **Filled** by the nightly build of main (`scripts/update-stable.sh`
  passes `--store-add`). Any other build can add its packages with
  `--store-add`, for example a lab clone that builds the same experiment
  recipe again and again.
- **Key:** a package is taken only when everything it is made from is the
  same: the cookbook commit, its recipe as `build-image.sh` writes it (the
  pinned `recipe.toml` and the patches it lists), a `path` source's files,
  its rule (source or binary) and the keys of its build dependencies and
  relibc. So an experiment that patches the kernel, base or relibc gets
  exactly those packages cooked again (all static programs, for relibc).
- **Log:** `pkg-store:` lines say which recipes came from the store, from
  which build, and which were left to the cookbook. The manifest's
  `[package_origins]` adds "from the package store (built in <build ID>)"
  or "built here" to every package.
- **Build key:** the packages are signed with the cookbook's local key
  (`build/id_ed25519*.toml`, not the package repository's key). The store
  keeps the key of the build that filled it, and a clone with another key
  takes it over once (its old packages are then cooked again or restored).
- **Size and cleanup:** about 650 MB for main's SD card packages. Entries
  not used for 30 days are removed at the next `--store-add`.

Measured on the build host (12 cores), SD card image with the experiment
`tcc` (one recipe of its own) on top of main:

| Build | Time |
|---|---|
| Fresh clone (no `target/`), no store | 258 s |
| Clone that built main before, no store | 72 s |
| Fresh clone, with the store | 36 s |
| With a kernel patch experiment, with the store (only the kernel cooked) | 45 s |

Earlier switches between bigger experiment sets took 7 to 11 minutes
without the store and 45 s with it (the v0.8.0 release set). Five
packages (relibc, bootloader, ion, userutils, oomtest) differ in their
hash between two builds from the same sources without the store as well:
they are not built bit for bit the same, which the store does not change.

## Kernel only, on macOS

```sh
rustup toolchain install nightly-2026-05-24 --profile minimal --component rust-src,llvm-tools
cd upstream/kernel   # clone of gitlab.redox-os.org/redox-os/kernel
mkdir -p build/aarch64
RUST_TARGET_PATH=$PWD/targets cargo rustc --bin kernel \
    --target targets/aarch64-unknown-kernel.json --release \
    -Z build-std=core,alloc -Zbuild-std-features=compiler-builtins-mem -Z json-target-spec \
    -- -C link-arg=-T -Clink-arg=$PWD/linkers/aarch64.ld \
       -C link-arg=-z -Clink-arg=max-page-size=0x1000 \
       --emit link=$PWD/build/aarch64/kernel.all
~/.rustup/toolchains/nightly-2026-05-24-aarch64-apple-darwin/lib/rustlib/aarch64-apple-darwin/bin/llvm-objcopy \
    --strip-debug build/aarch64/kernel.all build/aarch64/kernel
```

The toolchain version comes from the kernel's `rust-toolchain.toml`. Then
boot it with `scripts/qemu-raspi3b.sh --daily --kernel upstream/kernel/build/aarch64/kernel`.

## CI image mirror

GitHub's runners get 403 from static.redox-os.org and gitlab.redox-os.org
(#409). So the QEMU boot test in CI boots Redox's daily aarch64 server image
from our pre-release [`ci-image`](https://github.com/redox-rpi/redox-rpi/releases/tag/ci-image),
and builds U-Boot itself.

- `scripts/refresh-ci-image.py` copies the newest daily there once a week.
  It checks the copy against Redox's `SHA256SUM`, then uploads it with a
  `SHA256SUM` of its own and a `latest.txt` naming it. It keeps the last two
  copies and writes the date, source and SHA-256 into the release notes.
- `scripts/update-stable.sh` runs it on Mondays on the build host. Without
  a token it only logs that; a failure never fails the night. By hand:
  `scripts/refresh-ci-image.py [--dry-run]`.
- The workflows read `latest.txt`. While it is missing they use the copy of
  2026-11-11.
- Token: a fine-grained token for `redox-rpi/redox-rpi` only, permission
  *Contents: read and write*, in `~/.config/redox-rpi/ci-image-token`
  (mode 600) on the build host. It is separate from the nightly's token.
  Creating it is the maintainer's step.

## CI runner

Some jobs (`qemu-boot.yml`, `upstream-weekly.yml`) can run on a
self-hosted runner with the label `homenode` (only that label, so not
`self-hosted`). Until the repository variable `HOMENODE_RUNNER` is `on`,
every job runs on GitHub's runners; set it to `off` to go back, for example
while the runner is down. Pull requests from forks run on GitHub's runners
only, after a maintainer approves them, and get the label `external`
(`label-external.yml`, twice a day; it never checks out their code). Who may merge
what is in the [PMP, Merge rights](process/pmp.md#merge-rights).

What the project requires from such a runner (the admins implement it):
- **Forks never run on it.** For a pull request GitHub takes the workflow
  from the PR, so a fork can change `runs-on`; the runner itself must refuse
  any pull-request job whose head is not `redox-rpi/redox-rpi`, before the
  first step. Still read the workflow diff before approving a fork PR that
  touches `.github/`.
- **Isolated:** its own user and container, no access to the maintainer's
  files, secrets or signing key, no devices (no serial ports), no access to
  the local network or the host's own services, internet only. Limited CPU
  and RAM, so builds and Pi tests keep running.
- **Registered for this repository only**, one job at a time.

A stalled upstream server must not block the one runner: the build scripts
set `GIT_HTTP_LOW_SPEED_LIMIT=1000` and `GIT_HTTP_LOW_SPEED_TIME=120`, so a
git transfer below 1000 bytes/s for 2 minutes fails with "Operation too
slow" and the step names the URL (#1079). Set them in the environment to
change the limit.

## Nightly

`scripts/update-stable.sh` builds main every night, tests it on the Pi and
makes it the stable image if it passes (its header has the steps). The timer
is set up by the host's admin; this is what it relies on (#1805).

**Folders and lab values** come from `~/.config/redox-rpi/lab.env`
(`KEY=value` lines, full paths, read by `scripts/lab-env.sh`):

| Name | What for | Without it |
|---|---|---|
| `REDOX_LAB_LOGS` | serial console logs (`serial.log`, `serial-pi400.log`), logs of the nightly's parts | `~/redox/test/logs` |
| `REDOX_NIGHTLY_DIR` | the nightly's clones `pi-tests`, `visit`, `tcc-track` | `~/redox/build/nightly` |
| `REDOX_TOOLCHAIN_CACHE` | pinned toolchain archives | `~/redox/cache/toolchain` |
| `REDOX_PKG_STORE` | package store that the nightly fills | no store |
| `REDOX_BUILD_SERVER` | address the Pi boots and installs from | images without our package repository; needed for the Pi test |
| `REDOX_PI`, `REDOX_PI_SERIAL` | the test Pi and its serial console | a night without the Pi |
| `REDOX_PI400_SERIAL` | the Pi 400's serial console | no Pi 400 image |

On a host that still has the earlier folders (`~/redox-rpi/logs`,
`~/pi-tests-stable`, `~/rpi-project/toolchain-cache`, …) those stay the
default.

**A night without the Pi:** with `--no-pi`, or by itself when the Pi's
settings, its serial device or its serial log are missing, the script builds
main, fills the package store, runs chaos in QEMU and writes the reports. It
stages nothing, keeps the stable image, publishes no packages and opens no
issue about the Pi. The log ends with `… builds, but was NOT tested on the
Pi: <reason>`.

**What the admin sets up:**
- `lab.env` with the names above, and the GitHub token in
  `~/.config/redox-rpi/github-token` (mode 600). For the packages also the
  signing key in `~/.config/redox-rpi/pkg-key/`, for the CI image mirror
  `~/.config/redox-rpi/ci-image-token`.
- A clone of this repository for the nightly alone, in
  `~/redox/build/nightly/redox-rpi`. Nobody else works there.
  The check of the package repository needs `build/tools/bin/pkgar` in it;
  `scripts/publish-pkg-repo.sh` names the command and installs it at the
  first publish. Until then the log says that the check did not run.
- A service that runs a copy of the clone's `scripts/update-stable.sh` in a
  login shell, with `UPDATE_STABLE_ROOT` set to the clone, and appends the
  output to a file per day; and a timer for it. The script deletes the copy.
- A reader that appends each serial console to its file in
  `REDOX_LAB_LOGS`, as the only reader of the port.
- `/srv/tftp`, writable for the nightly's user, with the
  [services above](#what-the-project-needs-from-a-build-server).
- For the TCC track, in the service's environment: `VC4EMUL` (resim's
  program) and the folder of the VC4 compiler (`scripts/tcc-track.sh`).
- Only one host runs the nightly with pushing on: two would both write the
  night's records into pi-tests. Try a new host with `--no-push`.

## Nightly clean-up

`scripts/clean-build-host.py` keeps the build host tidy so sessions no
longer write delete lists by hand (#1791). It looks under two folders
of the root (default `~/redox`, change with `--root`) and at the test files of
the [web root](#clean-up-of-the-web-root), and touches nothing else:

- **`scratch/<topic>/<name>`** — removed when nothing inside it changed for
  7 days. Change is the newer of a file's mtime and ctime, so a tree copied in
  with `cp -p` or `rsync -a` (old mtime, fresh ctime) is not taken for old.
- **`work/<topic>/…`** — a git checkout or worktree is removed when the pull
  request of its branch is merged or closed **and** it holds no uncommitted
  change, no untracked file that git does not ignore, no stash, and no commit
  that is missing on GitHub. The branch's push state is judged against the
  pull request's head commit, so a squash merge (which deletes the branch and
  its remote ref) still counts as pushed. A full clone is also kept while any
  of its other local branches has an unpushed commit, or while it still has
  linked worktrees. No pull request, or any doubt: it is kept and listed.

A path always stays, whatever its age, when an open row of the pi-tests
queue names it (or names a parent or a child of it), when a running process
is at it or inside it (a process only in a parent folder, such as a login
shell in the home folder, does not count), or when it is reached through a
symlink (the script never follows a symlink out of the root). If the queue or
GitHub cannot be read, the script removes nothing and says so.

It is a **dry run by default**: it lists what it would do and changes
nothing. Removing needs `--remove`. Paths are printed relative to the root,
so the output carries no host name or home path and can be pasted into an
issue.

**Trash and how to get something back.** "Remove" moves the path to
`<root>/.trash/<date>/` with its original location kept underneath, so
`cp -a <root>/.trash/<date>/<original path> <original path>` restores it.
Trash is kept at least 3 full days (the age counts from the end of the
folder's date) and deleted on a later run. Every move and every delete is one
line — time, path, size, reason — in `<root>/.trash/clean-build-host.log`.

A clone that still has linked worktrees is never removed, so a worktree is
always trashed before its clone. After a linked worktree has been trashed, the
clone still lists it; `clean-build-host.py` runs `git worktree prune` in the
clone to drop the stale entry. To bring the worktree back, restore it from the
trash as above and run `git worktree repair <path>` in the clone.

The nightly timer is set up by the host's admin, not by this repository, and
only after the maintainer has seen a week of dry-run lists.
`scripts/test-clean-build-host.py` (run in CI) drives the script over a
throwaway root and checks every rule.

### Clean-up of the web root

The third area is the web server's folder, `$REDOX_WEB_ROOT` or `/srv/tftp`
(`--web-root`), since #1810. The script judges three kinds of entries there
and never touches anything else:

| Entry | Always kept |
|---|---|
| Test repositories: everything in `pkg/test/`, and a folder in `pkg/` with a `repo.toml` whose `repo.meta.json` has no `purpose`. A folder in `pkg/` without a `repo.toml` is only listed | none |
| Cards in `sdcard/`, each with its `.sha256`, `.manifest.toml` and `.meta.json` | release card: the last 2 versions; other families in the table of [standard-images.md](standard-images.md#our-images): the last 2 builds; a test family that an open row or pull request names: the newest build |
| `backup-…` folders of the stable images | the last 2 per board |

Everything else of these goes when all of this is true:

- No open row of the pi-tests queue names it. For a card that is the file or
  its build ID.
- No open pull request of the organisation names it, in its text, its
  comments or its reviews.
- Nothing in it changed for 7 days (`--web-days`), no link points to it and
  no process uses it.

If the queue or the pull requests cannot be read, nothing in the web root is
judged. If the trash would be inside the web root, nothing there is touched.

**Removing is a switch of its own:** `--remove` alone still only lists the web
root; `--remove --remove-web` moves the entries to the trash too, and then
writes `sdcard/index.json` and the start page again. Switching it on is the
maintainer's decision, after a week of lists. To bring something back, copy it
from the trash as above; for a card run `scripts/sdcard-index.py` afterwards.

