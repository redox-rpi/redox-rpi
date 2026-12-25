#!/usr/bin/env bash
# QEMU check of the startup sound's wait for the data partition (#1559), on
# an image built with the experiment sound and the network-boot config
# (60_data.service). QEMU's card has no data partition here (no --data), so
# startup-sound must not wait for /scheme/data: the saved volume, the kept
# output and the chime come before the first command after the login (the lines may come in the middle of the
# login prompt). With a
# data partition (`--data`) patches/experiments/sound/qemu-check.sh covers
# the wait for the mount.
#
# Usage: patches/experiments/sound/startup-qemu-check.sh [image]

set -uo pipefail

ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
image="${1:-$ROOT/upstream/redox/build/aarch64/minimal/harddrive.img}"
"$ROOT/scripts/qemu-raspi3b.sh" --image "$image" --timeout 300 \
    --run "echo R1; audio-output; echo R2" \
    --run "ls /scheme | grep -c '^data\$'; echo R3" > /dev/null 2>&1
status=$?
log="$(tr -d '\r' < "$ROOT/images/qemu-test.log" | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g')"
failed=0
pass() { echo "PASS: $1"; }
fail() { echo "FAIL: $1"; failed=1; }
[ $status -eq 0 ] || fail "QEMU run ($status)"
before="$(sed -n '1,/^R1$/p' <<< "$log")"
if grep -q "^R1$" <<< "$log"; then pass "the first command ran"; else fail "the first command ran"; fi
if grep -q "^redoxfs: no RedoxFS on /scheme/disk.mmc/0p1" <<< "$log"; then pass "the card has no data partition"; else fail "the card has no data partition"; fi
if grep -q "startup-sound: no data partition, using /etc/startup-sound$" <<< "$before"; then
    pass "startup-sound saw at once that there is none (before the first command)"
else
    fail "startup-sound saw at once that there is none (before the first command)"
fi
if grep -qE "startup-sound: (played|skipped|off|failed)" <<< "$before"; then
    pass "and was done before the first command"
else
    fail "and was done before the first command"
fi
if grep -q "^tone: wait: no /scheme/data after" <<< "$log"; then fail "no 30 s timeout"; else pass "no 30 s timeout"; fi
if grep -qE "panicked at|KERNEL PANIC|RELIBC PANIC" <<< "$log"; then fail "no panic"; else pass "no panic"; fi
exit $failed
