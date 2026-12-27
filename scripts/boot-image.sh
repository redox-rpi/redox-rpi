#!/usr/bin/env bash
# Make the small disk image for a network boot with the root filesystem on
# the SD card (#1320): only the kernel and the initfs of a full image, in a
# RedoxFS with the same UUID as the full image's. The Redox bootloader loads
# both from it and passes the UUID on, and the initfs then mounts the
# partition with that UUID, which is the one on the card.
#
# The bootloader is in the image too, in a FAT partition: it searches the disk
# it was started from first. Started from anywhere else it may find the card
# first and load the kernel that is installed there, not the server's.
#
# The RedoxFS starts at 3 MiB, not at 2: the bootloader also looks for one at
# 2 MiB of a whole disk and would pass that offset on.
#
# Usage: scripts/boot-image.sh --image <harddrive.img> --out <boot.img>
#
# Needs a build in this clone (the host tools) and mtools. The bootloader is
# the one of the full image, so the image may come from another clone.

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
ar="$ROOT/upstream/redox/build/fstools/bin/redoxfs-ar"
tool="$ROOT/tools/redoxfs-file/target/release/redoxfs-file"

image="" out=""
while [ $# -gt 0 ]; do
    case "$1" in
        --image) image="$2"; shift 2 ;;
        --out) out="$2"; shift 2 ;;
        *) echo "unknown argument: $1" >&2; exit 1 ;;
    esac
done
[ -n "$image" ] && [ -n "$out" ] || { echo "usage: $0 --image <harddrive.img> --out <boot.img>" >&2; exit 1; }
[ -x "$ar" ] || { echo "$ar missing, run scripts/build-image.sh" >&2; exit 1; }
cargo build -q --release --manifest-path "$ROOT/tools/redoxfs-file/Cargo.toml"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/fs/usr/lib/boot"
for file in kernel initfs; do
    "$tool" "$image" get "usr/lib/boot/$file" "$work/fs/usr/lib/boot/$file" > /dev/null
done
uuid="$("$tool" "$image" uuid)"
efi_start=$(sfdisk -d "$image" | awk -F'[=,]' '/name="EFI"/ {gsub(/ /,"",$2); print $2}')
[ -n "$efi_start" ] || { echo "no EFI partition in $image" >&2; exit 1; }
loader="$work/bootloader.efi"
mcopy -i "$image@@$((efi_start * 512))" ::EFI/BOOT/BOOTAA64.EFI "$loader"

# Room for RedoxFS itself, then whole MiB.
mib=$(($(du -sm --apparent-size "$work/fs" | cut -f1) + 8))
truncate -s "${mib}M" "$work/root.fs"
"$ar" "$work/root.fs" "$work/fs" > /dev/null
[ "$("$tool" "$work/root.fs" uuid "$uuid")" = "$uuid" ]

rm -f "$out"
truncate -s "$((mib + 4))M" "$out"
printf '%s\n' 'label: gpt' \
    'start=2048, size=4096, type=C12A7328-F81F-11D2-BA4B-00A0C93EC93B, name="EFI"' \
    "start=6144, size=$((mib * 2048)), type=0FC63DAF-8483-4772-8E79-3D69D8477DE4, name=\"REDOX\"" |
    sfdisk -q --no-reread --no-tell-kernel "$out"
dd if="$work/root.fs" of="$out" bs=1M seek=3 conv=notrunc status=none
mformat -i "$out@@1M" -T 4096 -h 64 -s 32 ::
mmd -i "$out@@1M" ::/EFI ::/EFI/BOOT
mcopy -i "$out@@1M" "$loader" ::/EFI/BOOT/BOOTAA64.EFI
for file in kernel initfs; do
    "$tool" "$out" get "usr/lib/boot/$file" "$work/back" > /dev/null
    cmp "$work/back" "$work/fs/usr/lib/boot/$file"
done
echo "boot image: $out, $((mib + 4)) MiB, root on the card with UUID $uuid"
