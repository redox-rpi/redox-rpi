#!/usr/bin/env bash
# Tests scripts/experiment-needs.sh: transitive resolution, build order,
# deduplication, and the two refusals (a needs cycle, a missing experiment).
# Builds synthetic patches/experiments trees in a temp directory, so it needs
# no Redox tree and runs on GitHub's runners.
#
#   scripts/test-experiment-needs.sh
set -u

here="$(cd "$(dirname "$0")" && pwd)"
resolver="$here/experiment-needs.sh"
fails=0

mk() {  # mk <root> <name> [need...]
    local root="$1" name="$2"
    shift 2
    mkdir -p "$root/patches/experiments/$name"
    [ $# -eq 0 ] || printf '%s\n' "$@" > "$root/patches/experiments/$name/needs"
}

expect_ok() {  # expect_ok <label> <expected> <root> <args...>
    local label="$1" expected="$2" root="$3"
    shift 3
    local got
    if ! got="$(ROOT="$root" "$resolver" "$@" 2>/dev/null)"; then
        echo "FAIL $label: resolver exited non-zero"; fails=$((fails + 1)); return
    fi
    if [ "$got" != "$expected" ]; then
        echo "FAIL $label: got [$got], expected [$expected]"; fails=$((fails + 1)); return
    fi
    echo "ok   $label"
}

expect_fail() {  # expect_fail <label> <message-substring> <root> <args...>
    local label="$1" want="$2" root="$3"
    shift 3
    local err status
    err="$(ROOT="$root" "$resolver" "$@" 2>&1 >/dev/null)"; status=$?
    if [ "$status" -eq 0 ]; then
        echo "FAIL $label: resolver succeeded, a failure was expected"; fails=$((fails + 1)); return
    fi
    case "$err" in
        *"$want"*) echo "ok   $label" ;;
        *) echo "FAIL $label: message [$err] lacks [$want]"; fails=$((fails + 1)) ;;
    esac
}

t="$(mktemp -d)"
trap 'rm -rf "$t"' EXIT

# 1. A leaf (no needs file) resolves to itself.
r="$t/leaf"; mk "$r" solo
expect_ok "leaf" "solo" "$r" solo

# 2. A two-level chain: desktop-autologin -> desktop -> orbital (#1475).
r="$t/chain"; mk "$r" orbital; mk "$r" desktop orbital; mk "$r" desktop-autologin desktop
expect_ok "two-level chain, build order" "orbital
desktop
desktop-autologin" "$r" desktop-autologin

# 3. A diamond: a needs b and c, both need d. d appears once, before b and c;
#    a is last.
r="$t/diamond"; mk "$r" d; mk "$r" b d; mk "$r" c d; mk "$r" a b c
expect_ok "diamond, dedup and order" "d
b
c
a" "$r" a

# 4. Two tops that share a need: it appears once.
expect_ok "shared need once" "d
b
c" "$r" b c

# 5. A comment and a blank line in a needs file are ignored.
r="$t/comment"; mk "$r" base2; mk "$r" top
printf '# a note\nbase2\n\n' > "$r/patches/experiments/top/needs"
expect_ok "comments ignored" "base2
top" "$r" top

# 6. A needs cycle is refused, naming the chain.
r="$t/cycle"; mk "$r" x y; mk "$r" y x
expect_fail "cycle refused" "cycle" "$r" x

# 7. A need with no experiment directory is refused.
r="$t/missing"; mk "$r" p q   # p needs q, but q has no directory
expect_fail "missing experiment refused" "no patches/experiments/q" "$r" p

echo
if [ "$fails" -eq 0 ]; then
    echo "all experiment-needs tests passed"
else
    echo "$fails experiment-needs test(s) failed"
    exit 1
fi
