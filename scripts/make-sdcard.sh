#!/usr/bin/env bash
# Create an SD card image for the Raspberry Pi 3, 3B+ and Zero 2 W: for network
# boot (default), with Redox on the card (--local), or started straight by
# the Pi firmware without U-Boot (--direct).
#
# Network boot:
# Partition 1 (FAT32, 63 MiB; --boot-size) holds the Raspberry Pi firmware, our U-Boot,
# config.txt and a boot script. Redox itself comes from the TFTP server on
# every boot (see scripts/netboot.sh), so a new build needs no new card.
# Partition 2 is a RedoxFS data partition that Redox mounts at /scheme/data, for
# everything that should survive a reboot. Redox mounts it by position
# (/scheme/disk.mmc/0p1, see config/raspi3bp.toml); it also has a fixed UUID
# (DATA_UUID) so tools can recognize it.
#
# Local boot (--local <harddrive.img>, built by scripts/build-image.sh --sdcard):
# partition 1 additionally holds the Redox bootloader as EFI/BOOT/BOOTAA64.EFI,
# which U-Boot starts; partition 2 is the Redox root filesystem from the image.
# boot.scr is the boot menu (boot-local.scr from scripts/netboot.sh, #243):
# this card by default, network boot when chosen. Without it U-Boot picks the
# target by itself and may boot from the network.
#
# Direct boot (--direct <harddrive.img>, experimental, issue #15): partition 1
# holds the firmware, kernel8.img (tools/rpi-boot-stub with the kernel built
# in) and the initramfs (initfs plus the RedoxFS partition of the image, which
# runs from RAM as with network boot), made by scripts/fw-direct-boot.sh.
# config.txt starts kernel8.img instead of U-Boot. Partition 2 is the data
# partition, as for network boot. With --card-root the root filesystem is on
# the card instead of part of the initramfs, and cmdline.txt names its UUID:
# it no longer takes RAM (#786), and changes to it survive a reboot. The
# layout is then partition 1 boot, partition 2 root (its files plus
# --root-free), partition 3 data, small and last: on the first boot growfs
# (base patch 0155, #24) extends it and its RedoxFS to the end of the card,
# so the image stays small and the whole card is used.
# With --data-size 0 there is no data partition and the root grows instead:
# the release card from v0.11.0 on (#1252).
#
# Needs: curl, sfdisk, partx, mtools, cargo (builds tools/redoxfs-file).
# Run scripts/build-uboot.sh first, and for network boot
# scripts/netboot.sh --server <ip>.
#
# Usage:
#   scripts/make-sdcard.sh [--tftp-dir <dir>] [--dir <name>] [--out <file>]
#                          [--boot-size <MiB>] [--data-size <MiB>]
#                          [--board pi4]
#   scripts/make-sdcard.sh --local <harddrive.img> [--out <file>]
#   scripts/make-sdcard.sh --direct <harddrive.img> [--out <file>] [--data-size <MiB>]
#                          [--card-root [--slots]]
#   all three also take [--family <name>]
#   --local also takes [--live], [--board pi4] and [--boot-version <name>]
#
#   --keymap <name>    keyboard layout at boot, written as KEYMAP=<name> into
#                      cmdline.txt (#36): de for German. Default: none,
#                      the layout is US. Release cards use the default;
#                      internal cards (lab, test, homenode, visit) pass
#                      --keymap de
#   --serial <level>   serial console, written as SERIAL=<level> into
#                      cmdline.txt (#619): verbose (as without it), quiet
#                      (errors, warnings and a few milestone lines with ms
#                      since power-on) or off (errors and warnings only, no
#                      login on the serial port). Default: none, verbose.
#                      Which value a release card uses is the maintainer's
#                      choice; lab, test and internal cards leave it out
#   --card-root        with --direct: the root filesystem on the card
#                      (partition 2) instead of in RAM, the data partition
#                      last (partition 3, /scheme/disk.mmc/0p2), where it
#                      grows to the end of the card on the first boot. The
#                      data partition starts at 64 MiB unless --data-size
#                      says otherwise. With --data-size 0 there is none: the
#                      root is last and grows to the end of the card (#1252;
#                      only for an image without 60_data.service, such as
#                      release-netboot)
#   --slots            with --card-root: the boot files in two boot slots
#                      on the FAT partition, for the system update (#1512,
#                      #1514, docs/topics/system-update.md). slots/a/ holds
#                      kernel8.img, initramfs, cmdline.txt, the devicetrees,
#                      overlays/ and system-version (the build ID); slots/b/
#                      is empty until an update fills it. config.txt picks
#                      the slot with os_prefix=slots/a/: the firmware then
#                      takes all of these from that folder. Firmware files
#                      and config.txt stay outside the slots. Each slot's
#                      cmdline.txt has BOOT_SLOT=<a|b> and SYSTEM_VERSION=,
#                      so the system knows which slot and version it started
#                      from. Slot a's kernel8.img comes
#                      from the image's rpi-boot-stub package if it has it
#   --root-free <MiB>  with --card-root: free space in the root filesystem
#                      (default 128); the root partition is its files plus
#                      this. It grows later only with --data-size 0
#   --live             with --local: the live bootloader (bootloader-live.efi)
#                      as BOOTAA64.EFI, which copies the root filesystem into
#                      RAM, as network boot does; for boards without an SD
#                      card driver in Redox (Pi 400, #299)
#   --manifest <toml>  the build manifest of the image, when its hash is no
#                      longer the one in build/manifests/ (after
#                      redoxfs-file uuid)
#   --boot-version <name>
#                      with --local: kernel and initfs come from the server,
#                      everything else is on the card (#1320). boot.scr is
#                      the one of --dir (netboot.sh --retry), which loads
#                      <dir>/<name>/; the name is in redox-boot.txt on
#                      partition 1. When the server is missing, the card
#                      starts its own kernel (redox-bootloader.efi). The root
#                      is the last partition, so growfs grows it to the end
#                      of the card
#   --board pi4        a card for the Pi 4 family (Pi 400, Pi 4B, CM4): the
#                      BCM2711 firmware files and config/config-pi4.txt
#                      instead of the Pi 3 ones (test version, #299)
#
#   --dir <name>       the directory of scripts/netboot.sh --dir whose boot.scr
#                      goes on the card (default redox; redox-zero2w for the
#                      Zero 2 W image)
#   --boot-size <MiB>  size of the boot area, partition 1 plus the first MiB
#                      (default 64). The files need about 12 MiB; below 48 the
#                      partition is FAT16, which the Pi firmware reads as well.
#                      With --data-size 0 this is the whole image: 32 fits a
#                      64 MB card.
#   --data-size <MiB>  size of the data partition (default 960, 0 for none;
#                      64 with --card-root). Only on a --card-root card does
#                      it grow with the card (growfs); otherwise pick the
#                      size you want to use.
#
# Also writes <out>.xz (a few MiB, the data partition is mostly zeros), which
# Raspberry Pi Imager ("Use custom") or SwiftFlash flashes directly. Or write
# <out> with dd.
#
# Partition 1 gets a `.uuid` file naming the image for SwiftFlash
# (github.com/zehrer/SwiftFlashCLI, docs/uuid-file.md): only the image block,
# never a device or flash UUID. VERSION in the environment sets its version
# (default: git describe), --family its id (default sdcard-netboot,
# sdcard-redox or sdcard-direct). scripts/publish-sdcard.sh rewrites it with
# the published family and version.

set -euo pipefail

BOOT_MIB=64
DATA_UUID="7265646f-7872-7069-2d64-617461000001"

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
. "$ROOT/scripts/rpi-firmware.sh"
tftp="$ROOT/build/tftp"
dir=redox
out="$ROOT/build/sdcard-netboot.img"
data_mib=
root_free_mib=128
image=
direct=
family=
live=
boot_version=
manifest=
card_root=
slots=
board=pi3
keymap=
serial=
while [ $# -gt 0 ]; do
    case "$1" in
        --tftp-dir) tftp="$2"; shift 2 ;;
        --dir) dir="$2"; shift 2 ;;
        --boot-size) BOOT_MIB="$2"; shift 2 ;;
        --out) out="$2"; shift 2 ;;
        --data-size) data_mib="$2"; shift 2 ;;
        --root-free) root_free_mib="$2"; shift 2 ;;
        --local) image="$2"; shift 2 ;;
        --direct) direct="$2"; shift 2 ;;
        --family) family="$2"; shift 2 ;;
        --live) live=yes; shift ;;
        --boot-version) boot_version="$2"; shift 2 ;;
        --manifest) manifest="$2"; shift 2 ;;
        --card-root) card_root=yes; shift ;;
        --slots) slots=yes; shift ;;
        --board) board="$2"; shift 2 ;;
        --keymap) keymap="$2"; shift 2 ;;
        --serial)
            case "$2" in
                verbose|quiet|off) serial="$2" ;;
                *) echo "--serial: verbose, quiet or off, not '$2'" >&2; exit 1 ;;
            esac
            shift 2 ;;
        *) echo "unknown argument: $1" >&2; exit 1 ;;
    esac
done

case "$board" in
    pi3) config_txt="$ROOT/config/config.txt" ;;
    pi4)
        config_txt="$ROOT/config/config-pi4.txt"
        FIRMWARE_FILES=("${PI4_FIRMWARE_FILES[@]}") ;;
    *) echo "unknown board: $board" >&2; exit 1 ;;
esac
[ -z "$manifest" ] || [ -f "$manifest" ] || { echo "$manifest missing" >&2; exit 1; }
if [ -n "$boot_version" ]; then
    [ -n "$image" ] && [ -z "$live" ] || { echo "--boot-version needs --local, without --live" >&2; exit 1; }
    [[ "$boot_version" =~ ^[A-Za-z0-9][A-Za-z0-9._+-]*$ ]] || { echo "--boot-version: letters, digits and . _ + - only" >&2; exit 1; }
fi
if [ -n "$live" ]; then
    [ -n "$image" ] || { echo "--live needs --local" >&2; exit 1; }
    live_efi="$(find "$ROOT/upstream/redox/recipes/core/bootloader/target" -path '*stage/usr/lib/boot/bootloader-live.efi' | head -1)"
    [ -n "$live_efi" ] || { echo "bootloader-live.efi missing, run scripts/build-image.sh" >&2; exit 1; }
fi

[ -z "$slots" ] || [ -n "$card_root" ] || { echo "--slots needs --direct --card-root" >&2; exit 1; }
[ -z "$slots" ] || [ "$board" = pi3 ] || { echo "--slots: only for the Pi 3 family for now (#1512)" >&2; exit 1; }
if [ -n "$card_root" ]; then
    [ -n "$direct" ] || { echo "--card-root needs --direct" >&2; exit 1; }
    # Small: growfs extends it to the end of the card on the first boot.
    [ -n "$data_mib" ] || data_mib=64
    # growfs grows the last partition. With --data-size 0 that is the root:
    # it gets the whole card, and there is no /scheme/data (#1252).
fi
[ -n "$data_mib" ] || data_mib=960

uboot="$ROOT/build/u-boot/u-boot.bin"
bootscr="$tftp/$dir/boot.scr"
if [ -n "$direct" ]; then
    [ -z "$image" ] || { echo "--local and --direct do not go together" >&2; exit 1; }
    fw="$ROOT/build/fw-direct"
    "$ROOT/scripts/fw-direct-boot.sh" --image "$direct" --out "$fw" --board "$board" ${card_root:+--card-root}
    if [ -n "$card_root" ]; then
        # The root filesystem from fw-direct-boot.sh's copy of the image,
        # whose banner says "direct".
        read -r root_start root_sectors < <(partx -g -o START,SECTORS -n 3 "$fw/harddrive.img")
        # The data partition is mounted at /scheme/data by 60_data.service,
        # which config/raspi3bp.toml has but the release image
        # (config/raspi3bp-release-netboot.toml) leaves out on purpose
        # (Pi test 733). On a card-root card the data partition is the third
        # one (/scheme/disk.mmc/0p2); the image's own unit names the second
        # one (0p1), which is the root partition here, so the root always
        # gets this unit. The release image has no /usr/bin/redoxfs, so the
        # unit runs the initfs's.
        tool="$ROOT/tools/redoxfs-file/target/release/redoxfs-file"
        [ -x "$tool" ] || cargo build --release --manifest-path "$ROOT/tools/redoxfs-file/Cargo.toml"
        unit=/usr/lib/init.d/60_data.service
        if "$tool" "$fw/harddrive.img" get "$unit" "$fw/60_data.service" >/dev/null 2>&1; then
            has_unit=yes
        else
            has_unit=
        fi
        # Without a data partition there is no unit either: the tools then keep
        # their settings in /etc and /var, as with an SD image (--sdcard).
        if [ "$data_mib" = 0 ] && [ -n "$has_unit" ]; then
            echo "--data-size 0: the image has $unit, use a release-netboot image" >&2
            exit 1
        fi
        cat > "$fw/60_data.service" <<'UNIT'
[unit]
description = "Data partition on the SD card"
requires_weak = ["00_base.target"]

[service]
cmd = "/scheme/initfs/bin/redoxfs"
args = ["/scheme/disk.mmc/0p2", "data"]
type = "oneshot"
UNIT
        [ "$data_mib" = 0 ] || "$tool" "$fw/harddrive.img" put "$unit" "$fw/60_data.service" >/dev/null
        rm -f "$fw/60_data.service"
        # The root filesystem in its own file, shrunk to what its files use
        # (redoxfs-resize min), then grown by --root-free.
        resize="$ROOT/upstream/redox/build/fstools/bin/redoxfs-resize"
        [ -x "$resize" ] || { echo "$resize missing, run scripts/build-image.sh first" >&2; exit 1; }
        root_fs="$out.root"
        rm -f "$root_fs"
        dd if="$fw/harddrive.img" of="$root_fs" bs=512 skip="$root_start" count="$root_sectors" status=none
        "$resize" "$root_fs" min >/dev/null
        # Its size, from the newest of the 256 headers at the start.
        fs_bytes=$(python3 - "$root_fs" <<'PY'
import struct, sys
ring = open(sys.argv[1], "rb").read(256 * 4096)
headers = [ring[i:i + 4096] for i in range(0, len(ring), 4096) if ring[i:i + 8] == b"RedoxFS\0"]
newest = max(headers, key=lambda h: struct.unpack_from("<Q", h, 40)[0])
print(struct.unpack_from("<Q", newest, 32)[0])
PY
)
        root_mib=$((((fs_bytes + (1 << 20) - 1) >> 20) + root_free_mib))
        truncate -s "${root_mib}M" "$root_fs"
        "$resize" "$root_fs" max >/dev/null
        root_sectors=$((root_mib * 2048))
        echo "make-sdcard: root partition ${root_mib} MiB ($((fs_bytes >> 20)) MiB of files, ${root_free_mib} MiB free)"
    fi
    # Room for the initramfs and the firmware files.
    min_mib=$((($(wc -c < "$fw/initramfs") >> 20) + 32))
    # With --slots room for two sets: the one written now and the update's.
    [ -z "$slots" ] || min_mib=$((((($(wc -c < "$fw/initramfs") + $(wc -c < "$fw/kernel8.img")) * 2) >> 20) + 32))
    [ "$BOOT_MIB" -ge "$min_mib" ] || BOOT_MIB=$min_mib
    [ "$out" != "$ROOT/build/sdcard-netboot.img" ] || out="$ROOT/build/sdcard-direct.img"
elif [ ! -f "$uboot" ]; then
    echo "$uboot missing, run scripts/build-uboot.sh" >&2
    exit 1
fi
if [ -n "$direct" ]; then
    :   # the boot files come from scripts/fw-direct-boot.sh above
elif [ -n "$image" ]; then
    [ -f "$image" ] || { echo "$image missing, run scripts/build-image.sh --sdcard" >&2; exit 1; }
    # The image's EFI partition (2) and RedoxFS partition (3), in sectors.
    read -r efi_start _ < <(partx -g -o START,SECTORS -n 2 "$image")
    read -r root_start root_sectors < <(partx -g -o START,SECTORS -n 3 "$image")
    data_mib=$(((root_sectors + 2047) / 2048))
    [ "$out" != "$ROOT/build/sdcard-netboot.img" ] || out="$ROOT/build/sdcard-redox.img"
    bootscr="$tftp/$dir/boot-local.scr"
    [ -z "$boot_version" ] || bootscr="$tftp/$dir/boot.scr"
    [ -f "$bootscr" ] || { echo "$bootscr missing, run scripts/netboot.sh --server <ip> --dir $dir" >&2; exit 1; }
else
    [ -f "$bootscr" ] || { echo "$bootscr missing, run scripts/netboot.sh --server <ip> --dir $dir" >&2; exit 1; }
fi

fetch_firmware "$ROOT"
cache="$firmware_cache"

tool="$ROOT/tools/redoxfs-file/target/release/redoxfs-file"
if [ -z "$image" ] && [ "$data_mib" -gt 0 ] && [ ! -x "$tool" ]; then
    cargo build --release --manifest-path "$ROOT/tools/redoxfs-file/Cargo.toml"
fi

# MBR, since the Pi boot ROM reads MBR only: FAT32 boot partition from 1 MiB
# to 64 MiB (FAT16 below 48 MiB, see --boot-size), then the data or root partition (type da, "non-FS data"; Redox
# finds its filesystems by content).
# FAT32 needs at least about 33 MiB; a smaller partition gets FAT16.
if [ "$BOOT_MIB" -ge 48 ]; then fat32=-F; fat_type=c; else fat32=; fat_type=e; fi
rm -f "$out"
[ -n "$card_root" ] || root_mib=0
truncate -s "$((BOOT_MIB + data_mib + root_mib))M" "$out"
{
    echo "start=2048, size=$(((BOOT_MIB - 1) * 2048)), type=$fat_type, bootable"
    if [ -n "$card_root" ]; then
        # Root, then data last if there is one: growfs grows the last partition.
        echo "start=$((BOOT_MIB * 2048)), size=$((root_mib * 2048)), type=da"
        [ "$data_mib" = 0 ] || echo "start=$(((BOOT_MIB + root_mib) * 2048)), type=da"
    elif [ "$data_mib" -gt 0 ]; then
        echo "start=$((BOOT_MIB * 2048)), type=da"
    fi
} | sfdisk -q "$out"

# Build the FAT partition in its own file, so it cannot grow past its size.
fat="$out.fat"
rm -f "$fat"
truncate -s "$((BOOT_MIB - 1))M" "$fat"
mformat -i "$fat" $fat32 -v REDOXBOOT ::

for file in "${FIRMWARE_FILES[@]}"; do
    [ "$(dirname "$file")" = . ] || mmd -i "$fat" -D s "::$(dirname "$file")" 2>/dev/null || true
    mcopy -i "$fat" "$cache/$file" "::$file"
done
if [ -n "$direct" ]; then
    # The firmware starts the stub and loads the initramfs right after it.
    # The Pi 4 firmware would load a 64-bit kernel at 0x200000; the stub is
    # linked for 0x80000 (tools/rpi-boot-stub/link.ld, #1372).
    load=
    [ "$board" = pi3 ] || load='\nkernel_address=0x80000'
    sed -e 's/^# Start U-Boot on the ARM cores/# Start rpi-boot-stub (kernel8.img, issue #15) on the ARM cores/' \
        -e "s/^kernel=u-boot.bin\$/kernel=kernel8.img$load\\ninitramfs initramfs followkernel/" \
        "$config_txt" > "$out.config"
    grep -q '^kernel=kernel8.img$' "$out.config" || { echo "$config_txt has no kernel=u-boot.bin line" >&2; exit 1; }
    if [ -n "$slots" ]; then
        # The active boot slot (#1514): the firmware takes the kernel, the
        # initramfs, cmdline.txt, the devicetree and the overlays from it.
        sed -i '/^initramfs initramfs followkernel$/a # Boot slot (system update, #1512): slots/a/ or slots/b/\nos_prefix=slots/a/' "$out.config"
        grep -q '^os_prefix=slots/a/$' "$out.config" || { echo "no os_prefix line in config.txt" >&2; exit 1; }
        # Whole sectors of 512 bytes, as sysupdate writes it (tools/sysupdate
        # pad_config, #1517): its switch of the slot then rewrites the file
        # in place, and only the sector with the os_prefix line changes.
        note='# padded to whole sectors: sysupdate switches the slot in place '
        min=$(($(wc -c < "$out.config") + ${#note} + 1))
        room=$(((min + 511) / 512 * 512 - min))
        { printf '%s' "$note"; printf '%*s' "$room" '' | tr ' ' '.'; echo; } >> "$out.config"
        [ $(($(wc -c < "$out.config") % 512)) -eq 0 ] || { echo "config.txt is not whole sectors" >&2; exit 1; }
    fi
    mcopy -i "$fat" "$out.config" ::config.txt
    rm -f "$out.config"
else
    mcopy -i "$fat" "$config_txt" ::config.txt
fi
if [ -n "$direct" ]; then image_id=sdcard-direct
elif [ -n "$image" ]; then image_id=sdcard-redox; else image_id=sdcard-netboot; fi
[ -z "$family" ] || image_id="$family"
cat > "$out.uuid" <<EOF
{
  "schemaVersion": 1,
  "image": {
    "id": "$image_id",
    "name": "Redox OS for Raspberry Pi (redox-rpi)",
    "version": "${VERSION:-$(git -C "$ROOT" describe --tags --match 'v[0-9]*' --always --dirty)}",
    "build": "$(date -u +%Y-%m-%dT%H:%M:%SZ)",
    "commit": "$(git -C "$ROOT" rev-parse --short HEAD)"
  }
}
EOF
mcopy -i "$fat" "$out.uuid" ::.uuid
rm -f "$out.uuid"
# Where the boot files go: the root of the FAT, or boot slot a.
slot_dir=
if [ -n "$slots" ]; then
    slot_dir=slots/a/
    mmd -i "$fat" ::slots ::slots/a ::slots/b ::slots/a/overlays
    for file in "${FIRMWARE_FILES[@]}"; do
        case "$file" in
            *.dtb|overlays/*) mcopy -i "$fat" "$cache/$file" "::$slot_dir$file" ;;
        esac
    done
    slot_version="${VERSION:-$(git -C "$ROOT" describe --tags --match 'v[0-9]*' --always --dirty)}"
    echo "$slot_version" > "$out.version"
    mcopy -i "$fat" "$out.version" "::${slot_dir}system-version"
    rm -f "$out.version"
fi
if [ -n "$slots" ]; then
    # Slot a from the image's rpi-boot-stub package when it has one (#1514):
    # the same file the system update later copies into slot b.
    "$ROOT/tools/redoxfs-file/target/release/redoxfs-file" "$fw/harddrive.img" \
        get usr/lib/boot/rpi/kernel8.img "$fw/kernel8-package.img" >/dev/null 2>&1 \
        && mv "$fw/kernel8-package.img" "$fw/kernel8.img" \
        && echo "make-sdcard: slot a's kernel8.img from the rpi-boot-stub package" || rm -f "$fw/kernel8-package.img"
fi
if [ -n "$direct" ]; then
    mcopy -i "$fat" "$fw/kernel8.img" "::${slot_dir}kernel8.img"
    mcopy -i "$fat" "$fw/initramfs" "::${slot_dir}initramfs"
elif [ -n "$image" ]; then
    mcopy -i "$fat" "$uboot" ::u-boot.bin
    if [ -n "$boot_version" ]; then
        echo "redox_version=$boot_version" > "$out.version"
        mcopy -i "$fat" "$out.version" ::redox-boot.txt
        rm -f "$out.version"
        # Without the server boot.scr starts the kernel on the card with it.
        mcopy -i "$image@@$((efi_start * 512))" ::EFI/BOOT/BOOTAA64.EFI "$out.efi"
        mcopy -i "$fat" "$out.efi" ::redox-bootloader.efi
        rm -f "$out.efi"
    else
        efi="$out.efi"
        rm -rf "$efi"
        mcopy -s -i "$image@@$((efi_start * 512))" ::EFI "$efi"
        [ -z "$live" ] || cp "$live_efi" "$efi/BOOT/BOOTAA64.EFI"
        mcopy -s -i "$fat" "$efi" ::EFI
        rm -rf "$efi"
    fi
    mcopy -i "$fat" "$bootscr" ::boot.scr
else
    mcopy -i "$fat" "$uboot" ::u-boot.bin
    mcopy -i "$fat" "$bootscr" ::boot.scr
fi
# Keyboard layout at boot (#36): --keymap <name> writes KEYMAP=<name>, which
# inputd takes from the command line; the firmware reads it from cmdline.txt.
# Without it the layout is US (release cards). Another name there (inputd
# --keymaps lists them) changes it after flashing. A direct-boot card with
# its root on the card has its root partition in this file too.
cmdline="${keymap:+KEYMAP=$keymap}"
# Serial console level (#619), next to it in the same file.
cmdline="${cmdline}${serial:+${cmdline:+ }SERIAL=$serial}"
if [ -n "$direct" ] && [ -f "$fw/cmdline.txt" ]; then
    cmdline="$(cat "$fw/cmdline.txt")${cmdline:+ $cmdline}"
fi
# The slot and its system version: sysswap in the initfs, which cannot read
# the FAT, learns the version from here (#1516); a fallback to slot a then
# moves the root back to it.
[ -z "$slots" ] || cmdline="${cmdline:+$cmdline }BOOT_SLOT=a SYSTEM_VERSION=$slot_version"
echo "$cmdline" > "$out.cmdline"
mcopy -i "$fat" "$out.cmdline" "::${slot_dir}cmdline.txt"
rm -f "$out.cmdline"
echo "Boot partition:"
mdir -i "$fat" -/ ::
dd if="$fat" of="$out" bs=1M seek=1 conv=notrunc status=none
rm -f "$fat"

if [ -n "$image" ]; then
    dd if="$image" of="$out" bs=512 skip="$root_start" count="$root_sectors" \
        seek="$((BOOT_MIB * 2048))" conv=notrunc status=none
elif [ "$data_mib" -gt 0 ]; then
    data="$out.data"
    rm -f "$data"
    truncate -s "${data_mib}M" "$data"
    printf '%s\n' \
        "This is the data partition of a redox-rpi SD card (https://github.com/redox-rpi)." \
        "Redox mounts it at /scheme/data. Everything stored here survives a reboot." \
        > "$out.readme"
    "$tool" "$data" mkfs "$DATA_UUID" "$out.readme" >/dev/null
    rm -f "$out.readme"
    # On a card-root card the data partition comes after the root.
    dd if="$data" of="$out" bs=1M seek="$((BOOT_MIB + root_mib))" conv=notrunc status=none
    rm -f "$data"
fi
if [ -n "$card_root" ]; then
    dd if="$root_fs" of="$out" bs=1M seek="$BOOT_MIB" conv=notrunc status=none
    rm -f "$root_fs"
fi

# The build manifest goes with the image it describes (docs/versioning.md).
if [ -n "$image$direct" ]; then
    [ -n "$manifest" ] || manifest="$(grep -l "\"harddrive.img\" = \"$(sha256sum < "$image$direct" | cut -d' ' -f1)\"" \
        "$ROOT"/build/manifests/*.toml 2>/dev/null | head -1 || true)"
    if [ -n "$manifest" ]; then
        cp "$manifest" "$out.manifest.toml"
    else
        echo "warning: no manifest in build/manifests/ matches $image$direct" >&2
    fi
fi

xz -T0 -6 -k -f "$out"

echo "SD card image: $out"
echo "compressed:    $out.xz ($(du -h "$out.xz" | cut -f1))"
sfdisk -l "$out" | tail -n +8
