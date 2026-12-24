#!/usr/bin/env bash
# QEMU check for the package desktop-autostart (#1344), on a card with the
# desktop as a package (desktop-via-pkg): three boots of the same disk.
#  1. `pkg install desktop-autostart` (it brings rpi-desktop); its two init
#     entries are in /etc/init.d.
#  2. After the restart Orbital and the launcher run without a login, the
#     launcher entries are in the expected language; `pkg remove
#     desktop-autostart` takes the entries and the programs away.
#  3. After the next restart Orbital does not start; the text console is back.
# The screen of boots 2 and 3 is kept as images/autostart-{2-desktop,3-console}.ppm:
# look at them, boot 2 has to show the launcher bar with restart and
# power off, its menu (autostart-2-desktop-menu.ppm) the names in the
# language, boot 3 the login.
#
# Usage: qemu-autostart-check.sh <harddrive.img> <flat repo> [de|en]
# The last argument is the language the launcher entries must have (default
# en; de on a card with /etc/keymap de and no LANG). The image is copied,
# the original stays as it is. PKG_PORT (default 18177) serves the repo and
# the steps on 127.0.0.1. SSH_PORT and DEVSH_PORT go to qemu-raspi3b.sh, for
# a second QEMU on the same host. Prints PASS or FAIL per step; exit status 0
# when all pass.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
image="${1:?harddrive.img}"
repo="$(cd "${2:?repo dir}" && pwd)"
lang="${3:-en}"
port="${PKG_PORT:-18177}"
[ -f "$repo/repo.toml" ] && [ -f "$repo/id_ed25519.pub.toml" ] || { echo "$repo is not a flat repository" >&2; exit 2; }
case "$lang" in de|en) ;; *) echo "language de or en" >&2; exit 2 ;; esac
work="$(mktemp -d)"
mkdir "$work/www"
cp "$image" "$work/disk.img"
mon="$work/monitor.sock"
log="$ROOT/images/qemu-test.log"
shots="$ROOT/images/autostart"
rm -f "$shots"-*.ppm
python3 -m http.server "$port" --bind 127.0.0.1 --directory "$repo" > "$work/http1.log" 2>&1 &
http1=$!
python3 -m http.server "$((port + 1))" --bind 127.0.0.1 --directory "$work/www" > "$work/http2.log" 2>&1 &
http2=$!
helper=
trap 'kill $http1 $http2 $helper 2>/dev/null; rm -rf "$work"' EXIT
sleep 1

# A screendump when the console log shows the marker (SHOT2-NOW, SHOT3-NOW).
shooter() {
    python3 - "$mon" "$log" "$shots-$1.ppm" "$2" <<'PY' &
import re, socket, sys, time
mon, log, out, mark = sys.argv[1:5]
for _ in range(4000):
    try:
        if re.search(rb"^" + mark.encode(), open(log, "rb").read().replace(b"\r", b""), re.M): break
    except OSError: pass
    time.sleep(0.5)
else: sys.exit(1)
m = socket.socket(socket.AF_UNIX); m.connect(mon)
def cmd(c, t=0.3): m.sendall(c.encode() + b"\n"); time.sleep(t)
cmd(f"screendump {out}", 3)
if mark == "SHOT2-NOW":
    # Open the launcher menu (bottom left) for its names: pointer to the top
    # left corner, then down in steps (QEMU's mouse is relative).
    for _ in range(10): cmd("mouse_move -200 -200", 0.1)
    time.sleep(1)
    for dx, dy in [(22, 50)] + [(0, 50)] * 8 + [(0, 6)]: cmd(f"mouse_move {dx} {dy}", 0.1)
    time.sleep(1); cmd("mouse_button 1", 0.2); cmd("mouse_button 0", 3)
    cmd(f"screendump {out[:-4]}-menu.ppm", 3)
PY
    helper=$!
}
# One boot of the disk; its steps come from steps.ion over HTTP.
boot() {
    local n="$1"; shift
    printf '%s\n' "$@" > "$work/www/steps.ion"
    "$ROOT/scripts/qemu-raspi3b.sh" --image "$work/disk.img" --sd-size 4096 --usb-net \
        --device usb-mouse --timeout "${QEMU_TIMEOUT:-1500}" --monitor "$mon" --run "sleep 30" \
        --run "curl -s -o /tmp/steps.ion http://10.0.2.2:$((port + 1))/steps.ion" --run "ion /tmp/steps.ion" > "$work/qemu$n.out" 2>&1
    echo "boot $n: qemu status $?"
    tr -d '\r' < "$log" | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g; s/\x1b\][^\a]*\a//g' > "$work/boot$n.log"
    cp "$log" "$ROOT/images/autostart-boot$n.log"
    cp "$ROOT/images/run.img" "$work/disk.img"
}

boot 1 \
    "echo \"flat http://10.0.2.2:$port\" > /etc/pkg.d/40_redox-rpi" \
    "for p in [base base-initfs bootloader kernel relibc pkgutils]; echo \"\$p 10.0.2.2\" >> /tmp/hold; end" \
    "cp /tmp/hold /etc/pkg/hold" \
    "pkg --yes install desktop-autostart &> /tmp/p.txt; echo INSTALL-STATUS \$?; tail -n 15 /tmp/p.txt; echo INSTALL-END" \
    "echo ETC; ls /etc/init.d; echo ETC-END"
shooter 2-desktop SHOT2-NOW
boot 2 \
    "sleep 40" \
    "echo PS; ps; echo PS-END" \
    "echo APPS; cat /usr/share/ui/apps/98_restart /usr/share/ui/apps/99_poweroff; echo APPS-END" \
    "echo SHOT2-NOW; sleep 25" \
    "pkg --yes remove desktop-autostart &> /tmp/r.txt; echo REMOVE-STATUS \$?; tail -n 10 /tmp/r.txt; echo REMOVE-END" \
    "echo LEFT; ls /etc/init.d /usr/share/ui/apps; ls /usr/bin/desktop-boot; echo LEFT-END"
wait "$helper" 2>/dev/null
shooter 3-console SHOT3-NOW
boot 3 \
    "sleep 40" \
    "echo PS; ps; echo PS-END" \
    "echo SHOT3-NOW; sleep 10"
wait "$helper" 2>/dev/null

fail=0
check() { if [ "$2" = 0 ]; then echo "PASS $1"; else echo "FAIL $1"; fail=1; fi; }
part() { sed -n "/^$2\$/,/^$2-END\$/p" "$work/boot$1.log"; }
inst="$(sed -n '/^INSTALL-STATUS/,/^INSTALL-END$/p' "$work/boot1.log")"
# pkg's exit status is 0 after an error too.
grep -aq "^Commit complete" <<< "$inst" && ! grep -aq "error:" <<< "$inst"; check "pkg install desktop-autostart" $?
words() { part "$@" | tr -s " " "\n"; }
words 1 ETC | grep -aqx "20_orbital" && words 1 ETC | grep -aqx "30_console_switch"; check "its entries are in /etc/init.d" $?
part 2 PS | grep -aq "/usr/bin/orbital" && part 2 PS | grep -aq "launcher"; check "boot 2: Orbital and the launcher run without a login" $?
grep -aq "desktop-boot: starting the desktop, language $lang" "$work/boot2.log" && part 2 APPS | grep -aqx "name\[de\]=Neu starten"; check "boot 2: texts in language $lang (look at the menu screendump)" $?
rem="$(sed -n '/^REMOVE-STATUS/,/^REMOVE-END$/p' "$work/boot2.log")"
! grep -aq "error:" <<< "$rem" && grep -aq "REMOVE-STATUS 0" <<< "$rem"; check "pkg remove desktop-autostart" $?
! words 2 LEFT | grep -aqE "^(20_orbital|30_console_switch|98_restart|99_poweroff)$|^/usr/bin/desktop-boot$"; check "boot 2: remove took the entries and programs away" $?
grep -aq "^PS-END" "$work/boot3.log" && ! part 3 PS | grep -aq "/usr/bin/orbital"; check "boot 3: Orbital does not start, the login is back" $?
if [ -f "$shots-2-desktop.ppm" ] && [ -f "$shots-3-console.ppm" ]; then
    p=$(python3 - "$shots-2-desktop.ppm" "$shots-3-console.ppm" <<'PY'
import sys
def load(p):
    d = open(p, "rb").read(); parts = d.split(b"\n", 3)
    w, h = map(int, parts[1].split()); return w, h, parts[3]
w, h, a = load(sys.argv[1]); _, _, b = load(sys.argv[2])
print(sum(1 for i in range(0, w * h * 3, 3) if a[i:i+3] != b[i:i+3]) * 100 // (w * h))
PY
)
else p=0; fi
echo "the screen of boot 2 and boot 3 differ in $p % of the pixels"; [ "$p" -ge 20 ]; check "the desktop at boot 2, the console at boot 3 (look at the screendumps)" $?
! cat "$work"/boot?.log | grep -aq "RELIBC PANIC"; check "no relibc panic" $?
! cat "$work"/boot?.log | grep -aqE "ended by signal SIG(SEGV|ABRT|BUS|ILL)"; check "no program ended by a signal" $?
echo "--- log"
for n in 1 2 3; do echo "boot $n:"; grep -aE -- "-STATUS|^Commit|rror|^name=|orbital|launcher|desktop-boot|EXCEPTION" "$work/boot$n.log" | grep -v "^\[" | tail -20; done
ls -la "$shots"-*.ppm 2>/dev/null
exit $fail
