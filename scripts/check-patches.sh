#!/usr/bin/env bash
# Check that this repository's patches apply to the upstream sources: the
# commits pinned in config/upstream.lock, or with --latest the newest commit
# of each upstream branch. Needs git only; builds nothing.
#
# Usage:
#   scripts/check-patches.sh [--latest] [--work <dir>] [--base <rev>]
#                            [--report <file>]
#
#   --latest      check against upstream HEAD instead of the pinned commits
#   --work <dir>  where the sources are fetched (default: build/check-patches)
#   --base <rev>  also check the patches and pins of commit <rev> (a pull
#                 request's base) and fail on what this tree breaks there:
#                 an experiment that applies at <rev> but not here, a new
#                 experiment that does not apply (#672). Defaults to the
#                 merge-base with origin/main so a local run matches CI, which
#                 always passes the pull request's base (#1726); pass a rev to
#                 override, and see "Without --base" below for the no-base case
#   --report <f>  write the experiments that do not apply and are not
#                 parked to <f> as a Markdown list (the nightly's report)
#
# For each component it applies the default patches in order, then each
# experiment on top of them (with the experiments it needs first). It prints
# one line per patch set and a Markdown summary to $GITHUB_STEP_SUMMARY when
# that is set.
#
# Sets of experiments that must also apply together are listed in
# config/experiment-combos.conf, one set per line in build order (#999,
# #687): two experiments that each apply alone can still change the same
# lines. A set is checked on each component where at least two of its
# experiments have patches, and reported like an experiment, named
# `a+b+c`. A set with a parked experiment counts as parked.
#
# The full experiment set of each image built by the nightly is checked the
# same way (#1524): the --experiment options of config/stable-image.conf,
# config/stable-image-pi400.conf and each row of config/visit-images.conf,
# plus the test experiments every non-release image also gets
# (config/test-experiments.conf). Each set's needs are resolved and the whole
# stack is applied together, so a fuzz that shows only in a real image's
# combination (and in no single experiment or hand-listed combo) fails here.
# These are reported like a combo, named `image:<config or visit-<row>>`.
#
# Experiments that are knowingly broken are listed in
# patches/experiments/parked.txt, one per line: the name, then the reason.
# They never fail the check.
#
# Exit status 1 if a default patch set does not apply, if a directory uses
# a patch number twice, or with a base (given or the origin/main merge-base
# default) if this tree breaks an experiment; 0 otherwise. With a base, a
# duplicate number the base has too is a warning (not the pull request's
# doing). Only when no base is in effect at all — on origin/main itself, or
# with origin/main not known locally — are non-applying experiments mere
# warnings; the run then ends with a loud reminder that CI would FAIL them.

set -euo pipefail

# A stalled upstream git server must not hang the run (#1079): git over
# HTTPS gives up after 120 s below 1000 bytes/s. Exported, so every git
# below (the cookbook's fetches too) gets it.
export GIT_HTTP_LOW_SPEED_LIMIT="${GIT_HTTP_LOW_SPEED_LIMIT:-1000}"
export GIT_HTTP_LOW_SPEED_TIME="${GIT_HTTP_LOW_SPEED_TIME:-120}"

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
work="$ROOT/build/check-patches"
latest=0
base=""
report=""
while [ $# -gt 0 ]; do
    case "$1" in
        --latest) latest=1; shift ;;
        --work) work="$2"; shift 2 ;;
        --base) base="$2"; shift 2 ;;
        --report) report="$2"; shift 2 ;;
        *) echo "unknown argument: $1" >&2; exit 1 ;;
    esac
done

# Without --base, an experiment that no longer applies is only a warning here,
# but CI always passes the pull request's base and FAILs on it (#1726): a local
# run then said 0 FAIL while CI said several. So default --base to the
# merge-base with origin/main, which is a branch's base. No-op on origin/main
# itself (the merge-base is HEAD) and when origin/main is not known locally
# (offline); the summary then ends with a loud reminder instead.
if [ -z "$base" ] && git -C "$ROOT" rev-parse --verify -q origin/main >/dev/null 2>&1; then
    mb="$(git -C "$ROOT" merge-base HEAD origin/main 2>/dev/null || true)"
    if [ -n "$mb" ] && [ "$mb" != "$(git -C "$ROOT" rev-parse HEAD 2>/dev/null)" ]; then
        base="$mb"
        echo "check-patches: no --base given; using the merge-base with origin/main ($base) to match CI" >&2
    fi
fi

# component   repository
repos="kernel     https://gitlab.redox-os.org/redox-os/kernel.git
relibc     https://gitlab.redox-os.org/redox-os/relibc.git
base       https://gitlab.redox-os.org/redox-os/base.git
bootloader https://gitlab.redox-os.org/redox-os/bootloader.git
redoxfs    https://gitlab.redox-os.org/redox-os/redoxfs.git
pkgutils   https://gitlab.redox-os.org/redox-os/pkgutils.git
fdt        https://github.com/repnop/fdt.git
redox-scheme https://gitlab.redox-os.org/redox-os/redox-scheme.git
netutils   https://gitlab.redox-os.org/redox-os/netutils.git
ion        https://gitlab.redox-os.org/redox-os/ion.git
coreutils  https://gitlab.redox-os.org/redox-os/coreutils.git
uutils     https://github.com/uutils/coreutils
userutils  https://gitlab.redox-os.org/redox-os/userutils.git
extrautils https://gitlab.redox-os.org/redox-os/extrautils.git"

# Experiments that apply only after others: the experiment's file "needs"
# (#1018; build-image.sh and CI read it too). $1 the tree, $2 the experiment.
needs() {
    sed 's/#.*//' "$1/patches/experiments/$2/needs" 2>/dev/null || true
}

# The sets of experiments that must apply together, one per line, always
# from this tree, so --base checks them on the base too.
combos() {
    sed 's/#.*//' "$ROOT/config/experiment-combos.conf" 2>/dev/null | grep -v '^[[:space:]]*$' || true
}

# The experiment names in a build-image.sh option list: the token after each
# --experiment, and the tail of each --experiment=NAME.
exps_of() {
    local prev="" tok
    for tok in "$@"; do
        case "$tok" in
            --experiment=*) printf '%s\n' "${tok#--experiment=}" ;;
            *) [ "$prev" = --experiment ] && printf '%s\n' "$tok" ;;
        esac
        prev="$tok"
    done
}

# The full experiment set of each nightly image, one line per image
# "<label> <experiment>...": the --experiment options of the stable 3B+ and
# Pi 400 configs and of each visit-images.conf row, plus the test experiments
# every non-release image also gets. Always from this tree's config, so
# --base checks the same sets on the base (#1524).
image_sets() {
    local test_exps f label rest set_exps
    test_exps="$(sed 's/#.*//' "$ROOT/config/test-experiments.conf" 2>/dev/null | awk 'NF { print $1 }' | tr '\n' ' ' || true)"
    for f in stable-image stable-image-pi400; do
        [ -f "$ROOT/config/$f.conf" ] || continue
        set_exps="$(exps_of $(sed 's/#.*//' "$ROOT/config/$f.conf") | tr '\n' ' ')"
        [ -n "$set_exps$test_exps" ] && printf '%s %s%s\n' "$f" "$set_exps" "$test_exps"
    done
    [ -f "$ROOT/config/visit-images.conf" ] || return 0
    while read -r label rest; do
        case "$label" in ''|deadline) continue ;; esac
        set_exps="$(exps_of $rest | tr '\n' ' ')"
        [ -n "$set_exps" ] && printf 'visit-%s %s%s\n' "$label" "$set_exps" "$test_exps"
    done < <(sed 's/#.*//' "$ROOT/config/visit-images.conf")
}

# The reason a patch set is parked: of the experiment, or of the first
# parked experiment of a set `a+b`. Empty if none is parked.
parked_reason() {
    local e
    for e in ${1//+/ }; do
        [ -z "${parked[$e]:-}" ] || { echo "$e: ${parked[$e]}"; return; }
    done
}

shopt -s nullglob

mkdir -p "$work"
rm -rf "$work/src"

# The base tree: its patches and pins, from git.
base_root=""
if [ -n "$base" ]; then
    git -C "$ROOT" cat-file -e "$base^{commit}" 2>/dev/null ||
        git -C "$ROOT" fetch -q --depth 1 origin "$base"
    base_root="$work/base-tree"
    rm -rf "$base_root"
    mkdir -p "$base_root"
    git -C "$ROOT" archive "$base" patches config/upstream.lock | tar -x -C "$base_root"
fi

# Parked experiments: name -> reason.
declare -A parked=()
if [ -f "$ROOT/patches/experiments/parked.txt" ]; then
    while read -r name reason; do
        case "$name" in ''|'#'*) continue ;; esac
        parked[$name]="${reason:-no reason given}"
    done < "$ROOT/patches/experiments/parked.txt"
fi

# The upstream source of a component at a commit (or HEAD), fetched once per
# run. Prints its directory.
source_dir() {
    local name="$1" url="$2" rev="$3" src
    src="$work/src/$name-${rev:-HEAD}"
    if [ ! -e "$src/.fetched" ]; then
        rm -rf "$src"
        git init -q "$src"
        git -C "$src" fetch -q --depth 1 "$url" "${rev:-HEAD}" || {
            echo "fetching $name ${rev:-HEAD} from $url failed or stalled (#1079)" >&2
            exit 1
        }
        git -C "$src" checkout -q FETCH_HEAD
        touch "$src/.fetched"
        echo .fetched >> "$src/.git/info/exclude"
    fi
    echo "$src"
}

# Check one tree. $1 the tree, $2 the results file: one line
# "<component> <experiment or -> ok|fail <rev> <first failing patch or count>".
check_tree() {
    local root="$1" out="$2" name url rev src short defaults bad base_tree dir exp patches files dep label set_exps touching
    : > "$out"
    while read -r name url; do
        if [ "$latest" = 1 ]; then
            rev=""
        else
            rev="$(awk -v n="$name" '$1 == n { print $2 }' "$root/config/upstream.lock")"
            [ -n "$rev" ] || { echo "$name - fail none no-pin-in-upstream.lock" >> "$out"; continue; }
        fi
        src="$(source_dir "$name" "$url" "$rev")"
        git -C "$src" reset -q --hard HEAD
        git -C "$src" clean -fdq
        short="$(git -C "$src" rev-parse --short HEAD)"

        # Apply patch files to the index; on failure, name the first one
        # that does not apply.
        apply() {
            local p
            for p in "$@"; do
                git -C "$src" apply --index "$p" 2>/dev/null || { echo "${p#"$root/patches/"}"; return 1; }
            done
        }

        defaults=("$root"/patches/"$name"/*.patch)
        if bad="$(apply "${defaults[@]}")"; then
            echo "$name - ok $short ${#defaults[@]}" >> "$out"
        else
            echo "$name - fail $short $bad" >> "$out"
            continue
        fi
        base_tree="$(git -C "$src" write-tree)"

        for dir in "$root"/patches/experiments/*/"$name"; do
            patches=("$dir"/*.patch)
            [ ${#patches[@]} -gt 0 ] || continue
            exp="$(basename "$(dirname "$dir")")"
            git -C "$src" read-tree --reset -u "$base_tree"
            files=()
            # $exp with the experiments it needs, resolved transitively and in
            # build order (#1476); the experiment's own patches are added after.
            for dep in $(ROOT="$root" "$ROOT/scripts/experiment-needs.sh" "$exp"); do
                [ "$dep" = "$exp" ] && continue
                files+=("$root"/patches/experiments/"$dep"/"$name"/*.patch)
            done
            files+=("${patches[@]}")
            if bad="$(apply "${files[@]}")"; then
                echo "$name $exp ok $short -" >> "$out"
            else
                echo "$name $exp fail $short $bad" >> "$out"
            fi
        done

        # Sets that must apply together, where two or more of the set
        # change this component.
        while read -r combo; do
            files=()
            touching=0
            for exp in $combo; do
                patches=("$root"/patches/experiments/"$exp"/"$name"/*.patch)
                [ ${#patches[@]} -eq 0 ] || touching=$((touching + 1))
                files+=("${patches[@]}")
            done
            [ "$touching" -ge 2 ] || continue
            git -C "$src" read-tree --reset -u "$base_tree"
            if bad="$(apply "${files[@]}")"; then
                echo "$name ${combo// /+} ok $short -" >> "$out"
            else
                echo "$name ${combo// /+} fail $short $bad" >> "$out"
            fi
        done < <(combos)

        # Each nightly image's full experiment set, with needs resolved,
        # applied together like a combo (#1524): names its needs first, so a
        # member that applies only on top of another is covered.
        while read -r label set_exps; do
            files=()
            touching=0
            for exp in $(ROOT="$root" "$ROOT/scripts/experiment-needs.sh" $set_exps); do
                patches=("$root"/patches/experiments/"$exp"/"$name"/*.patch)
                [ ${#patches[@]} -eq 0 ] || touching=$((touching + 1))
                files+=("${patches[@]}")
            done
            [ "$touching" -ge 2 ] || continue
            git -C "$src" read-tree --reset -u "$base_tree"
            if bad="$(apply "${files[@]}")"; then
                echo "$name image:$label ok $short -" >> "$out"
            else
                echo "$name image:$label fail $short $bad" >> "$out"
            fi
        done < <(image_sets)
    done <<< "$repos"
}

# Duplicate patch numbers in one directory ("0052" twice in patches/kernel):
# the order then depends on the rest of the file name. One line
# "<directory> <number>".
duplicates() {
    local root="$1" dir
    for dir in "$root"/patches/*/ "$root"/patches/experiments/*/*/; do
        find "$dir" -maxdepth 1 -name '[0-9][0-9][0-9][0-9]-*.patch' -printf '%f\n' |
            cut -c1-4 | sort | uniq -d | sed "s|^|${dir#"$root/"} |"
    done
}

head_results="$work/results-head.txt"
check_tree "$ROOT" "$head_results"
declare -A base_status=()
if [ -n "$base_root" ]; then
    check_tree "$base_root" "$work/results-base.txt"
    while read -r name exp status _; do
        base_status["$name $exp"]="$status"
    done < "$work/results-base.txt"
fi

summary=()
breaks=()
broken=()
failed=0
while read -r name exp status rev info; do
    if [ "$exp" = - ]; then
        if [ "$status" = ok ]; then
            echo "ok    $name@$rev: $info default patches"
            summary+=("| $name | \`$rev\` | default ($info) | ok |")
        else
            echo "FAIL  $name@$rev: default patches, first failing: $info"
            summary+=("| $name | \`$rev\` | default | **fails at \`$info\`** |")
            failed=1
        fi
        continue
    fi
    if [ "$status" = ok ]; then
        echo "ok    $name@$rev: experiment $exp"
        summary+=("| $name | \`$rev\` | experiment \`$exp\` | ok |")
        [ -z "${parked[$exp]:-}" ] ||
            echo "note  experiment $exp applies on $name but is in parked.txt"
        continue
    fi
    why_parked="$(parked_reason "$exp")"
    if [ -n "$why_parked" ]; then
        echo "park  $name@$rev: experiment $exp, first failing: $info (parked: $why_parked)"
        summary+=("| $name | \`$rev\` | experiment \`$exp\` | fails at \`$info\` (parked: $why_parked) |")
        continue
    fi
    broken+=("- \`$exp\` on $name \`$rev\`: fails at \`$info\`")
    was="${base_status["$name $exp"]:-}"
    if [ -n "$base_root" ] && [ "$was" != fail ]; then
        if [ "$was" = ok ]; then why="applies on the base, not here"; else why="new here, does not apply"; fi
        echo "FAIL  $name@$rev: experiment $exp, first failing: $info ($why)"
        summary+=("| $name | \`$rev\` | experiment \`$exp\` | **fails at \`$info\`** ($why) |")
        breaks+=("- \`$exp\` on $name: $why, first failing \`$info\`")
        failed=1
    else
        if [ -n "$base_root" ]; then why=" (fails on the base too)"; else why=""; fi
        echo "warn  $name@$rev: experiment $exp, first failing: $info$why"
        summary+=("| $name | \`$rev\` | experiment \`$exp\` | fails at \`$info\`$why |")
    fi
done < "$head_results"

# Duplicate patch numbers fail; with --base, only those the base does not
# have.
dups=()
declare -A base_dups=()
if [ -n "$base_root" ]; then
    while read -r d; do base_dups[$d]=1; done < <(duplicates "$base_root")
fi
while read -r d; do
    [ -n "$d" ] || continue
    if [ -z "$base_root" ] || [ -z "${base_dups[$d]:-}" ]; then
        echo "FAIL  duplicate patch number ${d#* } in ${d%% *}"
        dups+=("- **${d%% *}: ${d#* } twice**")
        breaks+=("- duplicate patch number ${d#* } in ${d%% *}")
        failed=1
    else
        echo "warn  duplicate patch number ${d#* } in ${d%% *} (the base has it too)"
        dups+=("- ${d%% *}: ${d#* } twice (the base has it too)")
    fi
done < <(duplicates "$ROOT")

if [ -n "$report" ]; then
    {
        echo "Experiments that do not apply and are not in patches/experiments/parked.txt: ${#broken[@]}"
        [ ${#broken[@]} -eq 0 ] || { echo; printf '%s\n' "${broken[@]}"; }
    } > "$report"
fi

if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then
    {
        if [ "$latest" = 1 ]; then echo "### Patches on the latest upstream"
        else echo "### Patches on the pinned upstream commits"; fi
        echo
        if [ ${#breaks[@]} -gt 0 ]; then
            echo "**This change breaks** (refresh in the same pull request, or park the experiment in \`patches/experiments/parked.txt\` with a reason):"
            echo
            printf '%s\n' "${breaks[@]}"
            echo
        fi
        echo "| Component | Commit | Patches | Result |"
        echo "|---|---|---|---|"
        printf '%s\n' "${summary[@]}"
        if [ ${#dups[@]} -gt 0 ]; then
            echo
            echo "Duplicate patch numbers:"
            echo
            printf '%s\n' "${dups[@]}"
        fi
    } >> "$GITHUB_STEP_SUMMARY"
fi

# If no base was in effect (on origin/main, or origin/main not known locally),
# the non-applying experiments above are only warnings here but FAIL in CI,
# which always runs with the pull request's base (#1726). Say so loudly.
if [ -z "$base_root" ] && [ ${#broken[@]} -gt 0 ]; then
    echo
    echo "WARNING: ran WITHOUT a base, so the ${#broken[@]} non-applying experiment(s) above are only warnings here. CI runs with the pull request's base and FAILs on them. Run on a branch with origin/main fetched, or pass --base <ref>, to see the result CI will give." >&2
fi
exit "$failed"
