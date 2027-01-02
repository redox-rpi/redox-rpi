#!/usr/bin/env bash
# QEMU check of classic pairing (#1497 step 3): `bt pair` finds headphones
# by an inquiry and pairs them with Secure Simple Pairing (Just Works), the
# link key goes into the key file, they connect again with the stored key
# after they were away and after a restart, and `bt forget` ends that.
# L2CAP (step 4): channels opened and closed 50 times on SDP's and AVDTP's
# PSM, data split and joined (the chip takes 27 bytes per packet), a PSM
# the headphones do not offer, and no channel left over. SDP (step 5): `bt
# info 1` reads the headphones' A2DP Sink record, and they read our A2DP
# Source record. AVDTP (step 7): `bt audio 1` sets a stream up, audiod plays a
# 2 s tone through btaudio, and libsbc decodes what the headphones heard; the
# image needs --experiment sound --experiment btaudio next to bluetooth. Step
# 9: the stream starts by itself when paired headphones connect (after
# pairing, when they come back, after a restart); `bt audio off` keeps it
# off until they connect again. The
# chip and the headphones are played by partner/partner.py (Bumble).
#
# Usage: BUMBLE=<source folder of google/bumble> patches/experiments/bluetooth/classic-qemu-check.sh [image]

set -uo pipefail

ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
image="${1:-$ROOT/upstream/redox/build/aarch64/minimal/harddrive.img}"
port="${QEMU_BT_PORT:-12398}"
: "${BUMBLE:?the source folder of https://github.com/google/bumble}"
export BUMBLE
mkdir -p "$ROOT/images"
work="$(mktemp -d)"
it="$ROOT/images/bt-classic.log"
qemu_log="$ROOT/images/qemu-test.log"
rm -f "$qemu_log"
python3 "$(dirname "$0")/partner/partner.py" --port "$port" --kinds headset --do "$work/do" --keys "$work/keys" --audio "$work/heard.sbc" > "$it" 2>&1 &
partner=$!
# The headphones read our SDP records after S2, and are away (off) for 8 s
# after A5.
(
    for step in "S2 sdp" "A5 sleep 8"; do
        until tr -d '\r' 2> /dev/null < "$qemu_log" | grep -q "^${step%% *}\$"; do sleep 0.1; done
        echo "${step#* }" > "$work/do.new" && mv "$work/do.new" "$work/do"
    done
) &
events=$!
trap 'kill $partner $events 2>/dev/null; rm -rf "$work"' EXIT
for _ in $(seq 100); do grep -q "^ready" "$it" && break; sleep 0.1; done

file='$(ls -d /scheme/data/bluetooth /etc/bluetooth ^> /dev/null | head -1)'
"$ROOT/scripts/qemu-raspi3b.sh" --image "$image" --timeout 600 \
    --mini-uart "tcp:127.0.0.1:$port" \
    --run "echo A1; bt list; echo A1 \$?" \
    --run "echo A2; echo 1 | bt pair; echo A2 \$?" \
    --run "sleep 4; echo Q1; cat /scheme/bt/status; bt devices; bt audio off; echo Q2 \$?" \
    --run "echo A3; bt list" \
    --run "echo A4; head -1 $file/devices; grep -c '^2 ' $file/devices" \
    --run "echo L1; bt l2cap 1 1 50; echo L1 \$?" \
    --run "echo L2; bt l2cap 1 0x19 50; echo L2 \$?" \
    --run "echo L3; bt l2cap 1 0x1001 3 3000; echo L3 \$?" \
    --run "echo L4; bt l2cap 1 0x1003 1; echo L4 \$?" \
    --run "echo L5; bt list; echo L6" \
    --run "echo S1; bt info 1; echo S1 \$?" \
    --run "echo S2; sleep 5; echo S3" \
    --run "echo S4; bt l2cap 1 1 1; echo S5" \
    --run "echo P1; bt audio 1; echo P1 \$?" \
    --run "cat /scheme/btaudio/status; audio-output bt; echo P2 \$?" \
    --run "tone -s 2 > /scheme/audio; echo P3 \$?" \
    --run "sleep 1; cat /scheme/btaudio/status; echo P4" \
    --run "bt audio off; echo P5 \$?; sleep 1; audio-output; echo P6" \
    --run "sleep 2; echo A5" \
    --run "sleep 3; bt list; sleep 40; echo A6; bt list; echo A7" > /dev/null 2>&1
status=$?
[ -s "$qemu_log" ] || { echo "FAIL: QEMU did not start ($status)"; exit 1; }
cp "$qemu_log" "$work/first.log"
# The same card once more: the headphones are on and wait.
mv "$ROOT/images/run.img" "$work/second.img"
"$ROOT/scripts/qemu-raspi3b.sh" --image "$work/second.img" --timeout 400 \
    --mini-uart "tcp:127.0.0.1:$port" \
    --run "sleep 40; echo C7; bt list; cat /scheme/bt/status; sleep 2; audio-output; echo C8" \
    --run "bt forget 1; echo F \$?; sleep 3; bt list; echo C9" > /dev/null 2>&1
second=$?
log="$(cat "$work/first.log" "$qemu_log" | tr -d '\r' | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g')"
first="$(tr -d '\r' < "$work/first.log" | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g')"
failed=0
pass() { echo "PASS: $1"; }
fail() { echo "FAIL: $1"; failed=1; }
part() { sed -n "/^$1\( [0-9]*\)\?\$/,/^$2\( [0-9]*\)\?\$/p" <<< "$log"; }
check() { if grep -qE "$4" <<< "$(part "$2" "$3")"; then pass "$1"; else fail "$1"; part "$2" "$3" | tail -6 | sed 's/^/    /'; fi; }
count() { if [ "$(grep -cE "$3" <<< "$4")" $2 ]; then pass "$1"; else fail "$1 ($(grep -cE "$3" <<< "$4"))"; fi; }
[ $status -eq 0 ] || fail "QEMU run ($status)"
[ $second -eq 0 ] || fail "second QEMU run ($second)"
partner_log="$(cat "$it")"
check "nothing is paired at first" A1 A2 "^A1 0$"
check "bt pair lists the headphones" A2 A3 "^  1 headphones Test headset$"
check "bt pair pairs them" A2 A3 "^Paired\."
check "and ends well" A2 A3 "^A2 0$"
check "bt list shows them connected" A3 A4 "^1 headphones Test headset \(classic(, numbers compared)?, connected\)$"
check "the key file is version 2" A4 A5 "^redox-rpi bluetooth 2$"
check "with one classic line" A4 L1 "^1$"
check "L2CAP: SDP's channel 50 times, none left" L1 L2 "^l2cap: psm 0x0001, 50 of 50 opened and closed, their MTU [0-9]+, 0 bytes back, 0 channels left, echo 40 bytes back$"
check "L2CAP: AVDTP's channel 50 times, none left" L2 L3 "^l2cap: psm 0x0019, 50 of 50 opened and closed, their MTU 1021, 0 bytes back, 0 channels left"
check "L2CAP: 3000 bytes split and joined, 3 times" L3 L4 "^l2cap: psm 0x1001, 3 of 3 opened and closed, their MTU 1021, 9000 bytes back, 0 channels left"
check "L2CAP: a PSM they do not offer" L4 L5 "round 1: the device does not offer this channel"
check "and that ends with an error" L4 L5 "^L4 [1-9]"
check "the headphones stay connected" L5 L6 "^1 headphones Test headset \(.*, connected\)$"
# 53 of the L2CAP test, and two for each stream (at least four of them).
count "the headphones saw at least 61 channels open" "-ge 61" "^headset: channel (0019|1001) open$" "$partner_log"
opened="$(grep -cE "^headset: channel (0019|1001) open$" <<< "$partner_log")"
count "and as many closed: none leaks" "-eq $opened" "^headset: channel (0019|1001) closed$" "$partner_log"
# Step 9: the stream starts by itself.
check "the stream started by itself after pairing" Q1 Q2 "^audio 1$"
check "devices shows them connected, with the sound" Q1 Q2 "^1 classic connected audio headphones Test headset$"
check "bt audio off stops it" Q1 Q2 "^audio: stopped$"
check "SDP: bt info reads the A2DP Sink record" S1 S2 "^service [0-9]+: Audio Sink \(0x110b\); profile A2DP \(0x110d\) 1\.3; L2CAP psm 0x0019, AVDTP [0-9]\.[0-9]"
check "SDP: and counts the services" S1 S2 "^services: [1-9]"
check "SDP: bt info ends well" S1 S2 "^S1 0$"
count "SDP: the headphones read our Audio Source record" "-eq 1" "^headset: sdp Audio Source, A2DP 1\.4, psm 0019$" "$partner_log"
count "SDP: one record of it" "-eq 1" "^headset: sdp 1 records$" "$partner_log"
check "SDP: no channel left after both" S4 S5 "0 channels left"
# AVDTP (step 7): a 2 s tone from audiod through btaudio to the headphones.
check "AVDTP: the stream is set up" P1 P2 "^audio: sbc 44100 Hz JointStereo 16 blocks 8 subbands Loudness bitpool 53, [0-9]+ kbit/s, up to [0-9]+ bytes of frames per packet$"
check "AVDTP: bt audio ends well" P1 P2 "^P1 0$"
check "AVDTP: btaudio has the stream" P1 P2 "^stream sbc 44100 Hz JointStereo 16 blocks 8 subbands Loudness bitpool 53, [0-9]+ kbit/s, [0-9]+ frames per packet$"
check "AVDTP: audiod plays to the headphones" P2 P3 "^P2 0$"
check "AVDTP: the tone is played" P3 P4 "^P3 0$"
check "AVDTP: packets sent" P3 P4 "^packets [1-9][0-9]+$"
check "AVDTP: no sink errors" P3 P4 "^sink_errors 0$"
check "AVDTP: bt audio off" P4 P6 "^audio: stopped$"
# audiod keeps the choice bt (step 9) and plays to the sound card meanwhile.
check "AVDTP: audiod waits for the headphones, sound card meanwhile" P5 P6 "^route bt waiting "
count "AVDTP: the headphones were configured with bitpool 53 (pairing, bt audio, back, restart)" "-ge 4" "^headset: a2dp configured, bitpool 53$" "$partner_log"
count "AVDTP: and started" "-ge 4" "^headset: a2dp started$" "$partner_log"
# A stream gets packets only while audiod plays to it.
count "AVDTP: streams closed with every packet in order" "-ge 2" "^headset: a2dp closed after [0-9]+ packets, 0 gaps$" "$partner_log"
count "AVDTP: no stream lost a packet" "-eq 0" "^headset: a2dp closed after .*, [1-9][0-9]* gaps$" "$partner_log"
grep -E "^(underruns|late|resyncs) " <<< "$(part P3 P4)" | sed 's/^/info: btaudio /'
grep -E "^headset: a2dp closed" "$partner_log" | sed 's/^/info: /'
# What the headphones heard, decoded by Google's libsbc (the test oracle, as
# in patches/experiments/btaudio/qemu-check.sh).
LIBSBC_REV=6e505650145c9973d08a0bdd5e5f5e1914305e40
if git clone -q https://github.com/google/libsbc.git "$work/libsbc" && git -C "$work/libsbc" checkout -q "$LIBSBC_REV" &&
    make -s -C "$work/libsbc" > /dev/null 2>&1 &&
    cc -O2 -I "$work/libsbc/include" "$ROOT/tools/sbc-check/libsbc-decode.c" "$work/libsbc/bin/libsbc.a" -o "$work/decode" &&
    (cd "$ROOT/tools/sbc-check" && cargo build -q --release); then
    if "$work/decode" "$work/heard.sbc" "$work/heard.wav"; then pass "AVDTP: libsbc decodes every frame the headphones heard"; else fail "AVDTP: libsbc decodes every frame the headphones heard"; fi
    report="$("$ROOT/tools/sbc-check/target/release/sbc-check" tone "$work/heard.wav" 1000)"
    sed 's/^/info: /' <<< "$report"
    val() { sed -n "s/^$1 //p" <<< "$report"; }
    if [ "$(val runs)" = 1 ]; then pass "AVDTP: one tone, no gap"; else fail "AVDTP: one tone, no gap ($(val runs) stretches)"; fi
    if awk -v s="$(val seconds)" 'BEGIN { exit !(s >= 1.95 && s <= 2.05) }'; then pass "AVDTP: tone 2 s long"; else fail "AVDTP: tone 2 s long ($(val seconds))"; fi
    if awk -v h="$(val hz)" 'BEGIN { exit !(h >= 995 && h <= 1005) }'; then pass "AVDTP: 1000 Hz"; else fail "AVDTP: 1000 Hz ($(val hz))"; fi
    if awk -v n="$(val snr)" 'BEGIN { exit !(n >= 25) }'; then pass "AVDTP: SNR at least 25 dB"; else fail "AVDTP: SNR at least 25 dB ($(val snr))"; fi
else
    fail "AVDTP: libsbc or sbc-check build"
fi
count "the headphones were paired once" "-eq 1" "^headset: paired$" "$partner_log"
count "Just Works: nobody was asked to compare" "-eq 0" "^confirm" "$log"
check "they connect again after they were away" A6 A7 "^1 headphones Test headset \(.*, connected\)$"
count "btd logs both connections" "-ge 2" "^btd: device 1 connected$" "$first"
count "btd logs that they were away" "-ge 1" "^btd: device 1 disconnected$" "$first"
count "the stream started by itself when they came back" "-ge 3" "^btd: audio: device 1 playing$" "$first"
check "after a restart the stream starts by itself" C7 C8 "^audio 1$"
check "and audiod plays to the headphones, with no command typed" C7 C8 "^route bt \(Bluetooth headphones\)$"
check "after a restart they connect without pairing" C7 C8 "^1 headphones Test headset \(.*, connected\)$"
count "with the stored key each time" "-ge 2" "^chip: stored key given$" "$partner_log"
count "the links are encrypted" "-ge 3" "^chip: classic link encrypted$" "$partner_log"
check "bt forget" C8 C9 "^F 0$"
# bt list's lines only: audiod's log names the headphones too.
if part C8 C9 | grep -qE "^[0-9]+ headphones"; then fail "the list is empty after bt forget"; else pass "the list is empty after bt forget"; fi
if [ "$(sed -n '/^C7$/,$p' <<< "$log" | grep -c "^btd: device 1 paired$")" -eq 0 ]; then pass "no new pairing after the restart"; else fail "no new pairing after the restart"; fi
count "forget ends the link" "-ge 2" "^headset: disconnected" "$partner_log"
# No keys in the logs: the key file is never printed.
if grep -qE "(^| )[0-2] [0-9a-f]{12} [0-9a-f]{32}" <<< "$log"; then fail "no key in the serial log"; else pass "no key in the serial log"; fi
if grep -qE "panicked at|KERNEL PANIC|RELIBC PANIC" <<< "$log"; then fail "no panic"; else pass "no panic"; fi
exit $failed
