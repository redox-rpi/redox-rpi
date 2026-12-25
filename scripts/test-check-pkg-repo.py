#!/usr/bin/env python3
"""Tests for scripts/check-pkg-repo.py's repo.toml completeness check.

The library check (--image) needs a real card image and pkgar, so it is not
tested here; this covers repo_toml() and check_contents(): the whole repository
passes, a stale entry (listed, file gone) fails, a missing .toml fails, and a
.pkgar no entry lists fails. Both the flat and the target-directory layout.
"""

import importlib.util
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("check_pkg_repo", HERE / "check-pkg-repo.py")
m = importlib.util.module_from_spec(spec)
spec.loader.exec_module(m)

failures = 0


def check(name, ok):
    global failures
    print(f"{'ok  ' if ok else 'FAIL'} {name}")
    if not ok:
        failures += 1


def make_repo(root, listed, files, flat=True):
    """Write a repo.toml listing <listed> and touch each path in <files>."""
    where = root if flat else root / m.TARGET
    where.mkdir(parents=True, exist_ok=True)
    lines = ['build_id = "test"', "", "[packages]"]
    lines += [f'{n} = "00"' for n in listed]
    (where / "repo.toml").write_text("\n".join(lines) + "\n")
    for f in files:
        (where / f).write_bytes(b"x")
    return where


def problems_of(root):
    toml_path = m.repo_toml(root)
    assert toml_path is not None, root
    return m.check_contents(toml_path)[2]


with tempfile.TemporaryDirectory() as tmp:
    tmp = Path(tmp)

    # A whole flat repository: every listed package has its two files, plus the
    # repository key, which is not a package.
    root = tmp / "whole"
    make_repo(root, ["a", "b"],
              ["a.pkgar", "a.toml", "b.pkgar", "b.toml", "id_ed25519.pub.toml"])
    check("whole repository has no problems", problems_of(root) == [])

    # A stale entry: b is listed, but its .pkgar is gone.
    root = tmp / "stale"
    make_repo(root, ["a", "b"], ["a.pkgar", "a.toml", "b.toml"])
    probs = problems_of(root)
    check("stale entry (missing .pkgar) is reported",
          len(probs) == 1 and "stale entry" in probs[0] and "b.pkgar" in probs[0])

    # A listed package missing its .toml.
    root = tmp / "notoml"
    make_repo(root, ["a"], ["a.pkgar"])
    probs = problems_of(root)
    check("missing .toml is reported",
          len(probs) == 1 and "a.toml" in probs[0])

    # A .pkgar no repo.toml entry lists: no client installs it.
    root = tmp / "orphan"
    make_repo(root, ["a"], ["a.pkgar", "a.toml", "c.pkgar", "c.toml"])
    probs = problems_of(root)
    check("unlisted .pkgar is reported",
          len(probs) == 1 and "not listed" in probs[0] and "c" in probs[0])

    # The target-directory layout (no --flat): repo.toml and files under
    # aarch64-unknown-redox/.
    root = tmp / "target"
    make_repo(root, ["a"], ["a.pkgar", "a.toml"], flat=False)
    check("target-directory layout is found and whole", problems_of(root) == [])

    # No repo.toml at all.
    root = tmp / "empty"
    root.mkdir()
    check("no repo.toml returns None", m.repo_toml(root) is None)

print("all pass" if not failures else f"{failures} FAILED")
sys.exit(1 if failures else 0)
