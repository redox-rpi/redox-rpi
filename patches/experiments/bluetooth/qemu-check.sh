#!/usr/bin/env bash
# QEMU check for the bluetooth experiment (#54): QEMU's raspi3b has the
# mini UART but no Bluetooth chip, so fake-hci.py plays the chip on a TCP
# port that the mini UART connects to. QEMU's board is a 3B, so there is no
# bt_power file and `bt up` leaves the power alone.
#
# Usage: patches/experiments/bluetooth/qemu-check.sh [image]

set -uo pipefail

ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
image="${1:-$ROOT/upstream/redox/build/aarch64/minimal/harddrive.img}"
port="${QEMU_BT_PORT:-12399}"
hci_log="$ROOT/images/fake-hci.log"
mkdir -p "$ROOT/images"
rm -f "$hci_log"
python3 "$(dirname "$0")/fake-hci.py" "$port" "$hci_log" &
fake=$!
trap 'kill $fake 2>/dev/null' EXIT
for _ in $(seq 50); do
    grep -q "^listening" "$hci_log" 2>/dev/null && break
    sleep 0.1
done

# No `wait` for the scans in the background: ion sometimes reports such a job
# as done while bt still runs, and the next command then finds the chip busy.
"$ROOT/scripts/qemu-raspi3b.sh" --image "$image" --timeout 800 \
    --mini-uart "tcp:127.0.0.1:$port" \
    --run "echo P \$(cat /scheme/gpio/30/mode) \$(cat /scheme/gpio/33/mode) \$(cat /scheme/gpio/33/pull)" \
    --run "ls /scheme/btuart" \
    --run "grep lost /scheme/btuart/status" \
    --run "ls /scheme/hci0; echo H0; cat /scheme/hci0/ctl" \
    --run "bt up" \
    --run "bt info" \
    --run "echo H1; cat /scheme/hci0/ctl" \
    --run "bt loopback 64" \
    --run "echo power off > /scheme/hci0/ctl; bt cmd fc96; bt up" \
    --run "bt up 115200; echo U1 \$(cat /scheme/btuart/baud)" \
    --run "bt up 460800; echo U2 \$(cat /scheme/btuart/baud)" \
    --run "bt up" \
    --run "bt scan 2" \
    --run "bt scan 10" \
    --run "echo B \$(grep empty_reads /scheme/btuart/status)" \
    --run "bt scan 5" \
    --run "echo C \$(grep empty_reads /scheme/btuart/status)" \
    --run "grep lost /scheme/btuart/status" \
    --run "bt scan 5 > /dev/null &" \
    --run "sleep 1; cat /scheme/btuart/data" \
    --run "sleep 6" \
    --run "bt inquiry 2; bt scan --classic 2" \
    --run "bt cmd 1009" \
    --run "bt cmd fc99" \
    --run "echo 400000000 > /scheme/btuart/clock" \
    --run "bt diag" \
    --run "cat /scheme/btuart/clock" \
    --run "echo firmware > /scheme/btuart/clock" \
    --run "bt scan 1; echo D1; cat /scheme/bt/status" \
    --run "bt cmd fc98; bt scan 1; echo D2; cat /scheme/bt/status" \
    --run "bt cmd fc97; bt scan 1; echo D3; cat /scheme/bt/status" \
    --run "bt scan 8 > /dev/null &" \
    --run "sleep 2; bt scan 1; bt cmd 1009" \
    --run "sleep 8" \
    --run "bt scan 50 > /dev/null &" \
    --run "sleep 2; kill \$(ps | grep '/usr/bin/bt\$' | cut -d' ' -f1); echo KILL \$?" \
    --run "sleep 3; echo D4; bt scan 1" \
    --run "echo D5; echo scan 99 > /scheme/bt/control" \
    --run "ls /scheme/bt" \
    --run "echo 'cat /scheme/bt/status; echo scan 1 > /scheme/bt/control' > /tmp/user.ion; chmod 644 /tmp/user.ion" \
    --run "su user < /tmp/user.ion" \
    --run "sleep 64; echo D6; cat /scheme/bt/status" > /dev/null 2>&1
status=$?
log="$(tr -d '\r' < "$ROOT/images/qemu-test.log" | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g')"
failed=0
check() {
    if grep -qE "$2" <<< "$log"; then echo "PASS: $1"; else echo "FAIL: $1"; failed=1; fi
}
[ $status -eq 0 ] || { echo "FAIL: QEMU run ($status)"; failed=1; }
check "driver started" "bcm2835-btuartd: mini UART at 0x3f215000, 11[0-9]{4} baud"
check "pins 30 and 33 alt5, 33 pulled up" "^P alt5 alt5 up"
check "scheme files" "^baud[[:space:]]+clock[[:space:]]+data[[:space:]]+flow[[:space:]]+lpo[[:space:]]+status"
check "status counts lost bytes" "^lost 0"
check "no bt_power on QEMU's 3B" "^power: no /scheme/rpi-firmware/bt_power"
check "ROM version, build 0" "^version: Bluetooth 4.1 \(HCI 7, LMP 7\), manufacturer 15 \(Broadcom\), subversion 6119, firmware build 0$"
check "firmware loaded" "^firmware: /usr/lib/firmware/brcm/BCM4345C0.hcd, 323 records"
check "firmware build after loading" "firmware build 344$"
check "up" "^up$"
check "UART switched to 921600" "^uart: 9[0-9]{5} baud \(asked for 921600\)"
check "bt info shows the adapter and its speed" "^adapter: hci0, bcm-uart, speed 9[0-9]{5}$"
check "bcm-hcid serves hci0" "^ctl[[:space:]]+data[[:space:]]+log"
if sed -n '/^H0$/,/^firmware/p' <<< "$log" | tr '\n' ' ' | grep -qE "transport bcm-uart ready no starts 0 speed - firmware 0"; then echo "PASS: hci0 is off at boot"; else echo "FAIL: hci0 is off at boot"; failed=1; fi
if sed -n '/^H1$/,/^firmware/p' <<< "$log" | tr '\n' ' ' | grep -qE "transport bcm-uart ready yes starts 1 speed 9[0-9]{5} firmware 344"; then echo "PASS: hci0 after bt up: ready, 921600, firmware"; else echo "FAIL: hci0 after bt up: ready, 921600, firmware"; failed=1; fi
check "btd status names the adapter" "^adapter hci0$"
check "btd status has the rate" "^baud 9[0-9]{5}$"
check "loopback 64 KiB back whole" "^loopback: 65 of 65 packets of 1021 bytes back, 0 wrong, 0 lost, 66365 bytes good"
check "refused rate keeps 115200" "^uart: the chip refused 921600 baud \(status 01\), staying at 115200"
check "bt up 115200 keeps the start rate" "^U1 11[0-9]{4}$"
check "bt up 460800" "^U2 4[56][0-9]{4}$"
check "address" "^address: 43:45:C0:00:1F:AC$"
check "name" "^name: BCM4345C0$"
check "LE scan finds the beacon" "^le 11:22:33:44:55:66 rssi -42 redox-beacon$"
check "LE scan count, and the half report at the end does no harm" "^scan: 2 devices$"
check "1000 reports in a row all arrive" "^scan: 1000 reports$"
# Before `bt up` and after the 1000 reports.
if [ "$(grep -cE "^lost 0" <<< "$log")" = 2 ]; then echo "PASS: no lost bytes"; else echo "FAIL: no lost bytes"; failed=1; fi
# A reader that asked every 100 ms found nothing about 50 times in 5 s.
before="$(sed -n 's/^B empty_reads //p' <<< "$log")"; after="$(sed -n 's/^C empty_reads //p' <<< "$log")"
if [ -n "$before" ] && [ -n "$after" ] && [ $((after - before)) -lt 25 ]; then
    echo "PASS: an idle scan sleeps until data comes ($((after - before)) empty reads in 5 s)"
else
    echo "FAIL: an idle scan sleeps until data comes (empty reads before '$before', after '$after')"; failed=1
fi
check "a second program cannot open the port" "cat:.*[Bb]usy"
check "control characters in a name become dots" "^le 07:08:09:0A:0B:0C rssi -70 a\.\[2$"
check "reset answered on the first try" "^reset: answered on try 1$"
check "inquiry finds the PC" "^bredr FE:CA:EF:BE:ED:FE class 0a010c$"
check "inquiry count" "^inquiry: 1 devices$"
check "inquiry goes through btd" "^inquiry: 2 s, through btd$"
if [ "$(grep -cE "^inquiry: 1 devices$" <<< "$log")" -ge 2 ]; then echo "PASS: bt scan --classic finds the PC too"; else echo "FAIL: bt scan --classic finds the PC too"; failed=1; fi
check "btd sets classic up next to TrouBLE" "classic: eir,ssp,class,page_scan; ACL buffers 1021x8, LE buffers 251x8"
check "raw command" "^00 ac 1f 00 c0 45 43$"
check "unknown command status" "^01$"
check "diag: pins" "^gpio 32: mode alt5"
check "diag: lpo clock read" "^lpo: enabled [01], busy [01], source [0-9]+"
check "diag: line status" "^  after: cts_line [01], rts [01], tx_fifo 0"
check "diag: reset answered with each flow setting" "^answered with flow: auto, auto-low, none$"
check "diag: baud sweep answered (QEMU ignores the divider)" "^baud sweep answered for core MHz: 250, 275, 300, 325, 350, 375, 400, 450, 500$"
check "bt up takes the firmware's clock, flow auto-low" "^uart: core clock [0-9]+ Hz set by firmware \(firmware (measures|reports) [0-9]+\), 115[0-9]{3} baud, flow auto-low$"
check "a clock set by hand stays" "^uart: core clock 400000000 Hz set by hand"
check "diag: core clock idle and under load" "^core clock under load: firmware reports [0-9]+, measures"
check "diag: reset at the driver's clock" "^reset at the driver's clock, flow auto-low: 04 0e 04 01 03 0c 00  <- Command Complete$"
check "the sweep gives the clock back to the firmware" "^firmware$"
# QEMU's core clock is 350 MHz: 115131 baud every time, also after the sweep,
# or the divider's rate for 921600 (930851) and 460800 (460526) after bt up.
if grep -E "^uart: core clock 350000000 Hz set by firmware" <<< "$log" | grep -qvE " (115131|930851|460526) baud,"; then
    echo "FAIL: the baud rate does not drift over the sweep"; failed=1
else
    echo "PASS: the baud rate does not drift over the sweep"
fi
if grep -q "^launch after 323 records$" "$hci_log"; then echo "PASS: fake saw the whole firmware"; else echo "FAIL: fake saw the whole firmware"; failed=1; fi
if grep -q "^baud 921600$" "$hci_log" && grep -q "^baud 921600 refused$" "$hci_log"; then echo "PASS: fake got 921600, once refused"; else echo "FAIL: fake got 921600, once refused"; failed=1; fi
if grep -q "^classic 0c24 040100$" "$hci_log" && grep -q "^classic 0c1a 02$" "$hci_log"; then echo "PASS: fake got the class of device and page scan"; else echo "FAIL: fake got the class of device and page scan"; failed=1; fi
if grep -q "^stray byte" "$hci_log"; then echo "FAIL: stray bytes on the UART"; failed=1; else echo "PASS: no stray bytes"; fi

# btd. The status lines after the marker $1, on one line, without lines that
# other programs log in between.
btd_status() { sed -n "/^$1\$/,/^starts/p" <<< "$log" | grep -E '^(chip|firmware|connected|starts) ' | tr '\n' ' '; }
starts() { btd_status "$1" | sed 's/.*starts //; s/ //g'; }
check "bt scan goes through btd" "^scan: LE for 2 s, through btd$"
check "bt says that another bt is scanning" "^bt: another bt is using btd$"
check "bt says that btd has the adapter" "^bt: .*another program is using the adapter\)$"
for d in D1 D2 D3; do
    if [[ "$(btd_status $d)" == "chip on firmware 344 connected 0 starts "* ]]; then
        echo "PASS: $d: btd's chip is on with its firmware"
    else
        echo "FAIL: $d: btd's chip is on with its firmware ($(btd_status $d))"; failed=1
    fi
done
if [ "$(starts D2)" = $(($(starts D1) + 1)) ]; then echo "PASS: btd starts a chip that was reset"; else echo "FAIL: btd starts a chip that was reset"; failed=1; fi
if [ "$(starts D3)" = $(($(starts D2) + 1)) ]; then echo "PASS: btd starts a chip that was reset during a scan"; else echo "FAIL: btd starts a chip that was reset during a scan"; failed=1; fi
check "a normal user cannot read the status" "^cat: /scheme/bt/status: Permission denied"
check "a normal user cannot use control" "'/scheme/bt/control': Permission denied"
check "a wrong request is refused" "^Invalid argument"
check "the scan to kill was running" "KILL 0$"
if sed -n '/^D4$/,/^D5$/p' <<< "$log" | grep -q "^scan: 0 devices"; then echo "PASS: a scan works after one that was killed"; else echo "FAIL: a scan works after one that was killed"; failed=1; fi
if [[ "$(btd_status D6)" == "chip off firmware 0 "* ]]; then echo "PASS: btd switches the chip off after a minute"; else echo "FAIL: btd switches the chip off after a minute ($(btd_status D6))"; failed=1; fi
exit $failed
