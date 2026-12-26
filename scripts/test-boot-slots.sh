#!/usr/bin/env bash
# Checks a card made with scripts/make-sdcard.sh --direct --card-root --slots
# (#1514, docs/topics/system-update.md) and boots each boot slot in QEMU.
#
# 1. Layout: config.txt has os_prefix=slots/a/; slots/a/ has kernel8.img,
#    initramfs, cmdline.txt (with BOOT_SLOT=a), the devicetrees, overlays/
#    and system-version; slots/b/ is empty; the free space takes a second
#    slot.
# 2. Slot a: boots to the login prompt with slot a's kernel8.img, initramfs
#    and cmdline.txt, and BOOT_SLOT=a reaches the system.
# 3. Slot b: in a copy of the card, slot a copied to slots/b/, its
#    cmdline.txt set to BOOT_SLOT=b and config.txt to os_prefix=slots/b/, as
#    an update will do; boots the same, with BOOT_SLOT=b.
#
# QEMU runs no Pi firmware, so it does not read config.txt: this script
# loads the slot's files the way the firmware does with os_prefix. That the
# firmware follows os_prefix is a Pi row.
#
# Usage: scripts/test-boot-slots.sh <card.img> [--work <dir>]
# Exits 0 when every check passes. Uses scripts/qemu-raspi3b.sh, so one run
# per clone at a time (images/run.img).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
card=
work=
while [ $# -gt 0 ]; do
    case "$1" in
        --work) work="$2"; shift 2 ;;
        -*) echo "unknown argument: $1" >&2; exit 1 ;;
        *) card="$1"; shift ;;
    esac
done
[ -f "$card" ] || { echo "usage: scripts/test-boot-slots.sh <card.img> [--work <dir>]" >&2; exit 1; }
[ -n "$work" ] || work="$(mktemp -d)"
mkdir -p "$work"
work="$(cd "$work" && pwd)"
fails=0
check() {
    if [ "$2" = "$3" ]; then echo "ok   $1"; else echo "FAIL $1: '$2', expected '$3'"; fails=$((fails + 1)); fi
}

# The FAT partition starts at 1 MiB (make-sdcard.sh).
fat="$card@@1M"
config="$(mtype -i "$fat" ::config.txt)"
check "config.txt names slot a" "$(grep -c '^os_prefix=slots/a/$' <<< "$config")" 1
check "no kernel8.img outside the slots" "$(mdir -b -i "$fat" ::kernel8.img 2>/dev/null | wc -l)" 0
for file in kernel8.img initramfs cmdline.txt system-version bcm2710-rpi-3-b-plus.dtb \
    bcm2710-rpi-zero-2-w.dtb overlays/disable-bt.dtbo overlays/mmc.dtbo; do
    check "slots/a/$file" "$(mdir -b -i "$fat" "::slots/a/$file" 2>/dev/null | wc -l)" 1
done
check "slots/b/ empty" "$(mdir -b -i "$fat" ::slots/b 2>/dev/null | wc -l)" 0
check "slot a's cmdline.txt has BOOT_SLOT=a" "$(mtype -i "$fat" ::slots/a/cmdline.txt | grep -c 'BOOT_SLOT=a\( \|$\)')" 1
# mdir prints sizes with spaces between the thousands ("14 047 110 bytes").
slot_bytes=$(mdir -i "$fat" -/ ::slots/a | awk '/^Total files listed/ {getline; sub(/.*files/, ""); sub(/ *bytes.*/, ""); gsub(/[^0-9]/, ""); print}')
free_bytes=$(mdir -i "$fat" :: | awk '/bytes free/ {sub(/ *bytes free.*/, ""); gsub(/[^0-9]/, ""); print}')
echo "     slot a: $slot_bytes bytes, free: $free_bytes bytes"
check "a second slot fits" "$([ "$free_bytes" -gt "$slot_bytes" ] && echo yes)" yes

# Boot one slot: its kernel8.img, initramfs and cmdline.txt, as the firmware
# loads them with os_prefix=slots/<slot>/.
boot_slot() {
    local slot="$1" image="$2" dir="$work/slot-$1"
    rm -rf "$dir"
    mkdir -p "$dir"
    for file in kernel8.img initramfs cmdline.txt; do
        mcopy -n -i "$image@@1M" "::slots/$slot/$file" "$dir/$file"
    done
    echo "     slot $slot: $(cat "$dir/cmdline.txt")"
    local log="$ROOT/images/qemu-test.log"
    rm -f "$log"
    "$ROOT/scripts/qemu-raspi3b.sh" --direct "$dir" --image "$image" --timeout 300 \
        --run "grep -a -q BOOT_SLOT=$slot /scheme/kernel.dtb && echo SLOT-SEEN-$slot" \
        > "$work/qemu-$slot.out" 2>&1 || true
    local text
    text="$(tr -d '\r' < "$log" 2>/dev/null | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g' || true)"
    check "slot $slot: login prompt" "$(grep -a -c 'login:' <<< "$text" | awk '{print ($1 > 0) ? "yes" : "no"}')" yes
    check "slot $slot: BOOT_SLOT=$slot in the system" "$(grep -a -c "^SLOT-SEEN-$slot" <<< "$text")" 1
    check "slot $slot: no panic" "$(grep -a -c -i 'panicked\|kernel panic' <<< "$text")" 0
    cp "$log" "$work/qemu-$slot.log" 2>/dev/null || true
}

boot_slot a "$card"

# Slot b as an update fills it: a copy of slot a, then config.txt switched.
copy="$work/card-b.img"
cp "$card" "$copy"
fatb="$copy@@1M"
rm -rf "$work/slot-a-files"
mkdir -p "$work/slot-a-files"
mcopy -s -n -i "$fatb" "::slots/a/*" "$work/slot-a-files/"
sed -i 's/BOOT_SLOT=a\( \|$\)/BOOT_SLOT=b\1/' "$work/slot-a-files/cmdline.txt"
mcopy -s -o -i "$fatb" "$work/slot-a-files/"* ::slots/b/
mtype -i "$fatb" ::config.txt | sed 's#^os_prefix=slots/a/$#os_prefix=slots/b/#' > "$work/config-b.txt"
mcopy -o -i "$fatb" "$work/config-b.txt" ::config.txt
check "config.txt names slot b" "$(mtype -i "$fatb" ::config.txt | grep -c '^os_prefix=slots/b/$')" 1
boot_slot b "$copy"

echo "logs in $work"
if [ "$fails" -gt 0 ]; then
    echo "test-boot-slots: $fails check(s) failed"
    exit 1
fi
echo "test-boot-slots: all checks passed"
