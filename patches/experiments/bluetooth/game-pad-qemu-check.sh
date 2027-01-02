#!/usr/bin/env bash
# QEMU check that a Bluetooth game controller plays the games, as a USB one
# does (#1551): btd sends its reports to inputd as controller events, Orbital
# passes them to the front window, and SDL's Redox joystick driver gives them
# to the game. Two controllers of partner/partner.py are paired: `xboxpad`
# (LE, HID over GATT) and `classicpad` (classic HID). Then, from a flat
# package set, `pkg install rpi-desktop ltris prboom freedoom`, the desktop
# starts, and:
#  1. LTris (SDL 1.2) opens the controller; the LE controller holds the stick
#     left and presses X (LTris: hard drop), then right and X: the two
#     pieces land at the left and at the right of the bowl;
#  2. PrBoom (SDL 1.2) on Freedoom's first level opens the controller; the
#     classic controller holds the stick right: the view turns. A fires.
# The games are checked by comparing screendumps (images/game-pad-*.ppm);
# look at them too.
#
# The image is a card (--sdcard) and needs --experiment bluetooth --experiment gamepad-test
# --experiment pkg-repo. The package set needs sdl1 with the Redox joystick
# driver (#1429) and the games of #1409, as /srv/tftp/pkg/pi400-min has.
#
# Usage: BUMBLE=<source folder of google/bumble> game-pad-qemu-check.sh <image> <repo>
# PKG_PORT (default 18185) and the port after it serve the set and the
# steps on 127.0.0.1; QEMU_BT_PORT (default 12401) is the partner's.
# Prints PASS or FAIL per step; exit status 0 when all pass.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
image="${1:?image}"
repo="$(cd "${2:?repo dir}" && pwd)"
port="${PKG_PORT:-18185}"
bt_port="${QEMU_BT_PORT:-12401}"
: "${BUMBLE:?the source folder of https://github.com/google/bumble}"
export BUMBLE
[ -f "$repo/repo.toml" ] && [ -f "$repo/id_ed25519.pub.toml" ] || { echo "$repo is not a flat repository" >&2; exit 2; }
mkdir -p "$ROOT/images"
work="$(mktemp -d)"
mkdir "$work/www"
mon="$work/monitor.sock"
log="$ROOT/images/qemu-test.log"
it="$ROOT/images/game-pad-partner.log"
shots="$ROOT/images/game-pad"
rm -f "$log" "$shots"-*.ppm
# A copy: pkg install writes to it. Build the image with --sdcard (1 GiB):
# the games need the room.
copy="$work/card.img"
cp "$image" "$copy"

python3 -m http.server "$port" --bind 127.0.0.1 --directory "$repo" > "$work/http1.log" 2>&1 &
http1=$!
python3 -m http.server "$((port + 1))" --bind 127.0.0.1 --directory "$work/www" > "$work/http2.log" 2>&1 &
http2=$!
python3 "$(dirname "$0")/partner/partner.py" --port "$bt_port" --kinds xboxpad,classicpad --do "$work/do" --keys "$work/keys" > "$it" 2>&1 &
partner=$!
helper=
watch=
trap 'kill $http1 $http2 $partner $helper $watch 2>/dev/null; rm -rf "$work"' EXIT
for _ in $(seq 100); do grep -q "^ready" "$it" && break; sleep 0.1; done

# The keys (log in, close the welcome window, start LTris' game) come from
# QEMU's monitor, the controllers from the partner, at markers in the log.
cat > "$work/drive.py" <<'PY'
import json, os, re, socket, sys, time
mon, log, shots, do, qsock = sys.argv[1:6]
def marker(n):
    for _ in range(6000):
        try:
            if re.search(rb"^" + n.encode() + rb"$", open(log, "rb").read().replace(b"\r", b""), re.M): return
        except OSError: pass
        time.sleep(0.5)
    sys.exit(1)
m = None
def cmd(c, t=0.3): m.sendall(c.encode() + b"\n"); time.sleep(t)
def shot(n): cmd(f"screendump {shots}-{n}.ppm", 3)
# The pointer is QEMU's USB tablet, moved to absolute places over QMP
# (0..32767 across the 640x480 screen); the relative mouse lands elsewhere.
q = None
def qmp(command, arguments=None):
    q.sendall(json.dumps({"execute": command, **({"arguments": arguments} if arguments else {})}).encode() + b"\n")
    while True:
        line = qf.readline()
        if not line or b'"return"' in line or b'"error"' in line: return line
def click(x, y):
    qmp("input-send-event", {"events": [
        {"type": "abs", "data": {"axis": "x", "value": x * 32767 // 640}},
        {"type": "abs", "data": {"axis": "y", "value": y * 32767 // 480}}]})
    time.sleep(1); cmd("mouse_button 1", 0.2); cmd("mouse_button 0", 1)
def same(a, b):
    try: return open(f"{shots}-{a}.ppm", "rb").read() == open(f"{shots}-{b}.ppm", "rb").read()
    except OSError: return False
def pad(words, t):
    while os.path.exists(do): time.sleep(0.1)
    open(do + ".new", "w").write(words); os.rename(do + ".new", do)
    print("pad:", words, flush=True); time.sleep(t)
marker("LOGIN-NOW")
m = socket.socket(socket.AF_UNIX); m.connect(mon)
q = socket.socket(socket.AF_UNIX); q.connect(qsock); qf = q.makefile("rb"); qf.readline(); qmp("qmp_capabilities")
for k in "root": cmd("sendkey " + k)
cmd("sendkey ret", 2)
for k in "password": cmd("sendkey " + k)
cmd("sendkey ret")
marker("CLOSE-WELCOME"); time.sleep(5); cmd("sendkey ret", 3)
marker("LT-GO")
shot("lt-0-menu")
# The menu by mouse (the keys sent by QEMU do not always reach it): New
# Game, then Start Game at the top of its page.
click(160, 312); time.sleep(2); shot("lt-0d-newgame")
click(160, 253); time.sleep(5); shot("lt-1-game")
pad("hold xboxpad left 3", 4); pad("hold xboxpad x 0.3", 2); shot("lt-2-left")
pad("hold xboxpad right 3", 4); pad("hold xboxpad x 0.3", 2); shot("lt-3-right")
print("LT-END", flush=True)
marker("PB-GO")
shot("pb-0"); time.sleep(3); shot("pb-1-idle")
pad("hold classicpad right 1.5", 3); shot("pb-2-turned")
pad("hold classicpad a 0.5", 1); shot("pb-3-fired")
print("DRIVE-END", flush=True)
PY
python3 "$work/drive.py" "$mon" "$log" "$shots" "$work/do" "$work/qmp.sock" > "$work/drive.out" 2>&1 &
helper=$!

steps="$work/www/steps.ion"
echo "# written by game-pad-qemu-check.sh" > "$steps"
step() { printf '%s\n' "$1" >> "$steps"; }
step "echo \"flat http://10.0.2.2:$port\" > /etc/pkg.d/40_redox-rpi"
step "for p in [base base-initfs bootloader kernel relibc pkgutils]; echo \"\$p 10.0.2.2\" >> /tmp/hold; end"
step "cp /tmp/hold /etc/pkg/hold"
step "pkg --yes install rpi-desktop ltris prboom freedoom &> /tmp/p.txt; echo INSTALL-STATUS \$?; tail -4 /tmp/p.txt; echo INSTALL-END"
step "echo FREEDOOM; cat /usr/games/freedoom1; echo FREEDOOM-END"
step "gamepad-test --console > /tmp/pad.txt &"
step "echo PAIR1; echo 1 | bt pair; echo PAIR1-END"
step "sleep 5; echo PAIR2; echo 1 | bt pair; echo PAIR2-END"
step "sleep 8; echo DEVICES; cat /scheme/bt/devices; echo DEVICES-END"
step "sleep 5; echo LOGIN-NOW; sleep 15"
step "desktop"
step "sleep 20; echo CLOSE-WELCOME; sleep 15"
step "ltris > /tmp/lt.txt ^> /tmp/lt.err &"
step "sleep 40; echo LT-GO; sleep 50"
step "echo LT-OUT; cat /tmp/lt.txt /tmp/lt.err; echo LT-OUT-END"
# LTris goes, so that PrBoom is the front window and gets the events.
# (ion has no $!: the pid from ps, its first column.)
step "ps | grep /usr/bin/ltris | head -n 1 | cut -d \" \" -f 1 > /tmp/lt.pid; echo LT-PID \$(cat /tmp/lt.pid)"
step "kill \$(cat /tmp/lt.pid); sleep 3"
step "/usr/games/prboom -iwad /usr/share/games/doom/freedoom1.wad -warp 1 1 -skill 1 -nomonsters -width 640 -height 480 -nomusic -nosound > /tmp/pb.txt ^> /tmp/pb.err &"
step "sleep 90; echo PB-GO; sleep 30"
step "echo PB-OUT; cat /tmp/pb.txt /tmp/pb.err; echo PB-OUT-END"
step "echo PAD; cat /tmp/pad.txt; echo PAD-END"
step "echo STATE; ps | grep -E 'ltris|prboom'; free; echo STATE-END"
(
    while sleep 30; do
        [ -f "$log" ] || continue
        [ $(($(date +%s) - $(stat -c %Y "$log"))) -lt 900 ] && continue
        echo "no console output for 15 minutes, QEMU stopped" >&2
        python3 -c 'import socket,sys; m=socket.socket(socket.AF_UNIX); m.connect(sys.argv[1]); m.sendall(b"quit\n")' "$mon"; exit
    done
) &
watch=$!
"$ROOT/scripts/qemu-raspi3b.sh" --image "$copy" --usb-net --device usb-tablet --qmp "$work/qmp.sock" --mini-uart "tcp:127.0.0.1:$bt_port" \
    --timeout "${QEMU_TIMEOUT:-3600}" --monitor "$mon" --run "sleep 30" \
    --run "curl -s -o /tmp/steps.ion http://10.0.2.2:$((port + 1))/steps.ion" --run "ion /tmp/steps.ion" > "$work/qemu.out" 2>&1
echo "qemu status $?"
wait "$helper" 2>/dev/null

out="$(tr -d '\r' < "$log" | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g; s/\x1b\][^\a]*\a//g')"
partner_log="$(cat "$it")"
fail=0
check() { if [ "$2" = 0 ]; then echo "PASS $1"; else echo "FAIL $1"; fail=1; fi; }
part() { sed -n "/^$1\$/,/^$1-END\$/p" <<< "$out"; }
inst="$(sed -n '/^INSTALL-STATUS/,/^INSTALL-END$/p' <<< "$out")"
# pkg's exit status is 0 after an error too.
grep -aq "^Commit complete" <<< "$inst" && ! grep -aq "error:" <<< "$inst"; check "pkg install rpi-desktop ltris prboom freedoom" $?
grep -aq "^xboxpad: paired" <<< "$partner_log"; check "the LE controller was paired" $?
grep -aq "^classicpad: paired" <<< "$partner_log"; check "the classic controller was paired" $?
grep -aq "^DRIVE-END" "$work/drive.out"; check "all keys and controller steps were sent" $?
lt="$(part LT-OUT)"
grep -aq "^Opened game controller 0" <<< "$lt"; check "LTris opened the controller" $?
grep -aq "num axes: 6, num buttons: 15" <<< "$lt"; check "as SDL's Redox OS Controller (6 axes, 15 buttons)" $?
pb="$(part PB-OUT)"
grep -aq "opened Redox OS Controller" <<< "$pb"; check "PrBoom opened the controller" $?
# Where the screen changed between two screendumps: the share of pixels, and
# the mean x of the changed pixels in the lower half.
differ() {
    python3 - "$shots-$1.ppm" "$shots-$2.ppm" <<'PY'
import sys
def load(p):
    d = open(p, "rb").read(); parts = d.split(b"\n", 3)
    w, h = map(int, parts[1].split()); return w, h, parts[3]
w, h, a = load(sys.argv[1]); _, _, b = load(sys.argv[2])
n = 0; xs = []
for y in range(h):
    for x in range(w):
        i = (y * w + x) * 3
        if a[i:i+3] != b[i:i+3]:
            n += 1
            # The bottom rows of LTris' bowl, where a dropped piece lands.
            if h * 3 // 4 <= y < h - 40: xs.append(x)
# Blocks of 20x20 whose mean colour moved by more than 24: a turn moves
# nearly all, animated textures (water, lights) few.
B = 20; moved = 0; blocks = 0
for by in range(0, h - B + 1, B):
    for bx in range(0, w - B + 1, B):
        sa = sb = 0
        for y in range(by, by + B):
            i = (y * w + bx) * 3
            sa += sum(a[i:i + 3 * B]); sb += sum(b[i:i + 3 * B])
        blocks += 1
        moved += abs(sa - sb) / (3 * B * B) > 24
print(n * 100 // (w * h), min(xs) if xs else -1, max(xs) if xs else -1, w, moved * 100 // blocks)
PY
}
have() { [ -f "$shots-$1.ppm" ] && [ -f "$shots-$2.ppm" ]; }
if have lt-1-game lt-2-left && have lt-2-left lt-3-right; then
    read -r _ left _ w _ <<< "$(differ lt-1-game lt-2-left)"
    read -r _ _ right _ _ <<< "$(differ lt-2-left lt-3-right)"
    # The left drop reaches the bowl's left wall, the right one its right
    # wall; both pieces in the middle would be about 80 apart.
    echo "LTris: the first piece reached x $left at the bottom, the second x $right (width $w)"
    [ "$left" -ge 0 ] && [ "$right" -gt $((left + 150)) ]; check "LTris: stick left and X, then right and X, put the pieces left and right" $?
else
    check "LTris screendumps" 1
fi
if have pb-0 pb-1-idle && have pb-1-idle pb-2-turned; then
    read -r _ _ _ _ idle <<< "$(differ pb-0 pb-1-idle)"
    read -r _ _ _ _ turned <<< "$(differ pb-1-idle pb-2-turned)"
    echo "PrBoom: $idle % of the screen's blocks changed while idle, $turned % after the stick"
    [ "$idle" -le 15 ] && [ "$turned" -ge 40 ]; check "PrBoom: the stick turns the view" $?
else
    check "PrBoom screendumps" 1
fi
! grep -aq "RELIBC PANIC" <<< "$out"; check "no relibc panic" $?
# Up to the end of the steps: what happens when QEMU stops is not this check's.
! sed '/^STATE-END$/q' <<< "$out" | grep -aqE "EXCEPTION RAISED|ended by signal SIG(SEGV|ABRT|BUS|ILL)"; check "no program crashed" $?
echo "--- log"
grep -aE -- "-(STATUS|END)|^Commit|rror|Paired|ltris|prboom|joystick|controller|Mem:" <<< "$out" | tail -40
part DEVICES
part PAD | tail -30
grep -aE "paired|held|connected|disconnected" <<< "$partner_log"
cat "$work/drive.out"
ls -la "$shots"-*.ppm 2>/dev/null
cp "$log" "$ROOT/images/game-pad.log"
exit $fail
