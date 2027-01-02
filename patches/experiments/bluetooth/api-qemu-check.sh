#!/usr/bin/env bash
# QEMU check of btd's API (#1497 decision 4, step 9; tools/bt/API.md), the
# way the desktop app uses it: everything runs as the normal user `user`, a
# member of the group bluetooth, and goes through /scheme/bt only (status,
# devices, events, and control requests written with `bt request` or `bt
# pair`). The cycle: a classic scan finds the headphones, pairing, the
# stream starts by itself, disconnect holds them, connect brings them back
# with the sound, forget; `events` counts the changes meanwhile. audiod
# follows them (#1639): its route is bt while they play, hw after
# disconnect, bt again after connect, and a tone the user plays then
# reaches them with no `audio-output bt` typed. The chip and
# the headphones are played by partner/partner.py (Bumble). The image needs
# --experiment sound --experiment btaudio next to bluetooth.
#
# Usage: BUMBLE=<source folder of google/bumble> patches/experiments/bluetooth/api-qemu-check.sh [image]

set -uo pipefail

ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
image="${1:-$ROOT/upstream/redox/build/aarch64/minimal/harddrive.img}"
port="${QEMU_BT_PORT:-12399}"
: "${BUMBLE:?the source folder of https://github.com/google/bumble}"
export BUMBLE
mkdir -p "$ROOT/images"
work="$(mktemp -d)"
it="$ROOT/images/bt-api.log"
qemu_log="$ROOT/images/qemu-test.log"
rm -f "$qemu_log"
python3 "$(dirname "$0")/partner/partner.py" --port "$port" --kinds headset --keys "$work/keys" > "$it" 2>&1 &
partner=$!
trap 'kill $partner 2>/dev/null; rm -rf "$work"' EXIT
for _ in $(seq 100); do grep -q "^ready" "$it" && break; sleep 0.1; done

# The user's script, one line per run (single quotes: ion keeps $? as it is).
lines=(
    'bt events 40 300 > /tmp/ev &'
    'echo X1; id; cat /scheme/bt/status; cat /scheme/bt/devices; echo X1e'
    'echo X2; bt request scan 5 classic; echo X2 $?'
    'echo X3; echo 1 | bt pair; echo X3 $?'
    'sleep 5; echo X4; bt devices; cat /scheme/bt/status; audio-output; echo X4e'
    'echo X5; bt request disconnect 1; echo X5 $?; bt devices; audio-output; echo X5e'
    'sleep 10; echo X6; bt devices; echo X6e'
    'echo X7; bt request connect 1; echo X7 $?; bt devices; cat /scheme/bt/status; audio-output; echo X7e'
    'echo X7t; tone -s 1 > /scheme/audio; echo X7t $?; echo X7te'
    'echo X8; bt request forget 1; echo X8 $?; sleep 3; bt devices; echo X8e'
    'echo X9; cat /tmp/ev; echo X9e'
)
runs=(--run "rm -f /tmp/api.ion")
for line in "${lines[@]}"; do
    runs+=(--run "echo '$line' >> /tmp/api.ion")
done
"$ROOT/scripts/qemu-raspi3b.sh" --image "$image" --timeout 600 \
    --mini-uart "tcp:127.0.0.1:$port" \
    "${runs[@]}" \
    --run "chmod 644 /tmp/api.ion; su user < /tmp/api.ion; echo Z" > /dev/null 2>&1
status=$?
[ -s "$qemu_log" ] || { echo "FAIL: QEMU did not start ($status)"; exit 1; }
log="$(tr -d '\r' < "$qemu_log" | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g')"
partner_log="$(cat "$it")"
failed=0
pass() { echo "PASS: $1"; }
fail() { echo "FAIL: $1"; failed=1; }
part() { sed -n "/^$1\( [0-9]*\)\?\$/,/^$2\( [0-9]*\)\?\$/p" <<< "$log"; }
check() { if grep -qE "$4" <<< "$(part "$2" "$3")"; then pass "$1"; else fail "$1"; part "$2" "$3" | tail -6 | sed 's/^/    /'; fi; }
count() { if [ "$(grep -cE "$3" <<< "$4")" $2 ]; then pass "$1"; else fail "$1 ($(grep -cE "$3" <<< "$4"))"; fi; }
[ $status -eq 0 ] || fail "QEMU run ($status)"
check "the script runs as the normal user" X1 X1e "^uid=[1-9][0-9]*\(user\)"
check "the user reads status" X1 X1e "^chip "
check "status has the audio field" X1 X1e "^audio none$"
check "scan <s> classic finds the headphones" X2 X3 "^inquiry: 1 devices$"
check "and ends well" X2 X3 "^X2 0$"
check "the user pairs them" X3 X4 "^Paired\."
check "and that ends well" X3 X4 "^X3 0$"
check "devices: connected, the sound plays there" X4 X4e "^1 classic connected audio headphones Test headset$"
check "status: audio 1" X4 X4e "^audio 1$"
check "audiod plays to them (route bt)" X4 X4e "^route bt \(Bluetooth headphones\)$"
check "disconnect holds them" X5 X5e "^disconnect: device 1 held$"
check "and ends well" X5 X5e "^X5 0$"
check "devices: held, no sound" X5 X5e "^1 classic held - headphones Test headset$"
check "disconnect: audiod back to the sound card (route hw)" X5 X5e "^route hw \(sound card\)$"
check "they stay held" X6 X6e "^1 classic held - headphones Test headset$"
check "connect brings them back" X7 X7e "^connect: device 1 connected$"
check "with the sound" X7 X7e "^audio: sbc 44100 Hz JointStereo"
check "and ends well" X7 X7e "^X7 0$"
check "devices: connected with the sound again" X7 X7e "^1 classic connected audio headphones Test headset$"
check "connect: audiod plays to them again (route bt)" X7 X7e "^route bt \(Bluetooth headphones\)$"
check "the user plays a tone" X7t X7te "^X7t 0$"
check "forget ends well" X8 X8e "^X8 0$"
if part X8 X8e | grep -q "^1 classic"; then fail "devices is empty after forget"; else pass "devices is empty after forget"; fi
count "events counted the changes" "-ge 8" "^event [0-9]+$" "$(part X9 X9e)"
count "the headphones were paired once" "-eq 1" "^headset: paired$" "$partner_log"
count "two streams: after pairing and after connect" "-ge 2" "^headset: a2dp started$" "$partner_log"
count "disconnect and forget ended the link" "-ge 2" "^headset: disconnected" "$partner_log"
count "the tone reached the headphones (a stream closed with packets)" "-ge 1" "^headset: a2dp closed after [1-9][0-9]* packets" "$partner_log"
grep -E "^headset: a2dp closed" <<< "$partner_log" | sed 's/^/info: /'
if grep -qE "(^| )[0-2] [0-9a-f]{12} [0-9a-f]{32}" <<< "$log"; then fail "no key in the serial log"; else pass "no key in the serial log"; fi
if grep -qE "panicked at|KERNEL PANIC|RELIBC PANIC" <<< "$log"; then fail "no panic"; else pass "no panic"; fi
exit $failed
