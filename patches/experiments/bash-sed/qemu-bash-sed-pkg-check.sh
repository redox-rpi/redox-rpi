#!/usr/bin/env bash
# QEMU check for sh-hint and the packages bash and sed (#1231), on a card
# that has sh-hint but neither bash nor sed, the way a user meets them:
#
# 1. typed `sed` and `bash` print the hint: ion's COMMAND_NOT_FOUND from
#    sh-hint's /etc/xdg/ion/initrc, called for sed, bash and another name.
#    (qemu-raspi3b.sh sends all --run commands as one line, and ion drops
#    the rest of a line after a command it cannot find, so the handler is
#    called directly; ion itself calls it for a typed command);
# 2. wcurl, a `#!/bin/sh` script, prints the hint from /usr/bin/sh, exit 127;
# 3. installs bash and sed: /usr/bin/sh stays sh-hint's and runs bash as
#    sh (argv[0], POSIX mode), a
#    `#!/bin/sh` script with sed runs, and wcurl downloads from the host;
# 4. clear, reset and usr/lib/charset.alias are still the card's files, from
#    coreutils and diffutils, and pkg lists no file with two owners (#1618:
#    bash-sed's ncursesw and sed leave them out);
# 5. removes bash, readline, ncursesw, terminfo and sed: the hint is back;
#    installs bash and sed again and checks 3 and 4 once more (the
#    reinstall item of Test 1157);
# 6. removes bash alone: the hint is back, typed `bash` too.
#
# The card: an image built with --pkg-only bash-sed (and pkg-hold, pkg-repo);
# the repository: scripts/publish-pkg-repo.sh --flat --out <dir> --image
# <card> and --closure bash --closure sed from the same build. The card is
# copied, the original stays as it is.
#
# Usage: qemu-bash-sed-pkg-check.sh <card> <repo>
#
# On a Pi (pi-tests), the same steps and checks without QEMU:
#   STEPS_ONLY=<dir> REPO_URL=<flat repo URL> HOLD_HOST=<repo host> \
#     qemu-bash-sed-pkg-check.sh
#     writes steps.ion, t.sh and hello.txt to <dir>, which must be served at
#     <REPO_URL>/test/ (the steps fetch t.sh and hello.txt from there);
#   LOG_ONLY=<serial log> qemu-bash-sed-pkg-check.sh
#     checks the serial log of `ion steps.ion` run on the Pi.
# PKG_PORT (default 18177) and the next port serve the repository and the
# steps on 127.0.0.1. Prints PASS or FAIL per step; exit status 0 when every
# step passes.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
port="${PKG_PORT:-18177}"
work="$(mktemp -d)"
mkdir "$work/www"
trap 'rm -rf "$work"' EXIT
if [ -n "${STEPS_ONLY:-}" ]; then
    repo_url="${REPO_URL:?flat repository URL}"; hold_host="${HOLD_HOST:?repository host}"
    web="$repo_url/test"
elif [ -z "${LOG_ONLY:-}" ]; then
    repo_url="http://10.0.2.2:$port"; hold_host=10.0.2.2
    web="http://10.0.2.2:$((port + 1))"
else
    repo_url=unused; hold_host=unused; web=unused   # LOG_ONLY: the steps are not used
fi

printf '#!/bin/sh\nx=foo999\necho "$x" | sed -e s/foo/bar/\n' > "$work/www/t.sh"
echo "fetched-by-wcurl" > "$work/www/hello.txt"

# The steps are an ion script the card fetches: as one long command line ion
# drops everything after a command that fails to start.
steps="$work/www/steps.ion"
: > "$steps"
step() { printf '%s\n' "$1" >> "$steps"; }
# One retry: a failed download (Test 1339 run 1: "Transport endpoint is not
# connected" after "Fetch complete.") would fail every later step.
pkg_step() { step "pkg --yes $2 &> /tmp/p.txt || pkg --yes $2 &>> /tmp/p.txt; echo $1-STATUS \$?; cat /tmp/p.txt; echo $1-END"; }
files() { step "echo $1-FILES; ls -l /usr/bin/clear /usr/bin/reset /usr/lib/charset.alias; echo $1-FILES-END"; }
wcurl_run() { step "rm -f /tmp/hello.txt; cd /tmp; wcurl $web/hello.txt &> /tmp/w.txt; echo $1-WCURL-STATUS \$?; cd /; echo $1-WCURL-OUT; cat /tmp/w.txt; echo $1-WCURL-OUT-END; echo $1-WCURL \$(cat /tmp/hello.txt)"; }
# sh-hint's /usr/bin/sh: the same bytes all along.
own_sh() { step "echo $1-SH-OWN \$(cksum /usr/bin/sh | cut -d ' ' -f 1,2)"; }
use() {
    own_sh "$1"
    step "echo $1-BASH \$(bash --version | head -n 1)"
    step "echo $1-SED \$(sed --version | head -n 1)"
    step "curl -s -o /tmp/t.sh $web/t.sh; chmod +x /tmp/t.sh; echo $1-SCRIPT \$(/tmp/t.sh)"
    # bash started as argv[0] sh (#1595 fixed by #1601): its name and POSIX mode.
    step "echo $1-ARGV0 \$(sh -c 'echo \$0')"
    step "echo $1-POSIX \$(sh -c 'set -o' | grep -w posix)"
    wcurl_run "$1"
}
step "echo \"flat $repo_url\" > /etc/pkg.d/40_redox-rpi"
# The hold list names our repository by its host.
step "for p in [base base-initfs bootloader kernel relibc pkgutils]; echo \"\$p $hold_host\" >> /tmp/hold; end"
step "cp /tmp/hold /etc/pkg/hold"
typed() { step "echo $1; ion -c 'source /etc/xdg/ion/initrc; COMMAND_NOT_FOUND $2'; echo $1-END"; }
typed TYPED-1 sed; typed TYPED-B bash; typed TYPED-X nosuchprogram
step "echo BEFORE \$(ls /usr/bin | grep -c -x -e bash -e sed)"
own_sh H0; wcurl_run H0
files F0
pkg_step INSTALL "install bash sed"
files F1; use U1
pkg_step REMOVE "remove bash readline ncursesw terminfo sed"
step "echo REMOVED \$(ls /usr/bin | grep -c -x -e bash -e sed)"
own_sh H1; wcurl_run H1
pkg_step AGAIN "install bash sed"
files F2; use U2
pkg_step BASHGONE "remove bash"
own_sh H2; wcurl_run H2
typed TYPED-2 bash
step "echo STEPS-END"

if [ -n "${STEPS_ONLY:-}" ]; then
    mkdir -p "$STEPS_ONLY" && cp "$work/www/"* "$STEPS_ONLY/" && ls -l "$STEPS_ONLY"
    exit 0
fi
if [ -n "${LOG_ONLY:-}" ]; then
    log="$LOG_ONLY"; status=0
else
card="${1:?card image}"
repo="$(cd "${2:?repo dir}" && pwd)"
[ -f "$repo/repo.toml" ] && [ -f "$repo/id_ed25519.pub.toml" ] || { echo "$repo is not a flat repository" >&2; exit 2; }
copy="$work/card.img"
cp "$card" "$copy"
log="$ROOT/images/qemu-test.log"
rm -f "$log"
python3 -m http.server "$port" --bind 127.0.0.1 --directory "$repo" > "$work/http1.log" 2>&1 &
http1=$!
python3 -m http.server "$((port + 1))" --bind 127.0.0.1 --directory "$work/www" > "$work/http2.log" 2>&1 &
http2=$!
trap 'kill $http1 $http2 2>/dev/null; rm -rf "$work"' EXIT
"$ROOT/scripts/qemu-raspi3b.sh" --image "$copy" --usb-net --timeout "${QEMU_TIMEOUT:-1800}" --run "sleep 30" \
    --run "curl -s -o /tmp/steps.ion http://10.0.2.2:$((port + 1))/steps.ion" --run "ion /tmp/steps.ion" > "$work/qemu.out" 2>&1
status=$?
fi

out="$(tr -d '\r' < "$log" | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g; s/\x1b\][^\a]*\a//g')"
fail=0
check() { if grep -qaE "$2" <<< "$out"; then echo "PASS $1"; else echo "FAIL $1"; fail=1; fi; }
block() { sed -n "/^$1\$/,/^$1-END\$/p" <<< "$out"; }
has() { if block "$1" | grep -qaE "$3"; then echo "PASS $2"; else echo "FAIL $2"; fail=1; fi; }
hint="Install it with: pkg install bash sed"
[ $status -eq 0 ] || { echo "FAIL QEMU run ($status)"; fail=1; }
has TYPED-1 "typed sed says how to install it" "^sed is not installed. $hint"
has TYPED-B "typed bash says how to install it" "^bash is not installed. $hint"
has TYPED-2 "typed bash after pkg remove bash says it again" "^bash is not installed. $hint"
has TYPED-X "another unknown name keeps ion's message" "^ion: command not found: nosuchprogram"
check "the card has neither bash nor sed" "^BEFORE 0$"
sh0="$(grep -a "^H0-SH-OWN " <<< "$out" | head -n 1 | cut -d ' ' -f 2-)"
[[ "$sh0" =~ ^[0-9]+\ [0-9]+$ ]] || { echo "FAIL no checksum of /usr/bin/sh: $sh0"; fail=1; }
for h in H0 H1 H2; do
    check "/usr/bin/sh is sh-hint's ($h)" "^$h-SH-OWN $sh0$"
    check "wcurl (#!/bin/sh) exits 127 without bash ($h)" "^$h-WCURL-STATUS 127$"
    has "$h-WCURL-OUT" "wcurl names the script and the install ($h)" "cannot run .*wcurl.*|$hint"
done
for r in INSTALL AGAIN BASHGONE; do
    check "pkg $r" "^$r-STATUS 0$"
done
check "pkg remove bash ... sed" "^REMOVED 0$"
for u in U1 U2; do
    check "/usr/bin/sh is still sh-hint's ($u)" "^$u-SH-OWN $sh0$"
    check "bash answers ($u)" "^$u-BASH GNU bash"
    check "sed answers ($u)" "^$u-SED .*sed"
    check "a #!/bin/sh script with sed runs ($u)" "^$u-SCRIPT bar999$"
    check "bash runs as sh ($u)" "^$u-ARGV0 sh$"
    check "bash is in POSIX mode as sh ($u)" "^$u-POSIX posix[[:space:]]+on$"
    check "wcurl downloads ($u)" "^$u-WCURL fetched-by-wcurl$"
done
for r in INSTALL AGAIN; do
    block "$r" | grep -aq "usr/bin/sh" && { echo "FAIL pkg names /usr/bin/sh as a conflict ($r)"; fail=1; }
done
# Each file has one owner (#1618): pkgutils since #1596 lists a file two
# packages own as "Some transactions are ignored ... (modified locally)", on
# install and on remove.
if grep -aqE "transactions are ignored|modified locally" <<< "$out"; then
    echo "FAIL pkg ignores files two packages own"; grep -aE -- "-> .*modified locally" <<< "$out" | sort -u; fail=1
else
    echo "PASS no file with two owners (every pkg step)"
fi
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
grep -aE "ignored|modified locally|already exists|conflict" <<< "$out" | sort | uniq -c | head -12
panics="$(grep -acE "panicked|RELIBC PANIC" <<< "$out")"
[ "$panics" = 0 ] && echo "PASS no panics" || { echo "FAIL $panics panics"; fail=1; }
exit $fail
