#!/usr/bin/env python3
"""Host test for check-patch-numbers.py --merge-next / --prs (#1750).

    scripts/test-merge-next-numbers.py

#1730 and #1731 each added patches/base/0310-*.patch, were each fine alone, were
both labeled merge-next and merged seconds apart, and main ended with 0310
twice. This checks the cohort comparison the GitHub API is stubbed out, so no
network: two open pull requests that add the same number are flagged and both
are named, and a clean set passes.
"""
import importlib.util
import os
import sys
import tempfile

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


# --- conflicts() on the reconstructed pre-merge cohort (both still open) -----
def added(*paths):
    return {"added": cpn.numbers(paths)}


prs = {1730: added(A0310), 1731: added(B0310)}
found = cpn.conflicts(prs, main={})
check(found[1730] == [], "the older #1730 keeps 0310")
check(len(found[1731]) == 1 and "#1730" in found[1731][0],
      "the newer #1731 is flagged and names #1730")
check("same number" in found[1731][0], "the message says the number is shared")


# --- cohort_report() end to end with the GitHub API stubbed ------------------
def run_cohort(adds, numbers):
    """cohort_report with main_patches/added_patches stubbed; returns
    (exit code, job-summary text)."""
    orig_main, orig_added = cpn.main_patches, cpn.added_patches
    cpn.main_patches = lambda repo: ("deadbeefcafe", {})
    cpn.added_patches = lambda repo, n: cpn.numbers(adds.get(n, []))
    with tempfile.NamedTemporaryFile("w+", suffix=".md", delete=False) as f:
        summary_path = f.name
    os.environ["GITHUB_STEP_SUMMARY"] = summary_path
    try:
        code = cpn.cohort_report("o/r", numbers, "merge-next")
    finally:
        cpn.main_patches, cpn.added_patches = orig_main, orig_added
        del os.environ["GITHUB_STEP_SUMMARY"]
    return code, open(summary_path).read()


code, text = run_cohort({1730: [A0310], 1731: [B0310]}, [1730, 1731])
check(code == 1, "a cohort with two 0310 pull requests fails (exit 1)")
check("#1731" in text and "#1730" in text, "the job summary names both #1730 and #1731")
check("clash" in text.lower(), "the job summary calls it a clash")

code, text = run_cohort({1730: [A0310], 1731: [P0311]}, [1730, 1731])
check(code == 0, "a cohort with distinct numbers passes (exit 0)")
check("no two" in text.lower(), "the clean job summary says no two share a number")

# A pull request taking a number already on main is caught too.
orig = cpn.main_patches
cpn.main_patches = lambda repo: ("deadbeefcafe", cpn.numbers([A0310]))
cpn.added_patches = lambda repo, n: cpn.numbers([B0310])
os.environ["GITHUB_STEP_SUMMARY"] = tempfile.mkstemp(suffix=".md")[1]
code = cpn.cohort_report("o/r", [1740], "merge-next")
del os.environ["GITHUB_STEP_SUMMARY"]
cpn.main_patches = orig
check(code == 1, "a merge-next pull request taking a number already on main fails")

print(f"\n{fails} failure(s)" if fails else "\nall checks passed")
sys.exit(1 if fails else 0)
