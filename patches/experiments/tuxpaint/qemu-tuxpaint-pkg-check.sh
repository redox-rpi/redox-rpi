#!/usr/bin/env bash
# QEMU check for the package tuxpaint (#1228), on a card without the desktop
# (#1134) and with a USB mouse, the way a user gets it:
#
# 1. installs rpi-desktop, then tuxpaint alone, and prints the sizes;
# 2. checks the launcher entry and clicks it in the desktop's launcher bar;
# 3. draws a stroke with the mouse and saves with Ctrl-S;
# 4. ends Tux Paint, starts it again and opens the saved picture with
#    Ctrl-O: the stroke must be back, pixel by pixel;
# 5. removes tuxpaint: program and entry go, the desktop stays and starts.
#    This needs a pkg that keeps shared libraries (patches/pkgutils/0003).
#
# The package set comes from scripts/publish-pkg-repo.sh --flat with
# --closure rpi-desktop --closure tuxpaint (README.md), the card from
# scripts/make-sdcard.sh --card-root --root-free 256. The card is copied, the
# original stays as it is.
#
# Usage: qemu-tuxpaint-pkg-check.sh <card> <repo>
# LAUNCHER_X, LAUNCHER_Y: where the entry is on the 640x480 screen (default
# 168, 458: the fourth icon of a desktop with nothing else installed).
# PKG_PORT (default 18175) and the next port serve the set and the steps on
# 127.0.0.1. Screenshots: images/tuxpaint-*.ppm. Prints PASS or FAIL per
# step; exit status 0 when every step passes.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
card="${1:?card image}"
repo="$(cd "${2:?repo dir}" && pwd)"
port="${PKG_PORT:-18175}"
[ -f "$repo/repo.toml" ] && [ -f "$repo/id_ed25519.pub.toml" ] || { echo "$repo is not a flat repository" >&2; exit 2; }
work="$(mktemp -d)"
mkdir "$work/www" "$work/fw"
copy="$work/card.img"
cp "$card" "$copy"
# Kernel, initramfs and cmdline.txt (the root's UUID) of this very card.
read -r fat_start fat_sectors < <(partx -g -o START,SECTORS -n 1 "$copy")
dd if="$copy" of="$work/fat" bs=512 skip="$fat_start" count="$fat_sectors" status=none
mcopy -s -n -i "$work/fat" ::/ "$work/fw/" > /dev/null || { echo "cannot read the boot partition of $card" >&2; exit 2; }
mon="$work/monitor.sock"
log="$ROOT/images/qemu-test.log"
shots="$ROOT/images/tuxpaint"
rm -f "$log" "$shots"-*.ppm
python3 -m http.server "$port" --bind 127.0.0.1 --directory "$repo" > "$work/http1.log" 2>&1 &
http1=$!
python3 -m http.server "$((port + 1))" --bind 127.0.0.1 --directory "$work/www" > "$work/http2.log" 2>&1 &
http2=$!

# Waits for markers on the console and does what a person does at the
# keyboard and the mouse.
LAUNCHER_X="${LAUNCHER_X:-168}" LAUNCHER_Y="${LAUNCHER_Y:-458}" python3 - "$mon" "$log" "$shots" <<'PY' &
import os, re, socket, sys, time
mon, log, shots = sys.argv[1:4]
def marker(name):
    pattern = re.compile(rb"^" + name.encode(), re.M)
    while True:
        try:
            if pattern.search(open(log, "rb").read().replace(b"\r", b"")): return
        except OSError: pass
        time.sleep(1)
marker("LOGIN-NOW")
m = socket.socket(socket.AF_UNIX); m.connect(mon)
def cmd(c, t=0.3): m.sendall(c.encode() + b"\n"); time.sleep(t)
def shot(name): cmd(f"screendump {shots}-{name}.ppm", 3)
def word(w):
    for c in w: cmd(f"sendkey {c}", 0.2)
    cmd("sendkey ret", 2)
def to(x, y):
    for _ in range(10): cmd("mouse_move -200 -200", 0.1)
    while x > 0 or y > 0:
        dx, dy = min(x, 50), min(y, 50)
        cmd(f"mouse_move {dx} {dy}", 0.1); x -= dx; y -= dy
def click(): cmd("mouse_button 1"); cmd("mouse_button 0", 1)
def launch():
    to(int(os.environ["LAUNCHER_X"]), int(os.environ["LAUNCHER_Y"])); click()
# The desktop starts for the user logged in on the console (#814).
word("root"); word("password")
marker("CLOSE-WELCOME"); time.sleep(5); cmd("sendkey ret", 10); shot("1-desktop")
marker("LAUNCH1-NOW"); launch()
marker("DRAW-NOW")
click(); time.sleep(5)          # past the title screen
shot("2-before")
to(240, 200); cmd("mouse_button 1")
for _ in range(10): cmd("mouse_move 20 4")
for _ in range(6): cmd("mouse_move 0 15")
cmd("mouse_button 0", 2); to(240, 440); time.sleep(3); shot("3-stroke")
cmd("sendkey ctrl-s", 20)
marker("LAUNCH2-NOW"); launch()
marker("OPEN-NOW")
click(); time.sleep(5)
cmd("sendkey ctrl-o", 30); shot("4-open")
cmd("sendkey ret", 30); to(240, 440); time.sleep(3); shot("5-reloaded")
PY
helper=$!
trap 'kill $http1 $http2 $helper 2>/dev/null; rm -rf "$work"' EXIT

# The steps are an ion script the card fetches: as one long command line ion
# drops everything after a command that fails to start.
steps="$work/www/steps.ion"
: > "$steps"
step() { printf '%s\n' "$1" >> "$steps"; }
pkg_step() { step "df /; pkg --yes $2 &> /tmp/p.txt; echo $1-STATUS \$?; cat /tmp/p.txt; df /; echo $1-END"; }
state() { step "echo $1-STATE; ls /usr/share/ui/apps /usr/bin/tuxpaint /usr/bin/tuxpaint-de ^>/dev/null; echo $1-STATE-END"; }
running() { step "echo $1-PS; ps | grep tuxpaint; echo $1-PS-END"; }
# "none" keeps the index valid when it is not running: an index into an empty
# list would end the whole script.
end_it() { step "let row = [@(ps | grep /usr/bin/tuxpaint) none]; kill @row[0] ^>/dev/null; sleep 3; kill -KILL @row[0] ^>/dev/null; sleep 2; echo ended"; }
step "echo \"flat http://10.0.2.2:$port\" > /etc/pkg.d/40_redox-rpi"
# The hold list names our repository by its host: the test's is 10.0.2.2.
step "for p in [base base-initfs bootloader kernel relibc pkgutils]; echo \"\$p 10.0.2.2\" >> /tmp/hold; end"
step "cp /tmp/hold /etc/pkg/hold"
pkg_step DESKTOP "install rpi-desktop"; state S0
pkg_step INSTALL "install tuxpaint"; state S1
step "echo ENTRY; cat /usr/share/ui/apps/73_tuxpaint; ls -l /usr/share/pixmaps/tuxpaint.png; echo ENTRY-END"
step "sleep 5; echo LOGIN-NOW; sleep 20"
step "desktop"
step "sleep 20; echo CLOSE-WELCOME; sleep 30"
step "echo LAUNCH1-NOW; sleep ${START_WAIT:-240}"; running P1
step "echo DRAW-NOW; sleep 90"
step "echo SAVED-PNG \$(ls /home/root/.tuxpaint/saved | grep -c png)"
step "ls -l /home/root/.tuxpaint/saved"
end_it
step "echo LAUNCH2-NOW; sleep ${START_WAIT:-240}"; running P2
step "echo OPEN-NOW; sleep 110"; running P3
end_it
pkg_step REMOVE "remove tuxpaint"; state S2
step "ls /usr/bin/orbital /usr/bin/desktop; ps | grep /usr/bin/orbital; echo LEFT-END"
step "ls /home/root/.tuxpaint/saved; echo PICTURES-END"

"$ROOT/scripts/qemu-raspi3b.sh" --direct "$work/fw" --image "$copy" --usb-net --device usb-mouse \
    --timeout "${QEMU_TIMEOUT:-5400}" --monitor "$mon" --run "sleep 60" \
    --run "curl -s -o /tmp/steps.ion http://10.0.2.2:$((port + 1))/steps.ion" --run "ion /tmp/steps.ion" > "$work/qemu.out" 2>&1
status=$?

out="$(tr -d '\r' < "$log" | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g; s/\x1b\][^\a]*\a//g')"
fail=0
check() { if [ "$2" = 0 ]; then echo "PASS $1"; else echo "FAIL $1"; fail=1; fi; }
between() { sed -n "/^$1/,/^$2\$/p" <<< "$out"; }
# pkg's exit status is 0 after an error too.
ok() { between "$2-STATUS" "$2-END" | grep -aq "^Commit complete" && ! between "$2-STATUS" "$2-END" | grep -aq "error:"; check "$1" $?; }
has() { between "$1-STATE" "$1-STATE-END" | grep -aq "$2"; }
runs() { between "$1-PS" "$1-PS-END" | grep -aq "/usr/bin/tuxpaint"; }
check "QEMU run" $status
ok "pkg install rpi-desktop" DESKTOP
! has S0 tuxpaint; check "the desktop does not bring Tux Paint" $?
ok "pkg install tuxpaint" INSTALL
echo "size: $(between INSTALL-STATUS INSTALL-END | sed -n 's/^ *Install size: *//p') installed with its libraries"
has S1 73_tuxpaint && has S1 "/usr/bin/tuxpaint-de"; check "Tux Paint is installed with its launcher entry" $?
between ENTRY ENTRY-END | grep -aq "^binary=/usr/bin/tuxpaint-de" && between ENTRY ENTRY-END | grep -aq "^-.*tuxpaint.png"
check "the entry names the program and its icon" $?
runs P1; check "a click on the launcher entry starts Tux Paint" $?
grep -aqE "^SAVED-PNG [1-9]" <<< "$out"; check "Ctrl-S saves a picture" $?
runs P2; check "Tux Paint starts a second time" $?
runs P3; check "Tux Paint still runs after Open" $?
python3 - "$shots" <<'PY'
import sys
def ppm(name):
    d = open(f"{sys.argv[1]}-{name}.ppm", "rb").read().split(b"\n", 3)
    w, h = map(int, d[1].split()); return w, h, d[3]
try:
    (w, h, a), (_, _, b), (_, _, c) = ppm("2-before"), ppm("3-stroke"), ppm("5-reloaded")
except OSError as e:
    print("FAIL", e); sys.exit(1)
px = lambda d, x, y: d[(y * w + x) * 3:(y * w + x) * 3 + 3]
# Around the stroke, inside the canvas.
box = [(x, y) for y in range(190, 360) for x in range(230, 470)]
drawn = [p for p in box if px(a, *p) != px(b, *p)]
back = sum(px(b, *p) == px(c, *p) for p in drawn)
print(f"stroke: {len(drawn)} pixels drawn, {back} of them back after Open")
print("PASS" if len(drawn) > 300 else "FAIL", "drawing with the mouse")
good = len(drawn) > 300 and back > 0.98 * len(drawn)
print("PASS" if good else "FAIL", "the saved picture opens again")
sys.exit(not good)
PY
[ $? = 0 ] || fail=1
ok "pkg remove tuxpaint" REMOVE
has S2 10_terminal && ! has S2 tuxpaint; check "Tux Paint and its entry are gone" $?
between REMOVE-END LEFT-END | grep -aq "/usr/bin/orbital" && ! between S2-STATE-END LEFT-END | grep -aq "No such file"
check "the desktop stays" $?
echo "--- log"
grep -aE -- "-(STATUS|END|STATE|PS)|tuxpaint|SAVED|/scheme/|error|rror:|PANIC|UNHANDLED" <<< "$out" | grep -av "^root:\|sleep" | tail -90
cp "$log" "$ROOT/images/tuxpaint-pkg.log"
ls -la "$shots"-*.ppm 2>/dev/null
exit $fail
