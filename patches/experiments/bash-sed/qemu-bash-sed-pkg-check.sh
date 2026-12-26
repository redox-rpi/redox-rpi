#!/usr/bin/env bash
# QEMU check for the packages bash and sed (#1231), on a card without them,
# the way a user gets them:
#
# 1. installs bash and sed from the repository: /usr/bin/sh is bash;
# 2. runs a `#!/bin/sh` script with sed, and wcurl (itself a `#!/bin/sh`
#    script) downloads a file from the host;
# 3. clear, reset (ncursesw has them too) and usr/lib/charset.alias (sed has
#    it too) are still the card's files, from coreutils and diffutils;
# 4. removes bash, readline, ncursesw, terminfo and sed, installs bash and
#    sed again and checks 1 to 3 once more (the reinstall item of Test 1157).
#
# The card: an image built with --pkg-only bash-sed (and pkg-hold, pkg-repo);
# the repository: scripts/publish-pkg-repo.sh --flat --out <dir> --image
# <card> and --closure bash --closure sed from the same build. The card is
# copied, the original stays as it is.
#
# Usage: qemu-bash-sed-pkg-check.sh <card> <repo>
# PKG_PORT (default 18177) and the next port serve the repository and the
# steps on 127.0.0.1. Prints PASS or FAIL per step; exit status 0 when every
# step passes.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
card="${1:?card image}"
repo="$(cd "${2:?repo dir}" && pwd)"
port="${PKG_PORT:-18177}"
[ -f "$repo/repo.toml" ] && [ -f "$repo/id_ed25519.pub.toml" ] || { echo "$repo is not a flat repository" >&2; exit 2; }
work="$(mktemp -d)"
mkdir "$work/www"
copy="$work/card.img"
cp "$card" "$copy"
log="$ROOT/images/qemu-test.log"
rm -f "$log"
python3 -m http.server "$port" --bind 127.0.0.1 --directory "$repo" > "$work/http1.log" 2>&1 &
http1=$!
python3 -m http.server "$((port + 1))" --bind 127.0.0.1 --directory "$work/www" > "$work/http2.log" 2>&1 &
http2=$!
trap 'kill $http1 $http2 2>/dev/null; rm -rf "$work"' EXIT

printf '#!/bin/sh\nx=foo999\necho "$x" | sed -e s/foo/bar/\n' > "$work/www/t.sh"
echo "fetched-by-wcurl" > "$work/www/hello.txt"
web="http://10.0.2.2:$((port + 1))"

# The steps are an ion script the card fetches: as one long command line ion
# drops everything after a command that fails to start.
steps="$work/www/steps.ion"
: > "$steps"
step() { printf '%s\n' "$1" >> "$steps"; }
pkg_step() { step "pkg --yes $2 &> /tmp/p.txt; echo $1-STATUS \$?; cat /tmp/p.txt; echo $1-END"; }
files() { step "echo $1-FILES; ls -l /usr/bin/clear /usr/bin/reset /usr/lib/charset.alias; echo $1-FILES-END"; }
use() {
    step "echo $1-SH \$(readlink /usr/bin/sh)"
    step "echo $1-BASH \$(bash --version | head -n 1)"
    step "echo $1-SED \$(sed --version | head -n 1)"
    step "curl -s -o /tmp/t.sh $web/t.sh; chmod +x /tmp/t.sh; echo $1-SCRIPT \$(/tmp/t.sh)"
    step "rm -f /tmp/hello.txt; cd /tmp; wcurl $web/hello.txt &> /tmp/w.txt; echo $1-WCURL-STATUS \$?; cd /; cat /tmp/w.txt; echo $1-WCURL \$(cat /tmp/hello.txt)"
}
step "echo \"flat http://10.0.2.2:$port\" > /etc/pkg.d/40_redox-rpi"
# The hold list names our repository by its host: the test's is 10.0.2.2.
step "for p in [base base-initfs bootloader kernel relibc pkgutils]; echo \"\$p 10.0.2.2\" >> /tmp/hold; end"
step "cp /tmp/hold /etc/pkg/hold"
step "echo BEFORE \$(ls /usr/bin | grep -c -x -e bash -e sed -e sh)"
files F0
pkg_step INSTALL "install bash sed"
files F1; use U1
pkg_step REMOVE "remove bash readline ncursesw terminfo sed"
step "echo REMOVED \$(ls /usr/bin | grep -c -x -e bash -e sed -e sh)"
pkg_step AGAIN "install bash sed"
files F2; use U2
step "echo STEPS-END"

"$ROOT/scripts/qemu-raspi3b.sh" --image "$copy" --usb-net --timeout "${QEMU_TIMEOUT:-1800}" --run "sleep 30" \
    --run "curl -s -o /tmp/steps.ion http://10.0.2.2:$((port + 1))/steps.ion" --run "ion /tmp/steps.ion" > "$work/qemu.out" 2>&1
status=$?

out="$(tr -d '\r' < "$log" | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g; s/\x1b\][^\a]*\a//g')"
fail=0
check() { if grep -qaE "$2" <<< "$out"; then echo "PASS $1"; else echo "FAIL $1"; fail=1; fi; }
block() { sed -n "/^$1\$/,/^$1-END\$/p" <<< "$out"; }
[ $status -eq 0 ] || { echo "FAIL QEMU run ($status)"; fail=1; }
check "the card has neither bash nor sed nor sh" "^BEFORE 0$"
for r in INSTALL AGAIN; do
    check "pkg install bash sed ($r)" "^$r-STATUS 0$"
    block "$r" | grep -aqiE "^error|failed|not found" && { echo "FAIL pkg reported an error ($r)"; fail=1; }
done
check "pkg remove bash ... sed" "^REMOVED 0$"
for u in U1 U2; do
    check "/usr/bin/sh is bash ($u)" "^$u-SH (/usr/bin/)?bash$"
    check "bash answers ($u)" "^$u-BASH GNU bash"
    check "sed answers ($u)" "^$u-SED .*sed"
    check "a #!/bin/sh script with sed runs ($u)" "^$u-SCRIPT bar999$"
    check "wcurl downloads ($u)" "^$u-WCURL fetched-by-wcurl$"
done
# clear, reset and charset.alias: the same size and time as before.
f0="$(block F0-FILES | grep -a "^-" | awk '{print $5, $6, $7, $8, $NF}')"
for f in F1 F2; do
    now="$(block $f-FILES | grep -a "^-" | awk '{print $5, $6, $7, $8, $NF}')"
    if [ -n "$f0" ] && [ "$(wc -l <<< "$f0")" = 3 ] && [ "$now" = "$f0" ]; then
        echo "PASS clear, reset and charset.alias are still the card's ($f)"
    else
        echo "FAIL clear, reset and charset.alias changed ($f)"; echo "$f0"; echo "--"; echo "$now"; fail=1
    fi
done
grep -aE "^(INSTALL|AGAIN)-STATUS|ignored|modified locally" <<< "$out" | head -12
panics="$(grep -acE "panicked|RELIBC PANIC" <<< "$out")"
[ "$panics" = 0 ] && echo "PASS no panics" || { echo "FAIL $panics panics"; fail=1; }
exit $fail
