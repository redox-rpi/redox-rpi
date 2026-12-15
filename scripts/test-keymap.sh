#!/usr/bin/env bash
# Check the keyboard layout at boot (#36) in QEMU: KEYMAP=de on the kernel
# command line (cmdline.txt on a Pi, QEMU -append here) switches inputd to
# `de` at boot; type on QEMU's USB keyboard at the console's login prompt,
# and compare the file the typed command wrote. Without KEYMAP= the layout
# must stay US. Any image since base 0144.
# Uses no network port, so it can run while other QEMU tests use port 12323.
#
# Usage (on the build host):
#   scripts/test-keymap.sh [--us | --card <card.img>] [image]
#
#   default        KEYMAP=de on the command line, German expected
#   --us           no KEYMAP=, US expected (release cards)
#   --card <img>   the command line from cmdline.txt of a card made by
#                  scripts/make-sdcard.sh: German if it has KEYMAP=de, US
#                  if it has no KEYMAP=

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
keymap=de
while [ $# -gt 0 ]; do
    case "$1" in
        --us) keymap=; shift ;;
        --card)
            # Partition 1 starts at 1 MiB on every card of make-sdcard.sh.
            line="$(mtype -i "$2@@1M" ::cmdline.txt | tr -d '\r')"
            echo "cmdline.txt of $2: ${line:-(empty)}"
            keymap="$(tr ' ' '\n' <<< "$line" | sed -n 's/^KEYMAP=//p')"
            case "$keymap" in ""|de) ;; *) echo "KEYMAP=$keymap: only de or none is checked" >&2; exit 1 ;; esac
            shift 2 ;;
        -*) echo "unknown argument: $1" >&2; exit 1 ;;
        *) break ;;
    esac
done
image="${1:-$ROOT/upstream/redox/build/aarch64/minimal/harddrive.img}"
# Only our U-Boot passes QEMU's -append on to Redox; with the upstream one
# KEYMAP= never arrives and the German check fails for no reason.
[ -f "$ROOT/build/u-boot/u-boot.bin" ] ||
    { echo "build/u-boot/u-boot.bin missing, run scripts/build-uboot.sh first" >&2; exit 1; }
socket="$ROOT/images/qemu-keymap-monitor.sock"
log="$ROOT/images/qemu-test.log"
out="$ROOT/images/qemu-keymap.out"
mkdir -p "$ROOT/images"
rm -f "$socket" "$log"

# The serial console only waits while the USB keyboard types, then shows the
# file.
"$ROOT/scripts/qemu-raspi3b.sh" --monitor "$socket" --image "$image" --timeout 600 \
    ${keymap:+--append "KEYMAP=$keymap"} \
    --run "sleep 150" --run "cat /home/root/de.txt" --run "inputd --keymap" \
    < /dev/null > "$out" 2>&1 &
qemu=$!
trap 'kill $qemu 2>/dev/null || true' EXIT

# The serial console logs in before the boot ends; type once the rootfs
# services (devshd comes late, after the keymap unit) are up.
for _ in $(seq 300); do
    grep -aq "sleep 150" "$log" 2>/dev/null && grep -aq "devshd" "$log" && break
    sleep 2
done
# the framebuffer getty comes up after the serial login; keys sent
# before it are lost
sleep 30

# QEMU key names, i.e. the keys of a US keyboard.
sendkeys() {
    python3 - "$socket" "$@" <<'PYEOF'
import socket, sys, time
mon = socket.socket(socket.AF_UNIX)
mon.connect(sys.argv[1])
for key in sys.argv[2:]:
    mon.sendall(f"sendkey {key}\n".encode())
    time.sleep(0.15)
time.sleep(1)
PYEOF
}

sendkeys r o o t ret
sleep 2
sendkeys p a s s w o r d ret
sleep 4
# cat > /home/root/de.txt, then the characters into cat (ion would parse
# them), then Ctrl-D
if [ -n "$keymap" ]; then
    sendkeys c a t spc shift-less spc shift-7 h o m e shift-7 r o o t shift-7 d e dot t x t ret
    sleep 1
    # zyß@{[]}\~|#öäü€"§'<> and the dead keys: ´e `a ^o ´space ^x give éàô´^x
    sendkeys y z minus alt_r-q alt_r-7 alt_r-8 alt_r-9 alt_r-0 alt_r-minus alt_r-bracket_right alt_r-less \
        backslash semicolon apostrophe bracket_left alt_r-e shift-2 shift-3 shift-backslash less shift-less \
        equal e shift-equal a grave_accent o equal spc grave_accent x ret ctrl-d
else
    sendkeys c a t spc shift-dot spc slash h o m e slash r o o t slash d e dot t x t ret
    sleep 1
    # The same keys give zyß"§ü;ö'ä on a German layout.
    sendkeys y z minus shift-2 shift-3 bracket_left semicolon apostrophe shift-semicolon ret ctrl-d
fi
sleep 2
# What the screen shows, for a failure.
python3 - "$socket" "$ROOT/images/qemu-keymap.ppm" <<'PYEOF'
import socket, sys, time
mon = socket.socket(socket.AF_UNIX)
mon.connect(sys.argv[1])
mon.sendall(f"screendump {sys.argv[2]}\n".encode())
time.sleep(2)
PYEOF

wait $qemu || { cat "$out"; echo "FAIL: QEMU run, see $log"; exit 1; }
fail=0
if [ -z "$keymap" ]; then
    if tr -d "\r" < "$log" | grep -aqF "keyboard layout de from the command line"; then
        echo "FAIL: inputd took a layout from the command line without KEYMAP="
        fail=1
    else
        echo "PASS: no KEYMAP= on the command line, inputd took none"
    fi
    if tr -d "\r" < "$log" | grep -aqx "us"; then
        echo "PASS: inputd --keymap prints us"
    else
        echo "FAIL: inputd --keymap did not print us"
        fail=1
    fi
    expected="yz-@#[;':"
    if tr -d '\r' < "$log" | grep -aqxF "$expected"; then
        echo "PASS: US layout typed $expected"
    else
        echo "FAIL: expected the line $expected in $log; cat printed:"
        tr -d '\r' < "$log" | grep -a -A3 "cat /home/root/de.txt" | tail -4
        echo "screen: $ROOT/images/qemu-keymap.ppm"
        exit 1
    fi
    exit $fail
fi
if tr -d "\r" < "$log" | grep -aqF "inputd: keyboard layout de from the command line"; then
    echo "PASS: inputd took KEYMAP=de from the command line"
else
    echo "FAIL: no line (inputd: keyboard layout de from the command line) in $log"
    fail=1
fi
if tr -d "\r" < "$log" | grep -aqx "de"; then
    echo "PASS: inputd --keymap prints de"
else
    echo "FAIL: inputd --keymap did not print de"
    fail=1
fi
expected='zyß@{[]}\~|#öäü€"§'"'"'<>éàô´^x'
if tr -d '\r' < "$log" | grep -aqxF "$expected"; then
    echo "PASS: German layout typed $expected"
else
    echo "FAIL: expected the line $expected in $log; cat printed:"
    tr -d '\r' < "$log" | grep -a -A3 "cat /home/root/de.txt" | tail -4
    echo "screen: $ROOT/images/qemu-keymap.ppm"
    exit 1
fi
exit $fail
