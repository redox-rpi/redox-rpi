set -e
cd $WORK/dead-1212/m
python3 - <<'EOF'
p = "tools/kerncheck/src/main.rs"
s = open(p).read()
old = """//!   starts after it ended. The first `poll()` waited into its timeout, the
//!   second failed with ENODEV. Expected: both return 1 with POLLHUP or
//!   POLLERR, the first within 2.5 s of its start, the second within 1 s.
"""
new = """//!   starts after it ended. The first `poll()` waited into its timeout (the
//!   second already gets POLLHUP with kernel 0105). Expected: both return 1
//!   with POLLHUP or POLLERR, the first within 2.5 s of its start, the second
//!   within 1 s.
"""
assert s.count(old) == 1
s = s.replace(old, new)
open(p, "w").write(s)
print("ok")
EOF
cd ../../eintr-1728/m
for f in tools/kerncheck/src/main.rs scripts/regression-set.py patches/experiments/kerncheck/README.md; do cp ../../dead-1212/m/$f $f; done
cp ../../dead-1212/m/patches/kernel/0106-*.patch patches/kernel/
git status --short
. $HOME/.cargo/env
nice -n 10 timeout 5400 scripts/build-image.sh --no-store --allow-dirty > ../build-1222b.log 2>&1 && echo build=0 || echo build=$?
grep -n "^error" -A12 ../build-1222b.log | head -40
cp upstream/redox/build/aarch64/minimal/harddrive.img ../img/poll-0106.img
C="kerncheck scheme-dead-poll; echo rc=\$?"
DEVSH_PORT=15923 SSH_PORT=15922 timeout 900 scripts/qemu-run.sh --image ../img/poll-0106.img "$C" "$C" "$C" "$C" "$C" "kerncheck scheme-dead; echo rc=\$?" 2>&1 | grep -a "kerncheck scheme-dead\|^ *rc=" | grep -v echo
