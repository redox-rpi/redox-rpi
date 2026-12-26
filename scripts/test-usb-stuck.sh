#!/usr/bin/env bash
# Check that dwc2d brings a stuck USB controller back (#835), in QEMU, with
# the test hooks in /tmp/dwc2d-cycle:
#
# 1. `restart`: the controller is restarted; keyboard and network card come
#    back (devshd answers, a key pressed arrives).
# 1b. Two restarts in a row go without a core reset, which can lose the
#    onboard hub of the 3B+ (#1300); `restart core` does one.
# 2. `stall`: every transfer times out until the next restart; dwc2d sees
#    the controller stuck, restarts it, and the network comes back.
#    Its registers at the first timeout are logged afterwards (#1305).
# 3. `stall keep 150`: the stall survives restarts for 150 s; restarts
#    follow with a growing pause and one summary line per minute; once the
#    stall is over, the next restart brings the network back.
# 4. `stall <address>` on the keyboard: only that device is reset (its hub
#    port off and on), no controller restart.
#
# Needs an image built with scripts/build-image.sh (network boot). The host
# port for devshd is 12323, or DEVSH_PORT=<port>.
#
# Usage:
#   scripts/test-usb-stuck.sh [image]

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
image="${1:-$ROOT/upstream/redox/build/aarch64/minimal/harddrive.img}"
socket="$ROOT/images/qemu-monitor.sock"
log="$ROOT/images/qemu-usb-stuck.log"
port="${DEVSH_PORT:-12323}"
failed=0

devsh() {
    python3 "$ROOT/scripts/devsh.py" 127.0.0.1 "$port" "$@" 2>/dev/null
}

type_text() {
    python3 - "$socket" "$1" <<'PYEOF'
import socket, sys, time
names = {" ": "spc", "\n": "ret", "/": "slash", ".": "dot", "-": "minus"}
mon = socket.socket(socket.AF_UNIX)
mon.connect(sys.argv[1])
for ch in sys.argv[2]:
    mon.sendall(f"sendkey {names.get(ch, ch)}\n".encode())
    time.sleep(0.15)
time.sleep(1)
PYEOF
}

# The serial log from line $1 on.
log_from() {
    tr -d '\r' < "$log" | tail -n "+$1"
}

lines() {
    tr -d '\r' < "$log" | wc -l
}

# Wait up to $3 seconds for a line matching $2 in the serial log after line
# $1.
wait_log() {
    local _
    for _ in $(seq "$3"); do
        log_from "$1" | grep -aqE "$2" && return 0
        sleep 1
    done
    return 1
}

check() {
    if "${@:2}"; then
        echo "PASS: $1"
    else
        echo "FAIL: $1"
        failed=1
    fi
}

wait_devsh() {
    local _
    for _ in $(seq "$1"); do
        devsh "echo ready" | grep -q ready && return 0
        sleep 3
    done
    return 1
}

cycle() {
    devsh "echo $1 > /tmp/dwc2d-cycle" > /dev/null
}

stop() {
    kill "$qemu" 2>/dev/null
    sleep 2
    pkill -P "$qemu" 2>/dev/null
    wait "$qemu" 2>/dev/null
}

rm -f "$socket" "$log"
DEVSH_PORT=$port timeout 900 "$ROOT/scripts/qemu-raspi3b.sh" --usb-net --monitor "$socket" --image "$image" \
    < /dev/null > "$log" 2>&1 &
qemu=$!
trap 'stop' EXIT
for _ in $(seq 20); do
    [ -S "$socket" ] && break
    sleep 1
done
if ! wait_devsh 60; then
    echo "FAIL: devshd did not answer"
    exit 1
fi

check "no drop logged in a boot without one" bash -c "! tr -d '\\r' < '$log' | grep -aq 'dwc2d: drop:'"

echo "== 1. restart"
n=$(lines)
cycle restart
check "controller restarted on request" wait_log "$n" "controller stuck \(restart requested\), restart 1 " 15
check "devshd back after the restart" wait_devsh 20
check "keyboard found again" wait_log "$n" "dwc2d: keyboard at address" 10
# dwc2d logs every key while /tmp/dwc2d-input-log exists; "a" is usage 0x04.
devsh "touch /tmp/dwc2d-input-log" > /dev/null
sleep 2
type_text "a"
check "keyboard back after the restart" wait_log "$n" "dwc2d: keyboard: usage 0x04 down" 10
devsh "rm /tmp/dwc2d-input-log" > /dev/null
check "USB works again after a minute" wait_log "$n" "USB works again after 1 restart" 90

echo "== 1b. three restarts in a row, the third with a core reset"
n=$(lines)
cycle restart
wait_devsh 20
cycle restart
check "second restart in a row without a core reset" wait_log "$n" "restart 2 \\(channels and root port\\)" 15
wait_devsh 20
cycle "restart core"
check "core reset on request" wait_log "$n" "restart 3 \\(core reset\\)" 15
check "devshd back after the core reset" wait_devsh 20
check "USB works again after three restarts" wait_log "$n" "USB works again after 3 restart" 90

echo "== 2. stall until the next restart"
n=$(lines)
cycle stall
check "stuck controller noticed and restarted" wait_log "$n" "controller stuck \(transfers.*restart 1 " 30
check "devshd back after the stall" wait_devsh 20
log_from "$n" | grep -a "controller stuck" | head -3

# The state from the first timeout, printed when USB works again (#1305).
check "state of the drop logged when USB works again" wait_log "$n" "dwc2d: drop: .* ago: first timeout: address [0-9]+ on channel" 90
check "with the core's registers" wait_log "$n" "dwc2d: drop: .* ago: HFNUM 0x[0-9a-f]+>0x.* GINTSTS 0x" 5
check "with the channels" wait_log "$n" "dwc2d: drop: .* ago: ch[0-9]+ (busy|idle) address [0-9]+ .*HCDMA" 5
check "with the restart's line" wait_log "$n" "dwc2d: drop: .* ago: controller stuck \\(transfers.*restart 1 " 5
check "the same in /tmp/dwc2d-drop" bash -c "python3 '$ROOT/scripts/devsh.py' 127.0.0.1 $port 'cat /tmp/dwc2d-drop' 2>/dev/null | grep -aq 'first timeout'"
log_from "$n" | grep -a "dwc2d: drop:"

echo "== 3. stall that survives restarts"
n=$(lines)
# The stall ends by itself: the network is gone until then.
cycle "stall keep 150"
started=$SECONDS
check "restart 4 after growing pauses" wait_log "$n" "controller stuck .*, restart 4 " 60
check "one summary line while it waits" wait_log "$n" "controller still stuck .*next restart in" 120
check "stall over after 150 s" wait_log "$n" "dwc2d: test: stall over" 60
# The next restart comes up to 64 s after the stall is over.
check "devshd back after the stall" wait_devsh 40
restarts=$(log_from "$n" | grep -ac "controller stuck (")
summaries=$(log_from "$n" | grep -ac "controller still stuck")
echo "restarts $restarts, summary lines $summaries"
check "no more than 8 restarts in that time" test "$restarts" -le 8
check "at most one summary line a minute" test "$summaries" -le $(( (SECONDS - started) / 60 + 1 ))
log_from "$n" | grep -aE "controller (still )?stuck|USB works again" | cut -c1-160

echo "== 4. one device stalled"
wait_log 1 "USB works again" 90 > /dev/null
n=$(lines)
# The keyboard: it is polled all the time, so its transfers time out at
# once, while the hub goes on answering the rescans.
address=$(log_from 1 | grep -aoE "dwc2d: keyboard at address [0-9]+" | tail -1 | grep -oE "[0-9]+$")
if [ -z "$address" ]; then
    echo "FAIL: no address of the keyboard in the log"
    failed=1
else
    cycle "stall $address"
    check "only the keyboard reset" wait_log "$n" "device at address $address keeps timing out, hub [0-9]+ port [0-9]+ off and on" 20
    check "keyboard found again after its reset" wait_log "$n" "dwc2d: keyboard at address" 20
    check "devshd answers after the device reset" wait_devsh 10
    check "no controller restart for one device" \
        bash -c "! tr -d '\r' < '$log' | tail -n +$n | grep -aq 'controller stuck ('"
fi

devsh "cat /tmp/dwc2d-wakeups" | grep -a "^usb "
if [ $failed = 0 ]; then
    echo "PASS: all"
else
    echo "FAIL: see $log"
fi
exit $failed
