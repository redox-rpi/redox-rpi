#!/usr/bin/env python3
"""Host test for scripts/package-origins.py (#1361).

    scripts/test-package-origins.py

clean() removes a copied-in patch file the recipe no longer lists. It found
the file by its basename but compared against the raw [source] patches
entries, so a patch the recipe listed with a leading ./ did not match and was
wrongly removed; the recipe then cooked without it. The fix reduces the listed
entries to basenames too. This checks a ./-listed patch is kept, an unlisted
one is removed, and a recipe's own tracked patch is never touched.
"""
import importlib.util
import os
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location(
    "package_origins", os.path.join(HERE, "package-origins.py"))
po = importlib.util.module_from_spec(spec)
spec.loader.exec_module(po)

fails = 0


def check(cond, msg):
    global fails
    print(("PASS " if cond else "FAIL ") + msg)
    if not cond:
        fails += 1


# listed_patches reduces ./-prefixed and plain entries to basenames.
with tempfile.TemporaryDirectory() as d:
    recipe = os.path.join(d, "r")
    os.makedirs(recipe)
    with open(os.path.join(recipe, "recipe.toml"), "w") as f:
        f.write('[source]\npatches = ["./a.patch", "b.patch"]\n')
    check(po.listed_patches(recipe) == {"a.patch", "b.patch"},
          "listed_patches strips the ./ prefix")

# clean() keeps a ./-listed untracked patch, removes an unlisted untracked
# one, and never removes a tracked patch.
with tempfile.TemporaryDirectory() as d:
    old = os.getcwd()
    try:
        os.chdir(d)
        subprocess.run(["git", "init", "-q"], check=True)
        subprocess.run(["git", "config", "user.email", "t@example.invalid"], check=True)
        subprocess.run(["git", "config", "user.name", "t"], check=True)
        rel = "web/foo"
        recipe = os.path.join("recipes", rel)
        os.makedirs(recipe)
        with open(os.path.join(recipe, "recipe.toml"), "w") as f:
            f.write('[source]\npatches = ["./keep.patch", "tracked.patch"]\n')
        for name in ("keep.patch", "stale.patch", "tracked.patch"):
            open(os.path.join(recipe, name), "w").close()
        # Only tracked.patch is committed; keep.patch and stale.patch are the
        # copied-in, untracked ones clean() may remove.
        subprocess.run(["git", "add", os.path.join(recipe, "tracked.patch")], check=True)
        subprocess.run(["git", "commit", "-qm", "init"], check=True)
        po.clean(rel)
        check(os.path.exists(os.path.join(recipe, "keep.patch")),
              "clean keeps a ./-listed patch (#1361)")
        check(not os.path.exists(os.path.join(recipe, "stale.patch")),
              "clean removes an unlisted untracked patch")
        check(os.path.exists(os.path.join(recipe, "tracked.patch")),
              "clean keeps a tracked patch")
    finally:
        os.chdir(old)

if fails:
    print(f"{fails} failed")
    sys.exit(1)
print("all passed")
