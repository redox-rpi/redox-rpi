#!/usr/bin/env bash
# QEMU check for the pwm-audio experiment (#250). QEMU's raspi3b does not
# emulate the PWM block, so bcm2835-pwmaudiod plays its ring to the clock:
# this checks the start-up, audiod on top of it, the audiohw contract, the
# stats file, the startup sound (#292), the stop file and the volume
# command (#336), not the sound. The image needs the experiment sound
# (#841), which starts the driver, audiod and the startup sound.
#
# Usage: patches/experiments/pwm-audio/qemu-check.sh [image]

set -uo pipefail

ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
image="${1:-$ROOT/upstream/redox/build/aarch64/minimal/harddrive.img}"
H=/scheme/audiohw
# --data: a data partition as on the network-boot card, where the startup
# sound looks for its switch and volume keeps its value.
"$ROOT/scripts/qemu-raspi3b.sh" --image "$image" --data --timeout 800 \
    --run "ls /scheme | grep audio" \
    --run "cat $H/stats" \
    --run "tone check" \
    --run "tone -s 2 > /scheme/audio; echo TONE \$?" \
    --run "tone -c left -f 440 -s 1 -o /tmp/l.raw; ls -l /tmp/l.raw" \
    --run "cat /tmp/l.raw > /scheme/audio; echo CAT \$?" \
    --run "echo 1 > $H/tone" \
    --run "tone chime -o /tmp/c.raw; ls -l /tmp/c.raw" \
    --run "poweroff --version" \
    --run "sound-test; echo SOUNDTEST \$?" \
    --run "volume 70; volume -20; volume; cat /scheme/data/audio-volume" \
    --run "sleep 4; echo IDLE-A \$(grep idle $H/stats)" \
    --run "tone -s 1 > /scheme/audio; echo IDLE-B \$(grep idle $H/stats)" \
    --run "echo 1 > $H/stop; echo STOP \$?" \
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
check "driver started without PWM clock" "bcm2835-pwmaudiod: .*\(QEMU\?\), playing to the clock"
check "audiohw and audio schemes" "^audiohw$"
check "audio scheme" "^audio$"
refute "audiod running (no error)" "audiod: .*(No such device|error)"
check "stats: clock mode" "^mode clock"
check "stats: no output in QEMU" "^output none \\(.*QEMU"
check "stats: range 2834" "^range 2834$"
check "short write EINVAL" "short write: EINVAL"
check "full ring EWOULDBLOCK" "accepted before EWOULDBLOCK"
check "tone through audiod" "^TONE 0$"
check "raw file 176400 bytes" "176400 .*/tmp/l.raw"
check "cat through audiod" "^CAT 0$"
check "CPU tone refused without PWM" "No such device"
check "chunks arrive" "^chunks [1-9][0-9]+"
check "loud chunks counted" "^loud_chunks [1-9]"
check "rate about 44.1 kHz" "^measured_rate_hz 4[34][0-9]{3}$"
check "no DMA faults" "^dma_faults 0$"
# QEMU has no PWM clock, so nothing can be heard and the chime is skipped (#841).
check "sound-test runs to the end (#593)" "^sound-test: done"
check "sound-test exit 0" "^SOUNDTEST 0$"
refute "sound-test without shell errors" "ion: .*(not found|error)"
check "startup sound skipped: no output" "startup-sound: skipped, no output can be heard: none \\(.*QEMU"
refute "data partition seen" "startup-sound: no data partition"
refute "startup script without shell errors" "integer expression expected|^ion: .*(error|not found)"
check "chime file 317520 bytes" "317520 .*/tmp/c.raw"
check "volume set, changed and saved" "^50$"
check "poweroff in the image" "^poweroff 0\.2\.0$"
check "idle after 3 s of silence (A3)" "^IDLE-A idle yes"
check "sound wakes it" "^IDLE-B idle no"
check "slept at least once" "^sleeps [1-9]"
check "stop accepted" "^STOP 0$"
check "driver stopped" "bcm2835-pwmaudiod: stopped"
check "stats: stopped" "^stopped$"
check "audio after stop still taken" "^AFTER 0$"
exit $failed
