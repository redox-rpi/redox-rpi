# Your own program on a release card

For people with a Pi, a release card and a Linux PC: how to build a small
program for Redox at home and install it on the card with `pkg install`.
You need nothing from our lab.

Tested on 2026-12-20 with v0.10.0 and the small program below: built on
Ubuntu 26.04 in a fresh clone, installed on the downloaded release card in
QEMU. Not tested on a real Pi.

## Which way fits

| You want | Way |
|---|---|
| a program on a card that runs the release | **a package** (steps 1 to 5). The card stays a release card, and `pkg install rpi-desktop` and the others still work |
| the program on the card from the first boot, or changes to the system itself (kernel, drivers, relibc) | **your own image** ([below](#your-own-image)) |

Start with the package. It builds in minutes, and a new version needs no
new card.

## 1. Prepare the PC

An x86_64 Linux PC with the packages and Rust toolchains from
[build-host.md](build-host.md#x86_64-linux-debian-ubuntu-fedora-arch-).
Clone the release your card runs:

```sh
git clone --branch v0.10.0 https://github.com/redox-rpi/redox-rpi.git
cd redox-rpi
git switch -c hello
```

Use the tag of your card: Redox has no stable system call interface, so a
package belongs to one release. After an update to a new release, build
the package again from that tag.

## 2. The program and its recipe

The program is a git repository of its own, here `hello` next to the
clone: a normal Cargo project with its `Cargo.lock` committed.

```sh
cargo new ../hello
(cd ../hello && cargo generate-lockfile && git add -A && git commit -m "hello 0.1.0")
git -C ../hello rev-parse HEAD     # the commit for the recipe
```

The recipe goes into an experiment in the redox-rpi clone
([packages.md](packages.md#1-a-recipe-in-an-experiment) explains the
parts, also for a program that starts at boot):

`patches/experiments/hello/config.toml`:

```toml
[packages]
hello = "source"
```

`patches/experiments/hello/recipes/other/hello/recipe.toml`:

```toml
[source]
git = "file:///home/you/hello"
rev = "<the full commit hash>"

[build]
template = "custom"
dependencies = ["relibc"]
script = """
COOKBOOK_CARGO_PATH=. cookbook_cargo
"""
```

`git` can be any address `git clone` takes. Commit both files: the build
stops when `patches/` has changes that are not committed.

```sh
git add patches/experiments/hello
git commit -m "hello: recipe"
```

## 3. Build only this package

```sh
scripts/build-image.sh --no-test-experiments --experiment hello r.hello
```

`r.hello` builds the package `hello` and what it needs, and no image. The
first run fetches the toolchain and the sources: 3 to 7 minutes on our
12-core build host. The clone then takes about 7 GB. Later runs take about 10 seconds. Lines like
`recipes/core/kernel: not built, its patches in the manifest are not in
this image` are expected here.

`--no-test-experiments` is needed: step 4 refuses packages from a build
with our test experiments.

## 4. Your own package repository

Once, the two tools and a signing key of your own:

```sh
cargo install --locked --root build/tools pkgar --version 0.2.4 --features cli
cargo install --locked --root build/tools pkgar-keys --version 0.2.4 --features cli
mkdir -p ../pkg-key
build/tools/bin/pkgar-keys gen --plaintext \
    --skey ../pkg-key/id_ed25519.toml --pkey ../pkg-key/id_ed25519.pub.toml
```

Keep `id_ed25519.toml` private. Then, after every build:

```sh
scripts/publish-pkg-repo.sh --flat --out ../my-repo --key-dir ../pkg-key hello
```

`../my-repo` now has `hello.pkgar`, `hello.toml`, the index `repo.toml`
and your public key. Packages from earlier runs stay in it. Serve the
folder over plain HTTP, for example:

```sh
python3 -m http.server 8000 --directory ../my-repo
```

`pkg` takes the public key from the same address, so use this in a network
you trust.

## 5. On the card

As root, with the address of your PC instead of `192.0.2.10`:

```sh
echo 'flat http://192.0.2.10:8000' > /etc/pkg.d/30_home
pkg install hello
hello
```

`pkg` lists what it will install and asks; Enter means yes.

- `flat` is needed: it means that all files are directly in that folder.
- The card has `40_redox-rpi` (our packages) and `50_redox` (Redox's own).
  `pkg` reads the files in name order and takes a package from the first
  repository that has it. With `30_home` yours comes first, so do not give
  your package the name of an existing one, unless you want to replace it.
- One line per address: of two repositories on the same host, only the
  first counts, also with another port.

A new version: commit it in the program's repository, put the new commit
hash into `rev`, commit the recipe, and repeat the build and
`publish-pkg-repo.sh`. Then on the card:

```sh
pkg update hello      # or pkg update, for all packages
```

`pkg` compares checksums, not version numbers. While your PC is off,
`pkg update` prints `skipping repository ...` and goes on with the others.

Remove it again:

```sh
pkg remove hello
rm /etc/pkg.d/30_home
```

## Your own image

Build it as in
[An image you built yourself](packages.md#an-image-you-built-yourself), and
add your experiment at the end of the experiments:

```sh
scripts/build-image.sh --release-netboot --release v0.10.0 \
    --experiment rpi-fb --experiment desktop-via-pkg --experiment sound \
    --experiment wifi --experiment pkg-hold --experiment pkg-repo \
    --experiment hello
```

Then make the card with `scripts/make-sdcard.sh`, as shown there. In QEMU
`hello` is on this card, and `pkg install rpi-desktop` and `desktop` work.

- `pkg-repo` needs `pkg-hold` before it. The build stops if it is missing.
- `--release` also leaves out our test experiments, sends no log to a log
  server, and keeps the US keyboard layout. For another layout give
  `make-sdcard.sh` the option `--keymap`, for example `--keymap de`.
- `pkg update` offers to replace your own kernel, drivers and relibc with
  the released ones. The section linked above says how to keep yours.

### What the errors of `pkg install rpi-desktop` mean

| Message | Reason |
|---|---|
| `Package ... not found` | no repository in `/etc/pkg.d` has the package; on a plain build only Redox's own is there. Or the address of our release is there without `flat` |
| `http: invalid uri character` | the line starts with `flat`, but `pkg` is the upstream one, without our patch |
| `Failed parsing package: TOML parse error` | the server answered with a web page. The address of the release page (`.../releases/tag/v0.10.0`) does this; the packages are at `.../releases/download/v0.10.0` |

On a plain build no line in `/etc/pkg.d` helps. Build the image with the
command above.
