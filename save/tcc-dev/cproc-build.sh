#!/usr/bin/env bash
# #327: netboot image with tcc and cproc-qbe.
set -euo pipefail
source ~/.cargo/env
cd ~/redox-rpi-tcc
date -u +%T
scripts/build-image.sh --experiment timesync --experiment tcc --experiment cproc-qbe --no-test-experiments > logs/cproc-netboot.log 2>&1
tail -1 logs/cproc-netboot.log
id=$(grep "^build_id" "$(readlink -f build/manifests/netboot-latest.toml)" | cut -d\" -f2)
cp "$(readlink -f build/manifests/netboot-latest.toml)" keep/cproc-netboot-$id.toml
cp upstream/redox/build/aarch64/minimal/harddrive.img keep/cproc-netboot-$id.img
grep -E "Install size" logs/cproc-netboot.log | tail -1
date -u +%T; echo CPROC-BUILD-DONE
