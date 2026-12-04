#!/usr/bin/env bash
# QEMU check for sound in SDL games (#335): Sopwith on the desktop plays its
# title tune through SDL2's Redox audio driver, audiod and
# bcm2835-pwmaudiod (which plays to the clock in QEMU). Needs an image with
# the desktop experiments:
#   scripts/build-image.sh --experiment timesync --experiment rpi-fb \
#     --experiment orbital --experiment orbital-apps \
#     --experiment cosmic-apps-source --experiment desktop
# Then kill -TERM must end Sopwith within 2 s (#405).
#
# Usage: patches/experiments/pwm-audio/qemu-sdl-check.sh [image]

set -uo pipefail

ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
image="${1:-$ROOT/upstream/redox/build/aarch64/minimal/harddrive.img}"
H=/scheme/audiohw
"$ROOT/scripts/qemu-raspi3b.sh" --image "$image" --timeout 900 \
    --run "desktop --yes" \
    --run "sleep 6" \
    --run "grep loud_chunks $H/stats; grep idle $H/stats" \
    --run "sopwith &> /tmp/sop.log &" \
    --run "sleep 15" \
    --run "cat /tmp/sop.log" \
    --run "ps | grep sopwith" \
    --run "grep loud_chunks $H/stats; grep peak $H/stats; grep idle $H/stats; grep dma_faults $H/stats" \
    --run "kill -TERM \$(ps | grep /usr/bin/sopwith | head -1 | cut -d ' ' -f1)" \
    --run "sleep 2" \
    --run "echo after-term; ps | grep /usr/bin/sopwith; echo end-term" > /dev/null 2>&1
status=$?
log="$(tr -d '\r' < "$ROOT/images/qemu-test.log" | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g')"
failed=0
check() {
    if grep -qE "$2" <<< "$log"; then echo "PASS: $1"; else echo "FAIL: $1"; failed=1; fi
}
[ $status -eq 0 ] || { echo "FAIL: QEMU run ($status)"; failed=1; }
check "Sopwith opened a window" "Initializing orbital window"
check "SDL chose the Redox audio driver" "You are using the SDL redox audio driver"
check "Sopwith still runs" "/usr/bin/sopwith"
grep -E "^loud_chunks [0-9]+$" <<< "$log" | awk '{print $2}' > /tmp/sdl-loud.$$
before=$(head -1 /tmp/sdl-loud.$$); after=$(tail -1 /tmp/sdl-loud.$$); rm -f /tmp/sdl-loud.$$
echo "loud_chunks before Sopwith: ${before:-?}, after: ${after:-?}"
if [ -n "$before" ] && [ -n "$after" ] && [ "$after" -gt "$before" ]; then
    echo "PASS: the title tune reached the driver"
else
    echo "FAIL: the title tune reached the driver"; failed=1
fi
# A3: silent for more than 3 s on the desktop, the driver sleeps; the tune
# wakes it.
idle="$(grep -E "^idle (yes|no)$" <<< "$log" | awk '{print $2}' | tr '\n' ' ')"
echo "idle before and after Sopwith: ${idle:-?}"
if [ "$idle" = "yes no " ]; then
    echo "PASS: asleep on the silent desktop, Sopwith woke the driver"
else
    echo "FAIL: asleep on the silent desktop, Sopwith woke the driver"; failed=1
fi
check "no DMA faults" "^dma_faults 0$"
# #405: SDL turns SIGTERM into SDL_QUIT; Sopwith must quit on it.
after_term="$(sed -n '/^after-term$/,/^end-term$/p' <<< "$log")"
if [ -n "$after_term" ] && ! grep -q "/usr/bin/sopwith" <<< "$after_term"; then
    echo "PASS: kill -TERM ended Sopwith within 2 s"
else
    echo "FAIL: kill -TERM ended Sopwith within 2 s (#405)"; failed=1
fi
exit $failed
