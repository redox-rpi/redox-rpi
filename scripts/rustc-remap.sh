#!/bin/sh
# RUSTC_WRAPPER of build-image.sh (#1029): cargo runs it as
# "rustc-remap.sh <rustc> <args>". It adds the path maps in
# REDOX_RPI_REMAP_RUSTFLAGS (--remap-path-prefix=<dir>=<name>, no spaces) to
# every rustc call, whatever target and RUSTFLAGS the recipe uses, and hands
# over to a wrapper that was set before (REDOX_RPI_NEXT_RUSTC_WRAPPER).
rustc="$1"
shift
# shellcheck disable=SC2086 # the maps are split on purpose
exec ${REDOX_RPI_NEXT_RUSTC_WRAPPER:-} "$rustc" "$@" $REDOX_RPI_REMAP_RUSTFLAGS
