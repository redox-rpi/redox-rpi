#!/usr/bin/env python3
"""Tests for scripts/check-pkg-channel.py (#1295), without network."""

import importlib.util
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("channel", HERE / "check-pkg-channel.py")
channel = importlib.util.module_from_spec(spec)
spec.loader.exec_module(channel)

KEY = 'pkey = "aa"\n'
GOOD = (False, ["repo.toml", "base.pkgar"], KEY)
RELEASES = {
    "v0.11.0": GOOD,
    "v0.11.1": GOOD,
    "v0.11.2": GOOD,
    "v0.11.10": GOOD,
    "v0.12.0": GOOD,
    "v0.11.3": (True, ["repo.toml"], KEY),
    "v0.11.4": (False, ["base.pkgar"], KEY),
    "v0.11.5": (False, ["repo.toml"], 'pkey = "bb"\n'),
    "v0.11.6": (False, ["repo.toml"], None),
}
FILE = "channel/v0.11"
# name, path, before, after, a part of the expected problem (None: accepted)
CASES = [
    ("new file", FILE, None, "v0.11.0\n", None),
    ("next release", FILE, "v0.11.0\n", "v0.11.1\n", None),
    ("number, not text", FILE, "v0.11.2\n", "v0.11.10\n", None),
    ("no newline at the end", FILE, "v0.11.0\n", "v0.11.1", None),
    ("broken file repaired", FILE, "oops\n", "v0.11.1\n", None),
    ("lower number", FILE, "v0.11.2\n", "v0.11.1\n", "not higher"),
    ("same number", FILE, "v0.11.1\n", "v0.11.1", "not higher"),
    ("other minor version", FILE, "v0.11.1\n", "v0.12.0\n", "one line"),
    ("no release", FILE, "v0.11.1\n", "v0.11.9\n", "no published release"),
    ("pre-release", FILE, "v0.11.1\n", "v0.11.3\n", "pre-release"),
    ("no repo.toml", FILE, "v0.11.1\n", "v0.11.4\n", "no repo.toml"),
    ("other key", FILE, "v0.11.1\n", "v0.11.5\n", "public key"),
    ("no key", FILE, "v0.11.1\n", "v0.11.6\n", "public key"),
    ("deleted", FILE, "v0.11.1\n", None, "deleted"),
    ("empty", FILE, "v0.11.1\n", "", "one line"),
    ("two lines", FILE, "v0.11.0\n", "v0.11.1\nv0.11.2\n", "one line"),
    ("candidate", FILE, "v0.11.0\n", "v0.11.1-rc1\n", "one line"),
    ("leading zero", FILE, "v0.11.0\n", "v0.11.01\n", "one line"),
    ("other name", "channel/latest", None, "v0.11.1\n", "not a channel file"),
    ("release as name", "channel/v0.11.1", None, "v0.11.1\n", "not a channel file"),
    ("folder", "channel/v0.11/x", None, "v0.11.1\n", "not a channel file"),
]

failed = 0
for name, path, before, after, want in CASES:
    got = channel.problems(path, before, after, RELEASES.get, KEY)
    good = not got if want is None else len(got) == 1 and want in got[0]
    print("ok  " if good else "FAIL", name, "" if good else got)
    failed += not good

# The whole script on a clone: no channel file changed, then a bad name (which
# needs no network), then a commit that does not exist.
with tempfile.TemporaryDirectory() as clone:
    def git(*args):
        subprocess.run(["git", "-C", clone, "-c", "user.name=t", "-c", "user.email=t@example.com",
                        *args], check=True, capture_output=True)

    def run(base, head):
        return subprocess.run([HERE / "check-pkg-channel.py", clone, base, head],
                              capture_output=True).returncode

    git("init", "-q")
    for path in ("README.md", "other.md", "channel/latest"):
        (Path(clone) / path).parent.mkdir(exist_ok=True)
        (Path(clone) / path).write_text("v0.11.1\n")
        git("add", ".")
        git("commit", "-qm", path)
    for name, base, head, want in (("no channel file changed", "HEAD~2", "HEAD~1", 0),
                                   ("bad name in a commit", "HEAD~1", "HEAD", 1),
                                   ("unknown commit", "nothing", "HEAD", 2)):
        got = run(base, head)
        print("ok  " if got == want else "FAIL", name, "" if got == want else got)
        failed += got != want

sys.exit(1 if failed else 0)
