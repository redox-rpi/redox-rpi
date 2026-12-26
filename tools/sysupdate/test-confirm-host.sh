#!/usr/bin/env bash
# Host test of `sysupdate try / confirm / rollback` (#1517) on directories:
# a root and a FAT with slot a (v1, the default) and slot b (v2, staged).
# What the firmware and sysswap do between boots is done by hand here:
# the try boot runs with --slot b and the root at v2, a fallback with
# --slot a and the root back at v1. scripts/test-sysupdate-cycle.sh runs
# the same cycle in QEMU.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
cargo build -q --manifest-path "$here/Cargo.toml"
bin="$here/target/debug/sysupdate"
t="$(mktemp -d)"; trap 'rm -rf "$t"' EXIT
fails=0
check() { if [ "$2" = "$3" ]; then echo "ok   $1"; else echo "FAIL $1: '$2', expected '$3'"; fails=$((fails + 1)); fi; }

# A stand-in pkg: --version, and update (records its arguments).
cat > "$t/pkg" <<'PKG'
#!/usr/bin/env bash
case "$1" in --version) echo "pkg 0.0"; exit 0 ;; --yes) shift; echo "$*" > "$(dirname "$0")/pkg-update.log"; exit 0 ;; esac
exit 1
PKG
chmod +x "$t/pkg"
echo "1 /usr/bin/getty" > "$t/context"
echo "boot: fine" > "$t/log"

fresh() { # the card right after `sysupdate stage`
    rm -rf "$t/root" "$t/boot"
    mkdir -p "$t/root/usr/lib/init.d" "$t/root/usr/lib/redox-rpi" "$t/root/etc/pkg" \
        "$t/root/var/lib/sysupdate/next" "$t/boot/slots/a" "$t/boot/slots/b"
    echo v1 > "$t/root/usr/lib/redox-rpi/system-version"
    printf '[installed.base]\nblake3 = "1"\n\n[installed.nano]\nblake3 = "2"\n' > "$t/root/etc/pkg/packages.toml"
    echo v2 > "$t/root/var/lib/sysupdate/next/system-version"
    printf 'arm_64bit=1\nos_prefix=slots/a/\nenable_uart=1\n' > "$t/boot/config.txt"
    printf 'arm_64bit=1\nos_prefix=slots/b/\nenable_uart=1\n' > "$t/boot/tryboot.txt"
    echo v1 > "$t/boot/slots/a/system-version"
    echo v2 > "$t/boot/slots/b/system-version"
    cp "$t/boot/config.txt" "$t/config-before"
}
# The try boot's sysswap: the root moves to v2, v1 goes to prev/.
swap_in() {
    rm -rf "$t/root/var/lib/sysupdate/next"; mkdir -p "$t/root/var/lib/sysupdate/prev"
    echo v1 > "$t/root/var/lib/sysupdate/prev/system-version"; echo v2 > "$t/root/usr/lib/redox-rpi/system-version"
}
# The fallback boot's sysswap: back to v1, v2 to next/.
swap_back() {
    rm -rf "$t/root/var/lib/sysupdate/prev"; mkdir -p "$t/root/var/lib/sysupdate/next"
    echo v2 > "$t/root/var/lib/sysupdate/next/system-version"; echo v1 > "$t/root/usr/lib/redox-rpi/system-version"
}
su() { "$bin" --root "$t/root" --boot "$t/boot" --pkg "$t/pkg" --context "$t/context" --log "$t/log" --no-reboot "$@"; }
slot_of() { sed -n 's#^os_prefix=slots/\(.\)/$#\1#p' "$t/boot/config.txt"; }
size_of() { wc -c < "$1" | tr -d ' '; }

# 1. A normal boot does nothing, not even read the FAT.
fresh
su --slot a confirm > /dev/null
check "no try: config.txt unchanged" "$(cmp -s "$t/boot/config.txt" "$t/config-before" && echo same)" same

# 2. try, a good try boot, confirm.
su try > /dev/null
check "try: trying = v2" "$(cat "$t/root/var/lib/sysupdate/trying")" v2
swap_in
su --slot b confirm > "$t/out"
check "confirm: config.txt names slot b" "$(slot_of)" b
check "confirm: config.txt is 512 bytes (one sector)" "$(size_of "$t/boot/config.txt")" 512
check "confirm: tryboot.txt gone" "$([ -e "$t/boot/tryboot.txt" ] && echo there || echo gone)" gone
check "confirm: no try pending" "$([ -e "$t/root/var/lib/sysupdate/trying" ] && echo there || echo gone)" gone
check "confirm: status" "$(grep -c '^confirmed v2 on slot b; v1 stays in slot a' "$t/root/var/lib/sysupdate/status")" 1
check "confirm: no pkg update at boot" "$([ -e "$t/pkg-update.log" ] && echo ran || echo no)" no
check "confirm: status asks for pkg update" "$(grep -c 'run `pkg update`' "$t/root/var/lib/sysupdate/status")" 1
inode=$(ls -i "$t/boot/config.txt" | awk '{print $1}')

# 3. A second confirm on the same slot changes nothing.
cp "$t/boot/config.txt" "$t/config-b"
su --slot b confirm > /dev/null
check "next boot: config.txt unchanged" "$(cmp -s "$t/boot/config.txt" "$t/config-b" && echo same)" same

# 4. rollback by hand: config.txt in place, back to slot a.
su --slot b rollback > /dev/null
check "rollback: config.txt names slot a" "$(slot_of)" a
check "rollback: 512 bytes, written in place" "$(size_of "$t/boot/config.txt") $(ls -i "$t/boot/config.txt" | awk '{print $1}')" "512 $inode"
check "rollback: status" "$(grep -c '^rollback to v1' "$t/root/var/lib/sysupdate/status")" 1

# 5. A try boot whose check fails: config.txt stays, the reason is kept,
# and the old slot's boot records the outcome.
fresh
su try > /dev/null
swap_in
SYSUPDATE_TEST_FAIL=1 su --slot b confirm > "$t/out"
check "failed check: config.txt unchanged" "$(cmp -s "$t/boot/config.txt" "$t/config-before" && echo same)" same
check "failed check: restarts" "$(grep -c 'would run: reboot $' "$t/out")" 1
swap_back
su --slot a confirm > /dev/null
check "fallback: config.txt unchanged" "$(cmp -s "$t/boot/config.txt" "$t/config-before" && echo same)" same
check "fallback: tryboot.txt gone" "$([ -e "$t/boot/tryboot.txt" ] && echo there || echo gone)" gone
check "fallback: status says why" "$(grep -c '^the try of v2 failed: forced by SYSUPDATE_TEST_FAIL (tests only); running v1 from slot a' "$t/root/var/lib/sysupdate/status")" 1
check "fallback: status shows it" "$(su status | grep -c '^last: the try of v2 failed')" 1

# 6. A try boot that never reaches confirm (a panic or a hang): the old
# slot boots and says so.
fresh
su try > /dev/null
su --slot a confirm > /dev/null
check "no confirm: status" "$(grep -c 'failed: no confirm: a hang, a panic or a power cut' "$t/root/var/lib/sysupdate/status")" 1
check "no confirm: config.txt unchanged" "$(cmp -s "$t/boot/config.txt" "$t/config-before" && echo same)" same

# 7. A try boot where the root did not move: a failed try.
fresh
su try > /dev/null
su --slot b confirm > "$t/out"
check "not swapped: failed" "$(grep -c 'the swap did not happen' "$t/root/var/lib/sysupdate/try-failed")" 1

# 8. A panic in the log fails the check.
fresh
su try > /dev/null
swap_in
echo "RELIBC PANIC: test" >> "$t/log"
su --slot b confirm > /dev/null
check "panic in the log: failed" "$(grep -c 'RELIBC PANIC' "$t/root/var/lib/sysupdate/try-failed")" 1

[ "$fails" -eq 0 ] && echo "PASS: all checks" || { echo "FAIL: $fails checks"; exit 1; }
