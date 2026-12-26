#!/usr/bin/env bash
# Print every experiment needed to build the given experiment(s), in build
# order (each one after all the experiments it needs) and once each, resolving
# the needs files transitively and refusing a cycle.
#
# An experiment's needs file (patches/experiments/<name>/needs) lists the
# experiments it applies on top of, in build order (#1018; docs/experiments.md).
# build-image.sh wants every one given with --experiment and before the
# experiment that needs it. The CI recipe-list loop (.github/workflows/
# qemu-boot.yml) and the nightly guard (scripts/test-recipes-list.sh) used to
# pass only the direct needs, so a two-level chain left the deeper one out:
# desktop-autologin needs desktop needs orbital dropped orbital and the
# build-image.sh call failed (#1476, #1475). This resolves the whole chain so
# they can pass it all.
#
#   scripts/experiment-needs.sh <experiment>...
#
# Prints one experiment per line, the needed ones first and each top-level
# experiment last in its own chain, so the output is ready to hand to
# build-image.sh as --experiment arguments in order. Exits non-zero, naming
# the chain, on a needs cycle or a need with no patches/experiments/<name>
# directory. ROOT (environment) overrides the repository root; the tests set it.
set -eu

ROOT="${ROOT:-$(cd "$(dirname "$0")/.." && pwd)}"
exp_dir="$ROOT/patches/experiments"

order=""          # resolved names, one per line, in build order
visiting=" "      # names on the current depth-first path, space-wrapped
done_names=" "    # names fully resolved, space-wrapped

contains() {  # contains <space-wrapped-list> <name>
    case "$1" in
        *" $2 "*) return 0 ;;
        *) return 1 ;;
    esac
}

visit() {  # visit <name> <chain-for-errors>
    local name="$1" chain="$2" dep
    if contains "$done_names" "$name"; then
        return 0
    fi
    if contains "$visiting" "$name"; then
        echo "experiment needs form a cycle: $chain$name" >&2
        exit 1
    fi
    if [ ! -d "$exp_dir/$name" ]; then
        echo "no patches/experiments/$name (needed via $chain$name)" >&2
        exit 1
    fi
    visiting="$visiting$name "
    if [ -f "$exp_dir/$name/needs" ]; then
        for dep in $(sed 's/#.*//' "$exp_dir/$name/needs"); do
            visit "$dep" "$chain$name -> "
        done
    fi
    visiting="${visiting%$name }"
    done_names="$done_names$name "
    order="$order$name
"
}

for top in "$@"; do
    visit "$top" ""
done
printf '%s' "$order"
