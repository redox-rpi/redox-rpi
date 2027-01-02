#!/usr/bin/env bash
# Host test for the nightly's folder settings (scripts/lab-env.sh) and for
# scripts/update-stable.sh on a host without the Pi's serial console (#1805).
# A throwaway home, a stub build and a stub curl: no network, no Pi.
#
#   scripts/test-nightly-settings.sh

set -uo pipefail
SRC="$(cd "$(dirname "$0")" && pwd)"
T="$(mktemp -d)"
trap 'rm -rf "$T"' EXIT
fails=0
check() { # text command...
    local text=$1; shift
    if "$@"; then echo "PASS $text"; else echo "FAIL $text"; fails=$((fails + 1)); fi
}
has() { grep -qF -- "$1" "$T/out"; }
hasnt() { ! has "$1"; }

# A clean environment: nothing of the caller's lab.env or settings.
clean() { env -i PATH="$T/bin:$PATH" HOME="$T/home" "$@"; }
value() { clean "${@:2}" bash -c '. "$1"; echo "${!2}"' _ "$SRC/lab-env.sh" "$1"; }
mkdir -p "$T/home/.config/redox-rpi" "$T/bin"
lab="$T/home/.config/redox-rpi/lab.env"

# --- folders ---
check "default log folder" [ "$(value REDOX_LAB_LOGS)" = "$T/home/redox/test/logs" ]
check "default toolchain cache" [ "$(value REDOX_TOOLCHAIN_CACHE)" = "$T/home/redox/cache/toolchain" ]
check "default nightly folder" [ "$(value REDOX_NIGHTLY_DIR)" = "$T/home/redox/build/nightly" ]
mkdir -p "$T/home/redox-rpi/logs" "$T/home/rpi-project/toolchain-cache"
check "the earlier host keeps its log folder" [ "$(value REDOX_LAB_LOGS)" = "$T/home/redox-rpi/logs" ]
check "the earlier host keeps its toolchain cache" \
    [ "$(value REDOX_TOOLCHAIN_CACHE)" = "$T/home/rpi-project/toolchain-cache" ]
echo "REDOX_LAB_LOGS=/from/lab.env" > "$lab"
check "lab.env goes before both defaults" [ "$(value REDOX_LAB_LOGS)" = /from/lab.env ]
check "the environment goes before lab.env" [ "$(value REDOX_LAB_LOGS REDOX_LAB_LOGS=/from/env)" = /from/env ]
check "Python scripts read the same value" \
    [ "$(cd "$SRC" && clean python3 -B -c 'from lab_env import lab_value; print(lab_value("REDOX_LAB_LOGS"), lab_value("REDOX_PI"))')" = "/from/lab.env " ]
rm -rf "$T/home/redox-rpi" "$T/home/rpi-project" "$lab"

# --- update-stable.sh ---
# The nightly's clone with the real scripts of this step and a stub build.
g() { git -C "$1" -c user.name=t -c user.email=t@example.com "${@:2}"; }
mkdir -p "$T/origin/scripts" "$T/origin/config" "$T/origin/patches" "$T/home/redox/build/nightly"
cp "$SRC"/{update-stable.sh,lab-env.sh,pi-tests-queue.sh,pi-board-busy.py} "$T/origin/scripts/"
echo "--keymap de" > "$T/origin/config/stable-image.conf"
printf '/build/\n/upstream/\n' > "$T/origin/.gitignore"
cat > "$T/origin/scripts/build-image.sh" <<'STUB'
#!/usr/bin/env bash
[ ! -e "$HOME/build-fails" ] || { echo "error: does not compile"; exit 1; }
if [ -e "$HOME/net-fails" ]; then
    line="$(head -n 1 "$HOME/net-fails")"; sed -i 1d "$HOME/net-fails"
    [ -z "$line" ] || { echo "$line"; exit 1; }
fi
mkdir -p build/manifests upstream/redox/build/aarch64/minimal
echo image > upstream/redox/build/aarch64/minimal/harddrive.img
echo 'build_id = "v0-stub"' > build/manifests/netboot-latest.toml
STUB
echo 'echo stage >> "$HOME/touched"' > "$T/origin/scripts/netboot.sh"
chmod +x "$T/origin/scripts/"*
g "$T/origin" init -q -b main && g "$T/origin" add . && g "$T/origin" commit -q -m one && g "$T/origin" tag v0.0.0
git clone -q "$T/origin" "$T/home/redox/build/nightly/redox-rpi"
# The test queue: a row that has the Pi 3B+, so a run that wants the Pi stops there.
mkdir "$T/queue"
printf '| N | Test | Who | Build | Needs | Status |\n|---|---|---|---|---|---|\n| 7 | x | y | z | Pi 3B+ | **on the Pi** %s |\n' \
    "$(date -u '+%Y-%m-%d %H:%M UTC')" > "$T/queue/queue.md"
g "$T/queue" init -q -b main && g "$T/queue" add . && g "$T/queue" commit -q -m q
git clone -q "$T/queue" "$T/home/redox/build/nightly/pi-tests"
# Every GitHub call and every push would go through curl or this token.
printf '#!/bin/sh\necho "$@" >> "$HOME/curl-calls"\necho "[]"\n' > "$T/bin/curl"
chmod +x "$T/bin/curl"
echo token > "$T/home/.config/redox-rpi/github-token"

night() { # environment... -- arguments...
    local env=()
    while [ "$1" != -- ]; do env+=("$1"); shift; done
    shift
    clean REDOX_TFTP_DIR="$T/tftp" ${env[@]+"${env[@]}"} \
        bash "$T/home/redox/build/nightly/redox-rpi/scripts/update-stable.sh" "$@" > "$T/out" 2>&1
    rc=$?
}
untouched() { [ ! -e "$T/home/touched" ] && [ ! -e "$T/home/curl-calls" ] && [ ! -e "$T/tftp" ]; }
console=(REDOX_BUILD_SERVER=192.0.2.1 REDOX_PI=192.0.2.2)

night --
check "no lab.env: exit 0" [ "$rc" = 0 ]
check "no lab.env: says what is missing" has "REDOX_PI or REDOX_PI_SERIAL is not set"
check "no lab.env: says the build was not tested" has "v0-stub builds, but was NOT tested on the Pi"
check "no lab.env: nothing staged, no issue" untouched

night "${console[@]}" REDOX_PI_SERIAL=/dev/serial/none --
check "no console: exit 0 and a clear line" has "NOT tested on the Pi: no serial console at /dev/serial/none"
check "no console: nothing staged, no issue" untouched

# /dev/null is a character device, as a console is.
night "${console[@]}" REDOX_PI_SERIAL=/dev/null --
check "console but no serial log: a clear line" has "no serial log at $T/home/redox/test/logs/serial.log"

mkdir -p "$T/home/redox/test/logs" && : > "$T/home/redox/test/logs/serial.log"
night "${console[@]}" REDOX_PI_SERIAL=/dev/null --
check "console and log: the run wants the Pi" has "a test is on the Pi"
check "console and log: not a run without the Pi" hasnt "NOT tested"

night "${console[@]}" REDOX_PI_SERIAL=/dev/null -- --no-pi
check "--no-pi: builds although the Pi is there and taken" has "NOT tested on the Pi: --no-pi"
check "--no-pi: nothing staged, no issue" untouched

: > "$T/home/build-fails"
night -- --no-pi
check "--no-pi: a build that fails is exit 1" [ "$rc" = 1 ]
check "--no-pi: a build that fails opens no Pi issue" untouched

rm "$T/home/build-fails"
# As the cookbook fails after a lost connection, once more with another text.
printf '%s\n' "curl: (6) Could not resolve host: example.org" \
    'Unable to sync keys: TomlRead(Error { message: "missing field `pkey`" })' > "$T/home/net-fails"
printf '#!/bin/sh\n' > "$T/bin/sleep"; chmod +x "$T/bin/sleep"
night -- --no-pi
check "a lost connection: the third try builds" has "v0-stub builds"

# The package check: a broken repository is an issue, a check that crashes is not.
mkdir -p "$T/tftp/pkg/pi400-min" && : > "$T/tftp/pkg/pi400-min/repo.toml"
pkg_night() { # body of the stub check
    printf '#!/usr/bin/env python3\n%s\n' "$1" > "$T/origin/scripts/check-pkg-repo.py"
    chmod +x "$T/origin/scripts/check-pkg-repo.py"
    g "$T/origin" add . && g "$T/origin" commit -q -m "stub check"
    rm -f "$T/home/curl-calls"
    night -- --no-pi
}
pkg_night 'open("/no/such/tool")'
check "package check crashes: logged" has "pkg-repo: the check did not run"
check "package check crashes: no issue" [ ! -e "$T/home/curl-calls" ]
pkg_night 'import sys; print("zlib.pkgar is missing"); sys.exit(1)'
check "package repository broken: an issue" grep -q /issues "$T/home/curl-calls"

[ "$fails" = 0 ] && echo ok || { echo "$fails failed; last output:"; cat "$T/out"; }
[ "$fails" = 0 ]
