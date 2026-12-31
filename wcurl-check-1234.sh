#!/usr/bin/env bash
# Build the default network-boot image at the merged bash-sed-1231 head and
# check in QEMU that a #!/bin/sh script, sed, and wcurl run (#1234/#1231).
set -uo pipefail
cd ~/rpi-project/quality/redox-rpi
: > WCURL-1234.status
say() { echo "$*" | tee -a WCURL-1234.status; }

git fetch origin bash-sed-1231 -q || { say "FETCH FAILED"; exit 1; }
git checkout -f bash-sed-1231 -q 2>/dev/null || git checkout -f -b bash-sed-1231 origin/bash-sed-1231 -q
git reset --hard origin/bash-sed-1231 -q
say "head: $(git log --oneline -1)"

say "=== build netboot (log wcurl-1234-build.log) ==="
if scripts/build-image.sh > wcurl-1234-build.log 2>&1; then
  say "build exit=0"
else
  say "build FAILED exit=$?"; tail -15 wcurl-1234-build.log | sed "s/^/  /" >> WCURL-1234.status; exit 1
fi
grep -E "^build v" wcurl-1234-build.log | tail -1 | sed "s/^/build_id: /" >> WCURL-1234.status

say "=== QEMU wcurl check (log wcurl-1234-qemu.log) ==="
scripts/qemu-raspi3b.sh --data --timeout 1200 \
  --run "ls -l /usr/bin/sh /usr/bin/bash /usr/bin/sed /usr/bin/wcurl; echo LS \$?" \
  --run "bash --version; echo BASHV \$?" \
  --run "sed --version; echo SEDV \$?" \
  --run "bash -c 'printf \"#!/bin/sh\nsed -e s/foo/bar/ <<E\nfoo999\nE\n\" > /tmp/t.sh'; chmod +x /tmp/t.sh; echo MK \$?" \
  --run "/tmp/t.sh; echo SHSCRIPT \$?" \
  --run "head -1 /usr/bin/wcurl; echo WCHEAD \$?" \
  --run "wcurl --help ^>/dev/null; echo WCURLHELP \$?" \
  --run "wcurl -o /tmp/e.html http://example.com; echo WCURLNET \$?" \
  --run "ls -l /tmp/e.html; echo GOT \$?" \
  > wcurl-1234-qemu.log 2>&1
say "qemu run exit=$?"
echo "WCURL-1234 DONE" | tee -a WCURL-1234.status
