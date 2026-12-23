#!/usr/bin/env bash
# Make the release image and card from the tested candidate: the candidate's
# network-boot image with only the release name changed, not a new build
# (docs/release-process.md, "Release", step 3; #1286). Then compare the new
# card with the candidate's card and run the candidate checks on it.
# Publishes nothing.
#
# Usage:
#   scripts/release-from-candidate.sh <candidate dir> <v<version>-rc<N>> <out dir>
#
#   <candidate dir>  holds the candidate as built: release-netboot.img,
#                    release-netboot.manifest.toml and the card
#                    redox-rpi-<candidate>.img; only read
#   <out dir>        must not exist. Gets release-netboot.img (also for the Pi
#                    boot, step 7), its manifest, the card
#                    redox-rpi-v<version>.img with its manifest, the files of
#                    the GitHub release in github/, and SHA256SUMS
#
# The clone must be clean and on the tag v<version>, because the boot files
# of the card come from it. Exits with 1 when a check fails.
#
# Needs: what make-sdcard.sh needs, mtools, partx, xz, python3, FUSE and the
# redoxfs of the last build (upstream/redox/build/fstools/bin/redoxfs).

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

die() { echo "release-from-candidate.sh: $*" >&2; exit 1; }
[ $# = 3 ] || { sed -n '2,/^$/s/^# \{0,1\}//p' "$0" >&2; exit 2; }

from="$(cd "$1" && pwd)" || die "no directory $1"
rc="$2"
[[ "$rc" =~ ^v[0-9]+\.[0-9]+\.[0-9]+-rc[0-9]+$ ]] || die "not a candidate name: $rc"
version="${rc%-rc*}"
[ ! -e "$3" ] || die "$3 exists"
tool=tools/redoxfs-file/target/release/redoxfs-file
redoxfs=upstream/redox/build/fstools/bin/redoxfs
oldcard="$from/redox-rpi-$rc.img"
for f in "$from/release-netboot.img" "$from/release-netboot.manifest.toml" "$oldcard" "$redoxfs"; do
    [ -f "$f" ] || die "missing: $f"
done
[ "$(git rev-parse HEAD)" = "$(git rev-parse "$version^{commit}" 2>/dev/null)" ] \
    || die "the clone is not on the tag $version"
[ -z "$(git status --porcelain --untracked-files=no)" ] || die "the clone has changes"
commit="$(sed -n 's/^commit = "\(.*\)"/\1/p' "$from/release-netboot.manifest.toml")"
[ "$commit" = "$(git rev-parse HEAD)" ] || die "the candidate was built from $commit, not from $version"
[ -x "$tool" ] || cargo build --release --manifest-path tools/redoxfs-file/Cargo.toml

mkdir -p "$3/github"
out="$(cd "$3" && pwd)"
work="$(mktemp -d)"
cleanup() {
    for m in "$work"/root-*; do
        if mountpoint -q "$m" 2>/dev/null; then fusermount -u "$m" || true; fi
    done
    sleep 1
    rm -rf "$work"
}
trap cleanup EXIT

echo "== rename $rc to $version"
image="$out/release-netboot.img"
cp "$from/release-netboot.img" "$image"
chmod u+w "$image"
for f in issue redox-rpi-release redox-rpi-manifest; do
    "$tool" "$image" get "/etc/$f" "$work/$f" >/dev/null
    grep -qF -- "$rc" "$work/$f" || die "/etc/$f does not name $rc"
    sed "s/${rc//./\\.}/$version/g" "$work/$f" > "$work/$f.new"
    "$tool" "$image" put "/etc/$f" "$work/$f.new" >/dev/null
    "$tool" "$image" get "/etc/$f" "$work/$f.back" >/dev/null
    cmp "$work/$f.new" "$work/$f.back"
done
old="$(sha256sum < "$from/release-netboot.img" | cut -d' ' -f1)"
new="$(sha256sum < "$image" | cut -d' ' -f1)"
grep -q "\"harddrive.img\" = \"$old\"" "$from/release-netboot.manifest.toml" \
    || die "the candidate's manifest does not belong to its image"
manifest="$out/release-netboot.manifest.toml"
sed -e "s/^release = \"${rc//./\\.}\"/release = \"$version\"/" -e "s/$old/$new/" \
    "$from/release-netboot.manifest.toml" > "$manifest"
build_id="$(sed -n 's/^build_id = "\(.*\)"/\1/p' "$manifest")"
# make-sdcard.sh finds the manifest by the hash of the image.
mkdir -p build/manifests
cp "$manifest" "build/manifests/release-netboot-$build_id-$version.toml"

echo "== card"
card="$out/redox-rpi-$version.img"
# No partition 3 on the candidate's card: made with --data-size 0, the root
# grows to the whole card (#1252).
data=()
[ -n "$(partx -g -o START -n 3 "$oldcard" 2>/dev/null)" ] || data=(--data-size 0)
scripts/make-sdcard.sh --direct "$image" --card-root "${data[@]}" --family redox-rpi --out "$card" > "$work/card.log" 2>&1 \
    || { tail -20 "$work/card.log"; die "make-sdcard.sh failed"; }
cmp "$manifest" "$card.manifest.toml"

echo "== compare with the card of $rc"
# Same partitions (number, start, size): the card was made with the same options.
layout() { partx -g -o NR,START,SECTORS "$1"; }
diff <(layout "$oldcard") <(layout "$card") || die "the partitions differ from the candidate's card"
echo "partitions: same"
part() { # <card> <number> <file>
    local s c
    read -r s c < <(partx -g -o START,SECTORS -n "$2" "$1")
    dd if="$1" of="$3" bs=512 skip="$s" count="$c" status=none
}
for k in old new; do
    [ $k = old ] && c="$oldcard" || c="$card"
    part "$c" 1 "$work/$k.p1"
    part "$c" 2 "$work/$k.p2"
    mkdir "$work/boot-$k" "$work/root-$k"
    mcopy -s -n -i "$work/$k.p1" ::/ "$work/boot-$k/" >/dev/null
    "$redoxfs" "$work/$k.p2" "$work/root-$k" >/dev/null 2>&1 &
    for _ in $(seq 20); do mountpoint -q "$work/root-$k" && break; sleep 0.5; done
    [ -f "$work/root-$k/etc/passwd" ] || die "cannot mount the root of $c"
done
python3 - "$work" <<'PY'
import hashlib, os, stat, sys

work = sys.argv[1]
ALLOWED = {
    "boot": {".uuid"},
    "root": {"etc/issue", "etc/redox-rpi-release", "etc/redox-rpi-manifest"},
}


def scan(root):
    found = {}
    for path, dirs, files in os.walk(root):
        for name in dirs + files:
            full = os.path.join(path, name)
            st = os.lstat(full)
            if stat.S_ISLNK(st.st_mode):
                # the mount point is part of absolute links
                content = os.readlink(full).replace(root, "")
            elif stat.S_ISREG(st.st_mode):
                with open(full, "rb") as f:
                    content = hashlib.file_digest(f, "sha256").hexdigest()
            else:
                content = ""
            found[os.path.relpath(full, root)] = (st.st_mode, st.st_uid, st.st_gid, content)
    return found


bad = False
for part, allowed in ALLOWED.items():
    a, b = scan(f"{work}/{part}-old"), scan(f"{work}/{part}-new")
    only = sorted(set(a) ^ set(b))
    # mode and owner must be the same for the renamed files too
    changed = {k for k in a.keys() & b.keys() if a[k] != b[k]}
    wrong = sorted(only + [k for k in changed if k not in allowed or a[k][:3] != b[k][:3]])
    print(f"{part}: {len(b)} entries, changed: {', '.join(sorted(changed)) or 'none'}")
    if wrong:
        bad = True
        print(f"  FAIL: {', '.join(wrong[:20])}")
sys.exit(bad)
PY

echo "== candidate checks"
fail=0
check() { if [ "$2" = "$3" ]; then echo "ok    $1: $2"; else echo "FAIL  $1: $2, expected $3"; fail=1; fi; }
size="$(stat -c %s "$card")"
check "size at most 1800000000 ($size)" "$([ "$size" -le 1800000000 ] && echo yes || echo no)" yes
check "devshd in partition 1" "$(grep -c -a devshd "$work/new.p1" || true)" 0
check "devshd in partition 2" "$(grep -c -a devshd "$work/new.p2" || true)" 0
check "/usr/bin/devshd" "$([ -e "$work/root-new/usr/bin/devshd" ] && echo there || echo missing)" missing
check "/usr/bin/ion (control)" "$([ -e "$work/root-new/usr/bin/ion" ] && echo there || echo missing)" there
check "RELEASE" "$(sed -n 's/^RELEASE="\(.*\)"/\1/p' "$work/root-new/etc/redox-rpi-release")" "$version"
check "KEYMAP= in cmdline.txt" "$(grep -c KEYMAP= "$work/boot-new/cmdline.txt" || true)" 0
[ $fail = 0 ] || die "a candidate check failed"

echo "== files"
name="redox-rpi-$version-pi3bplus.img"
xz -9 -T2 -k -c "$card" > "$out/github/$name.xz"
cp "$manifest" "$out/github/$name.manifest.toml"
(cd "$out/github" && sha256sum "$name.xz" "$name.manifest.toml" > SHA256SUMS && cat SHA256SUMS)
(cd "$out" && sha256sum -- *.img *.toml > SHA256SUMS && cat SHA256SUMS)
echo "pass. Next: the QEMU boot with an install from the package release (step 3)"
