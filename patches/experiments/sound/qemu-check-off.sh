#!/usr/bin/env bash
# QEMU check for an image built WITHOUT the experiment sound (#841): no
# audio driver service, no audiod, no tools, no startup sound, and no init
# error about a unit that is not there.
#
# Usage: patches/experiments/sound/qemu-check-off.sh [image]

set -uo pipefail

ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
image="${1:-$ROOT/upstream/redox/build/aarch64/minimal/harddrive.img}"
"$ROOT/scripts/qemu-raspi3b.sh" --image "$image" --data --timeout 600 \
    --run "ls /scheme" \
    --run "ps" \
    --run "ls /usr/lib/init.d" \
    --run "ls /usr/bin/tone /usr/bin/volume /usr/bin/audiotop /usr/lib/startup-sound.ion; echo LS \$?" > /dev/null 2>&1
status=$?
log="$(tr -d '\r' < "$ROOT/images/qemu-test.log" | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g')"
failed=0
check() {
    if grep -qE "$2" <<< "$log"; then echo "PASS: $1"; else echo "FAIL: $1"; failed=1; fi
}
refute() {
    if grep -qE "$2" <<< "$log"; then echo "FAIL: $1"; failed=1; else echo "PASS: $1"; fi
}
[ $status -eq 0 ] || { echo "FAIL: QEMU run ($status)"; failed=1; }
refute "no audiohw scheme" "^audiohw$"
refute "no audio scheme" "^audio$"
refute "no audio driver started" "bcm2835-(pwm|hdmi)audiod:"
refute "no audiod process" "audiod$"
refute "no audio units" "(19_audiohw|20_audiod|21_startup-sound)\.service"
refute "no startup sound" "startup-sound:"
refute "no missing unit" "init: unit .* not found"
check "tools and script absent" "^LS [1-9]"
exit $failed
