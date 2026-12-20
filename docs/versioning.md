# Versioning of images

Every image can be traced back to exactly what went into it: the
redox-rpi commit, the upstream commits, the patches and the experiments.

## What decides an image

| Input | Where |
|---|---|
| Upstream commits (redox build system, kernel, relibc, base, bootloader, fdt) | [`config/upstream.lock`](../config/upstream.lock) |
| Our patches | [`patches/<component>/`](../patches/) |
| Experiments, successful or not | [`patches/experiments/<name>/`](../patches/experiments/), each with a README and its result |
| Image contents | [`config/raspi3bp.toml`](../config/raspi3bp.toml) (network boot), [`config/raspi3bp-sdcard.toml`](../config/raspi3bp-sdcard.toml) (SD card) |

For relibc the same state is also a git branch: `redox-rpi` in
[redox-rpi/relibc](https://github.com/redox-rpi/relibc) is the pinned
commit (branch `upstream`) plus `patches/relibc/`, and `exp/<name>` adds a
relibc experiment. `git format-patch upstream..redox-rpi` gives the patch
files again. The patch files in this repository are what the build uses.

Packages other than the core components above come as binaries from the
Redox package server and are not pinned; the manifest records their
versions and hashes.

## Rules in `scripts/build-image.sh`

- Every source is checked out at its commit from `config/upstream.lock`.
- Experiments are only applied with `--experiment <name>`. Besides patches,
  an experiment may have a `config.toml` that adds packages or files to the
  image; the build includes it after the image's own config.
- Before building, each recipe source is compared with its commit plus
  patches. A direct edit in `upstream/redox/recipes/core/*/source` stops the
  build: turn it into a patch, or delete the source to drop it.
- A package is built or fetched again when its recipe, its patches or its
  rule (source or binary) changed since the last build in the same clone,
  for example when an experiment's recipe is no longer applied
  ([#772](https://github.com/redox-rpi/redox-rpi/issues/773)). The state is
  in `upstream/redox/.redox-rpi-package-origins.json`.
- Uncommitted changes to `patches/`, `config/`, `scripts/` or `tools/` stop
  the build too.
- `--allow-dirty` builds anyway: the build ID gets `-dirty.<hash>` and the
  differences are saved as `build/manifests/<image>-<build ID>.diff`.

## Combining experiments

Experiments are applied after the default patches, in the order of the
`--experiment` options; the base patch numbers in
[patches/README.md](../patches/README.md) say which order works. The release candidate v0.2.0 is:

```bash
scripts/build-image.sh [--sdcard] --experiment ldso-diagnostics \
    --experiment timesync --experiment sdhost-driver --experiment rtl8152
```

## Release names

- Releases are named `v0.x.y`, without `-alpha` or another suffix. From
  v0.4.0 on there is one release a week: one with at least one new feature
  raises `x` (v0.4.1 → v0.5.0), one with only fixes raises `y`
  (v0.4.0 → v0.4.1). After v0.9 comes v0.10; 1.0 is a separate decision.
  The full rule is in [release-process.md](release-process.md#numbering).
- Test candidates get `-rcN` (v0.2.0-rc2). The suffix appears only on test
  images, never on a release or its tag.
- How mature the release is, is said once in the release notes and in the
  README, for example: "Status: experimental (alpha)".
- v0.1.0-alpha keeps its name; it was the last release with the suffix.

## Build ID

```text
v0.1.0-alpha-61-g90ef0ee+xd025+o41c7-dirty.0f3e9a1b2c4d
└─ git describe ───────┘└exp┘└opt┘└─ unrecorded changes
```

- `+x` and four hex digits: a hash of the experiments, sorted, so the same
  set gives the same ID in any order. Without experiments the part is left
  out. Which experiments they are is in the manifest, in
  `EXPERIMENTS` in `/etc/redox-rpi-release`, and on the line below the build
  ID above the login prompt.
- `+o` and four hex digits: a hash of the other options that change the
  image: the keyboard layout (`--keymap`), and whether a log server and a
  build server are set. Only whether, not which address: build IDs are
  public. A build without any of them has no such part. The values are in the
  manifest. Older images do not have this part, whatever their options
  ([#1191](https://github.com/redox-rpi/redox-rpi/issues/1191)).
- `-dirty.` and a hash: only with `--allow-dirty`.

It is shown above the login prompt and in `/etc/redox-rpi-release`.

## Release name in the image

Release candidates are built with `--release <name>`, for example
`--release v0.3.0-rc2`. The release is the tested candidate's image with
only the name changed, not a new build
([release-process.md](release-process.md#release), step 3). The name appears in the image too, not
only in the file name:

- above the login prompt: `redox-rpi v0.3.0-rc2 (v0.3.0-dev-7-g1a2b3c4+x5d6e)`;
- `RELEASE="v0.3.0-rc2"` in `/etc/redox-rpi-release`, next to `BUILD_ID`;
- `release = "v0.3.0-rc2"` in both manifests.

The name is not in the build ID, so a candidate and the release made from it
have the same ID. It is in the file name of their manifests. A build
with `--release` names no log server and no build server, so a build of the
same commit without it can have another `+o` part. Only the build agent passes it
([release-process.md](release-process.md)).

## Development tags

Right after a release `vX.Y.Z` is tagged, the newest commit on `main` gets
the annotated tag `vX.(Y+1).0-dev`, for example `v0.7.0-dev` after v0.6.0:
the next release is planned with features, and no patch release is planned
(the maintainer, 2026-11-22). Only when a patch release is planned does it
get `vX.Y.(Z+1)-dev` instead, as `v0.4.1-dev` after v0.4.0 and `v0.5.1-dev`
after v0.5.0. If the plan changes, the release's candidates still show the
right name through `--release`, and a new `-dev` tag can follow (as
`v0.5.0-dev` after `v0.4.1-dev`). Like every tag, it needs the
maintainer's OK on the exact commit. The
build ID of a development build then names the release it works towards:
`v0.3.0-dev-12-g1a2b3c4` instead of `v0.2.0-12-g1a2b3c4`.

- A branch cut before the `-dev` tag keeps `v0.2.0-N` until it merges
  `main`.
- Clones need `git fetch --tags` to see the tag.
- Candidates still show their name through `--release`:
  `v0.3.0-rc2 (v0.3.0-dev-12-g…)`.
- A `-dev` tag is never released and gets no GitHub release.

Images built before 2026-10-28 have the experiment names in the ID itself,
for example `v0.1.0-alpha-28-gb5c59b2+ldso-diagnostics+sdhost-driver`. The
scripts treat both forms the same way: they find a manifest by the hash of
`harddrive.img`, not by its name.

## Manifest

The build writes the manifest twice:

- **In the image:** `/etc/redox-rpi-manifest`, with the build ID, config,
  commit, experiments, upstream commits and a hash of every applied patch.
- **Next to the image:** `build/manifests/<image>-<build ID>.toml`, with
  `-<release name>` after the build ID in a `--release` build. If that file
  belongs to another image, the new one gets `-2`, `-3` and so on: no build
  replaces the manifest of another image.
  It also has the hashes of `harddrive.img`, the kernel, `libc.so` and the
  bootloader, the GNU build ID of `libc.so` and every package with version,
  source commit and hash. `[package_origins]` says for each package whether
  it was fetched as a binary or built here, and where its recipe came from
  (upstream, upstream with our patches, an experiment, `tools/`).

`scripts/netboot.sh` puts the matching manifest into the TFTP directory as
`manifest.toml`. `scripts/make-sdcard.sh --local` writes it as
`<image>.manifest.toml`. Both find it by the hash of `harddrive.img`.

## Which build is running?

On the Pi:

```bash
cat /etc/redox-rpi-release      # build ID, experiments, release name
cat /etc/redox-rpi-manifest
sha256sum /usr/lib/libc.so
```

Compare the hash with the `[outputs]` section of the manifests in
`build/manifests/`. `libc.so` also has a GNU build ID (relibc patch `0006`).
It is a hash of the linked code, so the same code always gets the same ID.
On Linux, read it with `readelf -n libc.so`.
