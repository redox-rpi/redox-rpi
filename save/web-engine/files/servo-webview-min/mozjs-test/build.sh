#!/bin/bash
# mozjs (SpiderMonkey 153, willnode redox-0.26.4) for aarch64-unknown-redox, no JIT.
set -e
T=$HOME/redox-rpi-graphics/upstream/redox/prefix/aarch64-unknown-redox
export PATH=$T/rust-install/bin:$T/sysroot/bin:$PATH
export COOKBOOK_HOST_SYSROOT=$T/sysroot
export LIBCLANG_PATH=$T/clang-install/lib
export CC_aarch64_unknown_redox=aarch64-unknown-redox-gcc
export CXX_aarch64_unknown_redox=aarch64-unknown-redox-g++
export AR_aarch64_unknown_redox=aarch64-unknown-redox-ar
export TARGET_CC=aarch64-unknown-redox-gcc TARGET_CXX=aarch64-unknown-redox-g++
export HOST_CC=gcc HOST_CXX=g++
export CARGO_TARGET_AARCH64_UNKNOWN_REDOX_LINKER=aarch64-unknown-redox-gcc
export MOZJS_FROM_SOURCE=1 LIBZ_SYS_STATIC=1
# ICU putil.cpp: gettimeofday without <sys/time.h> on Redox
export CXXFLAGS_aarch64_unknown_redox="-include sys/time.h"
export CARGO_MAKEFLAGS="-j4"
unset CC CXX
export RUSTFLAGS="-C target-feature=-crt-static"
date -u +"=== start %H:%M"
nice -n 19 cargo build --release --target aarch64-unknown-redox -j4 2>&1
echo "BUILD-RC $?"
date -u +"=== end %H:%M"
