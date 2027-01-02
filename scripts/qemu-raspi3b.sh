#!/usr/bin/env bash
# Boot a Redox aarch64 image in QEMU's Raspberry Pi 3 machine (raspi3b).
#
# Works on macOS and Linux. Needs qemu-system-aarch64, curl, zstd and shasum
# (or sha256sum).
#
# Usage:
#   scripts/qemu-raspi3b.sh [--kernel <file>] [--image <file> | --daily] [--uboot ours|redox]
#                           [--test [--expect <regex>]... [--timeout <seconds>]]
#
#   Without --image or --daily it boots this clone's own build,
#   upstream/redox/build/aarch64/minimal/harddrive.img (scripts/build-image.sh),
#   and stops if there is none (#550).
#
#   --kernel <file>   replace usr/lib/boot/kernel in a copy of the image
#                     (uses tools/redoxfs-file)
#   --image <file>    boot this image
#   --daily           boot Redox's upstream daily server image (the newest in
#                     $DAILY_URL, or $DAILY_IMAGE) instead. Its own kernel
#                     panics on raspi3b (#550), so use it with --kernel, as CI
#                     does
#   --uboot ours      our U-Boot from scripts/build-uboot.sh (default if built),
#                     with the mainline devicetree adjusted like the config.txt
#                     overlays on a real Pi (PL011 console, SD on Arasan)
#   --uboot redox     the prebuilt U-Boot 2022.07 from Redox (the mirror now
#                     returns 403; use "ours", the default, built by
#                     scripts/build-uboot.sh)
#   --direct <dir|card>
#                     no U-Boot: kernel8.img and initramfs from
#                     scripts/fw-direct-boot.sh in <dir> (issue #15), loaded
#                     the way the Pi firmware does; --image is then only the
#                     SD card, e.g. build/sdcard-direct.img; a cmdline.txt in
#                     <dir> (from a --card-root card) goes to the kernel too.
#                     <card> is a whole card image from make-sdcard.sh
#                     --direct (.img): kernel8.img, initramfs and cmdline.txt
#                     come from its FAT partition, and the card is the SD
#                     card unless --image names another (#839)
#   --append <words>  more kernel command line words with --direct, after
#                     those of cmdline.txt (NAME=value become Redox
#                     environment variables, as on a Pi)
#   --usb-net         attach QEMU's USB network card (CDC Ethernet), with
#                     user networking: guest 10.0.2.15, host 10.0.2.2;
#                     a free host port forwards to devshd in the guest, another
#                     to sshd, starting from DEVSH_PORT (12323) and SSH_PORT
#                     (12222) and stepping up past any in use, so parallel runs
#                     never share a forward (#1693); the chosen ports are
#                     printed as "qemu-raspi3b: devsh on 127.0.0.1:<port>,
#                     ssh on 127.0.0.1:<port>"; QEMU_TFTP=<dir>
#                     serves that directory over TFTP at 10.0.2.2, for network
#                     boot (scripts/netboot.sh --server 10.0.2.2 --tftp-only)
#   --usb-net-socket <group:port>
#                     the same card, but its Ethernet frames travel as UDP
#                     datagrams to this host multicast group (QEMU's socket
#                     netdev) instead of user networking, which drops
#                     multicast; no DHCP there, the guest needs a static
#                     address (patches/experiments/multicast/README.md)
#   --usb-host <vid:pid>
#                     pass this USB device of the host through to the guest,
#                     alone on the root port (no USB keyboard, no --usb-net):
#                     QEMU's hub is full speed, and dwc2d has no split bulk
#                     transfers. Needs read-write access to the device node
#                     (udev rule, see patches/experiments/rtl8152/README.md)
#   --mini-uart <spec>
#                     connect the mini UART (where the Pi's Bluetooth chip
#                     sits) to this QEMU character device instead of
#                     nothing, e.g. tcp:127.0.0.1:12399 for a fake
#                     controller (patches/experiments/bluetooth/)
#   --device <spec>   add this QEMU device (repeatable), e.g.
#                     ds1338,bus=i2c-bus.1,address=0x68 for a clock on I2C
#                     bus 1 (QEMU has no DS3231; the DS1338 has the same
#                     time registers)
#   --append <words>  kernel command line words, as cmdline.txt on a Pi:
#                     QEMU puts them into the devicetree's /chosen bootargs,
#                     e.g. KEYMAP=de (#36)
#   --monitor <path>  QEMU monitor on this Unix socket, e.g. for typing on the
#                     USB keyboard with `sendkey`
#   --qmp <path>      QMP on this Unix socket, e.g. for absolute pointer
#                     events (`input-send-event`)
#   --test            boot without user input and exit 0 once every --expect
#                     pattern appeared on the serial console (default:
#                     "redox login:"), 1 on a kernel panic or timeout.
#                     The console output is kept in images/qemu-test.log.
#   --expect <regex>  extended regex that must appear (repeatable)
#   --run <command>   after the expected patterns, log in as root on the
#                     serial console and run this shell command (repeatable,
#                     implies --test); the output lands in the log, and the
#                     script waits until all commands are done
#   --data            add a RedoxFS data partition as the second GPT entry,
#                     like on the network-boot SD card (scripts/make-sdcard.sh),
#                     so Redox mounts it at /scheme/data. Doubles the SD card;
#                     the image's BIOS entry (unused on aarch64) goes away.
#                     Needs sfdisk (Linux)
#   --sd-size <MiB>   size of QEMU's SD card (a power of two, at least the
#                     image's size); above 2048 the card is SDHC
#   --timeout <s>     give up after this many seconds (default 900)
#
# The bootloader waits for a resolution choice: press Enter. In --test mode
# the script answers it automatically. Exit QEMU with Ctrl-A X.

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
IMAGES="$ROOT/images"
UBOOT_URL="https://gitlab.redox-os.org/Ivan/redox_firmware/-/raw/main/platform/raspberry_pi/rpi3/u-boot-rpi-3-b-plus.bin"
# DAILY_URL and DAILY_IMAGE (a file name there, instead of the newest in the
# listing) let CI use our mirror, release ci-image (#409).
DAILY_URL="${DAILY_URL:-https://static.redox-os.org/img/aarch64}"
BOOT_MENU="Arrow keys and enter select mode"

kernel=""
image=""
daily=no
test=no
expect=()
timeout=900
uboot=""
direct=""
append=""
run=()
sd_size=""
data=no
usb_net=no
usb_host=""
usb_net_socket=""
monitor=(-monitor none)
mini_uart=""
devices=()
append=()
qmp=()
while [ $# -gt 0 ]; do
    case "$1" in
        --kernel) kernel="$(cd "$(dirname "$2")" && pwd)/$(basename "$2")"; shift 2 ;;
        --image) image="$(cd "$(dirname "$2")" && pwd)/$(basename "$2")"; shift 2 ;;
        --daily) daily=yes; shift ;;
        --test) test=yes; shift ;;
        --expect) expect+=("$2"); shift 2 ;;
        --timeout) timeout="$2"; shift 2 ;;
        --run) run+=("$2"); test=yes; shift 2 ;;
        --sd-size) sd_size="$2"; shift 2 ;;
        --data) data=yes; shift ;;
        --uboot) uboot="$2"; shift 2 ;;
        --direct)
            uboot=direct
            if [ -f "$2" ]; then direct_card="$(cd "$(dirname "$2")" && pwd)/$(basename "$2")"; else direct="$(cd "$2" && pwd)"; fi
            shift 2 ;;
        --append) append="$2"; shift 2 ;;
        --usb-net) usb_net=yes; shift ;;
        --usb-net-socket) usb_net=yes; usb_net_socket="$2"; shift 2 ;;
        --usb-host) usb_host="$2"; shift 2 ;;
        --mini-uart) mini_uart="$2"; shift 2 ;;
        --device) devices+=(-device "$2"); shift 2 ;;
        --append) append=("-append" "$2"); shift 2 ;;
        --monitor) monitor=(-monitor "unix:$(cd "$(dirname "$2")" && pwd)/$(basename "$2"),server,nowait"); shift 2 ;;
        --qmp) qmp=(-qmp "unix:$(cd "$(dirname "$2")" && pwd)/$(basename "$2"),server,nowait"); shift 2 ;;
        *) echo "unknown argument: $1" >&2; exit 1 ;;
    esac
done
[ ${#expect[@]} -gt 0 ] || expect=("redox login:")

mkdir -p "$IMAGES"
cd "$IMAGES"

# A whole direct card: its boot files from the FAT partition (partition 1),
# the card itself as the SD card.
if [ -n "${direct_card:-}" ]; then
    command -v mcopy >/dev/null || { echo "--direct <card> needs mtools (mcopy)" >&2; exit 1; }
    p1=$(sfdisk -d "$direct_card" 2>/dev/null | sed -n 's/.*[^0-9]1 : start= *\([0-9]*\),.*/\1/p')
    [ -n "$p1" ] || { echo "$direct_card: no partition 1 (not a card image?)" >&2; exit 1; }
    direct="$IMAGES/direct-card"
    rm -rf "$direct"
    mkdir -p "$direct"
    for f in kernel8.img initramfs cmdline.txt; do
        mcopy -n -i "$direct_card@@$((p1 * 512))" "::$f" "$direct/$f" 2>/dev/null || [ "$f" = cmdline.txt ] ||
            { echo "$direct_card: no $f on the FAT partition" >&2; exit 1; }
    done
    [ -n "$image" ] || image="$direct_card"
fi

sha256() {
    if command -v sha256sum >/dev/null; then sha256sum "$@"; else shasum -a 256 "$@"; fi
}

our_uboot="$ROOT/build/u-boot/u-boot.bin"
if [ -z "$uboot" ]; then
    # Default to our own U-Boot. A missing build/u-boot/u-boot.bin then gives a
    # clear "run scripts/build-uboot.sh" message below, rather than silently
    # falling back to the prebuilt download, which now returns 403 (#1386).
    uboot=ours
fi
case "$uboot" in
    ours|direct)
        [ "$uboot" = direct ] || [ -f "$our_uboot" ] || { echo "$our_uboot missing, run scripts/build-uboot.sh" >&2; exit 1; }
        # Our U-Boot expects the devicetree from the Pi firmware. Use the
        # mainline one and apply what config.txt does on a real Pi:
        # disable-bt (console on the PL011) and mmc (SD card on Arasan).
        cp "$ROOT/build/u-boot/dtb/bcm2837-rpi-3-b-plus.dtb" qemu-3bp.dtb
        fdtput -t s qemu-3bp.dtb /chosen stdout-path "serial0:115200n8"
        fdtput -t s qemu-3bp.dtb /soc/mmc@7e202000 status disabled
        if [ "$uboot" = direct ]; then
            firmware=(-kernel "$direct/kernel8.img" -initrd "$direct/initramfs" -dtb qemu-3bp.dtb)
            # A card-root card names its root in cmdline.txt (REDOXFS_UUID),
            # which the Pi firmware passes in the devicetree; --append adds
            # more words.
            words="$( [ ! -f "$direct/cmdline.txt" ] || tr -d '\r\n' < "$direct/cmdline.txt")"
            words="$words${append:+${words:+ }$append}"
            [ -z "$words" ] || firmware+=(-append "$words")
        else
            firmware=(-kernel "$our_uboot" -dtb qemu-3bp.dtb)
        fi
        # The second serial port is the mini UART, unused without --mini-uart.
        extra_serial=(-serial null)
        ;;
    redox)
        if [ ! -f u-boot-rpi-3-b-plus.bin ] && ! curl -fsSLO "$UBOOT_URL"; then
            echo "downloading the prebuilt U-Boot failed: $UBOOT_URL" >&2
            echo "(the Redox mirror returns 403). Build our own with scripts/build-uboot.sh and use --uboot ours (the default)." >&2
            exit 1
        fi
        firmware=(-kernel u-boot-rpi-3-b-plus.bin)
        extra_serial=()
        ;;
    *) echo "unknown U-Boot: $uboot" >&2; exit 1 ;;
esac
echo "U-Boot: $uboot"
# The mini UART is the second serial port of the raspi machines.
[ -z "$mini_uart" ] || extra_serial=(-serial "$mini_uart")

own_build="$ROOT/upstream/redox/build/aarch64/minimal/harddrive.img"
if [ -n "$image" ] && [ "$daily" = yes ]; then
    echo "--image and --daily do not go together" >&2; exit 1
fi
if [ -z "$image" ] && [ "$daily" = no ]; then
    if [ ! -f "$own_build" ]; then
        echo "no image: $own_build does not exist. Build one with" >&2
        echo "scripts/build-image.sh, or pass --image <file>, or --daily (with --kernel) for" >&2
        echo "Redox's upstream daily image (#550)" >&2
        exit 1
    fi
    image="$own_build"
fi
if [ -z "$image" ]; then
    name="${DAILY_IMAGE:-$(curl -fsSL "$DAILY_URL/" | grep -oE 'redox_server_aarch64_[0-9-]+_[0-9]+_livedisk\.iso\.zst' | sort -u | tail -1)}"
    if [ ! -f "$name" ]; then
        echo "downloading $name"
        curl -fsSLO "$DAILY_URL/$name"
        expected="$(curl -fsSL "$DAILY_URL/SHA256SUM" | grep "$name" | cut -d' ' -f1)"
        echo "$expected  $name" | sha256 -c -
    fi
    image="${name%.zst}"
    [ -f "$image" ] || zstd -dq "$name" -o "$image"
    booted="UPSTREAM daily ${name%.zst}"
    if [ -z "$kernel" ]; then
        booted="$booted with its own kernel"
        echo "warning: booting Redox's UPSTREAM daily image with its own kernel, which panics on raspi3b (#550); not this clone's build" >&2
    fi
else
    booted="${image#"$ROOT"/}"
fi
[ -z "$kernel" ] || booted="$booted, kernel ${kernel#"$ROOT"/}"
[ -z "$direct" ] || booted="$booted, direct ${direct#"$ROOT"/}"
echo "image: $booted"

# Never boot the downloaded image itself, QEMU and redoxfs-file write to it.
cp "$image" run.img
# QEMU's SD card must be a power of two in size (SD card images are not).
size=$(wc -c < run.img)
sd=1
while [ "$sd" -lt "$size" ]; do sd=$((sd * 2)); done
if [ -n "$sd_size" ]; then sd=$((sd_size * 1024 * 1024)); fi
[ "$sd" -eq "$size" ] || truncate -s "$sd" run.img

tool="$ROOT/tools/redoxfs-file/target/release/redoxfs-file"
if [ -n "$kernel" ] || [ "$data" = yes ]; then
    [ -x "$tool" ] || cargo build --release --manifest-path "$ROOT/tools/redoxfs-file/Cargo.toml"
fi
if [ -n "$kernel" ]; then
    "$tool" run.img put usr/lib/boot/kernel "$kernel"
fi

if [ "$data" = yes ]; then
    # Redox mounts the second GPT entry (/scheme/disk.mmc/0p1) at /scheme/data;
    # in the image that is the EFI partition. New table: EFI, a data partition
    # in the second half of the card, then the root filesystem. The bootloader
    # skips RedoxFS partitions without a kernel.
    half=$(($(wc -c < run.img) / 512))
    part() { sfdisk -d run.img | grep "name=\"$1\"" | sed 's/^[^:]*: //'; }
    efi="$(part EFI)" root="$(part REDOX)"
    truncate -s $((half * 1024)) run.img
    rm -f run.data
    truncate -s $(((half - 2048) * 512)) run.data
    echo "Data partition of the QEMU SD card (scripts/qemu-raspi3b.sh --data)." > run.readme
    "$tool" run.data mkfs 7265646f-7872-7069-2d64-617461000001 run.readme > /dev/null
    dd if=run.data of=run.img bs=512 seek="$half" conv=notrunc status=none
    rm -f run.data run.readme
    printf '%s\n' "label: gpt" "$efi" \
        "start=$half, size=$((half - 2048)), type=0FC63DAF-8483-4772-8E79-3D69D8477DE4, uuid=7265646F-7872-7069-2D64-617461000001, name=\"DATA\"" \
        "$root" | sfdisk -q --no-reread --no-tell-kernel run.img
fi

# With --usb-net the guest's devshd (2323) and sshd (22) are forwarded to host
# ports. Pick free ones so two runs on one build host never share a forward: a
# shared forward sends one run's devsh into the other's guest, and a cleanup
# that stops "the QEMU on this port" then kills the wrong run (#1693). Bind-test
# from the requested DEVSH_PORT/SSH_PORT (or the default), step up until free,
# and print the chosen ports so a caller that passed a port can read the one
# actually used when its own was taken.
if [ "$usb_net" = yes ]; then
    free_port() {
        python3 - "$1" <<'PY'
import socket, sys
p = int(sys.argv[1])
for _ in range(500):
    s = socket.socket()
    try:
        s.bind(("127.0.0.1", p)); s.close(); print(p); break
    except OSError:
        s.close(); p += 1
else:
    sys.exit("qemu-raspi3b: no free host port at or above " + sys.argv[1])
PY
    }
    DEVSH_PORT="$(free_port "${DEVSH_PORT:-12323}")" || exit 1
    SSH_PORT="$(free_port "${SSH_PORT:-12222}")" || exit 1
    # free_port releases each port as soon as it finds it, so nothing is bound
    # between the two picks: with two runs racing, the ssh search can land on the
    # devsh port we just chose, and QEMU then refuses the duplicate hostfwd rule
    # (#1693 comment). Re-pick the ssh port above the devsh one when they match.
    [ "$SSH_PORT" != "$DEVSH_PORT" ] || SSH_PORT="$(free_port $((DEVSH_PORT + 1)))" || exit 1
    echo "qemu-raspi3b: devsh on 127.0.0.1:$DEVSH_PORT, ssh on 127.0.0.1:$SSH_PORT"
fi

qemu=(qemu-system-aarch64
    -M raspi3b -smp 4 -m 1024
    "${firmware[@]}"
    -drive file=run.img,if=sd,format=raw
    -display none "${monitor[@]}" ${qmp[@]+"${qmp[@]}"}
    ${devices[@]+"${devices[@]}"} ${append[@]+"${append[@]}"}
    -usb)
if [ -n "$usb_host" ]; then
    if [ "$usb_net" = yes ]; then
        echo "--usb-host and --usb-net do not go together" >&2
        exit 1
    fi
    qemu+=(-device "usb-host,vendorid=0x${usb_host%%:*},productid=0x${usb_host##*:}")
else
    qemu+=(-device usb-kbd)
fi
if [ -n "$usb_net_socket" ]; then
    qemu+=(-netdev "socket,id=usbnet,mcast=$usb_net_socket" -device usb-net,netdev=usbnet)
elif [ "$usb_net" = yes ]; then
    # DEVSH_PORT (picked free above) reaches devshd (port 2323) in the guest,
    # SSH_PORT sshd (port 22).
    qemu+=(-netdev "user,id=usbnet,hostfwd=tcp::${DEVSH_PORT:-12323}-:2323,hostfwd=tcp::${SSH_PORT:-12222}-:22${QEMU_TFTP:+,tftp=$QEMU_TFTP}" -device usb-net,netdev=usbnet)
fi

if [ "$test" = no ]; then
    # QEMU gets the terminal directly, so it switches it to raw mode and keys
    # like Enter reach the guest unchanged. mon:stdio keeps Ctrl-A X working.
    echo "Press Enter at the bootloader's resolution menu. Exit with Ctrl-A X."
    "${qemu[@]}" -serial mon:stdio ${extra_serial[@]+"${extra_serial[@]}"}
    exit
fi

log="$IMAGES/qemu-test.log"
fifo="$IMAGES/qemu-test.in"
rm -f "$log" "$fifo"
mkfifo "$fifo"
"${qemu[@]}" -serial stdio ${extra_serial[@]+"${extra_serial[@]}"} < "$fifo" > "$log" 2>&1 &
pid=$!
exec 3> "$fifo"
trap 'kill $pid 2>/dev/null || true; rm -f "$fifo"' EXIT

menu_answered=no
start=$SECONDS
while true; do
    if [ "$menu_answered" = no ] && grep -aq "$BOOT_MENU" "$log"; then
        printf '\r' >&3
        menu_answered=yes
    fi
    missing=0
    for pattern in "${expect[@]}"; do
        grep -aEq "$pattern" "$log" || missing=$((missing + 1))
    done
    if [ $missing -eq 0 ]; then
        echo "PASS after $((SECONDS - start))s: all expected patterns seen [image: $booted]"
        [ ${#run[@]} -gt 0 ] || exit 0
        break
    fi
    if grep -aq "KERNEL PANIC" "$log"; then
        grep -a -A4 "KERNEL PANIC" "$log" >&2
        echo "FAIL: kernel panic, see $log [image: $booted]" >&2
        exit 1
    fi
    if ! kill -0 $pid 2>/dev/null; then
        echo "FAIL: QEMU exited, see $log [image: $booted]" >&2
        exit 1
    fi
    if [ $((SECONDS - start)) -ge "$timeout" ]; then
        for pattern in "${expect[@]}"; do
            grep -aEq "$pattern" "$log" || echo "missing: $pattern" >&2
        done
        echo "FAIL: timeout after ${timeout}s, see $log [image: $booted]" >&2
        exit 1
    fi
    sleep 2
done

# Log in on the serial console and run the --run commands as one line,
# followed by a marker that only appears in the output, not in the echo of
# the typed line.
wait_for() {
    while ! grep -aq "$1" "$log"; do
        if ! kill -0 $pid 2>/dev/null; then echo "FAIL: QEMU exited, see $log [image: $booted]" >&2; exit 1; fi
        if [ $((SECONDS - start)) -ge "$timeout" ]; then echo "FAIL: timeout waiting for $1 [image: $booted]" >&2; exit 1; fi
        sleep 1
    done
}
sleep 2
printf 'root\r' >&3
wait_for "assword"
# login switches the terminal to no-echo after printing the prompt; keys sent
# before that are lost.
sleep 2
printf 'password\r' >&3
wait_for "root:"
line=""
for cmd in "${run[@]}"; do line="$line$cmd; "; done
printf '%secho RUN-DONE-$((40 + 2))\r' "$line" >&3
wait_for "RUN-DONE-42"
echo "RUN: done after $((SECONDS - start))s, output in $log"

