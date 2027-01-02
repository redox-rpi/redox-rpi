#!/usr/bin/env bash
# Wi-Fi from a file (#1337) in QEMU, on a --card-root card as the release
# card is made (scripts/make-sdcard.sh --direct --card-root --data-size 0):
#
#   1. wifi.txt with a passphrase that is too short (CRLF): the boot says
#      which line and why, the file stays, the settings do not change.
#   2. A valid wifi.txt in UTF-16 with a BOM, and macOS's ._wifi.txt: the
#      settings are in /etc/net/config.toml (mode 600), both files are gone
#      from the boot partition, the passphrase is in no block of it, and
#      kernel8.img and initramfs are byte for byte the same.
#   3. No file: nothing happens. `net-setup wifi from <file>` takes a file
#      typed on the Pi.
#
# QEMU has no Wi-Fi chip, so this shows the settings, not the join. The
# names and passphrases are made up. Without fsck.fat on the build host,
# the boot partition is kept as <work>/boot.part for `fsck_msdos -n` on a
# Mac.
#
# Needs an image with the package wifi (scripts/build-image.sh
# --release-netboot --experiment wifi), what make-sdcard.sh --direct needs,
# and mtools. One QEMU per clone (images/run.img).
#
# Usage:
#   scripts/test-wifi-file.sh <harddrive.img> [<work dir>]

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
image="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
work="${2:-$(mktemp -d)}"
mkdir -p "$work"
work="$(cd "$work" && pwd)"
card="$work/card.img"
log="$ROOT/images/qemu-test.log"
fail=0
check() {
    if eval "$2"; then echo "PASS $1"; else echo "FAIL $1"; fail=1; fi
}

"$ROOT/scripts/make-sdcard.sh" --direct "$image" --card-root --data-size 0 --out "$card" > "$work/card.log" 2>&1 \
    || { tail -20 "$work/card.log"; exit 1; }
start="$(partx -g -o START -n 1 "$card")"
sectors="$(partx -g -o SECTORS -n 1 "$card")"
fat="$card@@$((start * 512))"
direct="$work/direct"
rm -rf "$direct"
mkdir -p "$direct"
mcopy -n -i "$fat" ::/kernel8.img ::/initramfs "$direct/"
mcopy -n -i "$fat" ::/cmdline.txt "$direct/" 2>/dev/null || true
sums() { mcopy -n -i "$fat" ::/kernel8.img - | sha256sum | cut -c1-64; mcopy -n -i "$fat" ::/initramfs - | sha256sum | cut -c1-64; }
sums_before="$(sums)"
on_card() { mdir -b -i "$fat" ::/ 2>/dev/null | grep -ci "/$1\$" || true; }
put() { # <name> <file>
    mcopy -o -i "$fat" "$2" "::/$1"
}
boot_part() { dd if="$card" bs=512 skip="$start" count="$sectors" status=none; }

# One boot of the card; the card keeps what the boot wrote.
boot() { # <name> <qemu args>...
    local name="$1"
    shift
    echo "== boot: $name"
    "$ROOT/scripts/qemu-raspi3b.sh" --direct "$direct" --image "$card" --timeout 900 "$@" > "$work/$name.out" 2>&1 \
        || { echo "FAIL $name: QEMU run"; tail -15 "$work/$name.out"; fail=1; }
    cp "$log" "$work/$name.log"
    cp "$ROOT/images/run.img" "$card"
}

# 1. Too short a passphrase.
printf 'ssid=Example net\r\npsk=short\r\n' > "$work/bad.txt"
put wifi.txt "$work/bad.txt"
# Each count is printed as Cn=<count>: the commands run on one console line,
# between boot messages.
count() { grep -a -o "C$1=[0-9]*" "$work/$2.log" | tail -1; }
boot bad --run "echo C1=\$(grep -c 'Example net' /etc/net/config.toml)"
check "bad file: the line and the reason" 'grep -q "net-setup: wifi.txt: passphrase of 5 characters, needs 8 to 63; nothing changed" "$work/bad.log"'
check "bad file: nothing from the file in the log" '! grep -q "Example net\|short" <(grep "net-setup" "$work/bad.log")'
check "bad file: it stays" '[ "$(on_card wifi.txt)" = 1 ]'
check "bad file: settings unchanged" '[ "$(count 1 bad)" = C1=0 ]'

# 2. A valid file in UTF-16 (Notepad's "Unicode"), with ._wifi.txt.
python3 -c 'import sys; sys.stdout.buffer.write("ssid=Example net\r\npsk=example passphrase\r\n".encode("utf-16"))' > "$work/good.txt"
printf 'mac resource fork' > "$work/dot.txt"
put wifi.txt "$work/good.txt"
put ._wifi.txt "$work/dot.txt"
boot good --run "echo C1=\$(grep -c '^ssid = \"Example net\"' /etc/net/config.toml)" \
    --run "echo C2=\$(grep -c '^psk = \"example passphrase\"' /etc/net/config.toml)" \
    --run "echo C3=\$(grep -c '^wifi = \"on\"' /etc/net/config.toml)" --run "ls -l /etc/net/config.toml"
check "good file: taken" 'grep -q "net-setup: Wi-Fi settings taken from wifi.txt on the boot partition (network name 11 bytes, passphrase 18 bytes)" "$work/good.log"'
check "good file: overwritten and deleted" 'grep -q "net-setup: wifi.txt overwritten and deleted" "$work/good.log"'
check "good file: name, passphrase and wifi on in config.toml" '[ "$(count 1 good) $(count 2 good) $(count 3 good)" = "C1=1 C2=1 C3=1" ]'
check "good file: no dhcpd line at boot" '! grep -q "net-setup: dhcpd" "$work/good.log"'
check "good file: config.toml mode 600" 'grep -aq "^-rw------- .*/etc/net/config.toml" "$work/good.log"'
check "good file: gone from the card" '[ "$(on_card wifi.txt)" = 0 ]'
check "good file: ._wifi.txt gone" '[ "$(on_card ._wifi.txt)" = 0 ]'
utf16="$(printf 'example passphrase' | iconv -t UTF-16LE | xxd -p | tr -d '\n')"
check "good file: passphrase in no block of the boot partition" '! boot_part | xxd -p | tr -d "\n" | grep -q "$utf16"'
check "good file: kernel8.img and initramfs unchanged" '[ "$(sums)" = "$sums_before" ]'
check "good file: volume marked clean" '[ $(($(boot_part | dd bs=1 skip=$((0x41)) count=1 status=none | od -An -tu1) & 1)) = 0 ]'

# 3. No file; a file typed on the Pi.
boot none --run "echo ssid=Other example > /tmp/w.txt" --run "echo psk=other passphrase >> /tmp/w.txt" \
    --run "net-setup wifi from /tmp/w.txt" --run "echo C1=\$(grep -c '^ssid = \"Other example\"' /etc/net/config.toml)"
check "no file: no line at boot" '! grep -q "net-setup: .*boot partition" "$work/none.log"'
check "from <file>: taken" 'grep -q "net-setup: from /tmp/w.txt: network name 13 bytes, passphrase 16 bytes" "$work/none.log"'
check "from <file>: in config.toml" '[ "$(count 1 none)" = C1=1 ]'
check "kernel8.img and initramfs still unchanged" '[ "$(sums)" = "$sums_before" ]'

boot_part > "$work/boot.part"
echo "boot partition: $work/boot.part (fsck_msdos -n on a Mac)"
[ "$fail" = 0 ] && echo "ALL PASS" || echo "SOME FAILED"
exit "$fail"
