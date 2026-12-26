#!/usr/bin/env bash
# Fail when a pull request's description or commits use a closing keyword
# (close/closes/closed, fix/fixes/fixed, resolve/resolves/resolved) on a
# number that is a pull request, not an issue.
#
# GitHub shares one number space for issues and pull requests, so "Closes
# #1510" reads as an issue reference even when #1510 is a pull request:
# merging #1522 then closed pull request #1510 by accident (#1545). An issue
# reference is fine; a pull request reference is refused.
#
# Usage:
#   scripts/check-closes-pr.sh <base> <head> [<body file>]
#
#   <base> <head>  the pull request's base and head commits
#   <body file>    the pull request's description (optional)
#
# Each referenced number is classified with `gh api`. For tests, set
# CLOSES_PR_FIXTURE to a space-separated list of numbers to treat as pull
# requests, with no network; every other number is then an issue.
#
# Prints a GitHub error annotation and a $GITHUB_STEP_SUMMARY line when it
# finds one. Exit 0 when clean, 1 when a closing keyword points at a pull
# request, 2 on a usage error.

set -euo pipefail

[ $# -ge 2 ] || { echo "usage: $0 <base> <head> [<body file>]" >&2; exit 2; }
base="$1" head="$2" body="${3:-}"
repo="${GITHUB_REPOSITORY:-redox-rpi/redox-rpi}"

# A closing keyword (any tense), optional colon, our owner/repo optionally,
# then #N. Same keyword set as check-pr-refs.sh.
re='\b(close[sd]?|fix(e[sd])?|resolve[sd]?):?[[:space:]]+(redox-rpi/redox-rpi)?#[0-9]+'
text="$( { [ -n "$body" ] && cat "$body"; git log --format=%B "$base..$head"; } 2>/dev/null )" || true

# The referenced numbers, deduplicated.
nums="$(grep -ioE "$re" <<< "$text" | grep -oE '#[0-9]+' | tr -d '#' | sort -un)" || true
if [ -z "$nums" ]; then
    echo "no closing-keyword references"
    exit 0
fi

is_pr() {  # is_pr <number>  -> 0 when the number is a pull request
    local n="$1"
    if [ -n "${CLOSES_PR_FIXTURE+x}" ]; then
        case " $CLOSES_PR_FIXTURE " in *" $n "*) return 0 ;; *) return 1 ;; esac
    fi
    gh api "repos/$repo/pulls/$n" --silent 2>/dev/null
}

bad=""
for n in $nums; do
    if is_pr "$n"; then
        bad="$bad #$n"
    fi
done
bad="${bad# }"

if [ -n "$bad" ]; then
    msg="This pull request's description or commits use a closing keyword on $bad, which is a pull request, not an issue. GitHub shares one number space, so merging would close the pull request. Reference the issue the change fixes, or write \"Refs\" instead of a closing keyword (#1545)."
    echo "::error title=Closing keyword points at a pull request::$msg"
    if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then
        { echo "### Closing keyword points at a pull request"; echo; echo "$msg"; } >> "$GITHUB_STEP_SUMMARY"
    fi
    exit 1
fi
echo "closing-keyword references are issues: $(tr '\n' ' ' <<< "$nums")"
