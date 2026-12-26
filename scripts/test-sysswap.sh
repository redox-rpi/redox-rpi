#!/usr/bin/env bash
# QEMU test of sysswap (#1516): the root filesystem follows the boot slot.
#
# Usage: scripts/test-sysswap.sh <card.img> [--work <dir>] [--points <k,...>]
#
# <card.img> is a direct card-root card (scripts/make-sdcard.sh --direct
# --card-root) of an image whose initfs has sysswap. QEMU runs no Pi
# firmware, so a "slot" here is the card's kernel8.img, initramfs and
# cmdline.txt with SYSTEM_VERSION=v1 (slot a) or v2 (slot b) added, as
# scripts/make-sdcard.sh --slots writes them.
#
# 1. Stage: boot slot a; the root takes v1. Then stage v2 in
#    /var/lib/sysupdate/next as sysupdate stage (#1515) will: every file of
#    the base and relibc packages with a marker line added, a link that
#    points elsewhere, one file only v2 has and one only v1 has.
# 2. Forward: boot slot b; the root is v2, prev holds v1.
# 3. Back: then slot a; the root is v1 again, byte for byte, next holds v2.
#    pkg's list follows: v2's entries for the set's packages, the rest kept.
# 4. Power cut: from the staged card, boot slot b with SYSSWAP_TEST_STOP=k
#    and kill QEMU when sysswap stops before step k; boot again from that
#    card (slot b, then slot a, in turns): the root is all v2 or all v1.
#
# The files are compared on the host (tools/redoxfs-file). Exits 0 when
# every check passes. Uses scripts/qemu-raspi3b.sh, so one run per clone at
# a time (images/run.img). Takes about 30 minutes.

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
card=""
work=""
points=""
while [ $# -gt 0 ]; do
    case "$1" in
        --work) work="$2"; shift 2 ;;
        --points) points="$2"; shift 2 ;;
        *) card="$1"; shift ;;
    esac
done
[ -f "$card" ] || { echo "usage: scripts/test-sysswap.sh <card.img> [--work <dir>] [--points <k,...>]" >&2; exit 1; }
[ -n "$work" ] || work="$(mktemp -d)"
mkdir -p "$work"
work="$(cd "$work" && pwd)"
card="$(cd "$(dirname "$card")" && pwd)/$(basename "$card")"
tool="$ROOT/tools/redoxfs-file/target/release/redoxfs-file"
cargo build -q --release --manifest-path "$ROOT/tools/redoxfs-file/Cargo.toml"
recipes="$ROOT/upstream/redox/recipes/core"
STATE=var/lib/sysupdate
VERSION=usr/lib/redox-rpi/system-version
MARK='# sysswap-v2'
fails=0
check() {
    if [ "$2" = "$3" ]; then echo "ok   $1"; else echo "FAIL $1: '$2', expected '$3'"; fails=$((fails + 1)); fi
}

# --- slots -----------------------------------------------------------------
fat="$card@@1M"
mkdir -p "$work/files"
for file in kernel8.img initramfs cmdline.txt; do
    mcopy -o -n -i "$fat" "::$file" "$work/files/$file"
done
# The card has an MBR, so redoxfs-file works on its root partition cut out:
# the RedoxFS partition with the UUID that cmdline.txt names.
uuid="$(sed -n 's/.*REDOXFS_UUID=\([^ ]*\).*/\1/p' "$work/files/cmdline.txt")"
root_start="" root_size=""
for part in $(sfdisk -d "$card" | sed -n 's/.*start= *\([0-9]*\), *size= *\([0-9]*\).*/\1:\2/p'); do
    dd if="$card" of="$work/root.fs" bs=512 skip="${part%:*}" count="${part#*:}" status=none
    if [ "$(head -c 7 "$work/root.fs")" = RedoxFS ] && [ "$("$tool" "$work/root.fs" uuid)" = "$uuid" ]; then
        root_start="${part%:*}" root_size="${part#*:}"
        break
    fi
done
[ -n "$root_start" ] || { echo "no RedoxFS partition with UUID $uuid on $card" >&2; exit 1; }
cut_root() { dd if="$1" of="$work/root.fs" bs=512 skip="$root_start" count="$root_size" status=none; }
put_root() { dd if="$work/root.fs" of="$1" bs=512 seek="$root_start" conv=notrunc status=none; }

slot() { # <dir> <words>: a slot with these words added to cmdline.txt
    rm -rf "$1"
    mkdir -p "$1"
    cp "$work/files/kernel8.img" "$work/files/initramfs" "$1/"
    printf '%s %s\n' "$(tr -d '\n' < "$work/files/cmdline.txt")" "$2" > "$1/cmdline.txt"
}
slot "$work/slot-a" "SYSTEM_VERSION=v1"
slot "$work/slot-b" "SYSTEM_VERSION=v2"

# boot <name> <slot dir> <image> [qemu-raspi3b.sh options]: boot, keep the
# log as $work/<name>.log and the card as $work/<name>.img.
boot() {
    local name="$1" dir="$2" image="$3"
    shift 3
    local log="$ROOT/images/qemu-test.log"
    rm -f "$log"
    "$ROOT/scripts/qemu-raspi3b.sh" --direct "$dir" --image "$image" --test --timeout 600 "$@" \
        > "$work/$name.out" 2>&1 || echo "     ($name: qemu-raspi3b.sh failed, see $work/$name.out)"
    tr -d '\r' < "$log" 2>/dev/null | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g' > "$work/$name.log" || true
    cp "$ROOT/images/run.img" "$work/$name.img"
    grep -a 'sysswap:' "$work/$name.log" | sed "s/^/     $name: /" || true
}
# said <name> <text>: 1 when sysswap printed this line in that boot, else 0
said() { grep -a -q "sysswap: $2" "$work/$1.log" && echo 1 || echo 0; }
booted() { grep -a -c 'login:' "$work/$1.log" | awk '{print ($1 > 0) ? "yes" : "no"}'; }

# --- the system set ----------------------------------------------------------
# Every file of the base and relibc packages that the running system uses:
# no headers or static libraries, no links.
: > "$work/set"
for recipe in base relibc; do
    stage="$recipes/$recipe/target/aarch64-unknown-redox/stage"
    [ -d "$stage" ] || { echo "no $stage: build the image first" >&2; exit 1; }
    (cd "$stage" && find . -type f ! -path './usr/include/*' ! -name '*.a' ! -name '*.o' | sed 's#^\./##') >> "$work/set"
done
sort -u -o "$work/set" "$work/set"
grep -v -x "$VERSION" "$work/set" > "$work/set.tmp" && mv "$work/set.tmp" "$work/set"

# v1 as the card has it, v2 = v1 plus the marker line.
rm -rf "$work/v1" "$work/v2"
cut_root "$card"
: > "$work/set.found"
while read -r path; do
    mkdir -p "$work/v1/$(dirname "$path")" "$work/v2/$(dirname "$path")"
    if "$tool" "$work/root.fs" get "$path" "$work/v1/$path" > /dev/null 2>&1; then
        cp "$work/v1/$path" "$work/v2/$path"
        printf '%s\n' "$MARK" >> "$work/v2/$path"
        echo "$path" >> "$work/set.found"
    else
        rm -f "$work/v1/$path" "$work/v2/$path"
    fi
done < "$work/set"
mv "$work/set.found" "$work/set"
gone=usr/lib/sysswap-test/gone-in-v2
new=usr/lib/sysswap-test/new-in-v2
mkdir -p "$work/v1/usr/lib/sysswap-test" "$work/v2/usr/lib/sysswap-test"
echo gone > "$work/v1/$gone"
echo new > "$work/v2/$new"
# A link that points elsewhere in v2 (relibc's rename must move the link,
# not its target); redoxfs-file reads a link as its target.
link=usr/lib/sysswap-test/link
printf target-v1 > "$work/v1/$link"
printf target-v2 > "$work/v2/$link"
printf '%s\n' "$link" "$gone" "$new" >> "$work/set"
mkdir -p "$work/v1/$(dirname "$VERSION")" "$work/v2/$(dirname "$VERSION")"
echo v1 > "$work/v1/$VERSION.want"
echo v2 > "$work/v2/$VERSION.want"
count=$(wc -l < "$work/set")
bytes=$(du -sb "$work/v2" | cut -f1)
echo "     system set: $count files, $bytes bytes"

# pkg's list: v2 changes base's entry and adds a package, as pkg --root
# writes them into next/root/etc/pkg/packages.toml.
"$tool" "$work/root.fs" get etc/pkg/packages.toml "$work/packages-v1.toml" > /dev/null
cat > "$work/packages-set.toml" <<'TOML'
[installed.base]
remote = "local"
blake3 = "sysswap-v2"
manual = true
storage_size = 1
dependencies = []
dependents = ["sysswap-test"]

[installed.sysswap-test]
remote = "local"
blake3 = "sysswap-v2"
manual = false
storage_size = 1
dependencies = ["base"]
dependents = []
TOML

# The stage script, run on the card by ion.
next="/$STATE/next"
{
    echo "mkdir -p /usr/lib/sysswap-test"
    echo "echo gone > /$gone"
    echo "ln -s target-v1 /$link"
    # Every path in single quotes: in ion, @ starts an array (getty@.service).
    sed 's#/[^/]*$##' "$work/set" | sort -u | sed "s#^\(.*\)\$#mkdir -p '$next/root/\1'#"
    while read -r path; do
        case "$path" in
            "$gone") ;;
            "$link") echo "ln -s target-v2 '$next/root/$link'" ;;
            "$new") echo "echo new > '$next/root/$new'" ;;
            *) echo "cp '/$path' '$next/root/$path'"
               echo "echo '$MARK' >> '$next/root/$path'" ;;
        esac
    done < "$work/set"
    echo "mkdir -p '$next/root/etc/pkg'"
    echo "cp /etc/sysswap-packages.toml '$next/root/etc/pkg/packages.toml'"
    echo "cp /etc/sysswap-files $next/files"
    echo "echo $gone > $next/absent"
    echo "echo v2 > $next/system-version"
    echo "echo STAGED-OK"
} > "$work/stage.ion"
cp "$card" "$work/card.img"
"$tool" "$work/root.fs" put etc/sysswap-stage.ion "$work/stage.ion" > /dev/null
"$tool" "$work/root.fs" put etc/sysswap-files "$work/set" > /dev/null
"$tool" "$work/root.fs" put etc/sysswap-packages.toml "$work/packages-set.toml" > /dev/null
put_root "$work/card.img"

# root <image> <v1|v2> [<dir in the image>]: how many files of the set are
# as in that version (missing where the version has none), out of $count+1
# with the version file; with a dir, the files under <dir>/root instead.
root_is() {
    local want="$2" under="${3:-}" ok=0 path got="$work/got" image="$work/root.fs"
    cut_root "$1"
    while read -r path; do
        rm -f "$got"
        "$tool" "$image" get "${under:+$under/root/}$path" "$got" > /dev/null 2>&1 || true
        if [ -f "$work/$want/$path" ]; then
            cmp -s "$got" "$work/$want/$path" && ok=$((ok + 1))
        else
            [ -f "$got" ] || ok=$((ok + 1))
        fi
    done < "$work/set"
    if [ -z "$under" ]; then
        rm -f "$got"
        "$tool" "$image" get "$VERSION" "$got" > /dev/null 2>&1 || true
        cmp -s "$got" "$work/$want/$VERSION.want" && ok=$((ok + 1))
    else
        ok=$((ok + 1))
    fi
    echo "$ok"
}
all=$((count + 1))

# packages <image> <v1|v2>: yes when the root's pkg list is v1's, or v1's
# with the set's entries put in (keeping the user's dependents).
packages() {
    cut_root "$1"
    rm -f "$work/got.toml"
    "$tool" "$work/root.fs" get etc/pkg/packages.toml "$work/got.toml" > /dev/null 2>&1 || true
    python3 - "$work/packages-v1.toml" "$work/packages-set.toml" "$work/got.toml" "$2" <<'PY'
import copy, sys, tomllib
load = lambda p: tomllib.load(open(p, "rb"))
v1, s, want = load(sys.argv[1]), load(sys.argv[2]), sys.argv[4]
try:
    got = load(sys.argv[3])
except Exception as e:
    print(f"unreadable: {e}"); sys.exit()
exp = copy.deepcopy(v1)
if want == "v2":
    names = set(s["installed"])
    for name, entry in s["installed"].items():
        entry = dict(entry)
        users = {d for d in v1["installed"].get(name, {}).get("dependents", []) if d not in names}
        entry["dependents"] = sorted(users | set(entry["dependents"]))
        exp["installed"][name] = entry
print("yes" if got == exp else "no: " + ", ".join(k for k in sorted(set(got.get("installed", {})) | set(exp["installed"])) if got.get("installed", {}).get(k) != exp["installed"].get(k)))
PY
}

# --- 1. stage --------------------------------------------------------------
boot stage "$work/slot-a" "$work/card.img" --run "ion /etc/sysswap-stage.ion"
check "stage: the root takes v1" "$(said stage 'root takes system version v1')" 1
check "stage: staged" "$(grep -a -q '^STAGED-OK' "$work/stage.log" && echo 1 || echo 0)" 1
check "stage: root is v1" "$(root_is "$work/stage.img" v1)" "$all"
check "stage: next holds v2" "$(root_is "$work/stage.img" v2 "$STATE/next")" "$all"

# --- 2. forward --------------------------------------------------------------
boot forward "$work/slot-b" "$work/stage.img"
check "forward: login" "$(booted forward)" yes
check "forward: said so" "$(said forward 'root moved from system version v1 to v2')" 1
check "forward: root is v2" "$(root_is "$work/forward.img" v2)" "$all"
check "forward: prev holds v1" "$(root_is "$work/forward.img" v1 "$STATE/prev")" "$all"
check "forward: pkg list has v2's entries" "$(packages "$work/forward.img" v2)" yes

# --- 3. back -----------------------------------------------------------------
boot back "$work/slot-a" "$work/forward.img"
check "back: login" "$(booted back)" yes
check "back: said so" "$(said back 'root moved from system version v2 to v1')" 1
check "back: root is v1, byte for byte" "$(root_is "$work/back.img" v1)" "$all"
check "back: next holds v2 again" "$(root_is "$work/back.img" v2 "$STATE/next")" "$all"
check "back: pkg list as before" "$(packages "$work/back.img" v1)" yes

# --- 4. power cut ------------------------------------------------------------
# Steps of a swap: the old lists, the journal, two per file (out, in), one
# for each of the two files only one version has, then the pkg list, the
# version file, the journal's removal and the clean-up.
total=$((2 + 2 * (count - 2) + 2 + 4))
if [ -z "$points" ]; then
    points="0,1,2,3,$((total / 4)),$((total / 2)),$((total * 3 / 4)),$((total - 3)),$((total - 2)),$((total - 1))"
fi
echo "     a swap has $total steps; cuts before steps $points"
turn=0
for k in ${points//,/ }; do
    slot "$work/slot-b-stop" "SYSTEM_VERSION=v2 SYSSWAP_TEST_STOP=$k"
    boot "cut-$k" "$work/slot-b-stop" "$work/stage.img" --expect "sysswap: test stop before step $k "
    check "cut $k: stopped there" "$(said "cut-$k" "test stop before step $k ")" 1
    if [ $((turn % 2)) -eq 0 ]; then slot=b want=v2; else slot=a want=v1; fi
    turn=$((turn + 1))
    boot "after-$k" "$work/slot-$slot" "$work/cut-$k.img"
    check "cut $k, then slot $slot: login" "$(booted "after-$k")" yes
    check "cut $k, then slot $slot: root is $want" "$(root_is "$work/after-$k.img" "$want")" "$all"
    check "cut $k, then slot $slot: pkg list is $want's" "$(packages "$work/after-$k.img" "$want")" yes
    rm -f "$work/cut-$k.img" "$work/after-$k.img"
done

echo "     logs in $work"
if [ "$fails" -eq 0 ]; then echo "PASS: all checks"; else echo "FAIL: $fails checks"; fi
[ "$fails" -eq 0 ]
