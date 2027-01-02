#!/bin/bash
cd ~/redox-rpi-rel || exit 1
RUN='sleep 20; echo http://10.0.2.2:8080/pkg-test/wasm-20261223 > /etc/pkg.d/10_wasm; pkg --yes install wasmtime wasibench wasits; echo PKG $?; df /; wasmtime --version; echo WT-START $(date +%s); wasibench runall /usr/share/wasi-ts/list-wasmtime.txt; echo WT-STOP $(date +%s)'
DEVSH_PORT=14323 SSH_PORT=14222 nice -n 10 scripts/qemu-raspi3b.sh --usb-net --image ~/rpi-project/release/ut/image3.img --timeout 5400 --run "$RUN" > ~/rpi-project/release/ut/wasi.qemu.out 2>&1
cp images/qemu-test.log ~/rpi-project/release/ut/wasi.log
tr -d "\r" < images/qemu-test.log | grep -a "^PKG\|^WT-\|^WTS-END\|^wasmtime \|^WTS " | tail -90
