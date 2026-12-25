#!/usr/bin/env bash
# QEMU test of a whole system update (#1517): stage, try, confirm, and the
# ways a try fails.
#
# Usage: scripts/test-sysupdate-cycle.sh <card.img> <repo-dir> [--work <dir>] [--marker <path>]
#
# <card.img>: a direct card with boot slots (make-sdcard.sh --direct
#   --card-root --slots) of an image with sysupdate, fatfsd and sysswap
#   (--experiment sysupdate); slot a holds the card's version.
# <repo-dir>: a flat package repository with the new system set and its
#   system.toml (version v2, repository "flat http://10.0.2.2:<port>"). It
#   is served on 127.0.0.1:<port> (CYCLE_PORT, default 18517) while the
#   test runs; QEMU's user network reaches it at 10.0.2.2. A release's
#   repository is made by scripts/publish-pkg-repo.sh --flat --system v2
#   --system-repository "flat http://10.0.2.2:<port>" (#1518).
# --marker <path>: a file (relative to /) that only the new release has.
#   It must be missing on the card, there after the good try, and gone
#   again after the rollback: the new content really moved in and out.
#
# QEMU runs no Pi firmware, so this script is the firmware: it reads
# config.txt from the card (tryboot.txt for a try boot, the one-shot flag
# of `reboot --try`, #1519) and boots that slot's kernel8.img, initramfs
# and cmdline.txt. After each boot it reads the card on the host.
#
# It is the boot watchdog too (#1513). QEMU's BCM2835 power management
# block keeps the registers but counts nothing down. When the chosen file
# has kernel_watchdog_timeout, the firmware would start the watchdog; this
# script then adds BOOTWATCH_TEST_ARMED=1 to the command line (the running
# watchdog that bootwatch looks for in RSTC), sees each feed in QEMU's log
# (-d unimp: a write to PM_WDOG), reads PM_WDOG and PM_RSTC over the
# monitor, takes a cleared counter as bootwatch's stop, and resets (quits
# QEMU) when the counter runs out: the fed
# seconds after the last feed, or WATCHDOG_FIRST seconds (default 60;
# QEMU starts slower than a Pi) before the first one.
#
# 1. Stage and try on slot a: slot b and tryboot.txt are written.
# 2. Good try: slot b boots, the root moves to v2 (sysswap), confirm
#    makes slot b the default (config.txt rewritten in place, one byte
#    changed) and drops
#    tryboot.txt. The next normal boot stays on slot b.
# 3. rollback by hand: config.txt names slot a; slot a boots and the root
#    moves back.
# 4. Failed check (SYSUPDATE_TEST_FAIL=1 on slot b): config.txt stays; the
#    old slot boots, the root moves back, status says why.
# 5. A try boot that never comes up (slot b's kernel8.img broken): the
#    watchdog resets, the old slot boots, status says the try did not
#    confirm.
# 6. A try boot that hangs before its confirm (SYSUPDATE_TEST_FAIL=hang):
#    bootwatch feeds until its limit (BOOTWATCH_LIMIT=60), then the
#    watchdog resets without anyone acting, and the old slot boots.
#
# Uses scripts/qemu-raspi3b.sh, so one run per clone at a time. About 40
# minutes.

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
card="" repo="" work="" marker=""
while [ $# -gt 0 ]; do
    case "$1" in
        --work) work="$2"; shift 2 ;;
        --marker) marker="$2"; shift 2 ;;
        *) if [ -z "$card" ]; then card="$1"; else repo="$1"; fi; shift ;;
    esac
done
[ -f "$card" ] && [ -f "$repo/system.toml" ] || {
    echo "usage: scripts/test-sysupdate-cycle.sh <card.img> <repo-dir with system.toml> [--work <dir>]" >&2; exit 1; }
[ -n "$work" ] || work="$(mktemp -d)"
mkdir -p "$work"
work="$(cd "$work" && pwd)"
card="$(cd "$(dirname "$card")" && pwd)/$(basename "$card")"
port="${CYCLE_PORT:-18517}"
tool="$ROOT/tools/redoxfs-file/target/release/redoxfs-file"
cargo build -q --release --manifest-path "$ROOT/tools/redoxfs-file/Cargo.toml"
v2="$(sed -n 's/^version *= *"\(.*\)".*/\1/p' "$repo/system.toml")"
fails=0
check() {
    if [ "$2" = "$3" ]; then echo "ok   $1"; else echo "FAIL $1: '$2', expected '$3'"; fails=$((fails + 1)); fi
}

python3 -m http.server "$port" --bind 127.0.0.1 --directory "$repo" > "$work/http.log" 2>&1 &
http=$!
trap 'kill $http 2>/dev/null || true' EXIT

# One command on the QEMU monitor; prints its answer.
cat > "$work/monitor.py" <<'EOF'
import socket, sys, time
s = socket.socket(socket.AF_UNIX)
s.connect(sys.argv[1])
s.settimeout(5)
def until_prompt():
    out = b""
    while not out.endswith(b"(qemu) "):
        out += s.recv(4096)
    return out.decode(errors="replace")
until_prompt()
s.sendall(sys.argv[2].encode() + b"\n")
if sys.argv[2] != "quit":
    print(until_prompt().replace("(qemu) ", "").strip())
EOF
monitor() { python3 "$work/monitor.py" "$1" "$2" 2>/dev/null || true; }
# A register of the power management block (PM at 0x3f100000), as a number.
pm_reg() {
    local v
    v="$(monitor "$1" "xp /1wx $2" | tr -d '\033' | sed -n 's/^[0-9a-f]*: 0x\([0-9a-f]*\).*/\1/p' | tail -n 1)"
    echo $((16#${v:-0}))
}
PM_RSTC=0x3f10001c PM_WDOG=0x3f100024

fat() { echo "$1@@1M"; }
fat_text() { mtype -i "$(fat "$1")" "::$2" 2>/dev/null | tr -d '\r' || true; }
fat_has() { mdir -b -i "$(fat "$1")" "::$2" > /dev/null 2>&1 && echo yes || echo no; }
config_slot() { fat_text "$1" "$2" | sed -n 's#^os_prefix=slots/\(.\)/$#\1#p'; }
config_sectors() { mcopy -n -i "$(fat "$1")" ::config.txt "$work/config.tmp" && echo $(( $(wc -c < "$work/config.tmp") % 512 == 0 ? 1 : 0 )); }
config_bytes() { mcopy -n -i "$(fat "$1")" ::config.txt "$work/config.tmp" && wc -c < "$work/config.tmp" | tr -d ' '; }

# The root (RedoxFS partition with cmdline.txt's UUID), cut out for
# redoxfs-file, which does not read MBR cards.
uuid="$(fat_text "$card" slots/a/cmdline.txt | sed -n 's/.*REDOXFS_UUID=\([^ ]*\).*/\1/p')"
root_start="" root_size=""
for part in $(sfdisk -d "$card" | sed -n 's/.*start= *\([0-9]*\), *size= *\([0-9]*\).*/\1:\2/p'); do
    dd if="$card" of="$work/root.fs" bs=512 skip="${part%:*}" count="${part#*:}" status=none
    if [ "$(head -c 7 "$work/root.fs")" = RedoxFS ] && [ "$("$tool" "$work/root.fs" uuid)" = "$uuid" ]; then
        root_start="${part%:*}" root_size="${part#*:}"
        break
    fi
done
[ -n "$root_start" ] || { echo "no RedoxFS partition with UUID $uuid on $card" >&2; exit 1; }
root_file() { # <image> <path>: the file's first line, or "none"
    dd if="$1" of="$work/root.fs" bs=512 skip="$root_start" count="$root_size" status=none
    rm -f "$work/got"
    "$tool" "$work/root.fs" get "$2" "$work/got" > /dev/null 2>&1 && head -n 1 "$work/got" || echo none
}
v1="$(fat_text "$card" slots/a/system-version | head -n 1)"
echo "     card: slot a $v1; repository: $v2 on port $port"

# boot <name> <image> <normal|try> [--words "W..."] [--kernel-broken] [qemu-raspi3b.sh options]:
# the firmware's choice of slot, then QEMU. Keeps $work/<name>.log and
# the card afterwards as $work/<name>.img.
boot() {
    local name="$1" image="$2" mode="$3" words="" broken=no
    shift 3
    while [ $# -gt 0 ]; do
        case "$1" in
            --words) words="$2"; shift 2 ;;
            --kernel-broken) broken=yes; shift ;;
            *) break ;;
        esac
    done
    local cfg=config.txt
    [ "$mode" = try ] && [ "$(fat_has "$image" tryboot.txt)" = yes ] && cfg=tryboot.txt
    local slot
    slot="$(config_slot "$image" "$cfg")"
    local dir="$work/slot-$name"
    rm -rf "$dir"
    mkdir -p "$dir"
    for file in kernel8.img initramfs cmdline.txt; do
        mcopy -n -i "$(fat "$image")" "::slots/$slot/$file" "$dir/$file"
    done
    # The firmware starts the boot watchdog for this boot.
    local wd
    wd="$(fat_text "$image" "$cfg" | sed -n 's/^kernel_watchdog_timeout=\([0-9]*\).*/\1/p')"
    [ -z "$wd" ] || words="BOOTWATCH_TEST_ARMED=1${words:+ $words}"
    [ -z "$words" ] || printf '%s %s\n' "$(tr -d '\r\n' < "$dir/cmdline.txt")" "$words" > "$dir/cmdline.txt"
    [ "$broken" = no ] || head -c 65536 /dev/zero > "$dir/kernel8.img"
    echo "     $name: $cfg -> slot $slot: $(cat "$dir/cmdline.txt")"
    local log="$ROOT/images/qemu-test.log"
    rm -f "$log"
    rm -f "$work/$name.watchdog"
    if [ -z "$wd" ]; then
        "$ROOT/scripts/qemu-raspi3b.sh" --direct "$dir" --image "$image" --test --usb-net "$@" \
            > "$work/$name.out" 2>&1 || echo "     ($name: qemu-raspi3b.sh: $(tail -n 1 "$work/$name.out"))"
    else
        local mon="$work/$name.mon" qlog="$work/$name.qemu"
        rm -f "$mon" "$qlog"
        "$ROOT/scripts/qemu-raspi3b.sh" --direct "$dir" --image "$image" --test --usb-net \
            --monitor "$mon" --qemu-log "$qlog" "$@" > "$work/$name.out" 2>&1 &
        local qpid=$! start=$SECONDS feeds=0 last="" left=${WATCHDOG_FIRST:-60} n rstc wdog=1
        while kill -0 $qpid 2>/dev/null; do
            sleep 1
            n="$(grep -a -c 'bcm2835_powermgt_write: WDOG' "$qlog" 2>/dev/null || true)"
            n="${n:-0}"
            if [ "$n" -gt "$feeds" ]; then
                feeds=$n last=$SECONDS
                wdog="$(pm_reg "$mon" $PM_WDOG)"
                # 16 µs ticks, 65536 a second.
                left=$(((wdog & 0xfffff) / 65536))
            fi
            # Stopped: RSTC without a reset configured, then the counter
            # cleared (QEMU's RSTC reads 0x102 from its own reset, so the
            # cleared counter is what shows the stop).
            rstc="$(pm_reg "$mon" $PM_RSTC)"
            if [ "$feeds" -gt 0 ] && [ $((wdog & 0xfffff)) -eq 0 ] && [ $((rstc & 0x30)) -ne $((0x20)) ]; then
                echo "stopped after $((SECONDS - start)) s, $((feeds - 1)) feeds" > "$work/$name.watchdog"
                wait $qpid || echo "     ($name: qemu-raspi3b.sh: $(tail -n 1 "$work/$name.out"))"
                break
            fi
            if [ $((SECONDS - ${last:-$start})) -gt "$left" ]; then
                echo "reset after $((SECONDS - start)) s, $feeds feeds" > "$work/$name.watchdog"
                monitor "$mon" quit
                wait $qpid || true
                break
            fi
        done
        [ -f "$work/$name.watchdog" ] || { wait $qpid || echo "     ($name: qemu-raspi3b.sh: $(tail -n 1 "$work/$name.out"))"; }
        echo "     $name: watchdog ${wd} s: $(cat "$work/$name.watchdog" 2>/dev/null || echo "QEMU ended first, $feeds feeds")"
    fi
    tr -d '\r' < "$log" 2>/dev/null | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g' > "$work/$name.log" || true
    cp "$ROOT/images/run.img" "$work/$name.img"
    grep -a -E '^(sysswap|sysupdate|bootwatch):' "$work/$name.log" | sed "s/^/     $name: /" || true
}
said() { grep -a -q -- "$2" "$work/$1.log" && echo yes || echo no; }
status_of() { root_file "$1" var/lib/sysupdate/status; }
# After login: wait for confirm (it runs at the end of the boot), then show.
SHOW="sleep 20; sysupdate status"

# --- 1. stage and try --------------------------------------------------------
boot stage "$card" normal --timeout 900 \
    --run "sysupdate check http://10.0.2.2:$port/system.toml; sysupdate stage http://10.0.2.2:$port/system.toml; sysupdate try --no-reboot; sysupdate status"
check "stage: check sees the update" "$(said stage "update: $v1 -> $v2")" yes
check "stage: staged $v2" "$(said stage "staged $v2: start it once")" yes
check "stage: slot b holds $v2" "$(fat_text "$work/stage.img" slots/b/system-version | head -n 1)" "$v2"
check "stage: tryboot.txt names slot b" "$(config_slot "$work/stage.img" tryboot.txt)" b
check "stage: tryboot.txt starts the boot watchdog" "$(fat_text "$work/stage.img" tryboot.txt | grep -c '^kernel_watchdog_timeout=15$')" 1
check "stage: config.txt still slot a" "$(config_slot "$work/stage.img" config.txt)" a
check "stage: config.txt is whole sectors" "$(config_sectors "$work/stage.img")" 1
size_a="$(config_bytes "$work/stage.img")"
check "stage: trying $v2" "$(root_file "$work/stage.img" var/lib/sysupdate/trying)" "$v2"
[ -z "$marker" ] || check "stage: $marker not on the old system" "$(root_file "$work/stage.img" "$marker")" none
cp "$work/stage.img" "$work/staged.img"
mcopy -n -i "$(fat "$work/staged.img")" ::config.txt "$work/config-a.txt"

# --- 2. a good try -----------------------------------------------------------
boot good "$work/staged.img" try --timeout 600 --run "$SHOW"
check "good: sysswap moved the root to $v2" "$(said good "root moved from system version $v1 to $v2")" yes
check "good: root at $v2" "$(root_file "$work/good.img" usr/lib/redox-rpi/system-version)" "$v2"
check "good: config.txt names slot b" "$(config_slot "$work/good.img" config.txt)" b
check "good: config.txt keeps its size" "$(config_bytes "$work/good.img")" "$size_a"
check "good: config.txt differs in one byte" "$(mcopy -n -i "$(fat "$work/good.img")" ::config.txt "$work/c.txt"; cmp -l "$work/c.txt" "$work/config-a.txt" | wc -l | tr -d ' ')" 1
check "good: tryboot.txt gone" "$(fat_has "$work/good.img" tryboot.txt)" no
check "good: bootwatch fed the watchdog" "$(said good 'bootwatch: feeding the boot watchdog')" yes
check "good: watchdog stopped after the confirm" "$(cut -d' ' -f1 "$work/good.watchdog" 2>/dev/null)" stopped
check "good: status confirmed" "$(status_of "$work/good.img" | sed "s/;.*//")" "confirmed $v2 on slot b"
boot after-good "$work/good.img" normal --timeout 600 --run "$SHOW"
check "after good: slot b again, root $v2" "$(root_file "$work/after-good.img" usr/lib/redox-rpi/system-version)" "$v2"
check "after good: no swap" "$(said after-good 'root moved')" no
[ -z "$marker" ] || check "after good: $marker of the new release is there" \
    "$([ "$(root_file "$work/after-good.img" "$marker")" != none ] && echo yes)" yes

# --- 3. rollback by hand -----------------------------------------------------
boot rollback "$work/after-good.img" normal --timeout 600 --run "sleep 5; sysupdate rollback --no-reboot"
check "rollback: config.txt names slot a" "$(config_slot "$work/rollback.img" config.txt)" a
check "rollback: config.txt is as before the update" "$(mcopy -n -i "$(fat "$work/rollback.img")" ::config.txt "$work/c.txt"; cmp -s "$work/c.txt" "$work/config-a.txt" && echo same)" same
boot after-rollback "$work/rollback.img" normal --timeout 600 --run "$SHOW"
check "after rollback: root moved back" "$(said after-rollback "root moved from system version $v2 to $v1")" yes
check "after rollback: root at $v1" "$(root_file "$work/after-rollback.img" usr/lib/redox-rpi/system-version)" "$v1"
[ -z "$marker" ] || check "after rollback: $marker gone" "$(root_file "$work/after-rollback.img" "$marker")" none

# --- 4. a try whose check fails ----------------------------------------------
# confirm restarts; QEMU's reset would start the same slot again (no
# firmware), so stop at its message.
boot failed "$work/staged.img" try --words SYSUPDATE_TEST_FAIL=1 --timeout 600 \
    --expect "sysupdate: the try of $v2 failed: .*restarting into the old system"
check "failed: reason kept" "$(root_file "$work/failed.img" var/lib/sysupdate/try-failed)" \
    "forced by SYSUPDATE_TEST_FAIL (tests only)"
check "failed: config.txt unchanged" "$(mcopy -n -i "$(fat "$work/failed.img")" ::config.txt "$work/c.txt"; cmp -s "$work/c.txt" "$work/config-a.txt" && echo same)" same
boot after-failed "$work/failed.img" normal --timeout 600 --run "$SHOW"
check "after failed: root moved back" "$(said after-failed "root moved from system version $v2 to $v1")" yes
check "after failed: root at $v1" "$(root_file "$work/after-failed.img" usr/lib/redox-rpi/system-version)" "$v1"
check "after failed: status says why" "$(status_of "$work/after-failed.img")" \
    "the try of $v2 failed: forced by SYSUPDATE_TEST_FAIL (tests only); running $v1 from slot a"
check "after failed: config.txt unchanged" "$(mcopy -n -i "$(fat "$work/after-failed.img")" ::config.txt "$work/c.txt"; cmp -s "$work/c.txt" "$work/config-a.txt" && echo same)" same
check "after failed: tryboot.txt gone" "$(fat_has "$work/after-failed.img" tryboot.txt)" no

# --- 5. a try boot that never comes up -----------------------------------------
boot dead "$work/staged.img" try --kernel-broken --timeout 300
check "dead: no login" "$(said dead 'login:')" no
check "dead: the watchdog reset it, never fed" "$(cut -d' ' -f1,5,6 "$work/dead.watchdog" 2>/dev/null)" "reset 0 feeds"
boot after-dead "$work/dead.img" normal --timeout 600 --run "$SHOW"
check "after dead: root at $v1" "$(root_file "$work/after-dead.img" usr/lib/redox-rpi/system-version)" "$v1"
check "after dead: status" "$(status_of "$work/after-dead.img")" \
    "the try of $v2 failed: no confirm: a hang, a panic or a power cut during the try boot; running $v1 from slot a"
check "after dead: config.txt unchanged" "$(mcopy -n -i "$(fat "$work/after-dead.img")" ::config.txt "$work/c.txt"; cmp -s "$work/c.txt" "$work/config-a.txt" && echo same)" same

# --- 6. a try boot that hangs before its confirm --------------------------------
# Nobody acts: the expected line never comes, the watchdog ends the boot.
boot hang "$work/staged.img" try --words "BOOTWATCH_LIMIT=60 SYSUPDATE_TEST_FAIL=hang" --timeout 600 \
    --expect "no line expected: only the watchdog ends this boot"
check "hang: confirm hung" "$(said hang 'hanging before the confirm')" yes
check "hang: bootwatch gave up after its limit" "$(said hang 'bootwatch: no confirm in 60 s')" yes
check "hang: the watchdog reset it" "$(cut -d' ' -f1 "$work/hang.watchdog" 2>/dev/null)" reset
check "hang: config.txt unchanged" "$(mcopy -n -i "$(fat "$work/hang.img")" ::config.txt "$work/c.txt"; cmp -s "$work/c.txt" "$work/config-a.txt" && echo same)" same
boot after-hang "$work/hang.img" normal --timeout 600 --run "$SHOW"
check "after hang: root moved back" "$(said after-hang "root moved from system version $v2 to $v1")" yes
check "after hang: root at $v1" "$(root_file "$work/after-hang.img" usr/lib/redox-rpi/system-version)" "$v1"
check "after hang: status" "$(status_of "$work/after-hang.img")" \
    "the try of $v2 failed: no confirm: a hang, a panic or a power cut during the try boot; running $v1 from slot a"
check "after hang: tryboot.txt gone" "$(fat_has "$work/after-hang.img" tryboot.txt)" no

echo "     logs in $work"
if [ "$fails" -eq 0 ]; then echo "PASS: all checks"; else echo "FAIL: $fails checks"; fi
[ "$fails" -eq 0 ]
