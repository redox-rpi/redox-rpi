#!/usr/bin/env bash
# #1089 test: images without and with /etc/keymap, then test-keymap.sh in four modes.
set -u
cd ~/redox-rpi-rel
exec >> logs/k1089.log 2>&1
echo "start $(date -u +%T)"
git fetch -q origin keymap-etc-1089 && git checkout -q --detach FETCH_HEAD || exit 1
git log --oneline -1
mkdir -p keep/k1089
scripts/build-image.sh --release v0.10.0-rc1 --keymap de >/dev/null 2>&1; echo "release+keymap exit $? (want 1)"
scripts/build-image.sh > logs/k1089-us.log 2>&1 || { echo "us build failed"; exit 1; }
cp upstream/redox/build/aarch64/minimal/harddrive.img keep/k1089/us.img
echo "us image done $(date -u +%T)"
scripts/build-image.sh --keymap de > logs/k1089-de.log 2>&1 || { echo "de build failed"; exit 1; }
cp upstream/redox/build/aarch64/minimal/harddrive.img keep/k1089/de.img
grep keymap build/manifests/netboot-latest.toml
echo "de image done $(date -u +%T)"
for m in "--us us" "--etc de" "--override de" "cmdline us"; do
  set -- $m
  opt=$1; [ "$opt" = cmdline ] && opt=
  echo "== test-keymap.sh $opt keep/k1089/$2.img"
  scripts/test-keymap.sh $opt keep/k1089/$2.img | grep -E "PASS|FAIL"
  echo "exit ${PIPESTATUS[0]}"
done
echo "end $(date -u +%T)"
