#!/usr/bin/env bash
# Build a Redox image for the Raspberry Pi 3 Model B+ with this repository's
# patches.
#
# Needs an x86_64 Linux host prepared as described in docs/build-host.md.
# Sources are cloned into upstream/ on first use and pinned to the commits in
# config/upstream.lock. See docs/versioning.md for how a build is identified.
#
# Usage:
#   scripts/build-image.sh [--sdcard | --zero2w | --release-netboot]
#                          [--experiment <name>]... [--pkg-only <name>]...
#                          [--release <name>] [--no-test-experiments]
#                          [--no-pkg-repo]
#                          [--log-server <host[:port]> | --log-server off]
#                          [--keymap <name>]
#                          [--allow-dirty] [--recipes-only] [--list-recipes]
#                          [--no-store | --store-add]
#                          [make target]   (default: all)
#
#   --sdcard      the image that boots from the SD card
#                 (config/raspi3bp-sdcard.toml) instead of the network-boot
#                 image (config/raspi3bp.toml)
#   --zero2w      the smaller network-boot image for the Pi Zero 2 W
#                 (config/raspizero2w.toml)
#   --release-netboot
#                 the network-boot variant of the SD card image
#                 (config/raspi3bp-release-netboot.toml): its packages, no
#                 devshd; for automated rows on a release (T-SEC-1, T-SEC-2)
#   --experiment  also apply patches/experiments/<name>/ (repeatable): its
#                 patches (recipes/<category>/<recipe>/*.patch for recipes
#                 outside core), its config.toml (packages, files) if it has
#                 one, and its recipes/<path>/recipe.toml (at any depth),
#                 which replace the upstream recipes/<path>/recipe.toml
#   --pkg-only    like --experiment (patches, recipes, needs), but its
#                 config.toml does not go into the image: its packages are
#                 only built into the local repository, for
#                 scripts/publish-pkg-repo.sh, and its files are left out.
#                 For packages a card installs later with pkg (#1134). Shown
#                 as <name>(pkg) in the experiment list
#   --pkg-repo    with pkg-repo: the image names the flat repository
#                 <build server>:8080/pkg/<name> instead of /pkg, for a card
#                 family with a repository of its own (pi400-min, Pi test
#                 1353). Not with --release, which names the GitHub release
#   --release     name of a release or release candidate (v0.3.0-rc2): shown
#                 above the login prompt, as RELEASE in /etc/redox-rpi-release
#                 and as release in the manifest (docs/release-process.md);
#                 leaves out the test experiments and refuses an experiment
#                 marked test-only
#   --log-server  send the system log to this syslog server (logsink,
#                 docs/logs.md): the image gets logsink and /etc/logsink.conf.
#                 Default for every build but --release: REDOX_LOG_SERVER,
#                 else REDOX_BUILD_SERVER, from the build host's lab.env
#                 (scripts/lab-env.sh); none without lab.env (CI). "off": none.
#                 A --release build never names a log server (#842)
#   --keymap      keyboard layout of the image (#1089): /etc/keymap with this
#                 name (de for German; inputd --keymaps lists them), which the
#                 unit 05_keymap applies at boot. Default: no file, the layout
#                 is US. Internal images (lab, test, homenode, visit) pass
#                 --keymap de; a --release build refuses it, release images
#                 are US. KEYMAP= in cmdline.txt still wins over the file
#   --no-test-experiments
#                 leave out the experiments in config/test-experiments.conf,
#                 which every other build gets (diagnostics such as
#                 netstack-watch); for benchmark rows and A/B comparisons
#   --no-pkg-repo leave out the default experiment pkg-repo
#                 (config/default-experiments.conf): /etc/pkg.d then names
#                 only upstream's repository. Without --release, pkg-repo
#                 needs REDOX_BUILD_SERVER (lab.env); a build without it
#                 (CI, a PC outside the lab) leaves pkg-repo out by itself
#   --allow-dirty build even with uncommitted changes to patches/, config/,
#                 scripts/ or tools/, or with recipe sources that differ from
#                 their pinned commit plus patches; the differences are saved
#                 next to the manifest and the build ID gets "-dirty"
#   --recipes-only
#                 pin the recipes and add the patches as a build does, print
#                 the pinned recipes and stop: no cooking, no image. CI runs
#                 it, since the QEMU boot test builds only the kernel (#394)
#   --list-recipes
#                 print the same recipe list as --recipes-only but without
#                 touching the Redox tree (no pinning, patching or core-recipe
#                 check): a read-only overlay. CI uses it to expand every
#                 experiment cheaply (#1421); --recipes-only stays the
#                 reference and scripts/test-recipes-list.sh checks the two
#                 give the same list for the default and each experiment
#   --no-store    do not use the package store (below), as without one
#   --store-add   also save this build's packages in the package store; the
#                 nightly build of main does this (scripts/update-stable.sh)
#
# Package store (#985): when REDOX_PKG_STORE names a folder (lab.env on the
# build host, scripts/lab-env.sh), every recipe whose inputs match a package
# in the store is taken from there instead of being cooked again, and only
# the rest is cooked (scripts/pkg-store.py). The log says which, and the
# manifest's [package_origins] records it per package. Without
# REDOX_PKG_STORE (CI, other machines) nothing changes.
#
# Result: upstream/redox/build/aarch64/minimal/harddrive.img (network boot) or
#         upstream/redox/build/aarch64/sdcard/harddrive.img (--sdcard),
#         upstream/redox/build/aarch64/zero2w/harddrive.img (--zero2w),
#         upstream/redox/build/aarch64/release-netboot/harddrive.img
#         (--release-netboot),
#         and its manifest in build/manifests/

set -euo pipefail

# A stalled upstream git server must not hang the run (#1079): git over
# HTTPS gives up after 120 s below 1000 bytes/s. Exported, so every git
# below (the cookbook's fetches too) gets it.
export GIT_HTTP_LOW_SPEED_LIMIT="${GIT_HTTP_LOW_SPEED_LIMIT:-1000}"
export GIT_HTTP_LOW_SPEED_TIME="${GIT_HTTP_LOW_SPEED_TIME:-120}"
# recipes/**/recipe.toml: experiment recipes at any depth (wip/dev/lang/tcc).
shopt -s globstar

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
UPSTREAM="$ROOT/upstream"
REDOX="$UPSTREAM/redox"
FDT="$UPSTREAM/fdt-crate"
RSCHEME="$UPSTREAM/redox-scheme-crate"
KERNEL_RECIPE="$REDOX/recipes/core/kernel"
LOCK="$ROOT/config/upstream.lock"
MANIFESTS="$ROOT/build/manifests"
. "$ROOT/scripts/build-id.sh"

CONFIG_NAME=minimal
CONFIG="$ROOT/config/raspi3bp.toml"
experiments=()
pkg_only=()
allow_dirty=0
release=""
pkg_repo_name=""
log_server="${LOG_SERVER:-}"
log_server_set=0
[ -z "${LOG_SERVER+x}" ] || log_server_set=1
keymap=""
test_experiments=1
default_pkg_repo=1
recipes_only=0
list_recipes=0
use_store=1
store_add=0
while [ $# -gt 0 ]; do
    case "$1" in
        --sdcard)
            CONFIG_NAME=sdcard
            CONFIG="$ROOT/config/raspi3bp-sdcard.toml"
            shift ;;
        --zero2w)
            CONFIG_NAME=zero2w
            CONFIG="$ROOT/config/raspizero2w.toml"
            shift ;;
        --release-netboot)
            CONFIG_NAME=release-netboot
            CONFIG="$ROOT/config/raspi3bp-release-netboot.toml"
            shift ;;
        --experiment)
            [ -d "$ROOT/patches/experiments/$2" ] || { echo "no patches/experiments/$2" >&2; exit 1; }
            experiments+=("$2")
            shift 2 ;;
        --pkg-only)
            [ -d "$ROOT/patches/experiments/$2" ] || { echo "no patches/experiments/$2" >&2; exit 1; }
            experiments+=("$2")
            pkg_only+=("$2")
            shift 2 ;;
        --pkg-repo)
            [[ "${2:-}" =~ ^[A-Za-z0-9][A-Za-z0-9._-]*$ ]] || { echo "--pkg-repo needs the name of a repository under /pkg, like pi400-min" >&2; exit 1; }
            pkg_repo_name="$2"
            shift 2 ;;
        --release)
            [[ "${2:-}" =~ ^v[0-9]+\.[0-9]+\.[0-9]+(-rc[0-9]+)?$ ]] || { echo "--release needs a name like v0.3.0 or v0.3.0-rc2" >&2; exit 1; }
            release="$2"
            shift 2 ;;
        --log-server) log_server="${2:-}"; log_server_set=1; shift 2 ;;
        --keymap)
            [[ "${2:-}" =~ ^[a-z][a-z0-9_-]*$ ]] || { echo "--keymap needs a layout name like de" >&2; exit 1; }
            keymap="$2"
            shift 2 ;;
        --no-test-experiments) test_experiments=0; shift ;;
        --no-pkg-repo) default_pkg_repo=0; shift ;;
        --allow-dirty) allow_dirty=1; shift ;;
        --recipes-only) recipes_only=1; shift ;;
        --list-recipes) recipes_only=1; list_recipes=1; shift ;;
        --no-store) use_store=0; shift ;;
        --store-add) store_add=1; shift ;;
        -*) echo "unknown argument: $1" >&2; exit 1 ;;
        *) break ;;
    esac
done
# Release images never name a log server (#842, docs/logs.md).
if [ -n "$release" ] && [ "$log_server_set" = 1 ] && [ -n "$log_server" ] && [ "$log_server" != off ]; then
    echo "--release builds never name a log server (#842)" >&2
    exit 1
fi
# Release images are US: no /etc/keymap (#36, #1089).
if [ -n "$release" ] && [ -n "$keymap" ]; then
    echo "--release builds have no --keymap: release images are US (#1089)" >&2
    exit 1
fi

has_experiment() {
    local exp
    for exp in "${experiments[@]}"; do [ "$exp" = "$1" ] && return 0; done
    return 1
}

is_pkg_only() {
    local exp
    for exp in "${pkg_only[@]}"; do [ "$exp" = "$1" ] && return 0; done
    return 1
}

# An experiment's conflicts file names experiments its patches do not apply
# on top of.
conflict_of() {
    local c
    [ -f "$ROOT/patches/experiments/$1/conflicts" ] || return 1
    for c in $(cat "$ROOT/patches/experiments/$1/conflicts"); do
        has_experiment "$c" && { echo "$c"; return 0; }
    done
    return 1
}

# Default experiments (config/default-experiments.conf, #1746): every image
# gets them, releases included, before the chosen experiments (others need
# them). pkg-hold and pkg-repo: /etc/pkg.d names our package repository, so
# `pkg install tcc` works on every image without a line by hand. pkg-repo
# names the GitHub release on --release and the build server otherwise; a
# build without REDOX_BUILD_SERVER (CI, a PC outside the lab) leaves it out
# with a note instead of failing, and --no-pkg-repo leaves it out on purpose.
defaults=()
pkg_repo_by_default=0
while read -r exp _; do
    case "$exp" in ''|'#'*) continue ;; esac
    [ -d "$ROOT/patches/experiments/$exp" ] || { echo "config/default-experiments.conf: no patches/experiments/$exp" >&2; exit 1; }
    has_experiment "$exp" && continue
    if [ "$exp" = pkg-repo ] && [ -z "$release" ]; then
        [ "$default_pkg_repo" = 1 ] || continue
        if [ -z "$(. "$ROOT/scripts/lab-env.sh"; echo "${REDOX_BUILD_SERVER:-}")" ]; then
            echo "note: no REDOX_BUILD_SERVER (lab.env): pkg-repo left out, /etc/pkg.d names only upstream's repository" >&2
            continue
        fi
    fi
    if c="$(conflict_of "$exp")"; then
        echo "default experiment $exp left out: it conflicts with $c" >&2
        continue
    fi
    defaults+=("$exp")
    [ "$exp" != pkg-repo ] || pkg_repo_by_default=1
done < "$ROOT/config/default-experiments.conf"
experiments=("${defaults[@]}" "${experiments[@]}")

# Test experiments: diagnostics every image gets, after the chosen
# experiments, except releases and --no-test-experiments. One that conflicts
# with a chosen experiment is left out.
if [ -z "$release" ] && [ "$test_experiments" = 1 ]; then
    while read -r exp _; do
        case "$exp" in ''|'#'*) continue ;; esac
        [ -d "$ROOT/patches/experiments/$exp" ] || { echo "config/test-experiments.conf: no patches/experiments/$exp" >&2; exit 1; }
        has_experiment "$exp" && continue
        if c="$(conflict_of "$exp")"; then
            echo "test experiment $exp left out: it conflicts with $c" >&2
            continue
        fi
        # One that a chosen experiment needs goes right before it (netdiag
        # needs netstack-watch), the others at the end.
        placed=0
        for i in "${!experiments[@]}"; do
            if grep -qx "$exp" "$ROOT/patches/experiments/${experiments[$i]}/needs" 2>/dev/null; then
                experiments=("${experiments[@]:0:$i}" "$exp" "${experiments[@]:$i}")
                placed=1
                break
            fi
        done
        [ "$placed" = 1 ] || experiments+=("$exp")
    done < "$ROOT/config/test-experiments.conf"
fi
# An experiment's needs file lists the experiments it applies on top of, in
# build order (#1018; docs/experiments.md). They must be given, and before it.
for i in "${!experiments[@]}"; do
    exp="${experiments[$i]}"
    [ -f "$ROOT/patches/experiments/$exp/needs" ] || continue
    for dep in $(sed 's/#.*//' "$ROOT/patches/experiments/$exp/needs"); do
        found=""
        for j in "${!experiments[@]}"; do
            [ "${experiments[$j]}" = "$dep" ] && found="$j"
        done
        if [ -z "$found" ]; then
            echo "experiment $exp needs $dep: add --experiment $dep before --experiment $exp (patches/experiments/$exp/needs: $(sed 's/#.*//' "$ROOT/patches/experiments/$exp/needs" | xargs))" >&2
            exit 1
        fi
        if [ "$found" -gt "$i" ]; then
            echo "experiment $exp needs $dep first: give --experiment $dep before --experiment $exp" >&2
            exit 1
        fi
    done
done
for exp in "${experiments[@]}"; do
    if c="$(conflict_of "$exp")"; then
        echo "experiments $exp and $c do not go together" >&2
        exit 1
    fi
    # A test-only experiment (its directory has a test-only file) never goes
    # into a release.
    if [ -n "$release" ] && [ -f "$ROOT/patches/experiments/$exp/test-only" ]; then
        echo "--release with test-only experiment $exp" >&2
        exit 1
    fi
done

image_name=netboot
[ "$CONFIG_NAME" = minimal ] || image_name="$CONFIG_NAME"

# One build at a time: builds share upstream/ and build/ (docs/testing.md).
# Under scripts/with-build-lock.sh the caller already holds the lock.
if [ -z "${REDOX_RPI_BUILD_LOCK:-}" ]; then
    mkdir -p "$ROOT/build"
    exec 9> "$ROOT/build/.build-image.lock"
    if ! flock -n 9; then
        echo "another build is running in $ROOT, waiting for it" >&2
        flock 9
    fi
    export REDOX_RPI_BUILD_LOCK=1
fi

# Commit of an upstream source from config/upstream.lock.
pin() {
    local rev
    rev="$(awk -v name="$1" '$1 == name { print $2 }' "$LOCK")"
    [ -n "$rev" ] || { echo "$1 missing in $LOCK" >&2; exit 1; }
    echo "$rev"
}

# Patches for a component, in the order they are applied: ours, then those of
# each selected experiment.
patch_files() {
    local name="$1" exp patch
    for patch in "$ROOT/patches/$name"/*.patch; do
        [ -e "$patch" ] && echo "$patch"
    done
    for exp in "${experiments[@]}"; do
        for patch in "$ROOT/patches/experiments/$exp/$name"/*.patch; do
            [ -e "$patch" ] && echo "$patch"
        done
    done
    return 0
}

# File name a patch gets in the recipe directory; experiment patches are
# prefixed so they cannot collide with ours.
recipe_patch_name() {
    case "$1" in
        "$ROOT/patches/experiments/"*)
            local rel="${1#"$ROOT/patches/experiments/"}"
            echo "exp-${rel%%/*}-$(basename "$1")" ;;
        *) basename "$1" ;;
    esac
}

dirty=0
dirty_names=()
drift_report="$(mktemp)"
trap 'rm -f "$drift_report"' EXIT

# Compare a source checkout with its commit plus patches. Lock files and the
# .cargo directory are left out: cargo and the kernel recipe write them. So
# are the *.orig and *.rej files patch(1) leaves when the cookbook applies a
# patch with an offset or fuzz (kernel 0012 after 0008): they made every
# second build fail.
check_drift() {
    local label="$1" src="$2"
    shift 2
    [ -d "$src/.git" ] || return 0
    local diff
    diff="$(
        export GIT_INDEX_FILE
        GIT_INDEX_FILE="$(mktemp)"
        trap 'rm -f "$GIT_INDEX_FILE"' EXIT
        git -C "$src" read-tree HEAD
        if [ $# -gt 0 ] && ! git -C "$src" apply --cached "$@" 2>/dev/null; then
            echo "patches do not apply to the checkout"
            exit 0
        fi
        expected="$(git -C "$src" write-tree)"
        git -C "$src" read-tree HEAD
        git -C "$src" add -A .
        actual="$(git -C "$src" write-tree)"
        git -C "$src" diff "$expected" "$actual" -- . ':!Cargo.lock' ':!.cargo' \
            ':(glob,exclude)**/*.orig' ':(glob,exclude)**/*.rej'
    )"
    if [ -n "$diff" ]; then
        echo "$label: source differs from its commit plus patches" >&2
        { echo "### $label ($src)"; echo "$diff"; } >> "$drift_report"
        dirty_names+=("$src")
        dirty=1
    fi
}

mkdir -p "$UPSTREAM"

# The build system and recipe collection, at the pinned commit.
redox_rev="$(pin redox)"
if [ ! -d "$REDOX" ]; then
    git clone -q --depth 1 https://gitlab.redox-os.org/redox-os/redox.git "$REDOX" || {
        echo "cloning redox from gitlab.redox-os.org failed or stalled (#1079)" >&2
        rm -rf "$REDOX"
        exit 1
    }
fi
if [ "$(git -C "$REDOX" rev-parse HEAD)" != "$redox_rev" ]; then
    git -C "$REDOX" checkout -q -- recipes/core
    # Experiments also change recipe.toml files outside recipes/core: they
    # patch an upstream recipe (recipe_dirs, listed in .redox-rpi-recipes) or
    # replace one with their own (e.g. tests/relibc-tests-bins). Both are put
    # back only later, after this pin checkout, which would otherwise stop on
    # them ("local changes would be overwritten by checkout") on the first
    # build in a clone after a pin change (#1597). Put every recipe.toml an
    # earlier build changed back first; a recipe's source and target are not
    # tracked, so this never touches them.
    git -C "$REDOX" diff --name-only -z | while IFS= read -r -d '' f; do
        case "$f" in */recipe.toml | recipe.toml) git -C "$REDOX" checkout -q -- "$f" ;; esac
    done
    git -C "$REDOX" fetch -q --depth 1 origin "$redox_rev" || {
        echo "fetching redox $redox_rev from gitlab.redox-os.org failed or stalled (#1079)" >&2
        exit 1
    }
    git -C "$REDOX" checkout -q "$redox_rev"
fi

# A crate pinned in upstream.lock (fdt, redox-scheme), fetched shallow and
# patched with patches/<name>/*.patch. Unlike a cookbook recipe it has no cook
# step that re-materialises it, so this does: the crate is removed and cloned
# and patched again from scratch whenever it is absent, not at the pinned
# commit, or its patch set changed since the last build (a stamp beside the
# dir, like prepare_recipe's). So a source an interrupted run or a patch-set
# change left half-patched is rebuilt, not failed on by check_drift every later
# build (#1235 covered only cookbook recipes, which self-heal through
# reset_source/the recipe stamp; a pinned crate has neither, which left the
# stable nightly stuck on redox-scheme). Never reset or cleaned in place
# (#1235): removed and cloned again. If our patches do not apply to a fresh
# checkout the dir is removed again, so a bad patch set stops the build without
# leaving a half-patched source behind.
prepare_pinned_crate() {
    local name="$1" dir="$2" url="$3"
    local rev stamp sum patch
    rev="$(pin "$name")"
    local -a patches
    mapfile -t patches < <(patch_files "$name")
    stamp="$dir.patches"
    sum="$(for patch in "${patches[@]}"; do basename "$patch"; cat "$patch"; done | sha256sum | cut -d' ' -f1)"
    if [ -d "$dir" ] && { [ "$(git -C "$dir" rev-parse HEAD 2>/dev/null)" != "$rev" ] ||
                          [ "$(cat "$stamp" 2>/dev/null)" != "$sum" ]; }; then
        rm -rf "$dir" "$stamp"
    fi
    if [ ! -d "$dir" ]; then
        git init -q "$dir"
        git -C "$dir" fetch -q --depth 1 "$url" "$rev" || {
            echo "fetching $name $rev from $url failed or stalled (#1079)" >&2
            rm -rf "$dir"; exit 1
        }
        git -C "$dir" checkout -q FETCH_HEAD
        if [ "${#patches[@]}" -gt 0 ] && ! git -C "$dir" apply "${patches[@]}"; then
            echo "$name: our patches do not apply to $rev; not leaving a half-patched source (#1235)" >&2
            rm -rf "$dir"; exit 1
        fi
        echo "$sum" > "$stamp"
    fi
    [ "$(git -C "$dir" rev-parse HEAD)" = "$rev" ] || {
        echo "$dir is not at $rev from $LOCK: remove it to clone it again" >&2
        exit 1
    }
    check_drift "$name" "$dir" "${patches[@]}"
}

prepare_pinned_crate fdt "$FDT" https://github.com/repnop/fdt.git

# The redox-scheme crate, the library most schemes are built on, with our
# patches (patches/redox-scheme, #1457): pinned like fdt, and used by the
# recipes in SCHEME_CRATE_USERS (below) through [patch.crates-io].
prepare_pinned_crate redox-scheme "$RSCHEME" https://gitlab.redox-os.org/redox-os/redox-scheme.git

# A recipe whose target/ is gone (removed by hand, by `repo clean-target` or
# `make c.<name>`) has no source_info.toml: cook then resets its source with
# `git reset --hard` and applies the patches again. That keeps untracked
# files, so a file one of our patches created is still there and the patch
# fails with "file already exists" (#447). Remove such a source here; cook
# clones it again at the pinned commit and patches it, so there is nothing
# to compare. Not reset to its commit: a cook that takes the source as it
# is (the cookbook does when it does not check the source) then built an
# unpatched source, and a recipe that shares it (wifi's `same_as` base) did
# not find the files our patches add (#1235).
# Returns 1 when it removed the source, 0 when cook keeps the source as it is.
reset_source() {
    local recipe="$1"
    [ -d "$recipe/source/.git" ] || return 0
    [ -f "$recipe/target/aarch64-unknown-redox/source_info.toml" ] && return 0
    rm -rf "$recipe/source"
    return 1
}

# A recipe with a tarball source (a `tar =` line in [source]) keeps its
# download as source.tar and its unpacked tree as source/. Cook fetches and
# checks the tarball only when source.tar is missing: it does not notice when a
# pin bump gave the recipe a different tar URL or blake3, so an earlier build's
# tarball stays and the new recipe's patches fail against the wrong version
# (gettext 0.22.5 vs 1.0 after the v0.11.0 bump, #1610). Record the tarball the
# recipe asks for next to it; when it changes, drop the stale download, tree,
# build and package so cook fetches and checks it again. The first build in a
# clone only records it: a clone left with a stale tarball from before this
# change is cleared by hand once (as the v0.11.0 clones were), and every later
# bump is caught here. Git sources are left to cook, which checks out the
# pinned rev on an existing clone; a recipe with no source.tar is skipped.
refetch_changed_tarball_sources() {
    local t recipe toml name spec stamp old
    while IFS= read -r -d '' t; do
        recipe="$(dirname "$t")"
        toml="$recipe/recipe.toml"
        [ -f "$toml" ] || continue
        spec="$(awk '/^\[source\]/ { s = 1; next } /^\[/ { s = 0 }
                     s && /^(tar|blake3)[[:space:]]*=/ { print }' "$toml")"
        [ -n "$spec" ] || continue
        stamp="$recipe/.redox-rpi-source"
        old="$(cat "$stamp" 2>/dev/null || true)"
        if [ -n "$old" ] && [ "$old" != "$spec" ]; then
            name="$(basename "$recipe")"
            echo "recipes/${recipe#"$REDOX"/recipes/}: the recipe asks for a different tarball; dropping the stale download, tree and package so cook fetches it again (#1610)" >&2
            rm -rf "$recipe/source" "$recipe/source.tar" "$recipe/target"
            rm -f "$REDOX/repo/aarch64-unknown-redox/$name.pkgar" \
                  "$REDOX/repo/aarch64-unknown-redox/$name.toml"
        fi
        printf '%s\n' "$spec" > "$stamp"
    done < <(find "$REDOX/recipes" -name source.tar -print0 2>/dev/null)
}

# Remove the patch files this script copied into a recipe folder: the
# untracked *.patch files (an upstream recipe's own patches are tracked and
# stay). Run after `git checkout` of the recipe, so none of an earlier run is
# left next to it (#789).
drop_copied_patches() {
    local rel="$1" file
    git -C "$REDOX" ls-files -z --others -- ":(glob)$rel/*.patch" | while IFS= read -r -d '' file; do
        rm -f "$REDOX/$file"
    done
}

# Recipes an experiment patches as patches/experiments/<name>/recipes/
# <category>/<recipe>/*.patch (the "extra" recipes), and their patches.
recipe_dirs() {
    local exp
    for exp in "${experiments[@]}"; do
        [ -d "$ROOT/patches/experiments/$exp/recipes" ] || continue
        # A folder with its own recipe.toml is a whole new recipe (below).
        (cd "$ROOT/patches/experiments/$exp/recipes" && find . -name '*.patch' -printf '%h\n' |
            sort -u | while read -r dir; do [ -f "$dir/recipe.toml" ] || echo "$dir"; done)
    done | sed 's|^\./||' | sort -u
}
extra_patch_files() {
    local exp patch
    for exp in "${experiments[@]}"; do
        for patch in "$ROOT/patches/experiments/$exp/recipes/$1"/*.patch; do
            [ -e "$patch" ] && echo "$patch"
        done
    done
    return 0
}

# Pin a core recipe, copy its patches next to it and check its source.
# The cookbook does not notice changed patches in an already fetched recipe:
# drop its source and build when the patch set changed.
prepare_recipe() {
    local name="$1" recipe="$REDOX/recipes/core/$1"
    local -a files all
    mapfile -t files < <(patch_files "$name")
    # With the patches an experiment adds as an extra recipe (ion with
    # pty-sigint): one stamp for both sets, or each section would drop the
    # source the other one built (#1041).
    mapfile -t all < <(patch_files "$name"; extra_patch_files "core/$name")
    local stamp="$recipe/.redox-rpi-patches" sum patch
    sum="$(for patch in "${all[@]}"; do recipe_patch_name "$patch"; cat "$patch"; done | sha256sum | cut -d' ' -f1)"
    if [ "$(cat "$stamp" 2>/dev/null)" != "$sum" ]; then
        rm -rf "$recipe/source" "$recipe/target"
        echo "$sum" > "$stamp"
    fi
    if reset_source "$recipe"; then
        check_drift "$name" "$recipe/source" "${all[@]}"
    fi
    recipe_patches=""
    for patch in "${files[@]}"; do
        cp "$patch" "$recipe/$(recipe_patch_name "$patch")"
        recipe_patches="$recipe_patches\"$(recipe_patch_name "$patch")\", "
    done
}

# Kernel recipe: apply our kernel patches and build against the patched fdt.
# Rewritten on every run so changes to the patches are picked up.
# --list-recipes only needs the recipe list, so it skips every change to the
# Redox tree below (#1421); --recipes-only keeps preparing the tree.
if [ "$list_recipes" != 1 ]; then
git -C "$REDOX" checkout -q -- recipes/core/kernel
drop_copied_patches recipes/core/kernel
prepare_recipe kernel
cat > "$KERNEL_RECIPE/recipe.toml" <<EOF
[source]
git = "https://gitlab.redox-os.org/redox-os/kernel.git"
rev = "$(pin kernel)"
patches = [ $recipe_patches]

[build]
template = "custom"
script = """
cd "\${COOKBOOK_SOURCE}"
mkdir -p .cargo
cat > .cargo/config.toml <<END
[patch."https://github.com/repnop/fdt.git"]
fdt = { path = "$FDT" }
END
make install BUILD="\${COOKBOOK_BUILD}" DESTDIR="\${COOKBOOK_STAGE}"
"""
EOF
fi

# Other core recipes we pin: each one with a line in config/upstream.lock
# (also without patches: an unpinned recipe builds the newest upstream
# commit, #145), and each one with patches in patches/<recipe>/ or in
# patches/experiments/<name>/<recipe>/ of a selected experiment, which must
# then have a lock line. A new one needs no change here. The first three
# keep their old order (it decides the order in the manifest). pkgutils
# and netutils only when patches/<recipe>/ or an experiment has patches for
# them and this build asks for them from source (config/raspi3bp-sdcard.toml
# asks for both in every image, #1500); otherwise the image takes the upstream
# binary, without our patches, and the manifest must not list them (#1041).
# patches/u-boot/ is for scripts/build-uboot.sh, not a Redox recipe (#394).
# installer is the host tool, built by build_host_installer (#1620).
asks_for_source() {
    local exp
    local -a confs=("$CONFIG" "$ROOT/config/raspi3bp-sdcard.toml")
    for exp in "${experiments[@]}"; do confs+=("$ROOT/patches/experiments/$exp/config.toml"); done
    grep -qsE "^$1 = \"source\"" "${confs[@]}"
}
recipes=(bootloader base relibc)
while read -r name; do
    case " ${recipes[*]} redox kernel fdt redox-scheme installer experiments recipes u-boot " in *" $name "*) continue ;; esac
    case "$name" in pkgutils|netutils)
        [ -n "$(patch_files "$name")" ] && asks_for_source "$name" || continue ;;
    esac
    [ -d "$REDOX/recipes/core/$name" ] || { echo "$name: no recipe recipes/core/$name" >&2; exit 1; }
    recipes+=("$name")
done < <(
    awk '!/^#/ && NF == 2 { print $1 }' "$LOCK"
    # Only folders with patches name a recipe: a helper's __pycache__/ or
    # another folder without .patch files is no recipe (#895).
    for dir in "$ROOT"/patches/*/; do
        if compgen -G "$dir*.patch" > /dev/null; then basename "$dir"; fi
    done
    for exp in "${experiments[@]}"; do
        for dir in "$ROOT/patches/experiments/$exp"/*/; do
            if compgen -G "$dir*.patch" > /dev/null; then basename "$dir"; fi
        done
    done | sort -u
)

# Everything from here to check_core_recipes changes the Redox tree to make it
# ready to build (pin, patch, static linking) and checks it (#1041).
# --list-recipes needs only the recipe list, so it skips all of it (#1421);
# --recipes-only and a real build keep it.
if [ "$list_recipes" != 1 ]; then
# A core recipe an earlier run patched (it has our stamp) but this run does
# not, for example a recipe only an experiment patches (#789): back to
# upstream's recipe, without our patch files, stamps, build or package, so
# the image takes upstream's binary or builds it unpatched. Its source is
# removed, not reset: cook fetches it again.
for stamp in "$REDOX"/recipes/core/*/.redox-rpi-patches; do
    [ -e "$stamp" ] || continue
    name="$(basename "$(dirname "$stamp")")"
    case " kernel ${recipes[*]} " in *" $name "*) continue ;; esac
    echo "recipes/core/$name: patched by an earlier build, not by this one: back to upstream's recipe" >&2
    git -C "$REDOX" checkout -q -- "recipes/core/$name"
    drop_copied_patches "recipes/core/$name"
    rm -rf "$REDOX/recipes/core/$name/source" "$REDOX/recipes/core/$name/target"
    rm -f "$stamp" "$REDOX/recipes/core/$name/.redox-rpi-link" \
        "$REDOX/repo/aarch64-unknown-redox/$name.pkgar" "$REDOX/repo/aarch64-unknown-redox/$name.toml"
done

# Pin them and add our patches to their [source] section.
for name in "${recipes[@]}"; do
    git -C "$REDOX" checkout -q -- "recipes/core/$name"
    drop_copied_patches "recipes/core/$name"
    prepare_recipe "$name"
    # Our pin replaces an upstream recipe's own rev, and its own patches go
    # with it: they were made for that rev (uutils: tag 0.11.0 and
    # redox.patch; upstream's later recipe for 0.13.0 has none). A patch we
    # still need goes into patches/<recipe>/.
    recipe_toml="$REDOX/recipes/core/$name/recipe.toml"
    awk '/^\[/ { s = ($0 == "[source]") } s && /^rev = / { next } s && /^patches = \[/ { p = 1 } p { if (/\]/) p = 0; next } { print }' \
        "$recipe_toml" > "$recipe_toml.new" && mv "$recipe_toml.new" "$recipe_toml"
    sed -i "/^git = /a rev = \"$(pin "$name")\"\npatches = [ $recipe_patches]" "$recipe_toml"
done

# uutils leaves sync out of its Redox feature set, as rustix has no sync()
# there. patches/uutils/0003 calls relibc's sync(), which writes out every
# file system (#1449): build it and link /usr/bin/sync.
uutils_toml="$REDOX/recipes/core/uutils/recipe.toml"
if [ -f "$uutils_toml" ]; then
    if ! grep -q -- '--features feat_os_unix_redox,kill,nice,nproc ' "$uutils_toml" ||
        ! grep -q '^    nproc$' "$uutils_toml"; then
        echo "uutils: the recipe changed, cannot add sync (#1449)" >&2
        exit 1
    fi
    sed -i -e 's/--features feat_os_unix_redox,kill,nice,nproc /--features feat_os_unix_redox,kill,nice,nproc,sync /' \
        -e 's/^    nproc$/    nproc\n    sync/' "$uutils_toml"
fi

# Recipes in config/static-recipes.conf are linked statically: their build
# runs without DYNAMIC_INIT, so Rust keeps crt-static and the program does
# not load its own private copy of libc.so (#799: about 3 MB per running
# process). A change of that choice cleans the old build, which would
# otherwise stay linked the old way.
static_recipes=" $(awk '!/^#/ && NF { print $1 }' "$ROOT/config/static-recipes.conf" | paste -sd' ') "
for name in "${recipes[@]}"; do
    recipe="$REDOX/recipes/core/$name"
    mode=dynamic
    case "$static_recipes" in *" $name "*) mode=static ;; esac
    if [ "$mode" = static ]; then
        if grep -q '^template = "cargo"' "$recipe/recipe.toml"; then
            sed -i 's/^template = "cargo"$/template = "custom"\nscript = """\ncookbook_cargo\n"""/' "$recipe/recipe.toml"
        else
            sed -i '/^DYNAMIC_INIT$/d' "$recipe/recipe.toml"
            # uutils links the system libonig as a shared library, and the
            # sysroot has no libonig.a: without this, onig_sys builds its
            # bundled copy and links it statically.
            sed -i '/^export RUSTONIG_DYNAMIC_LIBONIG=1$/d' "$recipe/recipe.toml"
        fi
        if grep -q 'DYNAMIC_INIT\|^template = "cargo"' "$recipe/recipe.toml"; then
            echo "$name: cannot make the recipe static (config/static-recipes.conf)" >&2
            exit 1
        fi
    fi
    # No stamp yet: the recipe was built the upstream way, dynamically.
    if [ "$(cat "$recipe/.redox-rpi-link" 2>/dev/null || echo dynamic)" != "$mode" ]; then
        rm -rf "$recipe/target"
        echo "$mode" > "$recipe/.redox-rpi-link"
    fi
done

# Recipes built against our redox-scheme crate (#1457). Their script gets,
# before cookbook_cargo, a [patch.crates-io] for redox-scheme in the source's
# .cargo/config.toml (cargo install takes its config from the working
# directory), and a cargo update of the lock entry: cookbook_cargo builds
# with --locked. Cargo ignores a [patch] whose version does not match the
# lock without an error, so the build stops on "was not used" and on a
# redox-scheme 0.12.0 still taken from crates.io.
SCHEME_CRATE_USERS=(redoxfs)
for name in "${SCHEME_CRATE_USERS[@]}"; do
    recipe_toml="$REDOX/recipes/core/$name/recipe.toml"
    grep -qx 'cookbook_cargo' "$recipe_toml" || {
        echo "$name: no cookbook_cargo line for the redox-scheme patch" >&2
        exit 1
    }
    snippet="$(mktemp)"
    cat > "$snippet" <<SNIPPET
cd "\${COOKBOOK_SOURCE}"
mkdir -p .cargo
cat > .cargo/config.toml <<END
[patch.crates-io]
redox-scheme = { path = "$RSCHEME" }
END
log="\${COOKBOOK_BUILD}/redox-scheme-update.log"
cargo update --offline -p redox-scheme@0.12.0 > "\$log" 2>&1 || { cat "\$log" >&2; exit 1; }
if grep -q "was not used" "\$log"; then
    cat "\$log" >&2
    echo "$name: the redox-scheme patch was not used (#1457)" >&2
    exit 1
fi
if grep -A2 '^name = "redox-scheme"' Cargo.lock | grep -A1 '^version = "0.12.0"' | grep -q '^source = "registry'; then
    echo "$name: Cargo.lock still takes redox-scheme 0.12.0 from crates.io (#1457)" >&2
    exit 1
fi
cookbook_cargo
SNIPPET
    awk -v f="$snippet" '$0 == "cookbook_cargo" { while ((getline l < f) > 0) print l; next } { print }' \
        "$recipe_toml" > "$recipe_toml.new" && mv "$recipe_toml.new" "$recipe_toml"
    rm -f "$snippet"
done

# Other recipes patched by an experiment: patches/experiments/<name>/recipes/
# <category>/<recipe>/*.patch go into that recipe's [source] patches, after
# its own. Recipes patched by the previous run are reset first, so an
# experiment left out leaves no patch behind.
extra_list="$REDOX/.redox-rpi-recipes"
# core/<name> of a core recipe this run pins (above): the core loop has reset
# it and written its rev and patches; the extra section only adds the
# experiment's patches after them and leaves stamp and source alone (#1041).
pinned_core() {
    case "$1" in core/*) case " kernel ${recipes[*]} " in *" ${1#core/} "*) return 0 ;; esac ;; esac
    return 1
}
old_extra=""
[ -f "$extra_list" ] && old_extra="$(cat "$extra_list")"
if [ -f "$extra_list" ]; then
    while read -r rel; do
        pinned_core "$rel" && continue
        git -C "$REDOX" checkout -q -- "recipes/$rel"
        drop_copied_patches "recipes/$rel"
    done < "$extra_list"
fi
: > "$extra_list"
while read -r rel; do
    [ -n "$rel" ] || continue
    recipe="$REDOX/recipes/$rel"
    [ -f "$recipe/recipe.toml" ] || { echo "no recipe recipes/$rel" >&2; exit 1; }
    echo "$rel" >> "$extra_list"
    mapfile -t files < <(extra_patch_files "$rel")
    if ! pinned_core "$rel"; then
        stamp="$recipe/.redox-rpi-patches"
        sum="$(for patch in "${files[@]}"; do recipe_patch_name "$patch"; cat "$patch"; done | sha256sum | cut -d' ' -f1)"
        if [ "$(cat "$stamp" 2>/dev/null)" != "$sum" ]; then
            rm -rf "$recipe/source" "$recipe/target"
            echo "$sum" > "$stamp"
        fi
        reset_source "$recipe" || true
    fi
    names=""
    for patch in "${files[@]}"; do
        cp "$patch" "$recipe/$(recipe_patch_name "$patch")"
        names="$names\"$(recipe_patch_name "$patch")\", "
    done
    if grep -q '^patches = \[' "$recipe/recipe.toml"; then
        # Append to a one-line list, or before the "]" of a multi-line one.
        # The list's last entry gets a comma if it has none (libdrm's
        # patches = ["redox.patch"]).
        awk -v add="$names" '
            open && /^]/ {
                if (held) { if (prev ~ /"[ \t]*$/) prev = prev ","; print prev }
                print "    " add; print; open = 0; held = 0; next
            }
            open { if (held) print prev; prev = $0; held = 1; next }
            /^patches = \[/ {
                if (/]/) { if (/"[ \t]*]/) sub(/"[ \t]*]/, "\", " add "]"); else sub(/]/, add "]") }
                else open = 1
            }
            { print }' "$recipe/recipe.toml" > "$recipe/recipe.toml.new"
        mv "$recipe/recipe.toml.new" "$recipe/recipe.toml"
    else
        sed -i "0,/^\[source\]/s//[source]\npatches = [ $names]/" "$recipe/recipe.toml"
    fi
done < <(recipe_dirs)
while read -r rel; do
    [ -n "$rel" ] || continue
    grep -qxF "$rel" "$extra_list" && continue
    # A core recipe this run pins (ion, also pty-sigint's extra recipe): the
    # core loop above has already reset and patched it.
    pinned_core "$rel" && continue
    echo "recipes/$rel: patched by an earlier build, not by this one: back to upstream's recipe" >&2
    rm -rf "$REDOX/recipes/$rel/source" "$REDOX/recipes/$rel/target"
    rm -f "$REDOX/recipes/$rel/.redox-rpi-patches" \
        "$REDOX/repo/aarch64-unknown-redox/$(basename "$rel").pkgar" "$REDOX/repo/aarch64-unknown-redox/$(basename "$rel").toml"
done <<< "$old_extra"

# A pin bump can give a tarball recipe a different source; drop a stale
# download so cook fetches the new one (#1610).
refetch_changed_tarball_sources

# Every core recipe must now have its pin, our patches, the experiments' and
# its static linking; one that lost them would build without a message (#1041).
check_core_recipes() {
    local name mode patch
    for name in kernel "${recipes[@]}"; do
        mode=dynamic
        case "$static_recipes" in *" $name "*) mode=static ;; esac
        printf 'recipe\t%s\t%s\t%s\n' "$name" "$(pin "$name")" "$mode"
        while read -r patch; do
            printf 'patch\t%s\t%s\n' "$(recipe_patch_name "$patch")" "$patch"
        done < <(patch_files "$name"; extra_patch_files "core/$name")
    done | python3 "$ROOT/scripts/check-core-recipes.py" "$REDOX"
}
check_core_recipes
fi

if [ "$recipes_only" = 1 ]; then
    if [ "$list_recipes" = 1 ]; then
        # The same two lines as --recipes-only, computed without changing the
        # tree: the recipes array (above) and recipe_dirs, which --recipes-only
        # writes to extra_list in the skipped block. The existence check that
        # block does per recipe (#394) is kept here.
        extra=()
        while read -r rel; do
            [ -n "$rel" ] || continue
            [ -f "$REDOX/recipes/$rel/recipe.toml" ] || { echo "no recipe recipes/$rel" >&2; exit 1; }
            extra+=("$rel")
        done < <(recipe_dirs)
        echo "recipes: kernel ${recipes[*]}"
        [ ${#extra[@]} -eq 0 ] || echo "patched by experiments: ${extra[*]}"
    else
        echo "recipes: kernel ${recipes[*]}"
        [ ! -s "$extra_list" ] || echo "patched by experiments: $(paste -sd' ' "$extra_list")"
    fi
    exit 0
fi

# Our own packages: every tools/<name>/ with a recipe.toml. Most are built
# from this repository, and their recipe.toml holds only the [build] part.
# One with its own [source] builds a pinned commit of another redox-rpi
# repository (ddc: redox-rpi/vc4d, GPL-2.0-only, no source in this one).
# Host tools (redoxfs-file) have none.
for file in "$ROOT"/tools/*/recipe.toml; do
    tool="$(basename "$(dirname "$file")")"
    mkdir -p "$REDOX/recipes/other/$tool"
    if grep -q '^\[source\]' "$file"; then
        cp "$file" "$REDOX/recipes/other/$tool/recipe.toml"
    else
        # The cookbook copies a path source into source/ without removing
        # files that are gone from tools/, so a file from another branch's
        # build can break this one. Start from a fresh copy; target/ stays
        # for speed.
        rm -rf "$REDOX/recipes/other/$tool/source"
        {
            echo "[source]"
            echo "path = \"$ROOT/tools/$tool\""
            echo
            cat "$file"
        } > "$REDOX/recipes/other/$tool/recipe.toml"
    fi
    # A changed recipe (static or dynamic linking, #799) builds from scratch.
    sum="$(sha256sum < "$file" | cut -d' ' -f1)"
    if [ "$(cat "$REDOX/recipes/other/$tool/.redox-rpi-recipe" 2>/dev/null)" != "$sum" ]; then
        rm -rf "$REDOX/recipes/other/$tool/target"
        echo "$sum" > "$REDOX/recipes/other/$tool/.redox-rpi-recipe"
    fi
done

# Upstream recipes replaced by an experiment: every such recipe goes back to
# upstreams first, then the selected experiments versions are put in and
# their old build is cleaned, so they build from scratch: a static program
# would otherwise keep the relibc it was first linked with.
for file in "$ROOT"/patches/experiments/*/recipes/**/recipe.toml; do
    [ -e "$file" ] || continue
    rel="${file#"$ROOT"/patches/experiments/*/recipes/}"
    # A whole new recipe (assistant's llama-cpp) has no upstream version.
    git -C "$REDOX" ls-files --error-unmatch -- "recipes/$rel" > /dev/null 2>&1 || continue
    git -C "$REDOX" checkout -q -- "recipes/$rel"
done
for exp in "${experiments[@]}"; do
    for file in "$ROOT/patches/experiments/$exp"/recipes/**/recipe.toml; do
        [ -e "$file" ] || continue
        rel="${file#"$ROOT/patches/experiments/$exp/recipes/"}"
        destdir="$(dirname "$REDOX/recipes/$rel")"
        mkdir -p "$destdir"
        cp "$file" "$REDOX/recipes/$rel"
        # Its patches go with it under their own names: a whole recipe lists
        # them in its own [source] (recipe_dirs above leaves its folder out).
        # The list may also name an upstream recipe's own patch (sshd's
        # openssh lists redox.patch), which the git checkout above left in
        # place.
        for patch in "$(dirname "$file")"/*.patch; do
            [ -e "$patch" ] && cp "$patch" "$destdir/"
        done
        # Plain data the recipe reads from ${COOKBOOK_RECIPE} (relibc-tests'
        # skip.txt).
        for data in "$(dirname "$file")"/*.txt; do
            [ -e "$data" ] && cp "$data" "$destdir/"
        done
        # Every patch the recipe names must now be next to it, or the cook
        # would stop much later with a blake3 "No such file"; a half-built or
        # earlier-experiment clone could otherwise drop one (#1353).
        python3 "$ROOT/scripts/check-recipe-patches.py" "$destdir"
        if [ -x "$REDOX/target/release/repo" ]; then
            (cd "$REDOX" && ./target/release/repo clean-target "$(basename "$(dirname "$rel")")")
            reset_source "$destdir" || true
        fi
    done
done

# Uncommitted changes to anything that goes into the image.
repo_changes="$(git -C "$ROOT" status --porcelain -- patches config scripts tools)"
if [ -n "$repo_changes" ]; then
    echo "uncommitted changes:" >&2
    echo "$repo_changes" >&2
    {
        echo "### redox-rpi working tree"
        echo "$repo_changes"
        git -C "$ROOT" diff HEAD -- patches config scripts tools
    } >> "$drift_report"
    dirty=1
fi
if [ "$dirty" = 1 ] && [ "$allow_dirty" = 0 ]; then
    echo "Commit the changes (direct edits in a recipe source as a patch), or" >&2
    echo "pass --allow-dirty to build anyway and record them in the manifest." >&2
    if [ "${#dirty_names[@]}" -gt 0 ]; then
        # Nobody edited it by hand: a patch run that failed half-way (an
        # interrupted cook, or a reset that kept files our patches created)
        # left the source half-patched (#1235). Never reset or clean it in
        # place; remove it, so the next build clones and patches it again.
        echo "If nobody edited them by hand, a patch run that failed half-way left them (#1235):" >&2
        for src in "${dirty_names[@]}"; do
            case "$src" in
                "$REDOX"/recipes/*) echo "  rm -rf ${src%/source}/source ${src%/source}/target" >&2 ;;
                # Pinned crates: the next build clones and patches them again.
                "$FDT" | "$RSCHEME") echo "  rm -rf $src" >&2 ;;
            esac
        done
        echo "  then build again." >&2
    fi
    exit 1
fi

# Experiment configs may name the build server as @BUILD_SERVER@ (pkg-repo,
# pkg-persist): filled in from REDOX_BUILD_SERVER (scripts/lab-env.sh, the
# admins' lab.env on the build server) and recorded in the manifest, so the
# build stays reproducible. No value, no build: never a guessed address.
# A release image never names the build server (#1020, as the log server,
# #842): an experiment with @BUILD_SERVER@ is refused there.
# pkg-repo's @PKG_REPO@ and @PKG_HOST@ name our package repository: on a
# release the GitHub release of redox-rpi/pkg with the release's tag (a
# candidate's -rcN dropped: the packages are published under the final tag),
# otherwise the repository on the build server.
build_server=""
pkg_repo=""
pkg_host=""
for exp in "${experiments[@]}"; do
    conf="$ROOT/patches/experiments/$exp/config.toml"
    [ -f "$conf" ] || continue
    if [ -n "$release" ] && grep -q '@BUILD_SERVER@' "$conf"; then
        echo "--release builds never name the build server: experiment $exp uses @BUILD_SERVER@ (#1020)" >&2
        exit 1
    fi
    if [ -z "$release" ] && grep -q '@BUILD_SERVER@\|@PKG_REPO@\|@PKG_HOST@' "$conf" && [ -z "$build_server" ]; then
        . "$ROOT/scripts/lab-env.sh"
        lab_need REDOX_BUILD_SERVER
        build_server="$REDOX_BUILD_SERVER"
        [[ "$build_server" =~ ^[A-Za-z0-9.:-]+$ ]] ||
            { echo "REDOX_BUILD_SERVER is not an address or host name: $build_server" >&2; exit 1; }
    fi
done
for exp in "${experiments[@]}"; do
    conf="$ROOT/patches/experiments/$exp/config.toml"
    [ -f "$conf" ] && grep -q '@PKG_REPO@\|@PKG_HOST@' "$conf" || continue
    if [ -n "$release" ]; then
        pkg_repo="flat https://github.com/redox-rpi/pkg/releases/download/${release%-rc*}"
        pkg_host="github.com"
    else
        pkg_repo="http://$build_server:8080/pkg"
        # A family's own flat repository (--pkg-repo): same host, so the
        # hold list's @PKG_HOST@ still allows it
        [ -n "$pkg_repo_name" ] && pkg_repo="flat http://$build_server:8080/pkg/$pkg_repo_name"
        pkg_host="$build_server"
    fi
done
if [ -n "$pkg_repo_name" ]; then
    [ -z "$release" ] || { echo "--pkg-repo is not for --release builds: they name the GitHub release" >&2; exit 1; }
    [ -n "$pkg_repo" ] || { echo "--pkg-repo needs --experiment pkg-repo (pkg-hold first)" >&2; exit 1; }
fi
# Packages the build server's repository does not have (tcc, the desktop,
# games: they are published with a release) come from the GitHub release of
# the newest release tag at this commit, a second line after ours (#1746).
# The hold list still takes our patched base, kernel, relibc and pkgutils
# from the build server only. A release image has the release line already.
pkg_release_repo=""
if [ -z "$release" ] && [ -n "$pkg_repo" ]; then
    last_release="$(git -C "$ROOT" describe --tags --abbrev=0 --match 'v[0-9]*.[0-9]*.[0-9]' HEAD 2>/dev/null || true)"
    if [[ "$last_release" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
        pkg_release_repo="flat https://github.com/redox-rpi/pkg/releases/download/$last_release"
    else
        echo "note: no release tag at HEAD: /etc/pkg.d names no GitHub release" >&2
    fi
fi

# Log server for internal images (#842): the image sends its system log
# there (logsink). Release images never name one. Without --log-server the
# value comes from the build host's lab.env: REDOX_LOG_SERVER, else the build
# server, which runs the receiver. No lab.env (CI): none.
if [ -n "$release" ]; then
    log_server=""
elif [ "$log_server_set" = 0 ]; then
    . "$ROOT/scripts/lab-env.sh"
    log_server="${REDOX_LOG_SERVER:-${REDOX_BUILD_SERVER:-}}"
fi
[ "$log_server" != off ] || log_server=""
if [ -n "$log_server" ]; then
    [[ "$log_server" =~ ^(\[[0-9A-Fa-f:]+\]|[A-Za-z0-9.-]+)(:[0-9]+)?$ ]] ||
        { echo "log server is not host[:port]: $log_server" >&2; exit 1; }
fi

# Build ID: the redox-rpi version, a short hash of the experiments, one of the
# other options that change the image (scripts/build-id.sh, #1191) and whether
# the build has unrecorded changes. Shown above the login prompt and in
# /etc/redox-rpi-release. The same set of experiments, in any order, gives the
# same hash; their names are in the manifest and on the line below the ID.
version="${VERSION:-$(git -C "$ROOT" describe --tags --match 'v[0-9]*' --always)}"
build_id="$version"
exp_list=""
if [ "${#experiments[@]}" -gt 0 ]; then
    exp_list="$(for exp in "${experiments[@]}"; do
        if is_pkg_only "$exp"; then echo "$exp(pkg)"; else echo "$exp"; fi
    done | sort -u | paste -sd ' ' -)"
    build_id="$build_id+x$(printf '%s\n' $exp_list | sha256sum | cut -c1-4)"
fi
build_id="$build_id$(build_options_part "$keymap" "$log_server" "$build_server")"
dirty_sum=""
if [ "$dirty" = 1 ]; then
    dirty_sum="$(sha256sum < "$drift_report" | cut -c1-12)"
    build_id="$build_id-dirty.$dirty_sum"
fi
build_date="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
# A release or candidate name goes in front of the build ID on the console.
title="$build_id"
[ -n "$release" ] && title="$release ($build_id)"

# Manifest: everything that decides what is in the image.
manifest_head="$(mktemp)"
{
    echo "# redox-rpi build manifest, written by scripts/build-image.sh"
    echo "build_id = \"$build_id\""
    [ -n "$release" ] && echo "release = \"$release\""
    echo "image = \"$image_name\""
    echo "config = \"config/$(basename "$CONFIG")\""
    echo "built = \"$build_date\""
    echo "commit = \"$(git -C "$ROOT" rev-parse HEAD)\""
    echo "dirty = \"${dirty_sum:-no}\""
    [ -n "$build_server" ] && echo "build_server = \"$build_server\""
    [ -n "$pkg_repo" ] && echo "pkg_repo = \"$pkg_repo\""
    [ -n "$pkg_release_repo" ] && echo "pkg_release_repo = \"$pkg_release_repo\""
    [ -n "$log_server" ] && echo "log_server = \"$log_server\""
    [ -n "$keymap" ] && echo "keymap = \"$keymap\""
    printf 'experiments = ['
    for exp in "${experiments[@]}"; do printf ' "%s",' "$exp"; done
    echo ' ]'
    if [ ${#pkg_only[@]} -gt 0 ]; then
        # Of these, applied for their packages only, not on the image.
        printf 'pkg_only = ['
        for exp in "${pkg_only[@]}"; do printf ' "%s",' "$exp"; done
        echo ' ]'
    fi
    echo
    echo "[upstream]"
    awk '!/^#/ && NF == 2 { printf "%s = \"%s\"\n", $1, $2 }' "$LOCK"
    echo
    echo "[patches]"
    for name in fdt redox-scheme kernel "${recipes[@]}"; do
        patch_files "$name" | while read -r patch; do
            echo "\"${patch#"$ROOT/patches/"}\" = \"$(sha256sum < "$patch" | cut -c1-16)\""
        done
    done
    recipe_dirs | while read -r rel; do
        extra_patch_files "$rel" | while read -r patch; do
            echo "\"${patch#"$ROOT/patches/"}\" = \"$(sha256sum < "$patch" | cut -c1-16)\""
        done
    done
    for exp in "${experiments[@]}"; do
        conf="$ROOT/patches/experiments/$exp/config.toml"
        [ -f "$conf" ] && echo "\"experiments/$exp/config.toml\" = \"$(sha256sum < "$conf" | cut -c1-16)\""
        for file in "$ROOT/patches/experiments/$exp"/recipes/**/recipe.toml; do
            [ -e "$file" ] && echo "\"${file#"$ROOT/patches/"}\" = \"$(sha256sum < "$file" | cut -c1-16)\""
        done
    done
    # Pins (upstream.lock + the selected experiments' recipe revs) that differ
    # from origin/main: a branch behind main builds from an old revision with
    # nothing saying so (#1753, Test 1420 ran old Orbital). Best-effort: prints
    # nothing when origin/main is not fetched, so an offline build still builds.
    drift="$(python3 "$ROOT/scripts/pin-drift.py" --repo "$ROOT" --base origin/main \
             --experiments "${experiments[*]}" 2>/dev/null)" || drift=""
    [ -n "$drift" ] && { echo; echo "$drift"; }
} > "$manifest_head"

mkdir -p "$ROOT/build"
cat > "$ROOT/build/redox-rpi-version.toml" <<EOF
# Generated by scripts/build-image.sh

[[files]]
path = "/etc/redox-rpi-release"
data = """
NAME="redox-rpi, for the Redox OS operating system"
VERSION="${release:-$version}"
BUILD_ID="$build_id"
${release:+RELEASE=\"$release\"
}IMAGE="$image_name"
BUILD="$build_date"
COMMIT="$(git -C "$ROOT" rev-parse --short HEAD)"
EXPERIMENTS="$exp_list"
URL="https://github.com/redox-rpi/redox-rpi"
"""

[[files]]
path = "/etc/redox-rpi-manifest"
data = """
$(cat "$manifest_head")
"""

[[files]]
path = "/etc/issue"
data = """
########## Redox OS ##########
# Login with the following:  #
# \`user\`                     #
# \`root\`:\`password\`          #
##############################
redox-rpi $title ($image_name, $build_date)
${exp_list:+experiments: $exp_list
}
"""
EOF

# Experiments may add packages and files with a config.toml. A generated
# config includes them after the image's own config, so they win. Every
# image but the Zero 2 W's also gets curl (config/raspi3bp-http-client.toml
# says why it is not in the image configs).
fs_config="$CONFIG"
exp_configs=()
pkg_only_configs=()
[ "$CONFIG_NAME" = zero2w ] || exp_configs+=("$ROOT/config/raspi3bp-http-client.toml")
# USB sticks are mounted on every board but the Pi 400 (config/usb-sticks.toml).
case " ${experiments[*]} " in
    *" pi400 "*) ;;
    *) exp_configs+=("$ROOT/config/usb-sticks.toml") ;;
esac
for exp in "${experiments[@]}"; do
    conf="$ROOT/patches/experiments/$exp/config.toml"
    [ -f "$conf" ] || continue
    if grep -q '@BUILD_SERVER@\|@PKG_REPO@\|@PKG_HOST@' "$conf"; then
        mkdir -p "$ROOT/build/experiments"
        sed -e "s|@BUILD_SERVER@|$build_server|g" -e "s|@PKG_REPO@|$pkg_repo|g" -e "s|@PKG_HOST@|$pkg_host|g" \
            "$conf" > "$ROOT/build/experiments/$exp.toml"
        conf="$ROOT/build/experiments/$exp.toml"
    fi
    if is_pkg_only "$exp"; then
        pkg_only_configs+=("$conf")
    else
        exp_configs+=("$conf")
    fi
done
if [ -n "$log_server" ]; then
    # logsink with the server; each board sends under its own name, the
    # image name plus the end of its MAC address (LOG_HOSTNAME, {mac}).
    mkdir -p "$ROOT/build/experiments"
    cat > "$ROOT/build/experiments/log-server.toml" <<EOF
# Generated by scripts/build-image.sh (#842): system log to the log server.
[packages]
logsink = "source"

[[files]]
path = "/etc/logsink.conf"
data = """
LOG_SERVER=$log_server
LOG_HOSTNAME=rpi-$image_name-{mac}
"""
EOF
    exp_configs+=("$ROOT/build/experiments/log-server.toml")
fi
# pkg-repo's hold list (`kernel <build server>`) lets `pkg update` take new
# builds of our patched packages from the build server; pkg compares
# checksums, not versions, so an image newer than that repository would get
# an older base, kernel or relibc. An image that has pkg-repo only by default
# keeps pkg-hold's plain list instead: pkg never replaces those packages
# (#1746). A build that chooses pkg-repo, or another experiment with a hold
# list of its own (pkg-persist), keeps that list.
if [ "$pkg_repo_by_default" = 1 ]; then
    own_hold=""
    for exp in "${experiments[@]}"; do
        case "$exp" in pkg-hold|pkg-repo) continue ;; esac
        grep -q '"/etc/pkg/hold"' "$ROOT/patches/experiments/$exp/config.toml" 2>/dev/null && own_hold="$exp"
    done
    if [ -z "$own_hold" ]; then
        mkdir -p "$ROOT/build/experiments"
        {
            echo "# Generated by scripts/build-image.sh (#1746): pkg-hold's plain hold list,"
            echo "# after pkg-repo's: pkg never replaces our patched packages."
            awk '/^\[\[files\]\]/{p=1} p' "$ROOT/patches/experiments/pkg-hold/config.toml"
        } > "$ROOT/build/experiments/pkg-hold-plain.toml"
        grep -q '"/etc/pkg/hold"' "$ROOT/build/experiments/pkg-hold-plain.toml" ||
            { echo "pkg-hold's config.toml has no /etc/pkg/hold" >&2; exit 1; }
        exp_configs+=("$ROOT/build/experiments/pkg-hold-plain.toml")
    fi
fi
if [ -n "$pkg_release_repo" ]; then
    mkdir -p "$ROOT/build/experiments"
    cat > "$ROOT/build/experiments/pkg-release-repo.toml" <<EOF
# Generated by scripts/build-image.sh (#1746): the GitHub release as the
# second package repository, after 40_redox-rpi, before upstream's 50_redox.
[[files]]
path = "/etc/pkg.d/45_redox-rpi-release"
data = """
$pkg_release_repo
"""
EOF
    exp_configs+=("$ROOT/build/experiments/pkg-release-repo.toml")
fi
if [ -n "$keymap" ]; then
    # The keyboard layout as system configuration (#1089), in the format
    # welcome writes; 05_keymap (base 0144) applies it at boot.
    mkdir -p "$ROOT/build/experiments"
    cat > "$ROOT/build/experiments/keymap.toml" <<EOF
# Generated by scripts/build-image.sh (#1089): keyboard layout.
[[files]]
path = "/etc/keymap"
data = """
# Keyboard layout, read at boot (inputd --keymaps lists them)
$keymap
"""
EOF
    exp_configs+=("$ROOT/build/experiments/keymap.toml")
fi
if [ ${#exp_configs[@]} -gt 0 ]; then
    fs_config="$ROOT/build/experiments-$CONFIG_NAME.toml"
    {
        echo "# Generated by scripts/build-image.sh"
        printf 'include = ['
        printf ' "%s",' "$CONFIG" "${exp_configs[@]}"
        echo ' ]'
    } > "$fs_config"
fi
# --pkg-only: a second config, the image's plus the pkg-only experiments,
# gives their packages their build rules ("source") when they are built
# after the image. The package checks below use it too, so the packages of
# both stay recorded with one rule.
cook_config="$fs_config"
pkg_only_packages=""
if [ ${#pkg_only_configs[@]} -gt 0 ]; then
    cook_config="$ROOT/build/pkg-only-$CONFIG_NAME.toml"
    {
        echo "# Generated by scripts/build-image.sh (--pkg-only)"
        printf 'include = ['
        printf ' "%s",' "$fs_config" "${pkg_only_configs[@]}"
        echo ' ]'
    } > "$cook_config"
    pkg_only_packages="$(python3 -c '
import sys, tomllib
names = set()
for path in sys.argv[1:]:
    with open(path, "rb") as f:
        names.update(tomllib.load(f).get("packages", {}))
print(",".join(sorted(names)))' "${pkg_only_configs[@]}")"
fi

cd "$REDOX"
make_vars=(
    PODMAN_BUILD=0
    ARCH=aarch64
    BOARD=raspi3bp
    CONFIG_NAME="$CONFIG_NAME"
    REPO_BINARY=1
    FILESYSTEM_CONFIG="$fs_config"
)

# The prebuilt toolchain (gcc, rust, clang) comes from config/toolchain.lock,
# not from whatever static.redox-os.org has today: Redox replaces those
# archives in place, and on 2026-12-26 a new set broke every fresh clone
# (its rustc no longer links -lgcc for aarch64-unknown-redox, so libgcc_eh's
# outline atomics stayed undefined, #1624). A new prefix gets the pinned
# archives from the toolchain cache before make would download them; a
# prefix already made from other archives stops the build, since recipes
# may have been built with that toolchain too.
prime_toolchain() {
    local cache="${REDOX_TOOLCHAIN_CACHE:-$HOME/rpi-project/toolchain-cache}"
    local src="$cache/x86_64-unknown-linux-gnu/aarch64-unknown-redox" dst="prefix/aarch64-unknown-redox"
    local file sum have from
    while read -r file sum; do
        if [ -f "$dst/$file" ]; then
            have="$(sha256sum < "$dst/$file" | cut -d' ' -f1)"
            [ "$have" = "$sum" ] && continue
            echo "$REDOX/$dst/$file is not the toolchain in config/toolchain.lock" >&2
            echo "(sha256 ${have:0:12}, pinned ${sum:0:12}; #1624). Build in a fresh clone, or remove" >&2
            echo "upstream/redox/prefix and every recipe target/ built with it." >&2
            exit 1
        fi
        # <cache>/by-sha256/<sum> holds every set, so clones on different
        # pins share one cache (#1634); the per-name path is the first set.
        from="$cache/by-sha256/$sum"
        [ -f "$from" ] || from="$src/$file"
        if [ ! -f "$from" ] || [ "$(sha256sum < "$from" | cut -d' ' -f1)" != "$sum" ]; then
            echo "toolchain cache: $file ($sum) is not in $cache/by-sha256 or $src (config/toolchain.lock, #1624)" >&2
            exit 1
        fi
        mkdir -p "$dst"
        cp -p "$from" "$dst/$file.partial"
        mv "$dst/$file.partial" "$dst/$file"
        echo "toolchain: $file from $from" >&2
    done < <(awk '!/^#/ && NF == 2' "$ROOT/config/toolchain.lock")
}
prime_toolchain

# Redox's rustc for aarch64-unknown-redox linked libgcc after everything else
# (late-link-args -lgcc in its target spec) until its 2026-12-26 build, which
# dropped it. libgcc_eh.a of that toolchain calls the outline atomics
# (__aarch64_cas8_acq_rel, ...), which only libgcc.a defines, so programs that
# use std no longer linked (redoxfs, #1624). Put -lgcc back for every Rust
# link of the target: redoxer moves RUSTFLAGS into the target's
# CARGO_TARGET_*_RUSTFLAGS and leaves it out of host builds; the host cargo
# builds here (cookbook, fstools, installer) get it too, which gcc on Linux
# links anyway. Until upstream restores it (#1634).
export RUSTFLAGS="${RUSTFLAGS:+$RUSTFLAGS }-C link-arg=-lgcc"

# rustc and gcc write the paths of the sources they compile into the binaries
# (panic messages, file!(), assert, debug info): the clone, the prefix's Rust
# library sources (-Zbuild-std) and the cargo registry and git checkouts, all
# under the build user's home directory. Map them to neutral names, so an
# image does not name the build user or the build host's layout, and the same
# package is byte for byte the same from every clone (#1029). The last
# matching map wins (rustc and gcc), so the most specific comes last.
# Rust: through RUSTC_WRAPPER, not RUSTFLAGS. redoxer moves RUSTFLAGS to the
# aarch64-unknown-redox target only, so the kernel (aarch64-unknown-none) and
# the bootloader (UEFI) never see it, and relibc's Makefile sets RUSTFLAGS
# itself; the wrapper reaches every rustc that cargo runs.
# C: CPPFLAGS, not CFLAGS: the cookbook adds CPPFLAGS to every C and C++ build
# (configure, cmake, meson, the cc crate), and a CFLAGS from the environment
# would replace the -O2 that configure scripts default to.
cargo_home="${CARGO_HOME:-$HOME/.cargo}"
remap_rust=""
remap_c=""
for map in "$HOME=/build" "$ROOT=/redox-rpi" "$cargo_home=/cargo"; do
    case "$map" in *[[:space:]]*) continue ;; esac  # flags split on spaces
    remap_rust+=" --remap-path-prefix=$map"
    remap_c+=" -ffile-prefix-map=$map"
done
export REDOX_RPI_REMAP_RUSTFLAGS="${remap_rust# }"
if [ "${RUSTC_WRAPPER:-}" != "$ROOT/scripts/rustc-remap.sh" ]; then
    export REDOX_RPI_NEXT_RUSTC_WRAPPER="${RUSTC_WRAPPER:-}"  # sccache and the like
fi
export RUSTC_WRAPPER="$ROOT/scripts/rustc-remap.sh"
export CPPFLAGS="${CPPFLAGS:+$CPPFLAGS}$remap_c"
unset cargo_home remap_rust remap_c map

# The prefix's sysroot gets a copy of relibc (libc.a, crt*.o, headers) when
# it is first built, and make never builds it again. Statically linked
# programs (base with the initfs drivers, redoxfs, extrautils, ...) link
# against that copy, so in a clone that built before they kept the relibc
# of its first build while /usr/lib/libc.so was current: the same build ID,
# another image (#447). When relibc's commit or patches differ from the ones
# the sysroot was built with, upstream's static_clean removes the sysroot
# and the static recipes, and make builds them again with this relibc.
sysroot="prefix/aarch64-unknown-redox/sysroot"
sysroot_stamp="prefix/aarch64-unknown-redox/.redox-rpi-sysroot-relibc"
sysroot_relibc="$(pin relibc) $(cat recipes/core/relibc/.redox-rpi-patches)"
store_skip=()
rebuild_sysroot=0
if [ -d "$sysroot" ] && [ "$(cat "$sysroot_stamp" 2>/dev/null)" != "$sysroot_relibc" ]; then
    rebuild_sysroot=1
    echo "relibc differs from the prefix sysroot's: rebuilding the sysroot and static recipes" >&2
    CI="${CI:-1}" make static_clean "${make_vars[@]}"
    # static_clean knows only upstream's static recipes. Ours would keep the
    # old relibc (#1008: login missed a relibc fix): the core recipes in
    # config/static-recipes.conf and every package of tools/ that links
    # statically (no DYNAMIC_INIT line and not the cargo template; comments
    # do not count, devshd's says "no DYNAMIC_INIT").
    for name in $static_recipes; do
        rm -rf "recipes/core/$name/target"
    done
    for file in "$ROOT"/tools/*/recipe.toml; do
        grep -v '^[[:space:]]*#' "$file" | grep -q '^DYNAMIC_INIT$\|^template = "cargo"' && continue
        rm -rf "recipes/other/$(basename "$(dirname "$file")")/target"
    done
    # static_clean removed their target/: remove the sources we patch, as
    # above, or cook trips over the files our patches created.
    for name in kernel "${recipes[@]}"; do
        reset_source "recipes/core/$name" || true
    done
    while read -r rel; do
        [ -n "$rel" ] && { reset_source "recipes/$rel" || true; }
    done < "$extra_list"
fi
# make builds the sysroot when it is missing (left out by a build that
# stopped) or when the stamp differed above: `static_clean` cleans relibc's
# target but leaves the sysroot directory in place (upstream's prefix.mk only
# removes it inside the sysroot rule itself), so a changed relibc also means a
# rebuild even though the directory is still there (#1259). The sysroot rule
# runs `repo clean-target relibc` and `repo cook relibc`; the cookbook resets
# relibc's source with `git reset --hard`, which keeps the files our patches
# created, and the patches fail ("The next patch would create the file ...",
# #1235). Remove relibc's source and target so a cook clones it again, skip it
# in the store (its own package must not be fetched and patched), and build the
# sysroot before the store restore, below.
if [ ! -d "$sysroot" ] || [ "$rebuild_sysroot" = 1 ]; then
    rebuild_sysroot=1
    rm -rf recipes/core/relibc/source recipes/core/relibc/target
    store_skip=(--skip relibc)
fi
mkdir -p "$(dirname "$sysroot_stamp")"
echo "$sysroot_relibc" > "$sysroot_stamp"

# When a recipe's patch set changes, the cookbook resets its source with
# `git reset --hard` and applies the new patches. That keeps untracked files,
# so a file the old patches created (Orbital's src/compositor/gl.rs) makes
# the new patch fail with "already exists" (#734). reset_source above covers
# only recipes whose target/ is gone. Here every recipe with a git source
# gets a stamp of its patch list (names, contents, script) as the cookbook
# sees it; when the stamp changed since the last build, its source and
# target/ are removed, so the cookbook clones and patches it again when it
# cooks it. Not reset in place (#1235): when this build does not cook the
# recipe, the reset source stayed unpatched under the new stamp; the next
# build then cooked it as it was, or a recipe that shares it with `same_as`
# (wifi on base) missed the files our patches add. Those recipes lose their
# target/ too, so they are built again from the new source. A recipe
# without a stamp yet (the first build with this check) only gets its
# stamp: its untracked files may be the ones its current patches made.
python3 - <<'PY'
import glob, hashlib, json, os, shutil, tomllib
# Recipes whose source/ is a link into another recipe's (`same_as`).
shared = {}
for toml in glob.glob("recipes/**/recipe.toml", recursive=True):
    recipe = os.path.dirname(toml)
    link = os.path.join(recipe, "source")
    if os.path.islink(link):
        target = os.path.normpath(os.path.join(recipe, os.readlink(link)))
        shared.setdefault(os.path.dirname(target), []).append(recipe)
for toml in glob.glob("recipes/**/recipe.toml", recursive=True):
    recipe = os.path.dirname(toml)
    source = os.path.join(recipe, "source")
    if os.path.islink(source) or not os.path.isdir(os.path.join(source, ".git")):
        continue
    try:
        src = tomllib.load(open(toml, "rb")).get("source", {})
    except (OSError, tomllib.TOMLDecodeError):
        continue
    parts = []
    for patch in src.get("patches", []):
        try:
            data = open(os.path.join(recipe, patch), "rb").read()
        except OSError:
            data = b"missing"
        parts.append([patch, hashlib.sha256(data).hexdigest()])
    ident = hashlib.sha256(json.dumps([parts, src.get("script", "")]).encode()).hexdigest()
    stamp = os.path.join(recipe, ".redox-rpi-cook-patches")
    try:
        old = open(stamp).read().strip()
    except OSError:
        old = None
    if old is not None and old != ident:
        shutil.rmtree(source, ignore_errors=True)
        shutil.rmtree(os.path.join(recipe, "target"), ignore_errors=True)
        for user in shared.get(recipe, []):
            shutil.rmtree(os.path.join(user, "target"), ignore_errors=True)
            for ext in ("pkgar", "toml"):
                try:
                    os.remove(f"repo/aarch64-unknown-redox/{os.path.basename(user)}.{ext}")
                except OSError:
                    pass
        users = ", ".join(shared.get(recipe, []))
        print(f"{recipe}: patch set changed since the last build, source removed for a clean patch"
              + (f" (also the build of {users})" if users else ""))
    with open(stamp, "w") as f:
        f.write(ident + "\n")
PY

# A recipe's target/ keeps the package of the recipe that built it, and the
# cookbook publishes it again even when that recipe is gone: an experiment's
# recipe, its patches or its "source" rule (#772, Test 685). Clean every
# recipe whose target/ was made from another recipe, patches or rule than
# this build wants; after the build, stamp what each target/ was made from.
exp_touched=()
for dir in "$ROOT"/patches/experiments/*/recipes/**/; do
    compgen -G "$dir"recipe.toml > /dev/null || compgen -G "$dir"'*.patch' > /dev/null || continue
    rel="${dir#"$ROOT"/patches/experiments/*/recipes/}"
    exp_touched+=(--touched "${rel%/}")
done
exp_applied=()
for exp in "${experiments[@]}"; do
    for file in "$ROOT/patches/experiments/$exp"/recipes/**/recipe.toml; do
        [ -e "$file" ] || continue
        rel="${file#"$ROOT/patches/experiments/$exp/recipes/"}"
        exp_applied+=(--applied "$exp:$(dirname "$rel")")
    done
done
python3 "$ROOT/scripts/package-origins.py" check --config "$cook_config" "${exp_touched[@]}"
# Again: the steps since the first check also write to recipes/.
check_core_recipes

# make only rebuilds packages when repo.tag is older than what it tracks,
# which does not include our patches. The cookbook itself skips unchanged
# recipes, so letting it check every time is cheap.
repo_tag="build/aarch64/$CONFIG_NAME/repo.tag"
rm -f "$repo_tag"
# CI disables the cookbook's terminal UI, which needs a real terminal.
export CI="${CI:-1}"

# A package from upstream's binary repository can depend on packages its
# recipe does not name: cook --with-package-deps follows only the recipe,
# so they never reach the local repository and the installer stops with
# "Package ... not found" (#519: extrautils of 2026-11-16 needs bzip2).
# Cook first, then fetch what the configured packages need, as often as new
# dependencies come in, then build the image (make does not cook again
# while repo.tag is newer than what it tracks).
fetch_package_deps() {
    local repo="repo/aarch64-unknown-redox" round missing
    for round in 1 2 3 4 5; do
        missing="$(
            build/fstools/bin/redox_installer --config="$fs_config" --list-packages 2> /dev/null |
            awk -v repo="$repo" '
                function visit(name,   file, line, deps, n, i) {
                    if (name in seen) return
                    seen[name] = 1
                    file = repo "/" name ".toml"
                    if ((getline line < file) < 0) { missing[name] = 1; return }
                    close(file)
                    while ((getline line < file) > 0) {
                        if (line !~ /^depends = \[/) continue
                        gsub(/^depends = \[|\]|"| /, "", line)
                        n = split(line, deps, ",")
                        for (i = 1; i <= n; i++) if (deps[i] != "") visit(deps[i])
                    }
                    close(file)
                }
                { visit($1) }
                END { for (name in missing) print name }' | sort | paste -sd, -
        )"
        [ -n "$missing" ] || return 0
        echo "packages the binary packages need, not in the local repository: $missing" >&2
        make "r.$missing" "${make_vars[@]}"
    done
    echo "still missing after 5 rounds: $missing" >&2
    return 1
}
# Package store: put back what main already built, right before the cook (the
# steps above clean and rewrite recipes, and the cookbook goes by mtimes).
pkg_store=""
if [ "$use_store" = 1 ]; then
    . "$ROOT/scripts/lab-env.sh"
    pkg_store="${REDOX_PKG_STORE:-}"
fi
if [ "$store_add" = 1 ] && [ -z "$pkg_store" ]; then
    echo "--store-add needs REDOX_PKG_STORE (lab.env) and no --no-store" >&2
    exit 1
fi
store_log="$ROOT/build/pkg-store-$CONFIG_NAME.log"
rm -f "$store_log"
# make fstools fetches redoxfs for the host (host:redoxfs) into the same
# recipes/core/redoxfs/source and applies our patches. The cookbook keeps its
# fetch record per target, so the aarch64 cook then sees an unknown source,
# resets it with `git reset --hard` (which keeps new, untracked files) and
# applies the patches again; a patch that creates a file (redoxfs 0054,
# src/record_cache.rs) then fails, and so did every fresh clone (#1624). So
# when this run builds the host tools, it removes that source afterwards and
# the cook clones it again. Never reset or cleaned in place (#1235). So the
# host tools are built first (before the package-store restore, which would
# build them itself, #1385), and a redoxfs source without an aarch64 build
# next to it is removed: the one make fstools left, or one a failed build left.
# A warm clone has both and skips this.
if [ "${1:-all}" = all ] && [ ! -d build/fstools ]; then
    make fstools "${make_vars[@]}"
fi
if [ "${1:-all}" = all ] && [ -d recipes/core/redoxfs/source ] &&
   [ ! -d recipes/core/redoxfs/target/aarch64-unknown-redox ]; then
    rm -rf recipes/core/redoxfs/source recipes/core/redoxfs/source.tmp
fi

# The host installer writes the image's list of installed packages
# (etc/pkg/packages.toml) with its own copy of redox-pkg. make fstools builds
# it from crates.io, unpinned, and only when build/fstools is missing, so a
# clone kept the installer of its first build, and the image's packages had
# no version in `pkg list` (#1620). Build it here instead: the installer at
# its pin in upstream.lock, with [patch.crates-io] for redox-pkg, pkgar,
# pkgar-core and pkgar-keys onto pkgutils at its pin plus patches/pkgutils/
# (not the experiments' patches, so every image gets the same installer). A
# stamp of both pins, the patch set and the binary builds it again when one
# changes. Default features, as make fstools (FUSE mount; FSTOOLS_NO_MOUNT is
# not used here). make fstools still builds redoxfs, and never touches an
# existing build/fstools.
build_host_installer() {
    local inst_rev pkg_rev sum stamp patch src
    local dir="$REDOX/build/host-installer" bin="$REDOX/build/fstools/bin/redox_installer"
    inst_rev="$(pin installer)"
    pkg_rev="$(pin pkgutils)"
    local -a patches=("$ROOT"/patches/pkgutils/*.patch)
    # "2": bump when this function builds differently, so the stamp changes.
    sum="$({ echo "2 $inst_rev $pkg_rev"; for patch in "${patches[@]}"; do basename "$patch"; cat "$patch"; done; } |
        sha256sum | cut -d' ' -f1)"
    stamp="$REDOX/build/fstools.redox-rpi"
    if [ -x "$bin" ] && [ "$(cat "$stamp" 2>/dev/null)" = "$sum $(sha256sum < "$bin" | cut -d' ' -f1)" ]; then
        return 0
    fi
    [ -d "$REDOX/build/fstools" ] || make fstools "${make_vars[@]}"
    echo "building the host installer $inst_rev with pkgutils $pkg_rev and patches/pkgutils (#1620)" >&2
    rm -rf "$dir" "$stamp"
    mkdir -p "$dir"
    for src in "pkgutils $pkg_rev" "installer $inst_rev"; do
        set -- $src
        git init -q "$dir/$1"
        git -C "$dir/$1" fetch -q --depth 1 "https://gitlab.redox-os.org/redox-os/$1.git" "$2" &&
            git -C "$dir/$1" checkout -q FETCH_HEAD || {
            echo "fetching $1 $2 for the host installer failed" >&2
            rm -rf "$dir"; exit 1
        }
    done
    for patch in "${patches[@]}"; do
        git -C "$dir/pkgutils" -c user.name=redox-rpi -c user.email=build@redox-rpi am -q "$patch" || {
            echo "host installer: $(basename "$patch") does not apply to pkgutils $pkg_rev" >&2
            rm -rf "$dir"; exit 1
        }
    done
    # The installer's Cargo.toml ends with its [patch.crates-io] (ring).
    grep -q '^\[patch.crates-io\]' "$dir/installer/Cargo.toml" ||
        echo '[patch.crates-io]' >> "$dir/installer/Cargo.toml"
    sed -i '/^\[patch.crates-io\]/a\
redox-pkg = { path = "'"$dir"'/pkgutils/pkg-lib" }\
pkgar = { path = "'"$dir"'/pkgutils/pkgar" }\
pkgar-core = { path = "'"$dir"'/pkgutils/pkgar-core" }\
pkgar-keys = { path = "'"$dir"'/pkgutils/pkgar-keys" }' "$dir/installer/Cargo.toml"
    (
        cd "$dir/installer" &&
        env -u RUSTUP_TOOLCHAIN -u CC -u TARGET cargo update -q -p redox-pkg -p pkgar -p pkgar-core -p pkgar-keys &&
        CARGO_TARGET_DIR="$REDOX/build/host-installer-target" env -u RUSTUP_TOOLCHAIN -u CC -u TARGET \
            cargo install -q --root "$REDOX/build/fstools" --path . --locked --force
    ) || { echo "building the host installer failed" >&2; exit 1; }
    echo "$sum $(sha256sum < "$bin" | cut -d' ' -f1)" > "$stamp"
}
if [ "${1:-all}" = all ]; then
    build_host_installer
fi

# The restore uses the cookbook `repo` tool (cook-list, find, fetch). That
# binary is built by the cook below (make fstools), not before the restore,
# so on a fresh clone it does not exist yet and the first build fails in
# pkg-store.py before anything is cooked (#1385). Build it first when missing;
# a warm clone already has it, so the guard skips it.
if [ -n "$pkg_store" ] && [ "${1:-all}" = all ] && [ ! -x target/release/repo ]; then
    echo "building the cookbook tools before the package-store restore (fresh clone)" >&2
    make fstools "${make_vars[@]}"
fi
# Build the sysroot now, from the clean relibc source above, before the store
# restores the static recipes. Restoring base/kernel/redoxfs runs the
# cookbook's `repo fetch`, which resets and re-patches their relibc source, so
# by the time make's sysroot rule runs `repo cook relibc` the files our patches
# create are already there and the patch fails ("already exists", #1259).
# Skipping relibc in the store is not enough on its own: the fetch of a static
# recipe patches relibc all the same. Built here first, from the source just
# removed, the sysroot is up to date and make does not rebuild it, and relibc's
# own package cook finds its target in place. Only with the store on; a plain
# build cooks relibc once and never hits this.
if [ -n "$pkg_store" ] && [ "$rebuild_sysroot" = 1 ] && [ "${1:-all}" = all ]; then
    echo "building the prefix sysroot before the package-store restore (#1259)" >&2
    make prefix "${make_vars[@]}"
fi
if [ -n "$pkg_store" ] && [ "${1:-all}" = all ]; then
    python3 "$ROOT/scripts/pkg-store.py" restore --store "$pkg_store" --config "$cook_config" --log "$store_log" \
        "${store_skip[@]}"
fi
if [ "${1:-all}" = all ]; then
    make "$repo_tag" "${make_vars[@]}"
    fetch_package_deps
    # r.<name> republished the repository after repo.tag was written.
    touch "$repo_tag"
fi
make "${1:-all}" "${make_vars[@]}"
if [ -n "$pkg_only_packages" ] && [ "${1:-all}" = all ]; then
    echo "building the --pkg-only packages (not in the image): $pkg_only_packages"
    pkg_only_vars=("${make_vars[@]/#FILESYSTEM_CONFIG=*/FILESYSTEM_CONFIG=$cook_config}")
    make "r.$pkg_only_packages" "${pkg_only_vars[@]}"
fi
# The manifest (also the copy inside the image, written before the cook)
# lists the patches this build asked for. Stop if a package was made from a
# source without them (#1041). Core recipes: the pinned commit plus exactly
# our patches. Other recipes an experiment patches, many from a tarball:
# its patches, the last ones applied, come off again in reverse order.
check_cooked_sources() {
    local name rel recipe src bad=0 was_dirty="$dirty" head tmp i file
    local -a files
    for name in kernel "${recipes[@]}"; do
        recipe="$REDOX/recipes/core/$name" src="$REDOX/recipes/core/$name/source"
        mapfile -t files < <(patch_files "$name"; extra_patch_files "core/$name")
        if ! compgen -G "$recipe/target/aarch64-unknown-redox/stage*.toml" > /dev/null; then
            [ ${#files[@]} -eq 0 ] || echo "recipes/core/$name: not built, its patches in the manifest are not in this image" >&2
            continue
        fi
        if [ ! -d "$src/.git" ]; then
            [ ${#files[@]} -eq 0 ] && continue
            echo "recipes/core/$name: its package was not built from source, so without our patches" >&2
            bad=1
            continue
        fi
        head="$(git -C "$src" rev-parse HEAD)"
        if [ "$head" != "$(pin "$name")" ]; then
            echo "recipes/core/$name: built from commit $head, not $(pin "$name")" >&2
            bad=1
        fi
        dirty=0
        check_drift "$name" "$src" "${files[@]}"
        # --allow-dirty: a source changed by hand was reported before the cook.
        [ "$dirty" = 0 ] || [ "$was_dirty$allow_dirty" = 11 ] || bad=1
    done
    dirty="$was_dirty"
    while read -r rel; do
        pinned_core "$rel" && continue
        recipe="$REDOX/recipes/$rel" src="$REDOX/recipes/$rel/source"
        if ! compgen -G "$recipe/target/aarch64-unknown-redox/stage*.toml" > /dev/null; then
            echo "recipes/$rel: not built, its patches in the manifest are not in this image" >&2
            continue
        fi
        mapfile -t files < <(extra_patch_files "$rel")
        tmp="$(mktemp -d)"
        sed -n 's|^[-+][-+][-+] [ab]/\([^\t]*\).*|\1|p' "${files[@]}" | sort -u | while read -r file; do
            [ -f "$src/$file" ] || continue
            mkdir -p "$tmp/$(dirname "$file")"
            cp "$src/$file" "$tmp/$file"
        done
        for ((i = ${#files[@]} - 1; i >= 0; i--)); do
            patch -d "$tmp" -p1 -R -f -s < "${files[i]}" > /dev/null 2>&1 && continue
            echo "recipes/$rel: ${files[i]#"$ROOT/patches/"} is not in the source its package was built from" >&2
            bad=1
            break
        done
        rm -rf "$tmp"
    done < "$extra_list"
    [ "$bad" = 0 ] || {
        echo "the manifest lists patches or commits that are not in the packages: no manifest written (#1041)" >&2
        echo "remove source/ and target/ of the recipes named above and build again" >&2
        exit 1
    }
}
check_cooked_sources
python3 "$ROOT/scripts/package-origins.py" stamp --config "$cook_config"
if [ -n "$pkg_store" ]; then
    store_export=(--stamp-only)
    [ "$store_add" = 1 ] && store_export=()
    python3 "$ROOT/scripts/pkg-store.py" export --store "$pkg_store" --config "$cook_config" \
        --build-id "$build_id" "${store_export[@]}"
fi

# The full manifest next to the image: the build inputs, hashes of the main
# outputs and the packages the image was installed from.
image="$REDOX/build/aarch64/$CONFIG_NAME/harddrive.img"
[ -f "$image" ] || exit 0

# A network-boot image must fit the RAM layout of scripts/netboot.sh (#979):
# U-Boot unpacks it into the 256 MiB from 256 MiB on (128 MiB on the Zero 2 W),
# and the live bootloader then copies its RedoxFS into the RAM after it. A
# larger image does not boot, even with redox_gz_addr raised: the copy
# overwrites the image and the bootloader stops with a setup panic
# (docs/netboot.md, Limits).
case "$CONFIG_NAME" in
    minimal|release-netboot) netboot_max_mib=256 ;;
    zero2w) netboot_max_mib=128 ;;
    *) netboot_max_mib="" ;;
esac
if [ -n "$netboot_max_mib" ]; then
    image_bytes="$(wc -c < "$image")"
    if [ "$image_bytes" -gt $((netboot_max_mib << 20)) ]; then
        echo "error: the network-boot image is $((image_bytes >> 20)) MiB, more than the $netboot_max_mib MiB" \
            "a network boot can load (#979, docs/netboot.md, Limits). A config or experiment raises" \
            "filesystem_size; keep it at $netboot_max_mib or less. Image: $image" >&2
        exit 1
    fi
fi

stage_file() {
    find "$REDOX/recipes/core/$1/target" -path "*/stage/$2" 2>/dev/null | head -1
}
# The packages installed in the image: the installer records each one as
# /var/lib/packages/<name>.pkgar_head. Read them from a copy of the image
# through the RedoxFS FUSE tool; without FUSE, fall back to the installer's
# own list (the configured packages, without runtime dependencies).
# (Until 2026-11-11 the manifest listed every package in the cookbook's
# repository, which also has packages of other builds: row 326.)
installed_packages() {
    local mnt copy
    packages=""
    if command -v fusermount > /dev/null && [ -x build/fstools/bin/redoxfs ]; then
        mnt="$(mktemp -d)"
        copy="$(mktemp)"
        cp "$image" "$copy"
        build/fstools/bin/redoxfs -d "$copy" "$mnt" > /dev/null 2>&1 &
        fuse_pid=$!
        for _ in $(seq 1 20); do
            [ -d "$mnt/var/lib/packages" ] && break
            sleep 0.5
        done
        [ -d "$mnt/var/lib/packages" ] &&
            packages="$(ls "$mnt/var/lib/packages" | sed -n 's/\.pkgar_head$//p')"
        fusermount -u "$mnt" 2> /dev/null
        wait "$fuse_pid" 2> /dev/null
        rm -rf "$mnt" "$copy"
    fi
    packages_source="installed in the image (/var/lib/packages)"
    if [ -z "$packages" ]; then
        packages="$(build/fstools/bin/redox_installer --config="$fs_config" --list-packages 2> /dev/null)"
        packages_source="configured (redox_installer --list-packages, without runtime dependencies; no FUSE to read the image)"
    fi
}
installed_packages
[ -n "$packages" ] || { echo "cannot tell the packages in $image" >&2; exit 1; }
# Every configured package must be in the image. The installer can list a
# package and still install nothing for it, when its entry in the local
# repository has no hash (#365: curl = "ignore" in another config).
if [ "$packages_source" = "installed in the image (/var/lib/packages)" ]; then
    missing="$(comm -23 <(build/fstools/bin/redox_installer --config="$fs_config" --list-packages 2> /dev/null | sort) \
        <(sort <<< "$packages") | tr '\n' ' ')"
    if [ -n "${missing// }" ]; then
        echo "configured but not installed in $image: $missing" >&2
        echo "(check their entries in $REDOX/repo/aarch64-unknown-redox/repo.toml)" >&2
        exit 1
    fi
fi
# pkg must be ours, built with patches/pkgutils/, not Redox's prebuilt one:
# that one cannot read a flat repository and exits 0 when it fails. A config
# that loses pkgutils = "source" would ship it without a word (#1500). The
# message is from patches/pkgutils/0001.
if grep -qx pkgutils <<< "$packages" && ! grep -qaF "comes earlier in /etc/pkg.d" "$image"; then
    echo "$image: its pkg is not built from patches/pkgutils/ (Redox's prebuilt pkg, #1500)" >&2
    echo "(config/raspi3bp-sdcard.toml must have pkgutils = \"source\")" >&2
    exit 1
fi

# The path maps above keep the build user's home directory out of what we
# compile (#1029). A release must not name it at all: stop when it is in the
# image (the root filesystem and the boot partition); other images warn.
home_hits="$(grep -caF "$HOME/" "$image" || true)"
if [ "$home_hits" -gt 0 ]; then
    if [ -n "$release" ]; then
        echo "error: $image names the build user's home directory ($home_hits places, #1029);" \
            "strings -a on the image shows where" >&2
        exit 1
    fi
    echo "warning: the image names the build user's home directory ($home_hits places, #1029)" >&2
fi

mkdir -p "$MANIFESTS"
# A release or candidate name is in the file name, as it is not in the build
# ID; a manifest of another image is never replaced (#1191).
image_hash="$(sha256sum < "$image" | cut -d' ' -f1)"
manifest="$(manifest_file "$MANIFESTS" "$image_name-$build_id${release:+-$release}" "$image_hash")"
{
    cat "$manifest_head"
    echo
    echo "[outputs]"
    echo "\"harddrive.img\" = \"$image_hash\""
    for out in kernel:usr/lib/boot/kernel relibc:usr/lib/libc.so \
               bootloader:usr/lib/boot/bootloader.efi bootloader:usr/lib/boot/bootloader-live.efi; do
        file="$(stage_file "${out%%:*}" "${out#*:}")"
        [ -n "$file" ] && echo "\"/${out#*:}\" = \"$(sha256sum < "$file" | cut -d' ' -f1)\""
    done
    libc="$(stage_file relibc usr/lib/libc.so)"
    [ -n "$libc" ] && echo "libc_build_id = \"$(readelf -n "$libc" | awk '/Build ID/ { print $3 }')\""
    # The relibc the static programs were linked with (see static_clean above).
    echo "sysroot_relibc = \"$sysroot_relibc\""
    sysroot_libc="$REDOX/$sysroot/aarch64-unknown-redox/lib/libc.a"
    [ -f "$sysroot_libc" ] && echo "\"sysroot libc.a\" = \"$(sha256sum < "$sysroot_libc" | cut -d' ' -f1)\""
    echo
    echo "# Packages in the image, $packages_source:"
    echo "# version, upstream source commit, package hash."
    echo "[packages]"
    for name in $(sort <<< "$packages"); do
        toml="$REDOX/repo/aarch64-unknown-redox/$name.toml"
        if [ ! -f "$toml" ]; then
            echo "$name = \"? (not in the local repository)\""
            continue
        fi
        awk -v name="$name" -F' = ' '
            $1 == "version" { gsub(/"/, "", $2); v = $2 }
            $1 == "source_identifier" { gsub(/"/, "", $2); s = substr($2, 1, 12) }
            $1 == "blake3" { gsub(/"/, "", $2); b = substr($2, 1, 16) }
            END { printf "%s = \"%s %s %s\"\n", name, v, s, b }' "$toml"
    done
    echo
    store_origins=()
    [ -n "$pkg_store" ] && store_origins=(--store-log "$store_log")
    python3 "$ROOT/scripts/package-origins.py" manifest "${exp_applied[@]}" "${store_origins[@]}" \
        $(sort <<< "$packages")
} > "$manifest"
if [ "$dirty" = 1 ]; then
    cp "$drift_report" "${manifest%.toml}.diff"
fi
ln -sf "$(basename "$manifest")" "$MANIFESTS/$image_name-latest.toml"
rm -f "$manifest_head"
echo "build $build_id, manifest $manifest"
