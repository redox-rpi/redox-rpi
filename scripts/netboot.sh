#!/usr/bin/env bash
# Prepare a TFTP directory for booting Redox over the network with U-Boot.
#
# Copies the disk image (gzip-compressed) and the live bootloader into
# <tftp-dir>/<dir>/ and compiles config/netboot.cmd into netboot.scr there,
# plus boot.scr: put that on the SD card's FAT partition and U-Boot
# network-boots on its own. Both start with the boot menu
# (config/bootmenu.cmd, #243). Also writes boot-local.scr, the boot.scr for
# cards with Redox on them (scripts/make-sdcard.sh --local): menu with the
# card as default, network boot from this server when chosen.
#
# Run after scripts/build-image.sh and scripts/build-uboot.sh.
#
# Usage:
#   scripts/netboot.sh --server <ip> [--board rpi|zero2w|qemu] [--dir <name>]
#                      [--tftp-dir <dir>] [--image <file>] [--card-root]
#                      [--retry] [--keep-previous]
#   scripts/netboot.sh --back --dir <name> [--tftp-dir <dir>]
#
#   --server <ip>     address of the TFTP server as the board sees it
#                     (QEMU user networking: 10.0.2.2)
#   --board           rpi (default, Pi 3 and 3B+), zero2w (Pi Zero 2 W, 512 MB
#                     RAM, image at most 128 MiB), pi4 (Pi 400 test version,
#                     #299: the RAM addresses of rpi; default directory
#                     pi400) or qemu; selects
#                     the RAM addresses
#   --dir <name>      directory below the TFTP root, so boards with different
#                     images share one server (default: redox, for zero2w
#                     redox-zero2w). The SD card's boot.scr names it.
#   --tftp-dir <dir>  TFTP root (default: build/tftp)
#   --image <file>    disk image (default: the image from build-image.sh, for
#                     zero2w the one from build-image.sh --zero2w)
#   --card-root       the root filesystem is on the SD card (#1320): serve only
#                     the kernel and the initfs of --image, in a small image
#                     with the same RedoxFS UUID and the bootloader without
#                     the live disk in it (scripts/boot-image.sh)
#   --manifest <toml> the build manifest of --image, when its hash is no longer
#                     the one in build/manifests/ (after redoxfs-file uuid)
#   --tftp-only       load everything over TFTP, not HTTP (default for zero2w:
#                     U-Boot's r8152 driver fails to receive the HTTP transfer)
#   --http            use HTTP, with TFTP as fallback (default for rpi, qemu)
#   --menu-delay <s>  seconds the boot menu waits before the default boots
#                     (0 skips the menu, -1 waits for a key; default: 3 on
#                     cards with Redox on them, 0 on network-only cards,
#                     see config/bootmenu.cmd)
#   --tftp-blocksize <bytes>
#                     TFTP block size (default: U-Boot's 1468, for zero2w
#                     512: U-Boot's r8152 driver receives into a 2048-byte
#                     buffer, and two full-size frames that the adapter
#                     packs into one USB transfer overflow it; tested on a
#                     real Zero 2 W)
#   --retry           for Pis in daily use: the card's boot.scr never stops at
#                     the U-Boot prompt. Without network or server it shows
#                     one readable message on the screen and tries again
#                     every 10 seconds (config/netboot-retry.cmd). Needs a new
#                     card once; Ctrl-C ends it
#   --keep-previous   stage into a new directory and exchange it with <dir>
#                     when it is complete; the old one stays as
#                     <dir>.previous. Use it for a directory that only this
#                     script writes: files of others in it go along to
#                     .previous. An image that is staged already replaces
#                     nothing in .previous
#   --back            exchange <dir> and <dir>.previous, so the Pis start the
#                     image before at their next power-on; once more undoes it

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
REDOX="$ROOT/upstream/redox"

server=""
menu_delay=""
card_root=no
manifest=""
board=rpi
tftp="$ROOT/build/tftp"
dir=""
http=""
blocksize=""
image=""
retry=""
keep_previous=""
back=""
while [ $# -gt 0 ]; do
    case "$1" in
        --server) server="$2"; shift 2 ;;
        --board) board="$2"; shift 2 ;;
        --dir) dir="$2"; shift 2 ;;
        --menu-delay) menu_delay="$2"; shift 2 ;;
        --tftp-only) http=0; shift ;;
        --http) http=1; shift ;;
        --card-root) card_root=yes; shift ;;
        --manifest) manifest="$2"; shift 2 ;;
        --tftp-blocksize) blocksize="$2"; shift 2 ;;
        --tftp-dir) tftp="$2"; shift 2 ;;
        --image) image="$2"; shift 2 ;;
        --retry) retry=1; shift ;;
        --keep-previous) keep_previous=1; shift ;;
        --back) back=1; shift ;;
        *) echo "unknown argument: $1" >&2; exit 1 ;;
    esac
done

# The build ID in <dir>'s manifest, for the messages.
staged_id() { sed -n 's/^build_id = "\(.*\)"/\1/p' "$1/manifest.toml" 2>/dev/null | grep . || echo "no manifest"; }

# Exchange <dir> and <dir>.previous.
if [ -n "$back" ]; then
    [ -n "$dir" ] || { echo "--back needs --dir" >&2; exit 1; }
    [ -f "$tftp/$dir/netboot.scr" ] && [ -f "$tftp/$dir.previous/netboot.scr" ] ||
        { echo "no $tftp/$dir.previous to go back to" >&2; exit 1; }
    [ ! -e "$tftp/$dir.swap" ] || { echo "$tftp/$dir.swap is left over from an interrupted run; look at it first" >&2; exit 1; }
    mv "$tftp/$dir" "$tftp/$dir.swap"
    mv "$tftp/$dir.previous" "$tftp/$dir"
    mv "$tftp/$dir.swap" "$tftp/$dir.previous"
    echo "$dir/ is now $(staged_id "$tftp/$dir"), before it was $(staged_id "$tftp/$dir.previous")"
    exit 0
fi
[ -n "$server" ] || { echo "--server is required" >&2; exit 1; }

case "$board" in
    # RAM starts at 0; U-Boot and the firmware live near the top of the first
    # GiB, the kernel is loaded at 0x80000.
    # The compressed image goes right after the 256 MiB disk image.
    rpi|pi4) img_addr=0x10000000; gz_addr=0x20000000; mkimage="$ROOT/build/u-boot/obj/tools/mkimage" ;;
    # 512 MB, less the GPU's share (gpu_mem=16): a 128 MiB image from
    # 128 MiB on, the compressed one after it. U-Boot sits near the top, the
    # Redox bootloader copies the RedoxFS partition into what is left.
    zero2w) img_addr=0x08000000; gz_addr=0x10000000; mkimage="$ROOT/build/u-boot/obj/tools/mkimage" ;;
    # RAM starts at 1 GiB.
    qemu) img_addr=0x50000000; gz_addr=0x60000000; mkimage="$ROOT/build/u-boot-qemu/obj/tools/mkimage" ;;
    *) echo "unknown board: $board" >&2; exit 1 ;;
esac
[ -x "$mkimage" ] || { echo "$mkimage missing, run scripts/build-uboot.sh ${board/zero2w/rpi}" >&2; exit 1; }
if [ -z "$image" ]; then
    if [ "$board" = zero2w ]; then image="$REDOX/build/aarch64/zero2w/harddrive.img"
    else image="$REDOX/build/aarch64/minimal/harddrive.img"; fi
fi
if [ -z "$http" ]; then
    if [ "$board" = zero2w ]; then http=0; else http=1; fi
fi
if [ -z "$blocksize" ] && [ "$board" = zero2w ]; then blocksize=512; fi
if [ "$http" = 1 ]; then http_url="http://$server:8080/"; else http_url=none; fi
if [ -z "$dir" ]; then
    case "$board" in zero2w) dir=redox-zero2w ;; pi4) dir=pi400 ;; *) dir=redox ;; esac
fi

bootloader="$(find "$REDOX/recipes/core/bootloader/target" -path '*stage/usr/lib/boot/bootloader-live.efi' | head -1)"
[ -n "$bootloader" ] || { echo "bootloader-live.efi missing, run scripts/build-image.sh" >&2; exit 1; }

full_image="$image"
if [ "$card_root" = yes ]; then
    work="$(mktemp -d)"
    trap 'rm -rf "$work"' EXIT
    "$ROOT/scripts/boot-image.sh" --image "$image" --out "$work/boot.img"
    image="$work/boot.img"
fi

# Pi 4 and 400: an image over 256 MiB is unpacked at 1 GiB, with the
# compressed one below it. The live bootloader copies the RedoxFS to the top
# of the first GiB, over the compressed image, which is no longer needed, but
# not over the image it reads. Needs more than 1 GiB of RAM.
room=$((gz_addr - img_addr))
if [ "$board" = pi4 ] && [ "$(wc -c < "$image")" -gt "$room" ]; then
    img_addr=0x40000000; gz_addr=0x10000000; room=$((512 << 20))
fi

# U-Boot unpacks the image from gz_addr to img_addr: it must fit in between.
if [ "$(wc -c < "$image")" -gt "$room" ]; then
    echo "$image is larger than $((room >> 20)) MiB, the space U-Boot has for it" >&2
    exit 1
fi

# Where the files are written: <dir> itself, or with --keep-previous a new
# directory that takes its place at the end.
stage="$tftp/$dir"
if [ -n "$keep_previous" ]; then
    stage="$tftp/$dir.new"
    rm -rf "$stage"
fi
mkdir -p "$stage"
rm -f "$stage/harddrive.img"
gzip -9 -c "$image" > "$stage/harddrive.img.gz"
if [ "$card_root" = yes ]; then
    rm -f "$stage/bootloader-live.efi"
else
    cp "$bootloader" "$stage/bootloader-live.efi"
fi

# The build manifest goes with the image it describes (docs/versioning.md).
[ -z "$manifest" ] || [ -f "$manifest" ] || { echo "$manifest missing" >&2; exit 1; }
[ -n "$manifest" ] || manifest="$(grep -l "\"harddrive.img\" = \"$(sha256sum < "$full_image" | cut -d' ' -f1)\"" \
    "$ROOT"/build/manifests/*.toml 2>/dev/null | head -1 || true)"
if [ -n "$manifest" ]; then
    cp "$manifest" "$stage/manifest.toml"
else
    rm -f "$stage/manifest.toml"
    echo "warning: no manifest in build/manifests/ matches $image" >&2
fi

script="$stage/netboot.cmd"
{
    echo "# Generated by scripts/netboot.sh"
    echo "if test -z \"\${redox_server}\"; then setenv redox_server $server; fi"
    echo "if test -z \"\${redox_dir}\"; then setenv redox_dir $dir/; fi"
    echo "if test -z \"\${redox_http}\"; then setenv redox_http $http_url; fi"
    echo "if test -z \"\${redox_img_addr}\"; then setenv redox_img_addr $img_addr; fi"
    echo "if test -z \"\${redox_gz_addr}\"; then setenv redox_gz_addr $gz_addr; fi"
    echo "setenv redox_card_root $card_root"
    if [ -n "$blocksize" ]; then
        echo "if test -z \"\${tftpblocksize}\"; then setenv tftpblocksize $blocksize; fi"
    fi
    if [ "$board" = pi4 ]; then
        # After a failed load (#394): the GENET MIB counters (UMAC + 0x400:
        # frames, FCS and length errors, RX and TX), the RBUF overflow and
        # error counters, and the registers of RX ring 16 (write pointer,
        # producer index with the discard count in bits 31:16, consumer
        # index, ..., read pointer) and EXT_RGMII_OOB_CTRL (bit 16: TXC
        # delay off).
        echo "if test -z \"\${redox_netdiag}\"; then setenv redox_netdiag 'md.l 0xfd580c00 0x60; md.l 0xfd580394 2; md.l 0xfd583000 0xc; md.l 0xfd58008c 1'; fi"
    fi
    if [ -n "$menu_delay" ]; then
        echo "if test -z \"\${redox_menu_delay}\"; then setenv redox_menu_delay $menu_delay; fi"
    fi
    cat "$ROOT/config/bootmenu.cmd"
    cat "$ROOT/config/netboot.cmd"
} > "$script"
"$mkimage" -q -A arm64 -T script -C none -n "redox-rpi netboot" -d "$script" "$stage/netboot.scr"

# boot.scr for the SD card: fetch netboot.scr from the server and run it, so
# changes to the script only need the TFTP side.
if [ -n "$retry" ]; then
    {
        echo "# Generated by scripts/netboot.sh --retry: network boot Redox from $server, $dir/"
        echo "setenv redox_server $server"
        echo "setenv redox_dir $dir/"
        echo "setenv redox_http $http_url"
        cat "$ROOT/config/netboot-retry.cmd"
    } > "$stage/boot.cmd"
else
cat > "$stage/boot.cmd" <<EOF
# Generated by scripts/netboot.sh: network boot Redox from $server, $dir/
usb start
setenv autoload no
dhcp
setenv serverip $server
tftpboot \${scriptaddr} $dir/netboot.scr && source \${scriptaddr}
EOF
fi
"$mkimage" -q -A arm64 -T script -C none -n "redox-rpi boot" -d "$stage/boot.cmd" "$stage/boot.scr"

# boot.scr for cards with Redox on them (make-sdcard.sh --local): the boot
# menu with the card as default; network boot from here when chosen there.
{
    echo "# Generated by scripts/netboot.sh: boot menu, card or network ($server)"
    echo "if test -z \"\${redox_server}\"; then setenv redox_server $server; fi"
    echo "if test -z \"\${redox_dir}\"; then setenv redox_dir $dir/; fi"
    if [ -n "$menu_delay" ]; then
        echo "if test -z \"\${redox_menu_delay}\"; then setenv redox_menu_delay $menu_delay; fi"
    fi
    cat "$ROOT/config/bootmenu.cmd"
    cat <<'EOF'

# The network was chosen: load that directory's netboot.scr, which skips the
# menu (redox_menu_done).
usb start
setenv autoload no
dhcp
setenv serverip ${redox_server}
tftpboot ${scriptaddr} ${redox_dir}netboot.scr && source ${scriptaddr}
EOF
} > "$stage/boot-local.cmd"
"$mkimage" -q -A arm64 -T script -C none -n "redox-rpi boot menu" -d "$stage/boot-local.cmd" "$stage/boot-local.scr"

if [ -n "$keep_previous" ] && [ -d "$tftp/$dir" ]; then
    # A --card-root image is made anew each time; its manifest tells.
    if cmp -s "$stage/harddrive.img.gz" "$tftp/$dir/harddrive.img.gz" ||
        cmp -s "$stage/manifest.toml" "$tftp/$dir/manifest.toml"; then
        # The same image again: what was before it stays .previous.
        mv "$tftp/$dir" "$tftp/$dir.old"
        mv "$stage" "$tftp/$dir"
        rm -rf "$tftp/$dir.old"
    else
        rm -rf "$tftp/$dir.previous"
        mv "$tftp/$dir" "$tftp/$dir.previous"
        mv "$stage" "$tftp/$dir"
    fi
elif [ -n "$keep_previous" ]; then
    mv "$stage" "$tftp/$dir"
fi

echo "TFTP directory ready: $tftp/$dir"
[ -z "$keep_previous" ] || [ ! -d "$tftp/$dir.previous" ] ||
    echo "now $(staged_id "$tftp/$dir"); back to $(staged_id "$tftp/$dir.previous"): scripts/netboot.sh --back --dir $dir --tftp-dir $tftp"
ls -l "$tftp/$dir"
