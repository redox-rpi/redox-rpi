#!/usr/bin/env bash
# Check the keyboard layout at boot (#36, #1089) in QEMU. The unit 05_keymap
# (base 0144) sets the layout from KEYMAP= on the kernel command line
# (cmdline.txt on a Pi, QEMU -append here), else from /etc/keymap in the
# image (build-image.sh --keymap), else it stays US. Type on QEMU's USB
# keyboard at the console's login prompt and compare the file the typed
# command wrote. Any image since base 0144.
# Uses no network port, so it can run while other QEMU tests use port 12323.
#
# Usage (on the build host):
#   scripts/test-keymap.sh [--us | --etc | --override | --card <card.img>] [image]
#
#   default        KEYMAP=de on the command line, German expected
#   --us           no KEYMAP=, an image without /etc/keymap: US expected
#                  (release images)
#   --etc          no KEYMAP=, an image with /etc/keymap de (build-image.sh
#                  --keymap de): German from the file expected
#   --override     KEYMAP=us on the command line, an image with /etc/keymap
#                  de: US expected, the command line wins over the file
#   --card <img>   the command line from cmdline.txt of a card made by
#                  scripts/make-sdcard.sh: German if it has KEYMAP=de, US
#                  if it has no KEYMAP= (an image without /etc/keymap)

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
# keymap: KEYMAP= on the command line; expect: the layout that must be
# active; from: where inputd must say it took it ("" for nowhere); file: the
# /etc/keymap the image must have.
keymap=de expect=de from="the command line" file=""
while [ $# -gt 0 ]; do
    case "$1" in
        --us) keymap= expect=us from=""; shift ;;
        --etc) keymap= expect=de from=/etc/keymap file=de; shift ;;
        --override) keymap=us expect=us from="the command line" file=de; shift ;;
        --card)
            # Partition 1 starts at 1 MiB on every card of make-sdcard.sh.
            line="$(mtype -i "$2@@1M" ::cmdline.txt | tr -d '\r')"
            echo "cmdline.txt of $2: ${line:-(empty)}"
            keymap="$(tr ' ' '\n' <<< "$line" | sed -n 's/^KEYMAP=//p')"
            case "$keymap" in
                de) expect=de from="the command line" ;;
                "") expect=us from="" ;;
                *) echo "KEYMAP=$keymap: only de or none is checked" >&2; exit 1 ;;
            esac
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
    ${file:+--run "cat /etc/keymap"} \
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
if [ "$expect" = de ]; then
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
console="$(tr -d '\r' < "$log")"
if [ -n "$file" ]; then
    # Only cat /etc/keymap prints the file's name on a line of its own
    # but inputd --keymap, which must print it too (--etc) or us
    # (--override).
    if grep -aqx "$file" <<< "$console"; then
        echo "PASS: the image has /etc/keymap $file"
    else
        echo "FAIL: /etc/keymap of the image does not name $file (build-image.sh --keymap $file)"
        fail=1
    fi
fi
if [ -n "$from" ]; then
    if grep -aqF "inputd: keyboard layout $expect from $from" <<< "$console"; then
        echo "PASS: inputd took $expect from $from"
    else
        echo "FAIL: no line (inputd: keyboard layout $expect from $from) in $log"
        fail=1
    fi
elif grep -aqF "inputd: keyboard layout" <<< "$console"; then
    echo "FAIL: inputd set a layout, but neither KEYMAP= nor /etc/keymap names one:"
    grep -aF "inputd: keyboard layout" <<< "$console"
    fail=1
else
    echo "PASS: no KEYMAP= and no /etc/keymap, inputd set no layout"
fi
if grep -aqx "$expect" <<< "$console"; then
    echo "PASS: inputd --keymap prints $expect"
else
    echo "FAIL: inputd --keymap did not print $expect"
    fail=1
fi
if [ "$expect" = de ]; then
    expected='zyß@{[]}\~|#öäü€"§'"'"'<>éàô´^x'
else
    expected="yz-@#[;':"
fi
if grep -aqxF "$expected" <<< "$console"; then
    echo "PASS: $expect layout typed $expected"
else
    echo "FAIL: expected the line $expected in $log; cat printed:"
    grep -a -A3 "cat /home/root/de.txt" <<< "$console" | tail -4
    echo "screen: $ROOT/images/qemu-keymap.ppm"
    exit 1
fi
exit $fail
