#!/usr/bin/env bash
# Mount the RedoxFS of a card image on the build host, to look inside it, or
# with --write to add or change files without building the image again
# (#1178). The same as `make mount` / `make unmount` in the upstream Redox
# build, which only knows harddrive.img.
#
# Read-only by default (#1239): redoxfs writes to the filesystem it mounts,
# also when nothing is changed (at the latest when it unmounts), so a plain
# mount of the image itself changes its checksum. Without --write the
# partition is copied to a temporary file and the copy is mounted; the image
# stays byte for byte the same. Changes in such a mount go to the copy and
# are dropped at --unmount.
#
# Mounts with the fstools redoxfs (FUSE): upstream/redox/build/fstools/bin/redoxfs
# after a build in this clone, else $REDOXFS, else redoxfs on the PATH.
# The partition table (MBR or GPT) is read to find the RedoxFS partitions;
# without --part the first one is mounted:
#   --card-root card, --local card   partition 2, the root filesystem
#   network-boot or --direct card    partition 2, the data partition
#   harddrive.img                    partition 3, the root filesystem
# A --card-root card has its data partition as partition 3 (--part 3).
#
# With no image, the most recent of build/sdcard-*.img (scripts/make-sdcard.sh)
# and upstream/redox/build/aarch64/*/harddrive.img (scripts/build-image.sh).
#
# Usage:
#   scripts/mount-image.sh [<image>] [<dir>] [--part <n>] [--dir <dir>] [--write]
#   scripts/mount-image.sh --unmount [<dir>]
#
#   <dir>          mount point (default build/mount)
#   --part <n>     mount partition <n> instead of the first RedoxFS one
#   --write        mount the image itself, so that changes go into it
#   --unmount      sync, unmount, wait until redoxfs has written everything
#                  and exited, and remove the mount point (and the copy of
#                  a read-only mount). After --write, do this before the
#                  image is written to a card or used again.
#
# Needs: FUSE (fusermount on Linux, macFUSE on macOS) and python3.

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"

image=""
dir=""
part=""
unmount=no
write=no
positional=()
while [ $# -gt 0 ]; do
    case "$1" in
        --unmount) unmount=yes; shift ;;
        --write) write=yes; shift ;;
        --part) part="$2"; shift 2 ;;
        --dir) dir="$2"; shift 2 ;;
        -h|--help) sed -n '2,/^$/s/^# \{0,1\}//p' "$0"; exit 0 ;;
        -*) echo "unknown option: $1" >&2; exit 1 ;;
        *) positional+=("$1"); shift ;;
    esac
done

if [ "$unmount" = yes ]; then
    [ "${#positional[@]}" -le 1 ] || { echo "--unmount takes only a directory" >&2; exit 1; }
    [ -n "$dir" ] || dir="${positional[0]:-}"
else
    [ "${#positional[@]}" -le 2 ] || { echo "too many arguments" >&2; exit 1; }
    image="${positional[0]:-}"
    [ -n "$dir" ] || dir="${positional[1]:-}"
fi
[ -n "$dir" ] || dir="$ROOT/build/mount"

# The mount point as an absolute path, so it matches the mount table and
# the redoxfs command line.
abspath() { (cd "$(dirname "$1")" && echo "$(pwd -P)/$(basename "$1")"); }

# Next to the mount point: the path of the copy a read-only mount uses.
copy_note() { echo "$(dirname "$1")/.$(basename "$1").mount-image-copy"; }
drop_copy() {
    local note
    note="$(copy_note "$1")"
    [ -f "$note" ] || return 0
    rm -f "$(cat "$note")" "$note"
}

is_mounted() {
    if command -v mountpoint > /dev/null; then
        mountpoint -q "$1"
    else
        mount | grep -qF " on $1 ("
    fi
}

# PIDs of the redoxfs processes that serve <dir>.
redoxfs_pids() {
    ps -eo pid=,args= | awk -v d="$1" '{
        n = split($2, p, "/"); if (p[n] != "redoxfs") next
        for (i = 3; i <= NF; i++) if ($i == d) { print $1; next }
    }'
}

if [ "$unmount" = yes ]; then
    [ -d "$dir" ] || { echo "$dir: not mounted"; exit 0; }
    dir="$(abspath "$dir")"
    pids="$(redoxfs_pids "$dir")"
    if ! is_mounted "$dir"; then
        echo "$dir: not mounted"
        rmdir "$dir" 2> /dev/null || true
        drop_copy "$dir"
        exit 0
    fi
    sync
    if [ "$(uname)" = Darwin ]; then
        umount "$dir"
    elif command -v fusermount3 > /dev/null; then
        fusermount3 -u "$dir"
    else
        fusermount -u "$dir"
    fi
    # redoxfs writes what it still holds when it exits: the image is
    # complete only after that.
    for pid in $pids; do
        for _ in $(seq 1 300); do
            kill -0 "$pid" 2> /dev/null || break
            sleep 0.1
        done
        if kill -0 "$pid" 2> /dev/null; then
            echo "redoxfs ($pid) has not exited after 30 s: the image may be incomplete" >&2
            exit 1
        fi
    done
    sync
    rmdir "$dir"
    if [ -f "$(copy_note "$dir")" ]; then
        drop_copy "$dir"
        echo "unmounted $dir (read-only: its copy is removed, the image is unchanged)"
    else
        echo "unmounted $dir"
    fi
    exit 0
fi

if [ -z "$image" ]; then
    shopt -s nullglob
    candidates=("$ROOT"/build/sdcard-*.img "$ROOT"/upstream/redox/build/aarch64/*/harddrive.img)
    shopt -u nullglob
    [ "${#candidates[@]}" -gt 0 ] || {
        echo "no image: build one (scripts/build-image.sh, scripts/make-sdcard.sh) or name it" >&2
        exit 1
    }
    image="$(ls -t "${candidates[@]}" | head -1)"
    echo "image: $image (the most recent)"
fi
[ -f "$image" ] || { echo "$image: no such file" >&2; exit 1; }

redoxfs="$ROOT/upstream/redox/build/fstools/bin/redoxfs"
if [ ! -x "$redoxfs" ]; then
    if [ -n "${REDOXFS:-}" ]; then
        redoxfs="$REDOXFS"
    else
        redoxfs="$(command -v redoxfs)" || {
            echo "no redoxfs: build an image in this clone (it builds the fstools) or set REDOXFS" >&2
            exit 1
        }
    fi
fi

# The RedoxFS partitions: number, start in bytes, size in bytes. A file
# that is one RedoxFS without a partition table gives "0 0 <size>".
partitions="$(python3 - "$image" <<'PY'
import struct, sys

SIG = b"RedoxFS\0"
path = sys.argv[1]
with open(path, "rb") as f:
    def read(off, n):
        f.seek(off)
        return f.read(n)

    f.seek(0, 2)
    size = f.tell()
    parts = []
    mbr = read(0, 512)
    if len(mbr) == 512 and mbr[510:512] == b"\x55\xaa":
        entries = [struct.unpack_from("<BBBBBBBBII", mbr, 446 + 16 * i) for i in range(4)]
        if any(e[4] == 0xEE for e in entries):
            hdr = read(512, 92)
            if hdr[:8] == b"EFI PART":
                lba, count, esize = struct.unpack_from("<QII", hdr, 72)
                table = read(lba * 512, count * esize)
                for i in range(count):
                    e = table[i * esize:(i + 1) * esize]
                    if e[:16] == b"\0" * 16:
                        continue
                    first, last = struct.unpack_from("<QQ", e, 32)
                    parts.append((i + 1, first * 512, (last - first + 1) * 512))
        else:
            for i, e in enumerate(entries):
                if e[4] != 0 and e[9] != 0:
                    parts.append((i + 1, e[8] * 512, e[9] * 512))
    for n, start, length in parts:
        if read(start, 8) == SIG:
            print(n, start, length)
    if not parts and read(0, 8) == SIG:
        print(0, 0, size)
PY
)"
[ -n "$partitions" ] || { echo "$image: no RedoxFS partition found" >&2; exit 1; }

if [ -n "$part" ]; then
    line="$(awk -v p="$part" '$1 == p' <<< "$partitions")"
    [ -n "$line" ] || {
        echo "$image: partition $part is not RedoxFS; RedoxFS partitions: $(awk '{print $1}' <<< "$partitions" | tr '\n' ' ')" >&2
        exit 1
    }
else
    line="$(head -1 <<< "$partitions")"
fi
read -r num start length <<< "$line"
[ $((start % 4096)) = 0 ] || { echo "partition $num does not start on a 4 KiB boundary" >&2; exit 1; }

mkdir -p "$dir"
dir="$(abspath "$dir")"
if is_mounted "$dir"; then
    echo "$dir is mounted already: scripts/mount-image.sh --unmount $dir first" >&2
    exit 1
fi
if [ -n "$(ls -A "$dir")" ]; then
    echo "$dir is not empty" >&2
    exit 1
fi

# Read-only: copy the partition to a temporary file and mount that, whole
# (block 0). The note next to the mount point tells --unmount to remove it.
source="$image"
block="$(printf '%x' $((start / 4096)))"
if [ "$write" = no ]; then
    source="$(mktemp "${TMPDIR:-/tmp}/mount-image.XXXXXX")"
    python3 - "$image" "$source" "$start" "$length" <<'PY'
import sys
src, dst, start, length = sys.argv[1], sys.argv[2], int(sys.argv[3]), int(sys.argv[4])
with open(src, "rb") as f, open(dst, "wb") as g:
    f.seek(start)
    while length > 0:
        chunk = f.read(min(length, 8 << 20))
        if not chunk:
            break
        g.write(chunk)
        length -= len(chunk)
PY
    echo "$source" > "$(copy_note "$dir")"
    block=0
fi

# redoxfs starts in the background and returns once the filesystem is
# mounted. The last argument is the block (4 KiB, hex) where it starts.
# Its messages go to a log that is shown only if the mount fails (it
# reports "Failed to set nice value" on every mount as a normal user).
log="$(mktemp)"
"$redoxfs" "$source" "$dir" "$block" > "$log" 2>&1 || true
for _ in $(seq 1 50); do is_mounted "$dir" && break; sleep 0.1; done
if ! is_mounted "$dir"; then
    cat "$log" >&2
    rm -f "$log"
    rmdir "$dir"
    drop_copy "$dir"
    echo "redoxfs did not mount $image" >&2
    exit 1
fi
rm -f "$log"

what="partition $num"; [ "$num" != 0 ] || what="the whole file"
if [ "$write" = yes ]; then
    echo "mounted $what of $image ($((length / 1048576)) MiB) on $dir, read-write"
    echo "unmount before using the image: scripts/mount-image.sh --unmount${dir:+ $dir}"
else
    echo "mounted a copy of $what of $image ($((length / 1048576)) MiB) on $dir, read-only:"
    echo "the image stays unchanged, changes are dropped at unmount (--write to keep them)"
    echo "unmount: scripts/mount-image.sh --unmount${dir:+ $dir}"
fi
