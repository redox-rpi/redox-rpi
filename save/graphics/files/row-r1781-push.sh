#!/bin/bash
set -e
cd ~/pi-tests
git pull -q --rebase
K=~/redox-rpi-graphics/keep
A=$(python3 $K/rowadd.py queue.md $K/row-r1781.md)
git -c user.name=stephan-xyz -c user.email=stephan@zehrer.net commit -qam "queue: $A Pi 3B+ vc4-prime on vc4d main with base 0001 regenerated (PR #1781)

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
git push -q
git log --oneline -1
git ls-remote origin main
grep -n "Next number" queue.md | tail -1
git show origin/main:queue.md | grep -n -E "^\| $A \||^## Done" | cut -c1-80
