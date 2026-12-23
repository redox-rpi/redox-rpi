#!/usr/bin/env bash
# QEMU check of legotrain through btd (#1331): the chip, a LEGO train hub and
# a keyboard are played by partner/partner.py (Bumble) on a TCP port that the
# mini UART connects to.
#
# Usage: BUMBLE=<source folder of google/bumble> patches/experiments/bluetooth/train-qemu-check.sh [image]

set -uo pipefail

ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
image="${1:-$ROOT/upstream/redox/build/aarch64/minimal/harddrive.img}"
port="${QEMU_BT_PORT:-12399}"
: "${BUMBLE:?the source folder of https://github.com/google/bumble}"
export BUMBLE
mkdir -p "$ROOT/images"
work="$(mktemp -d)"
it="$ROOT/images/bt-partner.log"
qemu_log="$ROOT/images/qemu-test.log"
rm -f "$qemu_log"
python3 "$(dirname "$0")/partner/partner.py" --port "$port" --kinds legohub,keyboard > "$it" 2>&1 &
partner=$!
trap 'kill $partner 2>/dev/null; rm -rf "$work"' EXIT
for _ in $(seq 100); do grep -q "^ready" "$it" && break; sleep 0.1; done

"$ROOT/scripts/qemu-raspi3b.sh" --image "$image" --timeout 600 \
    --mini-uart "tcp:127.0.0.1:$port" \
    --run "echo T1; legotrain scan 3; echo T1 \$?" \
    --run "echo T2; legotrain run 40 2; echo T2 \$?" \
    --run "echo T3; legotrain battery; echo T3 \$?" \
    --run "printf 'echo 50\nsleep 2\necho b\nsleep 1\necho fast\necho s\nsleep 1\necho q\n' > /tmp/feed.ion" \
    --run "echo T4; ion /tmp/feed.ion | legotrain; echo T4 \$?" \
    --run "legotrain run 60 60 > /tmp/run &" \
    --run "sleep 12; kill \$(ps | grep '/usr/bin/legotrain\$' | cut -d' ' -f1); echo KILL \$?" \
    --run "sleep 3; echo T5; cat /tmp/run; echo speed 50 > /scheme/bt/control; echo T6" \
    --run "echo 'legotrain scan 2' > /tmp/user.ion; chmod 644 /tmp/user.ion; su user < /tmp/user.ion; echo T7" \
    --run "legotrain run 101 2; echo T8 \$?; legotrain run 20; echo T8 \$?" \
    --run "cat /scheme/bt/status; echo T9" > /dev/null 2>&1
status=$?
[ -s "$qemu_log" ] || { echo "FAIL: QEMU did not start ($status)"; exit 1; }
log="$(tr -d '\r' < "$qemu_log" | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g')"
failed=0
pass() { echo "PASS: $1"; }
fail() { echo "FAIL: $1"; failed=1; }
part() { sed -n "/^$1\( [0-9]*\)\?\$/,/^$2\( [0-9]*\)\?\$/p" <<< "$log"; }
check() { if grep -qE "$4" <<< "$(part "$2" "$3")"; then pass "$1"; else fail "$1"; part "$2" "$3" | tail -8 | sed 's/^/    /'; fi; }
count() { local n; n=$(grep -cE "$2" "$it"); if [ "$n" = "$3" ]; then pass "$1"; else fail "$1 ($n, wanted $3)"; fi; }
[ $status -eq 0 ] || fail "QEMU run ($status)"
check "scan finds the hub, by kind only" T1 T2 "^hub 1 train hub rssi -?[0-9]+$"
check "and only the hub" T1 T2 "^hubs: 1$"
check "scan ends well" T1 T2 "^T1 0$"
check "run connects the hub" T2 T3 "^hub train hub$"
check "and sees the motor" T2 T3 "^motor on port A$"
check "and drives" T2 T3 "^speed 40$"
check "and stops" T2 T3 "^stopped$"
check "run ends well" T2 T3 "^T2 0$"
check "battery" T3 T4 "^battery 77 %$"
check "the drive takes a speed" T4 T5 "^speed 50$"
if [ "$(part T4 T5 | grep -c "^Type a speed from -100 to 100")" = 2 ]; then pass "a wrong speed shows the help again"; else fail "a wrong speed shows the help again"; fi
check "q ends it" T4 T5 "^T4 0$"
check "the killed one was driving" T5 T6 "^speed 60$"
check "and was killed" T4 T5 "KILL 0$"
check "speed without a train is refused" T5 T6 "Invalid argument"
check "a normal user cannot drive" T6 T7 "^legotrain: only root may use Bluetooth$"
check "a speed over 100 is refused" T7 T8 "^usage: legotrain"
check "btd still answers" T8 T9 "^chip on$"
count "the hub got speed 40" "^legohub: port 0 power 40$" 1
count "speed 50" "^legohub: port 0 power 50$" 1
count "speed 60" "^legohub: port 0 power 60$" 1
# run 40: stop, end; battery: end; drive: s, end; killed run: end.
count "and braked at each stop and each end" "^legohub: port 0 brake$" 6
count "each connection ended" "^legohub: disconnected" 4
count "the battery was asked for" "^legohub: battery asked$" 6
count "no unknown message" "^legohub: unknown" 0
if grep -qiE "f0:?f1:?f2:?f3:?f4|f4:?f3:?f2:?f1:?f0|Test hub" <<< "$log"; then fail "no address or name in the log"; else pass "no address or name in the log"; fi
exit $failed
