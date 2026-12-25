#!/usr/bin/env bash
# Publish redox-rpi's own packages as a pkg repository (issue #44).
#
# Takes packages from the cookbook's local repository of the last
# scripts/build-image.sh run, signs them again with the fixed redox-rpi
# repository key and writes them where the build host's HTTP server serves
# them:
#   <out>/id_ed25519.pub.toml                 public key, fetched by pkg
#   <out>/aarch64-unknown-redox/repo.toml     index: package = blake3
#   <out>/aarch64-unknown-redox/<name>.pkgar  and <name>.toml
#
# With --flat all files go straight into <out>, without the target
# directory: the assets of a GitHub release of redox-rpi/pkg, read by pkg
# through a "flat <url>" line in /etc/pkg.d (patches/pkgutils, #1020).
#
# Images built with --experiment pkg-repo have /etc/pkg.d/40_redox-rpi, so
# pkg asks this repository before static.redox-os.org. Packages published
# earlier stay in the index; a new run replaces those it publishes again.
#
# The secret key is created once with
#   cargo install --locked --root build/tools pkgar-keys --version 0.2.4 --features cli
#   build/tools/bin/pkgar-keys gen --plaintext \
#       --skey ~/.config/redox-rpi/pkg-key/id_ed25519.toml \
#       --pkey ~/.config/redox-rpi/pkg-key/id_ed25519.pub.toml
# and never leaves the build host. The pkgar tool is installed on the first
# run (also in the nightly clone) with
#   cargo install --locked --root build/tools pkgar --version 0.2.4 --features cli
#
# Outside the lab: docs/own-package.md shows this with a key and a folder of
# your own (--key-dir, --flat, --out).
#
# Usage:
#   scripts/publish-pkg-repo.sh [--out <dir>] [--flat] [--key-dir <dir>] [<package>...]
#   scripts/publish-pkg-repo.sh [--out <dir>] [--flat] [--key-dir <dir>]
#                               [--image <harddrive.img>] [--closure <package>]...
#                               [--system <version> [--system-repository <line>]]
#
#   --system writes system.toml next to repo.toml, after it: the system
#   version a card updates to with `sysupdate` (tools/sysupdate/README.md,
#   #1518), with the blake3 of the eight packages of the system set as they
#   are in repo.toml. <version> must be the version the release's cards
#   carry (slots/<x>/system-version, the release name). All eight must be in
#   the repository, or nothing is written and the run fails.
#   --system-repository adds the `repository =` line (an /etc/pkg.d line,
#   e.g. "flat https://github.com/redox-rpi/pkg/releases/download/v0.12.0").
#   A system.toml left by an earlier run whose hashes no longer match
#   repo.toml is removed, with a note: sysupdate would refuse it anyway.
#
#   --image publishes every package installed in the image (the
#   [installed] table of its /etc/pkg/packages.toml) and afterwards checks
#   that each one's blake3 in repo.toml is the image's, so `pkg update` on a
#   card of that image replaces nothing (#1135), and that the published
#   packages find their shared libraries on it (check-pkg-libs.py, #1319).
#   Use it for a release with the image of the same build.
#
#   --closure (repeatable) publishes the package and everything it depends on, at any
#   depth (`depends` in each package's .toml), so that a card gets the whole
#   set from one build and not newer libraries from static.redox-os.org
#   (#1019: rpi-desktop). Dependencies the build did not make itself (binary
#   packages from upstream, such as icon themes) are taken from
#   static.redox-os.org as the image's installer takes them, checked with
#   upstream's key and signed again with ours. Run it right after the build.
#
#   default packages: our patched upstream packages and our own tools that
#   exist in the local repository; devshd is never published (unencrypted,
#   for development images only), and nothing from a build with a test-only
#   experiment

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
REDOX="$ROOT/upstream/redox"
TARGET=aarch64-unknown-redox
src="$REDOX/repo/$TARGET"
out=/srv/tftp/pkg
key_dir="$HOME/.config/redox-rpi/pkg-key"
pkgar="$ROOT/build/tools/bin/pkgar"
packages=()
closures=()
image=
upstream_pkg=https://static.redox-os.org/pkg
flat=0
system_version=
system_repository=
# The system set: the packages pkg protects in our builds, plus the boot
# files (tools/sysupdate/README.md).
SYSTEM_SET=(kernel base relibc ion pkgutils libgcc libstdcxx rpi-boot-stub)
while [ $# -gt 0 ]; do
    case "$1" in
        --out) out="$2"; shift 2 ;;
        --flat) flat=1; shift ;;
        --key-dir) key_dir="$2"; shift 2 ;;
        --closure) closures+=("$2"); shift 2 ;;
        --image) image="$2"; shift 2 ;;
        --system) system_version="$2"; shift 2 ;;
        --system-repository) system_repository="$2"; shift 2 ;;
        -*) echo "unknown argument: $1" >&2; exit 1 ;;
        *) packages+=("$1"); shift ;;
    esac
done
[ -n "$system_version" ] || [ -z "$system_repository" ] ||
    { echo "--system-repository needs --system" >&2; exit 1; }
[ ${#closures[@]} -eq 0 ] && [ -z "$image" ] || [ ${#packages[@]} -eq 0 ] ||
    { echo "--closure and --image take no package list" >&2; exit 1; }
[ ${#closures[@]} -gt 0 ] || [ -n "$image" ] || [ ${#packages[@]} -gt 0 ] || packages=(base base-initfs bootloader kernel relibc pkgutils
    redoxfs pkg-persist redox-fatfs2 reboot timesync mdnsd
    ion libgcc libstdcxx rpi-boot-stub)
[ -x "$pkgar" ] || cargo install -q --locked --root "$ROOT/build/tools" pkgar --version 0.2.4 --features cli
[ -f "$key_dir/id_ed25519.toml" ] || { echo "no key in $key_dir; docs/own-package.md shows how to make one" >&2; exit 1; }
build_pkey="$REDOX/build/id_ed25519.pub.toml"
[ -f "$build_pkey" ] || { echo "$build_pkey missing, run scripts/build-image.sh" >&2; exit 1; }
# Build ID of the newest image (its manifest), for repo.toml.
manifest="$(ls -t "$ROOT"/build/manifests/*-latest.toml 2>/dev/null | head -1 || true)"
release="$( [ -n "$manifest" ] && sed -n 's/^build_id = "\(.*\)"/\1/p' "$manifest" || true)"
# Packages of a build with test-only experiments (diagnostics, see
# config/test-experiments.conf) are never published.
if [ -n "$manifest" ]; then
    for exp in $(sed -n 's/^experiments = \[\(.*\)\]/\1/p' "$manifest" | tr -d '",'); do
        if [ -f "$ROOT/patches/experiments/$exp/test-only" ]; then
            echo "the last build has test-only experiment $exp; build with --release or --no-test-experiments first" >&2
            exit 1
        fi
    done
fi

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# --image: the packages installed in the image, by name.
if [ -n "$image" ]; then
    redoxfs_file="$ROOT/tools/redoxfs-file/target/release/redoxfs-file"
    [ -x "$redoxfs_file" ] || { echo "$redoxfs_file missing, build tools/redoxfs-file" >&2; exit 1; }
    "$redoxfs_file" "$image" get /etc/pkg/packages.toml "$work/image-packages.toml" >/dev/null
    mapfile -t image_packages < <(sed -n 's/^\[installed\."\{0,1\}\([^]"]*\)"\{0,1\}\]$/\1/p' "$work/image-packages.toml")
    [ ${#image_packages[@]} -gt 0 ] || { echo "no installed packages in $image" >&2; exit 1; }
    # devshd is never published (see above): a lab image that has it gets
    # its other packages published and checked, with a note.
    for i in "${!image_packages[@]}"; do
        if [ "${image_packages[$i]}" = devshd ]; then
            echo "devshd is on the image, but never published: left out of the image check" >&2
            unset 'image_packages[i]'
        fi
    done
    image_packages=("${image_packages[@]}")
    packages+=("${image_packages[@]}")
fi
# Where the packages and repo.toml go.
if [ "$flat" = 1 ]; then pkgdir="$out"; else pkgdir="$out/$TARGET"; fi
mkdir -p "$pkgdir"

# blake3 of a pkgar archive's entries, as in repo.toml: bytes 96..128 of the
# header (signature 64, public key 32, blake3 32).
header_blake3() {
    od -An -tx1 -j96 -N32 "$1" | tr -d ' \n'
}

# --closure: every package the given one depends on, at any depth. A
# package the build made comes from $src, any other from upstream into
# $work/up (checked with upstream's key below).
up="$work/up"
mkdir -p "$up"
if [ ${#closures[@]} -gt 0 ]; then
    curl -fsS -m 60 -o "$up/id_ed25519.pub.toml" "$upstream_pkg/id_ed25519.pub.toml"
    queue=("${closures[@]}")
    declare -A seen=()
    while [ ${#queue[@]} -gt 0 ]; do
        name="${queue[0]}"; queue=("${queue[@]:1}")
        name="${name%%:*}"
        [ -n "${seen[$name]:-}" ] && continue
        seen[$name]=1
        if [ -f "$src/$name.pkgar" ]; then
            toml="$src/$name.toml"
        else
            for c in "${closures[@]}"; do
                [ "$name" = "$c" ] && { echo "$c is not in $src, build it first" >&2; exit 1; }
            done
            curl -fsS -m 60 -o "$up/$name.toml" "$upstream_pkg/$TARGET/$name.toml" ||
                { echo "$name: neither built nor in $upstream_pkg" >&2; exit 1; }
            curl -fsS -m 600 -o "$up/$name.pkgar" "$upstream_pkg/$TARGET/$name.pkgar"
            toml="$up/$name.toml"
            echo "$name: from upstream" >&2
        fi
        packages+=("$name")
        for dep in $(sed -n 's/^depends = \[\(.*\)\]/\1/p' "$toml" | tr -d '",'); do
            queue+=("$dep")
        done
    done
fi

declare -A done_names=()
for name in "${packages[@]}"; do
    [ -n "${done_names[$name]:-}" ] && continue
    done_names[$name]=1
    [ "$name" = devshd ] && { echo "skipping devshd" >&2; continue; }
    if [ -f "$src/$name.pkgar" ]; then
        from="$src"; from_pkey="$build_pkey"
    elif [ -f "$up/$name.pkgar" ]; then
        from="$up"; from_pkey="$up/id_ed25519.pub.toml"
    else
        echo "skipping $name: not in $src" >&2; continue
    fi
    rm -rf "$work/stage"
    mkdir -p "$work/stage"
    # umask 000: extract applies the umask to the file modes, and the modes
    # are part of the entries the blake3 in repo.toml covers. With 022 or
    # 002 a 0666 file (sopwith's hiscores.txt) changed, and the card's
    # installed hash no longer matched the repository's (#1135).
    (umask 000 && "$pkgar" extract --pkey "$from_pkey" --archive "$from/$name.pkgar" "$work/stage")
    "$pkgar" create --skey "$key_dir/id_ed25519.toml" --archive "$work/$name.pkgar" "$work/stage"
    hash="$(header_blake3 "$work/$name.pkgar")"
    size="$(stat -c %s "$work/$name.pkgar")"
    sed -e "s/^blake3 = .*/blake3 = \"$hash\"/" \
        -e "s/^network_size = .*/network_size = $size/" \
        "$from/$name.toml" > "$work/$name.toml"
    mv "$work/$name.pkgar" "$pkgdir/$name.pkgar"
    mv "$work/$name.toml" "$pkgdir/$name.toml"
    echo "$name $hash"
done

cp "$key_dir/id_ed25519.pub.toml" "$out/id_ed25519.pub.toml"

# The index lists every package in the output directory.
{
    echo "build_id = \"${release:-unknown}\""
    echo
    echo "[packages]"
    for toml in "$pkgdir"/*.toml; do
        name="$(basename "$toml" .toml)"
        # Not packages: the index itself, and the key in a flat repository.
        case "$name" in repo|system|id_ed25519.pub) continue ;; esac
        echo "$name = \"$(sed -n 's/^blake3 = "\(.*\)"/\1/p' "$toml")\""
    done
} > "$work/repo.toml"
mv "$work/repo.toml" "$pkgdir/repo.toml"
echo "repository: $out ($(sed '1,/^\[packages\]/d' "$pkgdir/repo.toml" | grep -c .) packages)"

# system.toml, after repo.toml (also when uploading): the hashes it names
# must be in the index a card then reads.
repo_hash() { sed -n "s/^$1 = \"\(.*\)\"\$/\1/p" "$pkgdir/repo.toml"; }
if [ -n "$system_version" ]; then
    missing=()
    for name in "${SYSTEM_SET[@]}"; do
        [ -n "$(repo_hash "$name")" ] && [ -f "$pkgdir/$name.pkgar" ] || missing+=("$name")
    done
    if [ ${#missing[@]} -gt 0 ]; then
        rm -f "$pkgdir/system.toml"
        echo "system.toml not written: the repository lacks ${missing[*]} of the system set" >&2
        exit 1
    fi
    {
        echo "version = \"$system_version\""
        [ -z "$system_repository" ] || echo "repository = \"$system_repository\""
        echo "[packages]"
        for name in "${SYSTEM_SET[@]}"; do
            echo "$name = \"$(repo_hash "$name")\""
        done
    } > "$work/system.toml"
    mv "$work/system.toml" "$pkgdir/system.toml"
    echo "system.toml: $system_version, ${#SYSTEM_SET[@]} packages"
elif [ -f "$pkgdir/system.toml" ]; then
    for name in "${SYSTEM_SET[@]}"; do
        if [ "$(sed -n "s/^$name = \"\(.*\)\"\$/\1/p" "$pkgdir/system.toml")" != "$(repo_hash "$name")" ]; then
            rm -f "$pkgdir/system.toml"
            echo "removed system.toml: $name changed in this run; publish again with --system" >&2
            break
        fi
    done
fi

# --image: every installed package of the image must have the image's hash
# in the index, or `pkg update` on its cards would replace it (#1135).
if [ -n "$image" ]; then
    bad=0
    for name in "${image_packages[@]}"; do
        want="$(sed -n "/^\[installed\.\"\{0,1\}$name\"\{0,1\}\]\$/,/^\[/s/^blake3 = \"\(.*\)\"/\1/p" "$work/image-packages.toml" | head -1)"
        have="$(sed -n "s/^$name = \"\(.*\)\"/\1/p" "$pkgdir/repo.toml")"
        if [ "$want" != "$have" ]; then
            echo "hash differs from the image: $name (image ${want:0:12}, repo ${have:0:12})" >&2
            bad=1
        fi
    done
    [ "$bad" = 0 ] || exit 1
    echo "image check: ${#image_packages[@]} installed packages, every hash as in repo.toml"
    published=()
    for name in "${!done_names[@]}"; do
        [ -f "$pkgdir/$name.pkgar" ] && published+=("$name")
    done
    "$ROOT/scripts/check-pkg-libs.py" --pkgar "$pkgar" --image "$image" "$out" "${published[@]}"
fi
