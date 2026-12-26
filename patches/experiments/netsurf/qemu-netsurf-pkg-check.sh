#!/usr/bin/env bash
# QEMU check for NetSurf as a package, as a user meets it (#1230), on a card
# without the desktop (#1134):
#  1. `pkg install rpi-desktop netsurf` from a flat package set; the launcher
#     entry 00_netsurf is there;
#  2. the desktop starts, and a click on NetSurf's icon in the launcher bar
#     starts netsurf-fb;
#  3. an address typed into the address bar opens a page served by this
#     script (a.html, with a picture);
#  4. a click on the link at the top of a.html opens b.html;
#  5. Page Down scrolls b.html down, the mouse wheel back up;
#  6. an https address typed into the address bar opens that page.
# Steps 3 and 4 are checked in the log of the script's web server, 5 and 6
# by comparing screendumps (images/netsurf-pkg-*.ppm). Look at the
# screendumps too: the https page has to show its text and pictures.
#
# QEMU's display is 640x480 and NetSurf's window 800x600: the launcher
# start needs SDL 1.2's fix for a window larger than the display (#1245),
# a patch of experiment sdl1-orbital, which netsurf therefore needs.
# The card has the US layout of a release card; the address is typed with
# QEMU's sendkey.
#
# Package set: scripts/publish-pkg-repo.sh --flat --closure rpi-desktop
# --closure netsurf (docs/packages.md). The card is copied, the original
# stays as it is.
#
# Usage: qemu-netsurf-pkg-check.sh <card> <repo> [https URL]
# PKG_PORT (default 18175) and the port after it serve the set and the pages
# on 127.0.0.1. SSH_PORT and DEVSH_PORT go to qemu-raspi3b.sh, for a second
# QEMU on the same host. Prints PASS or FAIL per step; exit status 0 when all pass.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
card="${1:?card image}"
repo="$(cd "${2:?repo dir}" && pwd)"
url="${3:-https://www.redox-os.org/}"
port="${PKG_PORT:-18175}"
[ -f "$repo/repo.toml" ] && [ -f "$repo/id_ed25519.pub.toml" ] || { echo "$repo is not a flat repository" >&2; exit 2; }
work="$(mktemp -d)"
mkdir "$work/www"
copy="$work/card.img"
cp "$card" "$copy"
# Kernel, initramfs and cmdline.txt (the root's UUID) of this very card.
read -r fat_start fat_sectors < <(partx -g -o START,SECTORS -n 1 "$copy")
dd if="$copy" of="$work/fat" bs=512 skip="$fat_start" count="$fat_sectors" status=none
mkdir "$work/fw"
mcopy -s -n -i "$work/fat" ::/ "$work/fw/" > /dev/null || { echo "cannot read the boot partition of $card" >&2; exit 2; }
mon="$work/monitor.sock"
log="$ROOT/images/qemu-test.log"
shots="$ROOT/images/netsurf-pkg"
rm -f "$log" "$shots"-*.ppm

# The pages. a.html: a large link at the top left, where step 4 clicks, and
# a picture. b.html: long enough to scroll.
{
    echo '<html><head><title>Page A</title></head><body style="margin:0">'
    echo '<p style="margin:0;font-size:40px"><a href="b.html">NEXT PAGE</a></p>'
    echo '<p>A picture:</p><img src="img.png" width="160" height="80" alt="picture"></body></html>'
} > "$work/www/a.html"
{
    echo '<html><head><title>Page B</title></head><body><h1>Page B</h1>'
    for i in $(seq 1 120); do echo "<p>Line $i of page B. $( [ $((i % 2)) = 0 ] && echo '<b>bold</b>' || echo '<i>italic</i>')</p>"; done
    echo '</body></html>'
} > "$work/www/b.html"
python3 - "$work/www/img.png" <<'PY'
import struct, sys, zlib
w, h = 160, 80
rows = b"".join(b"\0" + bytes(v for x in range(w) for v in (x * 255 // w, y * 255 // h, 128)) for y in range(h))
def chunk(t, d): return struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d))
open(sys.argv[1], "wb").write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
    + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b""))
PY

python3 -m http.server "$port" --bind 127.0.0.1 --directory "$repo" > "$work/http1.log" 2>&1 &
http1=$!
python3 -m http.server "$((port + 1))" --bind 127.0.0.1 --directory "$work/www" > "$work/http2.log" 2>&1 &
http2=$!
helper=
watch=
trap 'kill $http1 $http2 $helper $watch 2>/dev/null; rm -rf "$work"' EXIT
sleep 1

# The mouse and the keys come from QEMU's monitor, at markers in the
# console log. The pointer is moved to the top left corner first, then in
# steps of at most 50 pixels: QEMU's USB tablet is not used, the mouse is
# relative.
cat > "$work/drive.py" <<'PY'
import re, socket, sys, time
mon, log, shots, page_a, https = sys.argv[1:6]
def marker(n):
    for _ in range(6000):
        try:
            if re.search(rb"^" + n.encode(), open(log, "rb").read().replace(b"\r", b""), re.M): return
        except OSError: pass
        time.sleep(0.5)
    sys.exit(1)
m = None
def cmd(c, t=0.3): m.sendall(c.encode() + b"\n"); time.sleep(t)
def shot(n): cmd(f"screendump {shots}-{n}.ppm", 3)
def to(x, y):
    for _ in range(10): cmd("mouse_move -200 -200", 0.1)
    time.sleep(1.5)
    while x > 0 or y > 0:
        dx, dy = min(x, 50), min(y, 50); cmd(f"mouse_move {dx} {dy}", 0.1); x -= dx; y -= dy
    time.sleep(1)
def click(x, y): to(x, y); cmd("mouse_button 1", 0.2); cmd("mouse_button 0", 0.2)
keys = {":": "shift-semicolon", "/": "slash", ".": "dot", "-": "minus", "_": "shift-minus", "?": "shift-slash", "=": "equal", "&": "shift-7"}
def typ(s):
    for c in s: cmd("sendkey " + keys.get(c, c), 0.15)
def address(u):
    # Twice: the first click can go to the window, not the field.
    click(450, 42); time.sleep(1); cmd("mouse_button 1", 0.2); cmd("mouse_button 0", 0.2)
    time.sleep(1); cmd("sendkey ctrl-u", 1); typ(u); cmd("sendkey ret", 1)
marker("LOGIN-NOW")
m = socket.socket(socket.AF_UNIX); m.connect(mon)
for k in "root": cmd("sendkey " + k)
cmd("sendkey ret", 2)
for k in "password": cmd("sendkey " + k)
cmd("sendkey ret")
marker("CLOSE-WELCOME"); time.sleep(5); cmd("sendkey ret", 3)
marker("DRIVE-NOW")
shot("0-desktop")
click(72, 456); time.sleep(40); shot("1-launched")
address(page_a); time.sleep(20); shot("2-page-a")
click(60, 78); time.sleep(20); shot("3-page-b")
click(560, 300); time.sleep(1); cmd("sendkey pgdn", 1); time.sleep(5); shot("4-pgdn")
for _ in range(5): cmd("mouse_move 0 0 1", 0.3)
time.sleep(5); shot("5-wheel")
address(https); time.sleep(60); shot("6-https")
print("DRIVE-END", flush=True)
PY
python3 "$work/drive.py" "$mon" "$log" "$shots" "http://10.0.2.2:$((port + 1))/a.html" "$url" > "$work/drive.out" 2>&1 &
helper=$!

steps="$work/www/steps.ion"
echo "# written by qemu-netsurf-pkg-check.sh" > "$steps"
step() { printf '%s\n' "$1" >> "$steps"; }
step "echo \"flat http://10.0.2.2:$port\" > /etc/pkg.d/40_redox-rpi"
step "for p in [base base-initfs bootloader kernel relibc pkgutils]; echo \"\$p 10.0.2.2\" >> /tmp/hold; end"
step "cp /tmp/hold /etc/pkg/hold"
step "pkg --yes install rpi-desktop netsurf &> /tmp/p.txt; echo INSTALL-STATUS \$?; cat /tmp/p.txt; df -h /; echo INSTALL-END"
step "echo APPS; ls /usr/share/ui/apps; cat /usr/share/ui/apps/00_netsurf; echo APPS-END"
step "sleep 5; echo LOGIN-NOW; sleep 15"
step "desktop"
step "sleep 20; echo CLOSE-WELCOME; sleep 15"
step "echo DRIVE-NOW; sleep 330; echo DRIVE-DONE"
step "echo STATE; ps | grep netsurf; free; echo STATE-END"
(
    while sleep 30; do
        [ -f "$log" ] || continue
        [ $(($(date +%s) - $(stat -c %Y "$log"))) -lt 900 ] && continue
        echo "no console output for 15 minutes, QEMU stopped" >&2
        python3 -c 'import socket,sys; m=socket.socket(socket.AF_UNIX); m.connect(sys.argv[1]); m.sendall(b"quit\n")' "$mon"; exit
    done
) &
watch=$!
"$ROOT/scripts/qemu-raspi3b.sh" --direct "$work/fw" --image "$copy" --usb-net --device usb-mouse \
    --timeout "${QEMU_TIMEOUT:-3600}" --monitor "$mon" --run "sleep 60" \
    --run "curl -s -o /tmp/steps.ion http://10.0.2.2:$((port + 1))/steps.ion" --run "ion /tmp/steps.ion" > "$work/qemu.out" 2>&1
echo "qemu status $?"
wait "$helper" 2>/dev/null

out="$(tr -d '\r' < "$log" | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g; s/\x1b\][^\a]*\a//g')"
fail=0
check() { if [ "$2" = 0 ]; then echo "PASS $1"; else echo "FAIL $1"; fail=1; fi; }
part() { sed -n "/^$1\$/,/^$1-END\$/p" <<< "$out"; }
inst="$(sed -n '/^INSTALL-STATUS/,/^INSTALL-END$/p' <<< "$out")"
# pkg's exit status is 0 after an error too.
grep -aq "^Commit complete" <<< "$inst" && ! grep -aq "error:" <<< "$inst"; check "pkg install rpi-desktop netsurf" $?
part APPS | grep -aq "^binary=/usr/bin/netsurf-fb"; check "launcher entry 00_netsurf starts netsurf-fb" $?
grep -aq "^DRIVE-END" "$work/drive.out"; check "all mouse and key steps were sent" $?
part STATE | grep -aqE "^ *[0-9]+ .*netsurf-fb"; check "netsurf-fb runs, started from the launcher" $?
grep -aq '"GET /a.html' "$work/http2.log"; check "the typed address opened a.html" $?
grep -aq '"GET /img.png' "$work/http2.log"; check "the picture of a.html was loaded" $?
grep -aq '"GET /b.html' "$work/http2.log"; check "the link opened b.html" $?
# Share of pixels that differ between two screendumps, below the address bar.
differ() {
    python3 - "$shots-$1.ppm" "$shots-$2.ppm" <<'PY'
import sys
def load(p):
    d = open(p, "rb").read(); parts = d.split(b"\n", 3)
    w, h = map(int, parts[1].split()); return w, h, parts[3]
w, h, a = load(sys.argv[1]); _, _, b = load(sys.argv[2])
rows = range(60, h - 40)
n = sum(1 for y in rows for x in range(w) if a[(y*w+x)*3:(y*w+x)*3+3] != b[(y*w+x)*3:(y*w+x)*3+3])
print(n * 100 // (len(rows) * w))
PY
}
pct() { [ -f "$shots-$1.ppm" ] && [ -f "$shots-$2.ppm" ] && differ "$1" "$2" || echo 0; }
p=$(pct 3-page-b 4-pgdn); echo "Page Down changed $p % of the page"; [ "$p" -ge 5 ]; check "Page Down scrolls" $?
p=$(pct 4-pgdn 5-wheel); echo "the wheel changed $p % of the page"; [ "$p" -ge 5 ]; check "the mouse wheel scrolls (back up)" $?
p=$(pct 5-wheel 6-https); echo "the https address changed $p % of the page"; [ "$p" -ge 20 ]; check "the https page replaced page B (look at the screendump)" $?
! grep -aq "RELIBC PANIC" <<< "$out"; check "no relibc panic" $?
! grep -aqE "EXCEPTION RAISED|ended by signal SIG(SEGV|ABRT|BUS|ILL)" <<< "$out"; check "no program crashed" $?
echo "--- log"
grep -aE -- "-(STATUS|END)|^Commit|rror|netsurf|Mem:|/dev/" <<< "$out" | tail -30
grep -a "GET" "$work/http2.log" | grep -v steps.ion
cat "$work/drive.out"
ls -la "$shots"-*.ppm 2>/dev/null
cp "$log" "$ROOT/images/netsurf-pkg.log"
exit $fail
