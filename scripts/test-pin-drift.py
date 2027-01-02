#!/usr/bin/env python3
"""Host test for scripts/pin-drift.py (#1753).

    scripts/test-pin-drift.py

Builds a throwaway git repository that reproduces Test 1420 / Test 1360: a
feature branch kept Orbital at 56620bba while main moved it to 2e3a4157, so the
image was built from the old revision without anything saying so. Checks that
pin-drift calls that pin stale (and names both revisions), that a pin the branch
moves itself is "changed" not "stale", and that a pin deliberately left old but
equal to main is not flagged. No network; uses a local branch as origin/main.
"""
import importlib.util
import os
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location(
    "pin_drift", os.path.join(HERE, "pin-drift.py"))
pd = importlib.util.module_from_spec(spec)
spec.loader.exec_module(pd)

fails = 0


def check(cond, msg):
    global fails
    print(("PASS " if cond else "FAIL ") + msg)
    if not cond:
        fails += 1


# --- pure classify(), the heart of the stale-vs-changed distinction ----------
OLD = "56620bba" + "0" * 32
NEW = "2e3a4157a664b76a94a97677fa49ba335d556a1a"
X, X2, X3 = ("a" * 40, "b" * 40, "c" * 40)
check(pd.classify(OLD, OLD, NEW) == "stale",
      "classify: branch == merge-base, != main -> stale")
check(pd.classify(X3, X, X) == "changed",
      "classify: branch moved off the merge-base -> changed")
check(pd.classify(NEW, OLD, NEW) == "current",
      "classify: branch == main -> current")
check(pd.classify(X2, OLD, None) == "changed",
      "classify: a pin not on main -> changed")


# --- end to end over a real throwaway repository -----------------------------
def git(root, *args):
    subprocess.run(["git", "-C", root, *args], check=True,
                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def write(root, rel, text):
    path = os.path.join(root, rel)
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as f:
        f.write(text)


ORB = "patches/experiments/orbital/recipes/gui/orbital/recipe.toml"
PLANES = "patches/experiments/orbital-planes/recipes/gui/orbital/recipe.toml"


def recipe(rev):
    return f'[source]\ngit = "https://example/orbital.git"\nrev = "{rev}"\n'


def lock(redox, base):
    return f"# name        commit\nredox         {redox}\nbase          {base}\n"


with tempfile.TemporaryDirectory() as root:
    git(root, "init", "-q", "-b", "trunk")
    git(root, "config", "user.email", "t@localhost")
    git(root, "config", "user.name", "t")

    # Merge-base: Orbital OLD, orbital-planes OLD, redox X, base X.
    write(root, "config/upstream.lock", lock(X, X))
    write(root, ORB, recipe(OLD))
    write(root, PLANES, recipe(OLD))
    git(root, "add", "-A")
    git(root, "commit", "-qm", "base")

    # main moves Orbital to NEW and base to X2; leaves orbital-planes at OLD.
    git(root, "checkout", "-q", "-b", "mainline")
    write(root, ORB, recipe(NEW))
    write(root, "config/upstream.lock", lock(X, X2))
    git(root, "commit", "-qam", "main: bump orbital and base")

    # Feature branch off the merge-base: keeps Orbital OLD (stale) and
    # orbital-planes OLD (matches main -> not flagged); moves redox to X3
    # itself (changed); leaves base at X (stale, main moved it to X2).
    git(root, "checkout", "-q", "trunk")
    git(root, "checkout", "-q", "-b", "feature")
    write(root, "config/upstream.lock", lock(X3, X))
    git(root, "commit", "-qam", "feature: move redox on purpose")

    drift = pd.compute_drift(root, "mainline", ["orbital", "orbital-planes"])
    by = {d["name"]: d for d in drift} if drift else {}

    check(drift is not None, "drift computed (merge-base with mainline resolved)")

    orb = by.get("orbital:orbital")
    check(orb is not None and orb["state"] == "stale"
          and orb["image"].startswith("56620bba") and orb["main"].startswith("2e3a4157"),
          "Orbital 56620bba vs main 2e3a4157 is reported stale with both revs")

    check(by.get("base", {}).get("state") == "stale",
          "upstream.lock base is stale (main moved it, the branch did not)")
    check(by.get("redox", {}).get("state") == "changed",
          "upstream.lock redox the branch moved itself is changed, not stale")
    check("orbital-planes:orbital" not in by,
          "a pin left old but equal to main is not flagged")

    section = pd.toml_section(drift)
    check(section.startswith("[pin_drift]") and '"orbital:orbital"' in section
          and "stale:" in section,
          "toml_section renders a [pin_drift] block naming the stale Orbital")
    # The stale pins come first in the section (the warning is what matters).
    body = [l for l in section.splitlines() if l and not l.startswith(("[", "#"))]
    check(body and "stale:" in body[0],
          "stale pins are listed before changed ones")

print(f"\n{fails} failure(s)" if fails else "\nall checks passed")
sys.exit(1 if fails else 0)
