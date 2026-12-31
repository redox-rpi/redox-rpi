#!/usr/bin/env bash
# QEMU check for Tux Typing (#529) and the German layout (keyboard-de):
# 1. switches the layout to de (inputd -K de; since #1089 an image built
#    without --keymap de starts with us) and types on QEMU's USB keyboard
#    at the text console with the US key names
#    d e z y [ , which the German layout turns into "deyzü" (a file name);
# 2. starts the desktop and tuxtype with the German theme, prints its log,
#    whether it runs and the audio counter, and takes two screenshots
#    (images/tuxtype.ppm and images/tuxtype.ppm.2, the main menu);
# 3. opens Training, Basic Lessons and lesson 1 with the arrow keys and
#    Return, one screenshot each (images/tuxtype.ppm.3, .4 and .5);
# 4. starts the lesson with Space and p, types a s d f j k l (images/tuxtype.ppm.6) and counts
#    tuxtype's "index" errors, which mean a lesson character was not found
#    in keyboard.lst (Pi test 829). tuxtype starts through tuxtype-de with
#    no arguments, as from the launcher;
# 5. checks that tuxtype opened the full screen (#920);
# 6. focus changes (#921): opens a second window (orbterm), switches
#    between it and tuxtype with Super+Tab, leaves the lesson and its
#    menu with Esc in between (where the background was freed twice),
#    and checks that tuxtype still runs (images/tuxtype.ppm.7 to .9).
# Build with the desktop experiments (../desktop/README.md), keyboard-de,
# sdl1-orbital and tuxtype.
# Usage: qemu-tuxtype-check.sh [image]
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
image="${1:-$ROOT/upstream/redox/build/aarch64/minimal/harddrive.img}"
mon=$ROOT/images/qemu-monitor-tuxtype.sock
log=$ROOT/images/qemu-test.log
rm -f "$mon" "$log" "$ROOT"/images/tuxtype.ppm*
H=/scheme/audiohw
(
    # Wait until the serial session runs (the console's login is up then).
    for _ in $(seq 400); do
        tr -d "\r" < "$log" 2>/dev/null | grep -aq "^TYPE-NOW" && break
        sleep 1
    done
    python3 - "$mon" <<'PY'
import socket, sys, time
m = socket.socket(socket.AF_UNIX); m.connect(sys.argv[1])
def keys(names):
    for k in names:
        m.sendall(f"sendkey {k}\n".encode()); time.sleep(0.2)
keys(["r", "o", "o", "t", "ret"]); time.sleep(2)
keys(list("password") + ["ret"]); time.sleep(4)
# touch deyzü: with the German layout, US z gives y, y gives z, [ gives ü
keys(["t", "o", "u", "c", "h", "spc", "d", "e", "z", "y", "bracket_left", "ret"])
PY
    # The desktop opens a welcome terminal with the focus (#814): Return
    # closes it before tuxtype starts, so the menu keys reach tuxtype.
    for _ in $(seq 400); do
        tr -d "\r" < "$log" 2>/dev/null | grep -aq "^CLOSE-WELCOME" && break
        sleep 1
    done
    sleep 5
    python3 -c 'import socket,sys; m=socket.socket(socket.AF_UNIX); m.connect(sys.argv[1]); m.sendall(b"sendkey ret\n")' "$mon"
    for _ in $(seq 400); do
        [ "$(tr -d '\r' < "$log" | grep -ac "^loud_chunks")" -ge 2 ] && break
        sleep 1
    done
    python3 - "$mon" "$ROOT/images/tuxtype.ppm" <<'PY'
import socket, sys, time
m = socket.socket(socket.AF_UNIX); m.connect(sys.argv[1])
m.sendall(f"screendump {sys.argv[2]}\n".encode()); time.sleep(150)
m.sendall(f"screendump {sys.argv[2]}.2\n".encode()); time.sleep(3)
def keys(names):
    for k in names:
        m.sendall(f"sendkey {k}\n".encode()); time.sleep(0.5)
keys(["down", "down", "ret"]); time.sleep(15)
m.sendall(f"screendump {sys.argv[2]}.3\n".encode()); time.sleep(3)
keys(["ret"]); time.sleep(15)
m.sendall(f"screendump {sys.argv[2]}.4\n".encode()); time.sleep(3)
keys(["ret"]); time.sleep(15)
m.sendall(f"screendump {sys.argv[2]}.5\n".encode()); time.sleep(3)
# Space opens lesson 1, p starts its exercise, then type: each character
# of the exercise must be found in keyboard.lst (Pi test 829).
keys(["spc"]); time.sleep(10)
keys(["p"]); time.sleep(10)
keys(["a", "s", "d", "f", "j", "k", "l"]); time.sleep(5)
m.sendall(f"screendump {sys.argv[2]}.6\n".encode()); time.sleep(3)
PY
    # 6. Focus changes (#921), once orbterm is open and has the focus.
    for _ in $(seq 400); do
        tr -d "\r" < "$log" 2>/dev/null | grep -aq "^FOCUS-NOW" && break
        sleep 1
    done
    sleep 10
    python3 - "$mon" "$ROOT/images/tuxtype.ppm" <<'PY'
import socket, sys, time
m = socket.socket(socket.AF_UNIX); m.connect(sys.argv[1])
def keys(names, wait=0.5):
    for k in names:
        m.sendall(f"sendkey {k}\n".encode()); time.sleep(wait)
# orbterm has the focus: seven switches end on tuxtype.
keys(["meta_l-tab"] * 7, 3); time.sleep(3)
m.sendall(f"screendump {sys.argv[2]}.7\n".encode()); time.sleep(3)
# Three Esc go back from the exercise to the lesson list (XMLLesson).
for _ in range(3):
    keys(["esc"]); time.sleep(5)
m.sendall(f"screendump {sys.argv[2]}.8\n".encode()); time.sleep(3)
# Two switches there (away and back), then Esc leaves the lesson list:
# FreeBothBkgds, where the background was freed twice. tuxtype then ends
# through SDL_Quit (exit 0); without the fix it hung on the lesson list.
keys(["meta_l-tab"] * 2, 3); time.sleep(3)
keys(["esc"]); time.sleep(10)
m.sendall(f"screendump {sys.argv[2]}.9\n".encode()); time.sleep(3)
PY
) &
"$ROOT/scripts/qemu-raspi3b.sh" --image "$image" --timeout 900 --monitor "$mon" \
    --run "inputd -K de; echo KEYMAP \$(inputd --keymap)" \
    --run "sleep 25; echo TYPE-NOW" \
    --run "sleep 25" \
    --run "ls /home/root/deyz* | od -An -c" \
    --run "desktop --yes" \
    --run "sleep 20; echo CLOSE-WELCOME; sleep 15" \
    --run "grep loud_chunks $H/stats" \
    --run "tuxtype-de &> /tmp/tuxtype.log &" \
    --run "sleep 30" \
    --run "cat /tmp/tuxtype.log" \
    --run "ps | grep tuxtype" \
    --run "grep loud_chunks $H/stats" \
    --run "sleep 250" \
    --run "echo INDEX-ERRORS \$(grep -c index /tmp/tuxtype.log)" \
    --run "orbterm &> /tmp/orbterm.log &" \
    --run "sleep 5; echo FOCUS-NOW; sleep 90" \
    --run "echo FOCUS-PS \$(ps | grep -c /usr/bin/tuxtype)" \
    --run "echo TT-LOG-TAIL; tail -n 5 /tmp/tuxtype.log" \
    --run "sleep 5" > /dev/null 2>&1
status=$?
out="$(tr -d '\r' < "$log" | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g')"
failed=0
check() {
    if grep -qaE "$2" <<< "$out"; then echo "PASS: $1"; else echo "FAIL: $1"; failed=1; fi
}
[ $status -eq 0 ] || { echo "FAIL: QEMU run ($status)"; failed=1; }
check "layout de active for the test" "^KEYMAP de"
check "German layout: keys d e z y [ typed deyzü" "d +e +y +z +303"
check "SDL chose the Orbital video driver" "You are using the SDL orbital video driver"
check "tuxtype still runs" "/usr/bin/tuxtype"
if grep -qa "expansion error" <<< "$out"; then
    echo "FAIL: tuxtype-de (the launcher's entry) with no arguments"; failed=1
else
    echo "PASS: tuxtype-de (the launcher's entry) with no arguments"
fi
check "lesson keys found in keyboard.lst (no index errors)" "^INDEX-ERRORS 0$"
# #920: SDL's Orbital driver reports the display size, so tuxtype opens
# its full screen (in QEMU the display is small, so check the message).
if grep -qa "could not open the display in fullscreen" <<< "$out"; then
    echo "FAIL: tuxtype opened the full screen"; failed=1
else
    echo "PASS: tuxtype opened the full screen"
fi
# #921: tuxtype survives focus changes and leaving the lesson menu.
check "focus phase ran" "^FOCUS-NOW"
# Leaving the lesson list from there ends tuxtype through SDL_Quit. With
# the background freed twice it hung on the lesson list instead.
if grep -qa "orbital video driver quit" <<< "$(awk '/^FOCUS-NOW/{f=1} f' <<< "$out")"; then
    echo "PASS: tuxtype left the lesson list and ended normally"
else
    echo "FAIL: tuxtype left the lesson list and ended normally"; failed=1
fi
grep -aE "^FOCUS-PS [0-9]+" <<< "$out" | head -1
if grep -qaE "UNHANDLED EXCEPTION.*tuxtype|tuxtype.*(panicked|Segmentation)|ended by signal|free\(\)" <<< "$out"; then
    echo "FAIL: no tuxtype crash"; failed=1
else
    echo "PASS: no tuxtype crash"
fi
grep -aoE "Setting mode [0-9]+x[0-9]+@32" <<< "$out" | head -1
grep -aE "^loud_chunks [0-9]+$" <<< "$out" | awk '{print $2}' | tr '\n' ' ' | sed 's/^/loud_chunks before and after: /'; echo
ls -la "$ROOT"/images/tuxtype.ppm* 2>/dev/null
exit $failed
