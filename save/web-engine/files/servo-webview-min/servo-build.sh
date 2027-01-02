#!/bin/bash
# libservo winit_minimal example for aarch64-unknown-redox (redox-0.7.0 fork), no JIT,
# no default web features. Feasibility build for redox-rpi #1229.
T=$HOME/redox-rpi-graphics/upstream/redox/prefix/aarch64-unknown-redox
S=$HOME/rpi-project/graphics/servo/sysroot
export PATH=$T/rust-install/bin:$T/sysroot/bin:$PATH
export COOKBOOK_HOST_SYSROOT=$T/sysroot
export LIBCLANG_PATH=$T/clang-install/lib
export CC_aarch64_unknown_redox=aarch64-unknown-redox-gcc
export CXX_aarch64_unknown_redox=aarch64-unknown-redox-g++
export AR_aarch64_unknown_redox=aarch64-unknown-redox-ar
export TARGET_CC=aarch64-unknown-redox-gcc TARGET_CXX=aarch64-unknown-redox-g++
export HOST_CC=gcc HOST_CXX=g++
export CARGO_TARGET_AARCH64_UNKNOWN_REDOX_LINKER=aarch64-unknown-redox-gcc
export CFLAGS_aarch64_unknown_redox="-I$S/usr/include"
export CXXFLAGS_aarch64_unknown_redox="-include sys/time.h -I$S/usr/include"
export RUSTFLAGS="-C target-feature=-crt-static -L native=$S/usr/lib -C link-arg=-Wl,-rpath-link,$S/usr/lib"
export PKG_CONFIG_ALLOW_CROSS=1 PKG_CONFIG_SYSROOT_DIR=$S PKG_CONFIG_PATH=$S/usr/lib/pkgconfig PKG_CONFIG_LIBDIR=$S/usr/lib/pkgconfig
export MOZJS_FROM_SOURCE=1 LIBZ_SYS_STATIC=0 JEMALLOC_SYS_WITH_LG_PAGE=16
# libz-sys with zlib-rs carries a second Rust alloc shim
export RUSTFLAGS="$RUSTFLAGS -C link-arg=-Wl,--allow-multiple-definition -C link-arg=$HOME/rpi-project/graphics/servo/awslc-cpuid-stub.o"
export CARGO_MAKEFLAGS="-j4"
export CARGO_TARGET_DIR=$HOME/rpi-project/graphics/servo/target
unset CC CXX
cd servo-redox
date -u +"=== start %H:%M"
nice -n 19 cargo build --release --target aarch64-unknown-redox -j4 -p webview-min 2>&1
echo "BUILD-RC $?"
date -u +"=== end %H:%M"
du -sh $CARGO_TARGET_DIR
