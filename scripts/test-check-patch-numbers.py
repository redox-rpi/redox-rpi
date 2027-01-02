#!/usr/bin/env python3
"""Host test for scripts/check-patch-numbers.py (#1750).

    scripts/test-check-patch-numbers.py

#1730 and #1731 both added patches/base/0310-*.patch, both were green, and both
merged seconds apart, so main ended with the number twice and nothing caught it:
numbers() keeps one path per number (it could not see the clash), and --all
only reported. This checks the pure logic without the GitHub API:

- duplicates() sees the same number twice on main (0310 vs 0310);
- conflicts() flags the newer of two open pull requests that share a number;
- conflicts() flags a pull request taking a number main already has;
- clean inputs raise nothing.
"""
import importlib.util
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location(
    "check_patch_numbers", os.path.join(HERE, "check-patch-numbers.py"))
cpn = importlib.util.module_from_spec(spec)
spec.loader.exec_module(cpn)

fails = 0


def check(cond, msg):
    global fails
    print(("PASS " if cond else "FAIL ") + msg)
    if not cond:
        fails += 1


BASE = "patches/base"
A0310 = f"{BASE}/0310-bcm2835-audiohwd-read-the-event-queue-again-on-EINTR.patch"
B0310 = f"{BASE}/0310-console-and-storage-daemons-wait-again-when-a-signal.patch"
P0311 = f"{BASE}/0311-ramfs-procmgr-wait-again-when-a-signal.patch"
KEY = (BASE, "0310")


# duplicates(): the number twice on main is seen (the dict in numbers() hides
# it, so the test for the real bug goes through duplicates()).
dup = cpn.duplicates([A0310, B0310, P0311])
check(dup == {KEY: sorted([A0310, B0310])},
      "duplicates() reports 0310 twice on main and nothing else")
check(cpn.duplicates([A0310, P0311]) == {},
      "duplicates() is empty when every number is used once")
# numbers() keeps one path per number, which is why duplicates() is needed.
check(set(cpn.numbers([A0310, B0310])) == {KEY},
      "numbers() collapses the two 0310 files to one key")


# conflicts(): two open pull requests add 0310; the newer (1731) must move,
# the older (1730) keeps it.
def added(*paths):
    return {"added": cpn.numbers(paths)}


prs = {1730: added(A0310), 1731: added(B0310)}
found = cpn.conflicts(prs, main={})
check(found[1730] == [],
      "conflicts(): older pull request 1730 keeps 0310")
check(len(found[1731]) == 1 and "another number" in found[1731][0],
      "conflicts(): newer pull request 1731 is told to move off 0310")

# conflicts(): a pull request takes a number main already has.
found = cpn.conflicts({1740: added(B0310)}, main=cpn.numbers([A0310]))
check(len(found[1740]) == 1 and "main already has" in found[1740][0],
      "conflicts(): a number already on main is flagged")

# conflicts(): no clash when numbers differ.
found = cpn.conflicts({1730: added(A0310), 1731: added(P0311)}, main={})
check(found == {1730: [], 1731: []},
      "conflicts(): distinct numbers raise nothing")

print(f"\n{fails} failure(s)" if fails else "\nall checks passed")
sys.exit(1 if fails else 0)
