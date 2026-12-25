#!/usr/bin/env bash
# Check that build-image.sh --list-recipes gives the same recipe list as
# --recipes-only for the default build and for every experiment (#1421).
#
# --recipes-only prepares the Redox tree (pin, patch, static linking) and then
# prints the recipe list; --list-recipes prints the same list without touching
# the tree, so CI can expand all experiments cheaply. This is the guard that
# the two stay in step: it fails, with a diff, as soon as one path's list
# differs from the other's.
#
# Needs a set-up Redox tree (upstream/redox), so it runs on the build host,
# not on GitHub's runners (they cannot reach the Redox git over the network).
# --recipes-only changes recipes/core in place, exactly as a build does.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

# The experiments each with the ones its needs file lists, before it, so the
# list resolves as an image build would (#841) — the same as the QEMU boot
# test does.
args_for() {
    local exp="$1" n
    # Needs resolved transitively and in build order, the experiment itself
    # last, so a two-level chain is complete (#1476; scripts/experiment-needs.sh).
    for n in $(scripts/experiment-needs.sh "$exp"); do
        printf -- '--experiment\n%s\n' "$n"
    done
}

bad=0
check() {
    local label="$1"; shift
    local full list
    # Keep going on a non-zero exit so every experiment is reported, not just
    # the first that differs.
    full="$(scripts/build-image.sh --recipes-only "$@" 2>/dev/null)" || {
        echo "FAIL $label: --recipes-only exited $?" >&2; bad=1; return
    }
    list="$(scripts/build-image.sh --list-recipes "$@" 2>/dev/null)" || {
        echo "FAIL $label: --list-recipes exited $?" >&2; bad=1; return
    }
    if [ "$full" != "$list" ]; then
        echo "FAIL $label: --list-recipes differs from --recipes-only" >&2
        diff <(printf '%s\n' "$full") <(printf '%s\n' "$list") >&2 || true
        bad=1
    fi
}

check "default"
n=0
for dir in patches/experiments/*/; do
    exp="$(basename "$dir")"
    mapfile -t a < <(args_for "$exp")
    check "experiment $exp" --no-test-experiments "${a[@]}"
    n=$((n + 1))
done

if [ "$bad" = 0 ]; then
    echo "ok: --list-recipes matches --recipes-only for the default and $n experiments"
else
    echo "the recipe list differs between --recipes-only and --list-recipes (#1421)" >&2
    exit 1
fi
