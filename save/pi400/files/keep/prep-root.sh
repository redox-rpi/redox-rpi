#!/usr/bin/env bash
# prep.sh <component> <source dir under upstream>: worktree at pinned rev + main patches as commits
set -euo pipefail
C=$1; SRC=$2; ROOT=${ROOT:-$WORK/redox-rpi-pi400}; W=$WORK/redox-rpi-pi400-wt/bne/$C
rev=$(awk -v n=$C '$1==n{print $2}' $ROOT/config/upstream.lock)
cd $WORK/redox-rpi-pi400/$SRC
git worktree remove --force $W 2>/dev/null || true
git worktree add -q --detach $W $rev
cd $W
for p in $ROOT/patches/$C/*.patch; do
  git -c user.name=x -c user.email=x@x am -q --3way "$p" || { echo "FAIL $p"; git am --abort; exit 1; }
done
git log --oneline | head -2; git rev-list --count $rev..HEAD
