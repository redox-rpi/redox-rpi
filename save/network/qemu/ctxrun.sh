#!/bin/bash
# #92: pkg loop with a 1970 clock, sampling dwc2d/netstack CPU time every second.
cd ~/redox-rpi-zrtl
SAMPLER='ion -c "while true; echo CTX \$(date +%s); grep dwc2d /scheme/sys/context; grep netstack /scheme/sys/context; sleep 5; end" > /tmp/ctx.log &'
DEVSH_PORT=12391 scripts/with-build-lock.sh scripts/qemu-raspi3b.sh --image keep/t92q5-v0.4.0-dev-349-g1bf74324+x814f.img --usb-net --timeout 2400 \
  --run "sleep 20; cat /scheme/sys/context; grep dwc2d /scheme/sys/context; grep netstack /scheme/sys/context" \
  --run "$SAMPLER" \
  --run "for i in 1..60; echo ROUND \$i; pkg install --yes vim; ping -c 1 10.0.2.2; end" \
  --run "cat /tmp/ctx.log" > logs/t92-ctx-qemu.log 2>&1
echo qemu=$?
perl -pe 's/\e\][^\a]*\a//g; s/\e\[[0-9;?]*[a-zA-Z]//g; s/\r/\n/g' images/qemu-test.log > logs/t92-ctx-clean.log
grep -a -n "stuck in\|back after\|ROUND 59" logs/t92-ctx-clean.log | head
grep -a -c "^CTX" logs/t92-ctx-clean.log
