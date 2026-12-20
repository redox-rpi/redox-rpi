#!/usr/bin/env bash
# Builds with different experiment sets one after another in this clone,
# with a stopped relibc sysroot build in between, and checks that each build
# passes without --allow-dirty and without removing anything by hand (#1235).
# Takes about an hour on the build host; not run in CI (full image builds).
#
# Usage:
#   scripts/test-switch-experiments.sh [<log dir>]
#
# Checks after each build: exit status 0, base's source has the Wi-Fi
# driver our patches add, and after a build with the experiment wifi the
# wifi package was built from it (base's source, shared with `same_as`).

set -u

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
X="$ROOT/upstream/redox"
log="${1:-$(mktemp -d)}"
mkdir -p "$log"
REL=(--experiment rpi-fb --pkg-only orbital --pkg-only orbital-apps --pkg-only cosmic-apps-source
     --pkg-only desktop --experiment desktop-via-pkg --experiment tcc --experiment sound
     --experiment wifi --experiment pkg-hold --experiment pkg-repo)
fail=0

step() {
    local name="$1"; shift
    "$ROOT/scripts/build-image.sh" "$@" > "$log/$name.log" 2>&1
    local rc=$?
    if [ "$rc" = 0 ]; then echo "PASS $name builds"; else echo "FAIL $name: exit $rc (log $log/$name.log)"; fail=1; fi
    if [ -d "$X/recipes/core/base/source/drivers/net/bcm2835-sdiod" ]; then
        echo "PASS $name: base source has bcm2835-sdiod"
    else
        echo "FAIL $name: base source without bcm2835-sdiod"; fail=1
    fi
    case " $* " in *" --experiment wifi "*)
        if find "$X/recipes/other/wifi/target" -path "*stage/usr/lib/drivers/bcm2835-sdiod" 2> /dev/null | grep -q .; then
            echo "PASS $name: wifi package has the driver"
        else
            echo "FAIL $name: wifi package without the driver"; fail=1
        fi ;;
    esac
}

step 1-zero2w --zero2w --experiment rpi-fb
step 2-release-netboot --release-netboot "${REL[@]}"
step 3-netboot --experiment rpi-fb --experiment tcc
step 4-zero2w --zero2w --experiment rpi-fb
# A build that stopped while make rebuilt the relibc sysroot: no sysroot,
# relibc's source patched by the cook before.
rm -rf "$X/prefix/aarch64-unknown-redox/sysroot"
echo "sysroot removed, as by a build that stopped"
step 5-release-netboot --release-netboot "${REL[@]}"
echo "other relibc" > "$X/prefix/aarch64-unknown-redox/.redox-rpi-sysroot-relibc"
echo "sysroot stamp changed: the next build rebuilds the sysroot"
step 6-netboot --experiment rpi-fb --experiment tcc
step 7-release-netboot --release-netboot "${REL[@]}"

[ "$fail" = 0 ] && echo "all passed" || echo "some checks failed"
exit "$fail"
