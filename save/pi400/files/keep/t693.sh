#!/usr/bin/env bash
# #693: build with 0122/0123 (+ fatfsd for the #117 test), regression set, #117 test, backtrace check.
cd $WORK/redox-rpi-pi400-wt/oom || exit 1
scripts/build-image.sh --experiment redox-fatfs2 > $WORK/redox-rpi-pi400/keep/b693.log 2>&1 || { echo build failed; tail -5 $WORK/redox-rpi-pi400/keep/b693.log; exit 1; }
tail -1 $WORK/redox-rpi-pi400/keep/b693.log
scripts/regression-qemu.sh 2>&1 | grep -E "^(PASS|FAIL)|pass, |regression set"
echo "== #117"; scripts/test-scheme-reregister.sh 2>&1 | tail -8
echo "== #291"
CR=$'\r'
scripts/qemu-raspi3b.sh --usb-net --test --timeout 900 --run "sleep 20" \
  --run "${CR} env | grep -c RUST_BACKTRACE" \
  --run "${CR} ping -c 1 no.such.name" \
  --run "${CR} env RUST_BACKTRACE=1 ping -c 1 no.such.name" > /dev/null 2>&1
echo "qemu rc=$?"
L=$(tr -d '\r' < images/qemu-test.log | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g')
echo "Stack backtrace lines: $(grep -ac "Stack backtrace" <<< "$L")"
grep -a -E "^[0-9]+$|^Error:|Stack backtrace|PANIC|panic" <<< "$L" | tail -8
