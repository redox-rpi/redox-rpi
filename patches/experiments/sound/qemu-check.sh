#!/usr/bin/env bash
# QEMU check for the sound driver bcm2835-audiohwd (#617), on an image built
# with the experiment sound. QEMU's raspi3b has neither the PWM block nor
# HDMI, so both outputs play their ring to the clock: this checks the start
# with both outputs, switching at run time (also while sound plays),
# audio-output (show, switch, keep, restore), the stats, tone and stop
# files and audiod on top, and that the driver keeps running when a
# signal interrupts its event read (#1728), not the sound itself.
#
# Usage: patches/experiments/sound/qemu-check.sh [image]

set -uo pipefail

ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
image="${1:-$ROOT/upstream/redox/build/aarch64/minimal/harddrive.img}"
H=/scheme/audiohw
"$ROOT/scripts/qemu-raspi3b.sh" --image "$image" --data --timeout 900 \
    --run "ls /scheme | grep audio" \
    --run "audio-output" \
    --run "cat $H/stats" \
    --run "tone -s 4 > /scheme/audio &" \
    --run "audio-output jack; echo SWJ \$?" \
    --run "cat $H/output" \
    --run "audio-output hdmi; echo SWH \$?" \
    --run "audio-output jack; echo SWJ2 \$?" \
    --run "tone wait /tmp/no-such-file 4 ^> /dev/null; tone -s 1 > /scheme/audio; echo TONE \$?" \
    --run "cat $H/stats" \
    --run "echo speaker > $H/output; echo BAD \$?" \
    --run "echo 1 440 > $H/tone; echo DTONE \$?" \
    --run "echo hdmi > $H/output; echo RAW \$?" \
    --run "audio-output restore; echo RESTORE \$?" \
    --run "cat $H/output" \
    --run "sound-test; echo SOUNDTEST \$?" \
    --run "let w = [@split(\$(grep bcm2835-audiohwd /scheme/sys/context))]; echo AHW-PID \$w[0]" \
    --run "tone -s 3 > /scheme/audio &" \
    --run "kill -CONT \$w[0]; sleep 1; kill -CONT \$w[0]; sleep 1; kill -CONT \$w[0]; echo SIGCONT \$?" \
    --run "sleep 3; let v = [@split(\$(grep bcm2835-audiohwd /scheme/sys/context))]; echo AHW-PID-AFTER \$v[0]" \
    --run "tone -s 1 > /scheme/audio; echo AFTERCONT \$?" \
    --run "echo 1 > $H/stop; echo STOP \$?" \
    --run "echo hdmi > $H/output; echo AFTERSTOP \$?" \
    --run "tone -s 1 > /scheme/audio; echo AFTER \$?" \
    --run "cat $H/stats" > /dev/null 2>&1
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
check "jack plays to the clock" "bcm2835-audiohwd: jack: .*playing to the clock"
check "hdmi plays to the clock" "bcm2835-audiohwd: hdmi: .*playing to the clock"
refute "old drivers gone" "bcm2835-(pwm|hdmi)audiod"
check "audiohw scheme" "^audiohw$"
check "audio scheme" "^audio$"
refute "audiod running (no error)" "audiod: .*(No such device|error)"
check "boot output hdmi" "^output hdmi$"
check "both outputs" "^outputs jack hdmi$"
check "boot default built in" "^default hdmi \(built-in\)$"
check "stats: selected" "^selected (hdmi|jack)$"
check "stats: sample rate" "^sample_rate 44100$"
check "startup sound skipped in QEMU" "startup-sound: skipped, no output can be heard: none"
check "switch to jack" "^SWJ 0$"
check "switch logged" "bcm2835-audiohwd: output jack"
check "output file after switch" "^output jack$"
check "switch back to hdmi" "^SWH 0$"
check "switch to jack again" "^SWJ2 0$"
check "tone through audiod after switches" "^TONE 0$"
check "stats: switches" "^switches [3-9]"
check "stats: loud chunks" "^loud_chunks [1-9]"
refute "unknown output refused" "^BAD 0$"
# The jack plays to the clock in QEMU (no PWM): its CPU tone has nothing to
# write to and is refused.
refute "driver tone refused on the clock-only jack" "^DTONE 0$"
check "raw switch" "^RAW 0$"
check "restore" "^RESTORE 0$"
check "restore sets the kept jack" "audio-output: jack from /(etc|scheme/data)/audio-output"
check "sound-test runs to the end (#593)" "^sound-test: done"
check "sound-test exit 0" "^SOUNDTEST 0$"
refute "sound-test without shell errors" "ion: .*(not found|error)"
# #1728: SIGCONT interrupts the driver's event read (EINTR); it reads again.
pid="$(grep -oE "^AHW-PID [0-9]+$" <<< "$log" | head -1 | cut -d" " -f2)"
check "driver PID found" "^AHW-PID [0-9]+$"
check "SIGCONT sent three times" "^SIGCONT 0$"
if [ -n "$pid" ]; then check "driver still runs after SIGCONT, same PID" "^AHW-PID-AFTER $pid$"
else echo "FAIL: driver still runs after SIGCONT (no PID)"; failed=1; fi
check "tone after SIGCONT" "^AFTERCONT 0$"
check "stop" "^STOP 0$"
check "driver stopped" "bcm2835-audiohwd: stopped, jack output off"
refute "no switch after stop" "^AFTERSTOP 0$"
check "audio after stop accepted" "^AFTER 0$"
check "stats: stopped" "^output none \(stopped\)"
refute "no panic" "panicked at"
exit $failed
