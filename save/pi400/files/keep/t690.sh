#!/usr/bin/env bash
# #690: build with 0020-0022 and the checks, regression set, the three check.ion, chaos signals.
cd $WORK/redox-rpi-pi400-wt/oom || exit 1
scripts/build-image.sh --experiment tcc --experiment sig-pipe --experiment sigcont-restart \
  --experiment waitpid-signal --experiment chaos > $WORK/redox-rpi-pi400/keep/b690b.log 2>&1 || { echo build failed; tail -5 $WORK/redox-rpi-pi400/keep/b690b.log; exit 1; }
tail -1 $WORK/redox-rpi-pi400/keep/b690b.log
scripts/regression-qemu.sh 2>&1 | grep -E "^(PASS|FAIL)|pass, |regression set"
CR=$'\r'
scripts/qemu-raspi3b.sh --test --timeout 1500 --run "sleep 20" \
  --run "${CR} ion /usr/share/sigcont-restart/check.ion" \
  --run "${CR} ion /usr/share/waitpid-signal/check.ion" \
  --run "${CR} chaos --kind signals --rounds 20 --round-seed 0xd052b2d8d46e7181" \
  --run "${CR} chaos --kind signals --rounds 20 --seed 1" > /dev/null 2>&1
echo "qemu rc=$?"
tr -d '\r' < images/qemu-test.log | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g' | grep -a -E "SIGCONT-REPRO|WPSIG|chaos: done|FAIL|signals|PANIC|panic" | grep -v "^root" | tail -30
