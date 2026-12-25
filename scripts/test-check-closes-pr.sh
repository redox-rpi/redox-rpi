#!/usr/bin/env bash
# Tests scripts/check-closes-pr.sh: it extracts closing-keyword references
# from a pull request's body and commits and fails on one that points at a
# pull request, not an issue (#1545). The issue-vs-pull-request lookup is
# stubbed through CLOSES_PR_FIXTURE, so the test needs no network and runs on
# GitHub's runners.
#
#   scripts/test-check-closes-pr.sh
set -u

here="$(cd "$(dirname "$0")" && pwd)"
checker="$here/check-closes-pr.sh"
fails=0

# A throwaway git repo with a base commit and a head commit carrying the
# given commit-message body; prints "<base> <head>".
mkrepo() {  # mkrepo <dir> <commit message>
    local dir="$1" msg="$2"
    git -C "$dir" init -q
    git -C "$dir" config user.email t@example.com
    git -C "$dir" config user.name test
    git -C "$dir" commit -q --allow-empty -m "base"
    local base; base="$(git -C "$dir" rev-parse HEAD)"
    git -C "$dir" commit -q --allow-empty -m "$msg"
    local head; head="$(git -C "$dir" rev-parse HEAD)"
    printf '%s %s' "$base" "$head"
}

# run <label> <want-exit> <fixture> <body> <commit msg> [<message substring>]
run() {
    local label="$1" want="$2" fixture="$3" body="$4" cmsg="$5" substr="${6:-}"
    local dir; dir="$(mktemp -d)"
    local range; range="$(mkrepo "$dir" "$cmsg")"
    local bodyfile="$dir/body.md"; printf '%s\n' "$body" > "$bodyfile"
    local out status
    # Run from inside the repo: the checker reads commit messages with
    # `git log`, as it does in CI from the checkout.
    out="$(cd "$dir" && CLOSES_PR_FIXTURE="$fixture" "$checker" $range "$bodyfile" 2>&1)"; status=$?
    rm -rf "$dir"
    if [ "$status" -ne "$want" ]; then
        echo "FAIL $label: exit $status, expected $want -- $out"; fails=$((fails + 1)); return
    fi
    if [ -n "$substr" ] && [[ "$out" != *"$substr"* ]]; then
        echo "FAIL $label: output lacks [$substr] -- $out"; fails=$((fails + 1)); return
    fi
    echo "ok   $label"
}

# 1. Closes an issue: clean.
run "closes an issue" 0 "1510" "Closes #999" "work"

# 2. Closes a pull request: refused (the bug of #1522 -> #1510).
run "closes a pull request refused" 1 "1510" "Closes #1510" "work" "#1510"

# 3. "Refs" is not a closing keyword: a pull request reference is fine.
run "Refs a pull request is fine" 0 "1510" "Refs #1510" "work"

# 4. A closing keyword in a commit message, not the body, still counts.
run "closing keyword in commit" 1 "42" "no refs here" "Fixes #42"  "#42"

# 5. A mix: the issue passes, only the pull request is named.
run "mix names only the pull request" 1 "1510" "Fixes #999, closes #1510" "work" "#1510"

# 6. Owner/repo prefix and odd case are matched.
run "owner-prefixed, mixed case" 1 "1510" "RESOLVES redox-rpi/redox-rpi#1510" "work" "#1510"

# 7. No closing keyword at all: clean even when the number is a pull request.
run "no closing keyword" 0 "1510" "See #1510 for context" "work"

echo
if [ "$fails" -eq 0 ]; then
    echo "all check-closes-pr tests passed"
else
    echo "$fails check-closes-pr test(s) failed"
    exit 1
fi
