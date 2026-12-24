#!/usr/bin/env bash
# QEMU check for the experiment btaudio (#1497 step 8), on an image built
# with --experiment sound --experiment btaudio. QEMU has no Bluetooth: btd
# runs with the test stream (--fake-sink), which writes the SBC frames to a
# file. The check plays a tone through audiod to it, copies the file out
# over the serial console and decodes it with Google's libsbc (test oracle,
# as tools/sbc-check/libsbc-check.sh) on the build host.
#
# Usage: patches/experiments/btaudio/qemu-check.sh [image]
# Needs git, a C compiler, make and cargo on the host.

set -uo pipefail

ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
image="${1:-$ROOT/upstream/redox/build/aarch64/minimal/harddrive.img}"
LIBSBC_REV=6e505650145c9973d08a0bdd5e5f5e1914305e40
W="$(mktemp -d)"
trap 'rm -rf "$W"' EXIT
S=/scheme/btaudio/status
"$ROOT/scripts/qemu-raspi3b.sh" --image "$image" --timeout 1500 \
    --run "audio-output; echo SHOW \$?" \
    --run "audio-output bt; echo NOBTD \$?" \
    --run "btd --audio-only &" \
    --run "sleep 1; ls /scheme | grep btaudio" \
    --run "audio-output bt; echo NOSTREAM \$?" \
    --run "pkill btd; sleep 1" \
    --run "btd --audio-only --fake-sink /tmp/bt.sbc &" \
    --run "sleep 1; cat $S" \
    --run "audio-output bt; echo SWBT \$?" \
    --run "audio-output" \
    --run "tone -s 2 > /scheme/audio; echo TONE \$?" \
    --run "sleep 1; audio-output hdmi; echo SWHW \$?" \
    --run "audio-output" \
    --run "cat $S" \
    --run "audio-output bt; echo SWBT2 \$?" \
    --run "pkill btd; sleep 2" \
    --run "audio-output; echo AFTERKILL" \
    --run "tone -s 1 > /scheme/audio; echo AFTER \$?" \
    --run "echo SBC-BEGIN; base64 /tmp/bt.sbc; echo SBC-END" > /dev/null 2>&1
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
check "audiod runs, route shown" "^route hw \\(sound card\\)$"
check "bt refused without btd" "audio-output: bt: no Bluetooth headphones playing"
refute "bt refused without btd: exit status" "^NOBTD 0$"
check "btaudio scheme" "^btaudio$"
refute "bt refused without a stream" "^NOSTREAM 0$"
check "fake sink" "btd: btaudio: fake sink /tmp/bt.sbc"
check "stream status" "^stream sbc 44100 Hz JointStereo 16 blocks 8 subbands Loudness bitpool 53, 327 kbit/s, 5 frames per packet$"
check "switch to bt" "^SWBT 0$"
check "route bt shown" "^route bt \\(Bluetooth headphones\\)$"
check "tone through btaudio" "^TONE 0$"
check "switch back" "^SWHW 0$"
check "packets sent" "^packets [1-9][0-9]+$"
check "no sink errors" "^sink_errors 0$"
check "switch to bt again" "^SWBT2 0$"
check "fallback logged" "audiod: btaudio: .*back to the wired output"
if sed -n "/^SWBT2 0$/,/^AFTERKILL$/p" <<< "$log" | grep -q "^route hw (sound card)$"; then
    echo "PASS: back on the sound card after btd went"
else
    echo "FAIL: back on the sound card after btd went"; failed=1
fi
check "sound after btd went" "^AFTER 0$"
refute "no panics" "panicked at|RELIBC PANIC|KERNEL PANIC|UNHANDLED"
grep -E "^(underruns|late|resyncs) " <<< "$log" | tail -2 | sed 's/^/info: /'

# The SBC frames: base64 between the markers (the command line echo of
# "echo SBC-BEGIN" is skipped as it is not alone on its line).
sed -n '/^SBC-BEGIN$/,/^SBC-END$/p' <<< "$log" | sed '1d;$d' | tr -d ' ' | base64 -d > "$W/bt.sbc" 2>/dev/null
echo "info: $(wc -c < "$W/bt.sbc") bytes of SBC"
git clone -q https://github.com/google/libsbc.git "$W/libsbc" && git -C "$W/libsbc" checkout -q "$LIBSBC_REV" &&
    make -s -C "$W/libsbc" > /dev/null 2>&1 &&
    cc -O2 -I "$W/libsbc/include" "$ROOT/tools/sbc-check/libsbc-decode.c" "$W/libsbc/bin/libsbc.a" -o "$W/decode" ||
    { echo "FAIL: libsbc build"; exit 1; }
(cd "$ROOT/tools/sbc-check" && cargo build -q --release) || { echo "FAIL: sbc-check build"; exit 1; }
if "$W/decode" "$W/bt.sbc" "$W/bt.wav"; then echo "PASS: libsbc decodes every frame"; else echo "FAIL: libsbc rejects frames"; failed=1; fi
report="$("$ROOT/tools/sbc-check/target/release/sbc-check" tone "$W/bt.wav" 1000)"
sed 's/^/info: /' <<< "$report"
val() { sed -n "s/^$1 //p" <<< "$report"; }
awk -v r="$(val runs)" -v s="$(val seconds)" -v h="$(val hz)" -v n="$(val snr)" 'BEGIN {
    ok = 1
    if (r != 1) { print "FAIL: one tone, no gap (" r " stretches)"; ok = 0 } else print "PASS: one tone, no gap"
    if (s < 1.95 || s > 2.05) { print "FAIL: tone 2 s long (" s ")"; ok = 0 } else print "PASS: tone 2 s long"
    if (h < 995 || h > 1005) { print "FAIL: 1000 Hz (" h ")"; ok = 0 } else print "PASS: 1000 Hz"
    if (n < 25) { print "FAIL: SNR at least 25 dB (" n ")"; ok = 0 } else print "PASS: SNR at least 25 dB"
    exit !ok }' || failed=1
exit $failed
