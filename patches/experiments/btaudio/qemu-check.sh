#!/usr/bin/env bash
# QEMU check for the experiment btaudio (#1497 steps 8 and 9), on an image built
# with --experiment sound --experiment btaudio. QEMU has no Bluetooth: btd
# runs with the test stream (--fake-sink), which writes the SBC frames to a
# file. The check plays a tone through audiod to it, copies the file out
# over the serial console and decodes it with Google's libsbc (test oracle,
# as tools/sbc-check/libsbc-check.sh) on the build host. Step 9: `bt` is a
# kept choice; audiod plays to the sound card while no headphones stream and
# moves to them by itself when btd starts a stream, also after btd went.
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
    --run "audio-output bt; echo WANT \$?" \
    --run "audio-output; echo WAITING" \
    --run "cat /scheme/data/audio-output ^>/dev/null; cat /etc/audio-output ^>/dev/null; echo KEPT" \
    --run "audio-output restore; echo RESTORE \$?" \
    --run "tone -s 1 > /scheme/audio; echo WAITTONE \$?" \
    --run "btd --audio-only --fake-sink /tmp/bt.sbc &" \
    --run "sleep 3; ls /scheme | grep btaudio" \
    --run "cat $S" \
    --run "audio-output; echo PICKED" \
    --run "tone -s 2 > /scheme/audio; echo TONE \$?" \
    --run "sleep 1; audio-output hdmi; echo SWHW \$?" \
    --run "audio-output" \
    --run "cat $S" \
    --run "audio-output bt; echo SWBT2 \$?" \
    --run "sleep 2; audio-output; echo PICKED2" \
    --run "pkill btd; sleep 2" \
    --run "audio-output; echo AFTERKILL" \
    --run "tone -s 1 > /scheme/audio; echo AFTER \$?" \
    --run "btd --audio-only --fake-sink /tmp/bt2.sbc &" \
    --run "sleep 3; audio-output; echo BACK" \
    --run "tone -s 1 > /scheme/audio; echo TONE2 \$?" \
    --run "cat $S; echo STATUS2" \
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
between() { sed -n "/^$1\$/,/^$2\$/p" <<< "$log" | grep -qE "$3"; }
step() { if between "$2" "$3" "$4"; then echo "PASS: $1"; else echo "FAIL: $1"; failed=1; fi; }
if sed -n '1,/^SHOW 0$/p' <<< "$log" | grep -q "^route hw (sound card)$"; then
    echo "PASS: audiod runs, route hw"
else
    echo "FAIL: audiod runs, route hw"; failed=1
fi
check "bt chosen without btd" "^WANT 0$"
step "waiting for headphones" "WANT 0" "WAITING" "^route bt waiting "
step "bt kept" "WAITING" "KEPT" "^bt( (jack|hdmi))?$"
check "restore with bt kept" "^RESTORE 0$"
check "sound while waiting" "^WAITTONE 0$"
check "btaudio scheme" "^btaudio$"
check "fake sink" "btd: btaudio: fake sink /tmp/bt.sbc"
check "stream status" "^stream sbc 44100 Hz JointStereo 16 blocks 8 subbands Loudness bitpool 53, 327 kbit/s, 5 frames per packet$"
step "headphones picked up" "WAITTONE 0" "PICKED" "^route bt \\(Bluetooth headphones\\)$"
check "tone through btaudio" "^TONE 0$"
check "switch back" "^SWHW 0$"
step "route hw after hdmi" "SWHW 0" "SWBT2 0" "^route hw \\(sound card\\)$"
check "packets sent" "^packets [1-9][0-9]+$"
check "no sink errors" "^sink_errors 0$"
check "switch to bt again" "^SWBT2 0$"
step "headphones again" "SWBT2 0" "PICKED2" "^route bt \\(Bluetooth headphones\\)$"
step "waiting again after btd went" "PICKED2" "AFTERKILL" "^route bt waiting "
check "sound after btd went" "^AFTER 0$"
step "headphones back by themselves" "AFTER 0" "BACK" "^route bt \\(Bluetooth headphones\\)$"
check "tone to the headphones that came back" "^TONE2 0$"
step "packets to the headphones that came back" "TONE2 0" "STATUS2" "^packets [1-9][0-9]+$"
refute "no panics" "panicked at|RELIBC PANIC|KERNEL PANIC|UNHANDLED"
grep -E "^(underruns|late|resyncs) " <<< "$log" | tail -3 | sed 's/^/info: /'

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
