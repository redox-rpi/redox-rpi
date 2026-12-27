#!/usr/bin/env bash
# Host test for scripts/update-stable-pi400.sh (#1363): the nightly must tell
# "the Pi 400 booted a different image" — a card in its slot netboots its own
# path, so U-Boot loads pi400-home/<ver>/ instead of /srv/tftp/pi400 — from a
# real failure of the staged build, so it skips instead of opening
# "Nightly: main fails on the Pi 400". Runs the script's own detection
# (booted_other_image) through its --selftest hook; no serial console, TFTP or
# network.
#
#   scripts/test-pi400-foreign-image.sh
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
out="$("$ROOT/scripts/update-stable-pi400.sh" --selftest 2>&1)" && rc=0 || rc=$?
echo "$out"
if [ "$rc" != 0 ] || grep -q '^FAIL ' <<< "$out" || ! grep -q '^ALL PASS$' <<< "$out"; then
    echo "test-pi400-foreign-image: FAIL"
    exit 1
fi
echo "test-pi400-foreign-image: PASS"
