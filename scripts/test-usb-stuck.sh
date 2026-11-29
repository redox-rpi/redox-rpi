#!/usr/bin/env bash
# Check that dwc2d brings a stuck USB controller back (#835), in QEMU, with
# the test hooks in /tmp/dwc2d-cycle:
#
# 1. `restart`: the controller is restarted; keyboard and network card come
#    back (devshd answers, typed text arrives).
# 2. `stall`: every transfer times out until the next restart; dwc2d sees
#    the controller stuck, restarts it, and the network comes back.
# 3. `stall keep`: the stall survives restarts; restarts follow with a
#    growing pause and one summary line per minute; `stall off`, sent from
#    a job in the guest, ends it and the network comes back.
# 4. `stall <address>` on the network card: only that device is reset (its
#    hub port off and on), no controller restart.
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

echo "== 1. restart"
n=$(lines)
cycle restart
check "controller restarted on request" wait_log "$n" "controller stuck \(restart requested\), restart 1 " 15
check "devshd back after the restart" wait_devsh 20
check "keyboard found again" wait_log "$n" "dwc2d: keyboard at address" 10
sleep 2
type_text $'root\n'
sleep 2
type_text $'password\n'
sleep 4
type_text $'touch /home/root/typed-after-restart\n'
sleep 3
typed=no
for _ in 1 2 3; do
    devsh "ls /home/root" | grep -q typed-after-restart && typed=yes && break
    sleep 3
done
check "keyboard back after the restart" test "$typed" = yes
check "USB works again after a minute" wait_log "$n" "USB works again after 1 restart" 90

echo "== 2. stall until the next restart"
n=$(lines)
cycle stall
check "stuck controller noticed and restarted" wait_log "$n" "controller stuck \(transfers.*restart 1 " 30
check "devshd back after the stall" wait_devsh 20
log_from "$n" | grep -a "controller stuck" | head -3

echo "== 3. stall that survives restarts"
n=$(lines)
# The guest itself ends the stall after a while: the network is gone then.
devsh "nohup sh -c 'sleep 170; echo stall off > /tmp/dwc2d-cycle' > /dev/null 2>&1 &" > /dev/null
cycle "stall keep"
check "restart 4 after growing pauses" wait_log "$n" "controller stuck .*, restart 4 " 60
check "one summary line while it waits" wait_log "$n" "controller still stuck .*next restart in" 120
check "devshd back after stall off" wait_devsh 40
restarts=$(log_from "$n" | grep -ac "controller stuck (")
summaries=$(log_from "$n" | grep -ac "controller still stuck")
echo "restarts $restarts, summary lines $summaries"
check "no more than 8 restarts in that time" test "$restarts" -le 8
log_from "$n" | grep -aE "controller (still )?stuck|USB works again" | cut -c1-160

echo "== 4. one device stalled"
wait_log 1 "USB works again" 90 > /dev/null
n=$(lines)
address=$(log_from 1 | grep -aoE "network on the adapter at address [0-9]+" | tail -1 | grep -oE "[0-9]+$")
if [ -z "$address" ]; then
    echo "FAIL: no address of the network card in the log"
    failed=1
else
    cycle "stall $address"
    # Traffic, so that transfers to the card time out.
    devsh "echo ready" > /dev/null
    check "only the network card reset" wait_log "$n" "device at address $address keeps timing out, hub [0-9]+ port [0-9]+ off and on" 40
    check "devshd back after the device reset" wait_devsh 30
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
