#!/usr/bin/env bash
# Round trip for scripts/mount-image.sh (#1178), on a small card image made
# here: partition 1 a stand-in boot partition, 2 and 3 RedoxFS, the layout
# of a --card-root card. Mounts partition 2, writes a file, unmounts, mounts
# again and reads it back; the same through `make mount` / `make unmount`
# and for partition 3. Checks that the boot partition and the other
# RedoxFS stay as they were. Run in CI (.github/workflows/image-tools.yml).
#
# Usage:
#   scripts/test-mount-image.sh [<work dir>]
#
# Needs: redoxfs and redoxfs-mkfs (fstools of a build in this clone, or on
# the PATH, or REDOXFS / REDOXFS_MKFS), FUSE, sfdisk, python3, make.

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
work="${1:-$(mktemp -d)}"
mkdir -p "$work"
work="$(cd "$work" && pwd)"
fstools="$ROOT/upstream/redox/build/fstools/bin"
mkfs="${REDOXFS_MKFS:-}"
[ -n "$mkfs" ] || { [ -x "$fstools/redoxfs-mkfs" ] && mkfs="$fstools/redoxfs-mkfs"; } || mkfs="$(command -v redoxfs-mkfs)"

img="$work/card.img"
mnt="$work/mnt"
fail=0
check() {
    if eval "$2"; then echo "PASS $1"; else echo "FAIL $1"; fail=1; fi
}
cleanup() {
    "$ROOT/scripts/mount-image.sh" --unmount "$mnt" > /dev/null 2>&1 || true
    "$ROOT/scripts/mount-image.sh" --unmount "$ROOT/build/mount" > /dev/null 2>&1 || true
}
trap cleanup EXIT

# The card: 1 MiB gap, boot 1–64 MiB (random bytes), RedoxFS 64–96 MiB
# and 96–128 MiB.
rm -f "$img"
truncate -s 128M "$img"
printf 'label: dos\nstart=2048, size=129024, type=c\nstart=131072, size=65536, type=83\nstart=196608, size=65536, type=83\n' |
    sfdisk -q "$img"
dd if=/dev/urandom of="$img" bs=1M seek=1 count=63 conv=notrunc status=none
for n in 2 3; do
    rm -f "$work/p$n.fs"
    truncate -s 32M "$work/p$n.fs"
    "$mkfs" "$work/p$n.fs" > /dev/null
    dd if="$work/p$n.fs" of="$img" bs=1M seek=$((32 * n)) conv=notrunc status=none
done
boot_sum() { dd if="$img" bs=1M skip=1 count=63 status=none | sha256sum | cut -d' ' -f1; }
part_sum() { dd if="$img" bs=1M skip="$1" count=32 status=none | sha256sum | cut -d' ' -f1; }
boot_before="$(boot_sum)"
p3_before="$(part_sum 96)"

# 1. Partition 2 (the default): write, unmount, mount again, read.
"$ROOT/scripts/mount-image.sh" "$img" "$mnt"
echo "hello from the build host" > "$mnt/added.txt"
mkdir "$mnt/dir"; cp "$0" "$mnt/dir/script"
"$ROOT/scripts/mount-image.sh" --unmount "$mnt"
check "mount point removed after unmount" '[ ! -e "$mnt" ]'
check "partition 3 unchanged" '[ "$(part_sum 96)" = "$p3_before" ]'
"$ROOT/scripts/mount-image.sh" "$img" "$mnt"
check "file there after mounting again" 'grep -qx "hello from the build host" "$mnt/added.txt"'
check "copied file the same" 'cmp -s "$0" "$mnt/dir/script"'
"$ROOT/scripts/mount-image.sh" --unmount "$mnt"

# 2. The make wrappers, default mount point build/mount.
make -s -C "$ROOT" mount IMAGE="$img"
echo "via make" > "$ROOT/build/mount/make.txt"
make -s -C "$ROOT" unmount
check "make unmount removed build/mount" '[ ! -e "$ROOT/build/mount" ]'
"$ROOT/scripts/mount-image.sh" "$img" "$mnt"
check "file written via make mount there" 'grep -qx "via make" "$mnt/make.txt"'
check "earlier file still there" '[ -f "$mnt/added.txt" ]'
"$ROOT/scripts/mount-image.sh" --unmount "$mnt"

# 3. Partition 3 with --part: its own filesystem.
"$ROOT/scripts/mount-image.sh" "$img" "$mnt" --part 3
check "partition 3 has none of partition 2's files" '[ ! -e "$mnt/added.txt" ]'
echo "data" > "$mnt/data.txt"
"$ROOT/scripts/mount-image.sh" --unmount "$mnt"
"$ROOT/scripts/mount-image.sh" "$img" "$mnt" --part 3
check "partition 3 file there after mounting again" 'grep -qx data "$mnt/data.txt"'
"$ROOT/scripts/mount-image.sh" --unmount "$mnt"

# 4. Errors.
check "--part 1 (not RedoxFS) refused" '! "$ROOT/scripts/mount-image.sh" "$img" "$mnt" --part 1 2> /dev/null'
check "unmount of a directory not mounted is fine" '"$ROOT/scripts/mount-image.sh" --unmount "$mnt" > /dev/null'
check "boot partition unchanged" '[ "$(boot_sum)" = "$boot_before" ]'

[ "$fail" = 0 ] && echo "all passed" || echo "some checks failed"
exit "$fail"
