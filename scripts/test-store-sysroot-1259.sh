#!/usr/bin/env bash
# Reproduces #1259: with the package store on, a clone whose prefix sysroot has
# to be rebuilt (relibc changed since its last build) stopped at `cook relibc`
# with
#   The next patch would create the file ...  which already exists!
#   cook relibc - failed
#   make: *** [mk/prefix.mk:72: .../sysroot] Error 1
# The store ran `repo fetch` first and patched relibc; make's sysroot rule then
# ran `repo clean-target relibc` and `repo cook relibc`, and cook's
# `git reset --hard` kept the files the store's patches had just created, so
# the patches failed. `static_clean` cleans relibc's target but leaves the
# sysroot directory, so build-image.sh's "sysroot missing" guard never fired.
#
# build-image.sh now removes relibc's source/target and passes `--skip relibc`
# to pkg-store.py whenever the sysroot will be rebuilt (missing OR the stamp
# differs), so the store leaves relibc alone and cook starts from a clean
# clone. This test fails on the old build-image.sh and passes on the new one.
#
# Host test: two real builds with the store on. Slow; needs a build host and a
# clone that has already built once (a warm prefix and packages). Not run in CI
# (full image builds). It uses its own throwaway store under build/, so it does
# not touch the shared REDOX_PKG_STORE, and removes it on exit.
#
# Usage:
#   scripts/test-store-sysroot-1259.sh [<log dir>]

set -u

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
X="$ROOT/upstream/redox"
log="${1:-$(mktemp -d)}"
mkdir -p "$log"
store="$ROOT/build/pkg-store-1259-test"
stamp="$X/prefix/aarch64-unknown-redox/.redox-rpi-sysroot-relibc"
fail=0

cleanup() { rm -rf "$store"; }
trap cleanup EXIT

# A variable set in the environment wins over lab.env (scripts/lab-env.sh), so
# this points the store at a fresh folder of our own.
run() {
    local name="$1"; shift
    REDOX_PKG_STORE="$store" "$ROOT/scripts/build-image.sh" "$@" > "$log/$name.log" 2>&1
    return $?
}

# 1. A build that fills our store (relibc included) and leaves a current
#    sysroot. --store-add needs the store, which the warm clone already built.
rm -rf "$store"
if run 1-store-add --store-add; then
    echo "PASS 1-store-add: warm build with --store-add"
else
    echo "FAIL 1-store-add: build failed (log $log/1-store-add.log)"
    tail -20 "$log/1-store-add.log"
    echo "some checks failed"
    exit 1
fi
if compgen -G "$store/relibc/*.tar" > /dev/null; then
    echo "PASS 1-store-add: store holds a relibc package"
else
    echo "FAIL 1-store-add: store has no relibc package, cannot reproduce #1259"
    echo "some checks failed"
    exit 1
fi

# 2. Force a sysroot rebuild without changing relibc's store key: the store
#    still holds a relibc package that matches the current inputs, so the
#    restore fetches and patches relibc. This is the #1259 trigger.
echo "other relibc" > "$stamp"
echo "sysroot stamp changed; the store still holds relibc: the next build rebuilds the sysroot"

# 3. Build again with the store on. It must get past the prefix/sysroot step
#    (the old build-image.sh stopped there with "already exists").
if run 2-rebuild; then
    echo "PASS 2-rebuild: build with the store on got past the sysroot rebuild"
else
    echo "FAIL 2-rebuild: build stopped (log $log/2-rebuild.log)"
    grep -n "already exists\|cook relibc - failed\|mk/prefix.mk" "$log/2-rebuild.log" | head
    fail=1
fi

[ "$fail" = 0 ] && echo "all passed" || echo "some checks failed"
exit "$fail"
