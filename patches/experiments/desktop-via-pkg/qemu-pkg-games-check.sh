#!/usr/bin/env bash
# QEMU checks for "one package per game" (#1265), on a card without the
# desktop (#1134).
#
# alone:  installs rpi-desktop and one game, then checks the game's launcher
#         entry, that the other game did not come along, and that the game
#         runs in the desktop. Then installs the second game and removes the
#         first: its entry goes, the second game keeps entry and libraries
#         and still runs (needs the pkgutils fix of #1270). Then removes the second.
#         Run it once per order of the games. The second game is Ri-li for
#         Sopwith, Sopwith for the others. The downloads of the first
#         install are deleted before the second: pkg keeps them, and Tux
#         Typing's leave no room for another game (docs/packages.md).
# size:   installs rpi-desktop and one game, boots the same card again (init
#         empties /tmp, where pkg keeps its downloads) and prints the free
#         space on the root partition before, after and after the reboot.
# update: installs rpi-desktop and rpi-games from an older package set whose
#         rpi-games owns the launcher entries (v0.10.0), then updates from
#         the new set: each game has exactly one entry and still runs. Needs
#         a card with room for both versions of every changed package
#         (make-sdcard.sh --card-root --root-free 512): pkg keeps all new
#         files next to the old ones until the end.
#
# Package sets: scripts/publish-pkg-repo.sh --flat (docs/packages.md), both
# signed with the same key. The card is copied, the original stays as it is.
#
# Usage: qemu-pkg-games-check.sh alone|size <card> <repo> sopwith|ri-li|tuxtype
#        qemu-pkg-games-check.sh update <old card> <old repo> <new repo>
# PKG_PORT (default 18165) and the two ports after it serve the sets and the steps on 127.0.0.1.
# Prints PASS or FAIL per step; exit status 0 when every step passes.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
mode="${1:?alone, size or update}"
card="${2:?card image}"
repo="$(cd "${3:?repo dir}" && pwd)"
port="${PKG_PORT:-18165}"
case "$mode" in
    alone | size)
        first="${4:?sopwith, ri-li or tuxtype}"; new="$repo"
        case "$first" in sopwith) second=ri-li ;; ri-li | tuxtype) second=sopwith ;; *) echo "no game $first" >&2; exit 2 ;; esac ;;
    update) new="$(cd "${4:?new repo dir}" && pwd)" ;;
    *) echo "unknown mode $mode" >&2; exit 2 ;;
esac
for d in "$repo" "$new"; do
    [ -f "$d/repo.toml" ] && [ -f "$d/id_ed25519.pub.toml" ] || { echo "$d is not a flat repository" >&2; exit 2; }
done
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
shot="$ROOT/images/pkg-games-$mode${first:+-$first}.ppm"
rm -f "$log" "$shot"

python3 -m http.server "$port" --bind 127.0.0.1 --directory "$repo" > "$work/http1.log" 2>&1 &
http1=$!
python3 -m http.server "$((port + 1))" --bind 127.0.0.1 --directory "$new" > "$work/http2.log" 2>&1 &
http2=$!
python3 -m http.server "$((port + 2))" --bind 127.0.0.1 --directory "$work/www" > "$work/http3.log" 2>&1 &
http3=$!
helper=
trap 'kill $http1 $http2 $http3 $helper 2>/dev/null; rm -rf "$work"' EXIT
sleep 1

binary() { case "$1" in sopwith) echo /usr/bin/sopwith ;; ri-li) echo /usr/bin/Ri_li ;; tuxtype) echo /usr/bin/tuxtype ;; esac; }
# What the launcher entry starts: tuxtype-de is a script that runs tuxtype.
starter() { case "$1" in tuxtype) echo /usr/bin/tuxtype-de ;; *) binary "$1" ;; esac; }
entry() { case "$1" in sopwith) echo 68_sopwith ;; ri-li) echo 69_ri-li ;; tuxtype) echo 72_tuxtype ;; esac; }

# The desktop starts for the user logged in on the console (#814): log in as
# root there. Later close the welcome terminal and take the screendump.
marker() {
    for _ in $(seq 3000); do
        [ -f "$log" ] && tr -d "\r" < "$log" 2>/dev/null | grep -aq "^$1" && return
        sleep 1
    done
}
monitor() {
    python3 - "$mon" "$@" <<'PY'
import socket, sys, time
m = socket.socket(socket.AF_UNIX); m.connect(sys.argv[1])
for command in sys.argv[2:]:
    if command.startswith("wait "): time.sleep(float(command[5:])); continue
    m.sendall(command.encode() + b"\n"); time.sleep(0.2)
time.sleep(3)
PY
}
(
    marker LOGIN-NOW
    monitor "sendkey r" "sendkey o" "sendkey o" "sendkey t" "sendkey ret" "wait 2" \
        "sendkey p" "sendkey a" "sendkey s" "sendkey s" "sendkey w" "sendkey o" "sendkey r" "sendkey d" "sendkey ret"
    marker CLOSE-WELCOME
    sleep 5
    monitor "sendkey ret"
    marker SHOT-NOW
    monitor "screendump $shot"
) &
helper=$!

# The steps are an ion script the card fetches: as one long command line ion drops
# everything after a command that fails to start.
steps="$work/www/steps.ion"
echo "# written by qemu-pkg-games-check.sh" > "$steps"
step() { printf '%s\n' "$1" >> "$steps"; }
pkg_step() { step "pkg --yes $2 &> /tmp/p.txt; echo $1-STATUS \$?; cat /tmp/p.txt; df -h / /tmp; echo $1-END"; }
state() { step "echo $1-STATE; ls /usr/share/ui/apps /usr/bin/sopwith /usr/bin/Ri_li /usr/bin/tuxtype ^>/dev/null; echo $1-STATE-END"; }
# $1 = label, $2 = program, $3 = what starts it (default the program): start
# it in the desktop, look after 20 s (Tux Typing loads longer), end it.
# The program is named by the launcher entry's binary= line (checked below).
play() {
    step "${3:-$2} &> /tmp/game.txt &"
    step "sleep $([ "$2" = /usr/bin/tuxtype ] && echo 60 || echo 20); echo $1-PLAY; ps | grep $2; tail -5 /tmp/game.txt; echo $1-PLAY-END"
}
# The first word of ps' line for the program is its process number.
end_game() { step "let row = [@(ps | grep $1)]; kill @row[0]; sleep 3; kill -KILL @row[0] ^>/dev/null; sleep 2; echo ended"; }
start_desktop() {
    step "sleep 5; echo LOGIN-NOW; sleep 15"
    step "desktop"
    step "sleep 20; echo CLOSE-WELCOME; sleep 15"
}

step "echo \"flat http://10.0.2.2:$port\" > /etc/pkg.d/40_redox-rpi"
# The hold list names our repository by its host: the test's is 10.0.2.2.
step "for p in [base base-initfs bootloader kernel relibc pkgutils]; echo \"\$p 10.0.2.2\" >> /tmp/hold; end"
step "cp /tmp/hold /etc/pkg/hold; cat /etc/pkg/hold"
if [ "$mode" = size ]; then
    step "df -h /; echo FRESH-END"
    pkg_step INSTALL1 "install rpi-desktop $first"; state S1
elif [ "$mode" = alone ]; then
    b1="$(binary "$first")"; b2="$(binary "$second")"
    pkg_step INSTALL1 "install rpi-desktop $first"; state S1
    step "cat /usr/share/ui/apps/$(entry "$first"); echo ENTRY-END"
    start_desktop
    play G1 "$b1" "$(starter "$first")"; step "echo SHOT-NOW; sleep 10"; end_game "$b1"
    step "rm -rf /tmp/pkg_download"
    pkg_step INSTALL2 "install $second"; state S2
    pkg_step REMOVE1 "remove $first"; state S3
    play G2 "$b2" "$(starter "$second")"; end_game "$b2"
    pkg_step REMOVE2 "remove $second"; state S4
    step "ls /usr/bin/orbital /usr/bin/desktop; echo DESKTOP-END"
else
    pkg_step INSTALL1 "install rpi-desktop rpi-games"; state S1
    step "echo \"flat http://10.0.2.2:$((port + 1))\" > /etc/pkg.d/40_redox-rpi"
    pkg_step UPDATE "update"
    state S2
    start_desktop
    play G1 /usr/bin/sopwith; step "echo SHOT-NOW; sleep 10"; end_game /usr/bin/sopwith
    play G2 /usr/bin/Ri_li; end_game /usr/bin/Ri_li
    step "echo n | pkg update &> /tmp/p.txt; echo AGAIN-STATE; cat /tmp/p.txt; echo AGAIN-STATE-END"
fi
# Stop QEMU when the console log stands still for 15 minutes: no step takes
# that long, so the run hangs.
(
    while sleep 30; do
        [ -f "$log" ] || continue
        [ $(($(date +%s) - $(stat -c %Y "$log"))) -lt 900 ] && continue
        echo "no console output for 15 minutes, QEMU stopped" >&2
        monitor "screendump $shot" "quit"; exit
    done
) &
watch=$!
trap 'kill $http1 $http2 $http3 $helper $watch 2>/dev/null; rm -rf "$work"' EXIT
"$ROOT/scripts/qemu-raspi3b.sh" --direct "$work/fw" --image "$copy" --usb-net \
    --timeout "${QEMU_TIMEOUT:-5400}" --monitor "$mon" --run "sleep 60" \
    --run "curl -s -o /tmp/steps.ion http://10.0.2.2:$((port + 2))/steps.ion" --run "ion /tmp/steps.ion" > "$work/qemu.out" 2>&1
echo "qemu status $?"
if [ "$mode" = size ]; then
    # The card as the first run left it, booted again.
    cp "$log" "$work/first.log"
    cp "$ROOT/images/run.img" "$copy"
    "$ROOT/scripts/qemu-raspi3b.sh" --direct "$work/fw" --image "$copy" --usb-net --timeout 900 \
        --run "df -h /; ls /tmp /usr/share/ui/apps; echo REBOOT-END" > "$work/qemu2.out" 2>&1
    echo "qemu status $?"
    cat "$work/first.log" "$log" > "$work/both.log"; cp "$work/both.log" "$log"
fi
pkill -P "$helper" 2>/dev/null

out="$(tr -d '\r' < "$log" | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g; s/\x1b\][^\a]*\a//g')"
fail=0
check() { if [ "$2" = 0 ]; then echo "PASS $1"; else echo "FAIL $1"; fail=1; fi; }
part() { sed -n "/^$1\$/,/^$1-END\$/p" <<< "$out"; }
# pkg's exit status is 0 after an error too.
ok() { part_of "$2" | grep -aq "^Commit complete" && ! part_of "$2" | grep -aq "error:"; check "$1" $?; }
part_of() { sed -n "/^$1-STATUS/,/^$1-END\$/p" <<< "$out"; }
has() { part "$1-STATE" | grep -aq "$2"; }
game_in() { has "$1" "$(entry "$2")" && has "$1" "$(binary "$2")"; }
game_out() { ! has "$1" "[0-9]_$2" && ! has "$1" "$(binary "$2")"; }
runs() { part "$1-PLAY" | grep -aqE "^ *[0-9]+ +[0-9]+ +[0-9]+ .*$2 *\$"; }
if [ "$mode" = size ]; then
    ok "pkg install rpi-desktop $first" INSTALL1
    game_in S1 "$first"; check "$first is installed with its launcher entry" $?
    sed -n '/^S1-STATE-END/,/^REBOOT-END/p' <<< "$out" | grep -aq "$(entry "$first")"
    check "the entry is there after the reboot" $?
    for at in FRESH INSTALL1 REBOOT; do
        echo "free on / ($at): $(sed "/^$at-END/q" <<< "$out" | grep -aE '^/ +[0-9.]+M' | tail -1 | awk '{print $4}')"
    done
elif [ "$mode" = alone ]; then
    ok "pkg install rpi-desktop $first" INSTALL1
    game_in S1 "$first"; check "$first is installed with its launcher entry" $?
    game_out S1 "$second"; check "$second did not come along" $?
    grep -aq "^binary=$(starter "$first")\$" <<< "$out"; check "the entry starts $(starter "$first")" $?
    runs G1 "$b1"; check "$first runs in the desktop" $?
    ok "pkg install $second" INSTALL2
    game_in S2 "$first" && game_in S2 "$second"; check "both games with their entries" $?
    ok "pkg remove $first" REMOVE1
    has S3 "10_terminal" && game_out S3 "$first"; check "$first and its entry are gone" $?
    game_in S3 "$second"; check "$second stays with its entry" $?
    runs G2 "$b2"; check "$second still runs" $?
    ok "pkg remove $second" REMOVE2
    has S4 "10_terminal" && game_out S4 "$second"; check "$second and its entry are gone" $?
    ! sed -n '/^S4-STATE-END/,/^DESKTOP-END/p' <<< "$out" | grep -aq "No such file" && grep -aq "^DESKTOP-END" <<< "$out"
    check "the desktop stays" $?
else
    ok "pkg install rpi-desktop rpi-games (old set)" INSTALL1
    has S1 70_sopwith && has S1 71_ri-li; check "the old rpi-games brings the entries" $?
    ok "pkg update (new set)" UPDATE
    for g in sopwith ri-li; do
        game_in S2 "$g" && [ "$(part S2-STATE | grep -ac "[0-9]_$g")" = 1 ]
        check "$g has exactly one entry after the update" $?
    done
    runs G1 /usr/bin/sopwith; check "Sopwith runs after the update" $?
    runs G2 /usr/bin/Ri_li; check "Ri-li runs after the update" $?
    part AGAIN-STATE | grep -aq . && ! part AGAIN-STATE | grep -aqi "to update\|error"
    check "a second pkg update has nothing to do" $?
fi
echo "--- log"
grep -aE -- "-(STATUS|END|STATE|PLAY)|_sopwith|_ri-li|/dev/|/scheme/|error|rror:" <<< "$out" | tail -70
ls -la "$shot" 2>/dev/null
cp "$log" "$ROOT/images/pkg-games-$mode${first:+-$first}.log"
# The steps stop each game with kill: ending must not crash it (#1290).
! grep -aqE "ended by signal SIG(SEGV|ABRT|BUS|ILL)|EXCEPTION RAISED" <<< "$out"; check "no program crashed" $?
exit $fail
