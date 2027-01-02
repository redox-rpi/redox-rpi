#!/usr/bin/env python3
"""Pinned upstream revisions that differ from origin/main at build time (#1753).

An image is built from a checkout. config/upstream.lock pins the core sources,
and each selected experiment pins its own recipes with `rev =` in a recipe.toml
(for example patches/experiments/orbital/recipes/gui/orbital/recipe.toml). When
a branch is behind main on such a pin, the image is built from an old revision
without anything saying so: Test 1420 ran an image whose Orbital was still
56620bba while main had moved to 2e3a4157, which cost three test runs and a
false bug (#1717).

This tells a pin the branch *moved on purpose* from one it is merely *behind*
on, with a three-way comparison against the merge-base of HEAD and origin/main:

  branch == main                     current (not reported)
  branch == merge-base, != main      stale   (main moved, the branch did not;
                                              most likely an un-rebased branch)
  branch != merge-base               changed (this branch moves the pin)
  not on main                        changed (a pin the branch adds)

scripts/build-image.sh records the result in the manifest as a [pin_drift]
section (and so in /etc/redox-rpi-manifest), and scripts/pi-test.py prints it at
the start of a row and warns when a pin is stale. Needs git with origin/main
fetched; prints nothing (exit 0) when the base cannot be resolved, so a build
host without origin/main still builds.

Usage:
  scripts/pin-drift.py [--repo <root>] [--base origin/main]
                       [--experiments "a b c"] [--format toml|text]
"""
import argparse
import re
import subprocess
import sys
from pathlib import Path

LOCK_LINE = re.compile(r"^(\S+)\s+([0-9a-f]{7,40})\s*$")
REV_LINE = re.compile(r'^\s*rev\s*=\s*"([0-9a-f]{7,40})"', re.M)


def git(root, *args):
    p = subprocess.run(["git", "-C", str(root), *args], capture_output=True, text=True)
    return p.returncode, p.stdout.strip(), p.stderr.strip()


def show(root, ref, path):
    """The content of path at ref, or None when it is not there."""
    rc, out, _ = git(root, "show", f"{ref}:{path}")
    return out if rc == 0 else None


def lock_pins(text):
    """{name: commit} from an upstream.lock text."""
    pins = {}
    if text is None:
        return pins
    for line in text.splitlines():
        if line.lstrip().startswith("#"):
            continue
        m = LOCK_LINE.match(line)
        if m:
            pins[m.group(1)] = m.group(2)
    return pins


def recipe_rev(text):
    """The rev = "..." of a recipe.toml text, or None."""
    if text is None:
        return None
    m = REV_LINE.search(text)
    return m.group(1) if m else None


def classify(branch, base, main):
    """How a pin's branch value relates to main, given the merge-base value."""
    if branch == main:
        return "current"
    if main is None:
        return "changed"  # the branch adds a pin main does not have
    if branch == base and base != main:
        return "stale"    # main moved, the branch did not
    return "changed"      # the branch moved the pin itself


def compute_drift(root, base_ref, experiments):
    """List of {name, path, image, main, state} for every pin that differs from
    base_ref, newest-style three-way. Returns None when base_ref is unknown."""
    root = Path(root)
    rc, base, _ = git(root, "merge-base", "HEAD", base_ref)
    if rc != 0 or not base:
        return None  # no origin/main (offline, or a fresh clone): say nothing

    drift = []

    def consider(name, path, branch_val, lock_name=None):
        # lock_name set: path is config/upstream.lock and the value is that pin.
        main_text = show(root, base_ref, path)
        base_text = show(root, base, path)
        if lock_name is not None:
            main_val = lock_pins(main_text).get(lock_name)
            base_val = lock_pins(base_text).get(lock_name)
        else:
            main_val = recipe_rev(main_text)
            base_val = recipe_rev(base_text)
        state = classify(branch_val, base_val, main_val)
        if state != "current":
            drift.append({"name": name, "path": path, "image": branch_val,
                          "main": main_val or "(absent)", "state": state})

    # Core pins in config/upstream.lock.
    lock = root / "config" / "upstream.lock"
    if lock.exists():
        for name, rev in lock_pins(lock.read_text()).items():
            consider(name, "config/upstream.lock", rev, lock_name=name)

    # The selected experiments' recipe revs.
    seen = set()
    for exp in experiments:
        exp_dir = root / "patches" / "experiments" / exp / "recipes"
        if not exp_dir.is_dir():
            continue
        for recipe in sorted(exp_dir.rglob("recipe.toml")):
            rel = recipe.relative_to(root).as_posix()
            if rel in seen:
                continue
            seen.add(rel)
            rev = recipe_rev(recipe.read_text())
            if rev is None:
                continue
            consider(f"{exp}:{recipe.parent.name}", rel, rev)

    return drift


def toml_section(drift):
    """The [pin_drift] manifest section, or "" when nothing drifts."""
    stale = [d for d in drift if d["state"] == "stale"]
    changed = [d for d in drift if d["state"] != "stale"]
    if not drift:
        return ""
    lines = ["[pin_drift]",
             "# Pins that differ from origin/main at build time (scripts/pin-drift.py, #1753).",
             "# state stale = the branch is behind main (likely not part of the change);",
             "#       changed = the branch moves the pin on purpose."]
    for d in stale + changed:
        lines.append(f'"{d["name"]}" = "{d["state"]}: image {d["image"][:12]}'
                     f' main {d["main"][:12]} ({d["path"]})"')
    return "\n".join(lines)


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--repo", default=".")
    ap.add_argument("--base", default="origin/main")
    ap.add_argument("--experiments", default="")
    ap.add_argument("--format", choices=["toml", "text"], default="toml")
    a = ap.parse_args()

    drift = compute_drift(a.repo, a.base, a.experiments.split())
    if drift is None:
        print(f"pin-drift: {a.base} is not available; no drift recorded", file=sys.stderr)
        return 0
    if a.format == "toml":
        section = toml_section(drift)
        if section:
            print(section)
    else:
        if not drift:
            print(f"every pin matches {a.base}")
        for d in drift:
            print(f"{d['state']:8} {d['name']}: image {d['image'][:12]} "
                  f"main {d['main'][:12]} ({d['path']})")
    return 0


if __name__ == "__main__":
    sys.exit(main())
