#!/usr/bin/env python3
"""Check docs/experiments.md and the experiments' needs files (#1018).

Fails (exit 1) when:
- a directory under patches/experiments/ has no row in docs/experiments.md
  (a table row that links it, or its name in the "Now default patches"
  section);
- the page names an experiment that has no directory;
- a needs file names an experiment that does not exist, names one twice or
  itself, or the needs form a cycle (the build and the recipe-list CI resolve
  needs transitively with scripts/experiment-needs.sh, so a cycle would never
  terminate; #1476).

Usage: scripts/check-experiments.py [<repository root>]
"""

import os
import re
import sys

root = sys.argv[1] if len(sys.argv) > 1 else os.path.join(os.path.dirname(__file__), "..")
exp_dir = os.path.join(root, "patches", "experiments")
doc_path = os.path.join(root, "docs", "experiments.md")

dirs = sorted(d for d in os.listdir(exp_dir) if os.path.isdir(os.path.join(exp_dir, d)))
errors = []

# Names on the page: table rows link the directory; the "Now default
# patches" section names them in backticks.
listed = set()
section = ""
for n, line in enumerate(open(doc_path, encoding="utf-8"), 1):
    if line.startswith("## "):
        section = line[3:].strip()
    for name in re.findall(r"\(\.\./patches/experiments/([^/)]+)/?\)", line):
        if line.startswith("|"):
            listed.add(name)
            if name not in dirs:
                errors.append(f"docs/experiments.md:{n}: row for {name}, but patches/experiments/{name}/ does not exist")
    if section.startswith("Now default patches") and not line.startswith("|"):
        for name in re.findall(r"`([a-z0-9][a-z0-9-]*)`", line):
            listed.add(name)
            if name not in dirs:
                errors.append(f"docs/experiments.md:{n}: {name} listed as default, but patches/experiments/{name}/ does not exist")

for name in dirs:
    if name not in listed:
        errors.append(f"patches/experiments/{name}/: no row in docs/experiments.md")


def needs(name):
    path = os.path.join(exp_dir, name, "needs")
    if not os.path.exists(path):
        return []
    return [w for line in open(path, encoding="utf-8")
            for w in line.split("#", 1)[0].split()]


for name in dirs:
    own = needs(name)
    where = f"patches/experiments/{name}/needs"
    if len(set(own)) != len(own):
        errors.append(f"{where}: an experiment is listed twice")
    for dep in own:
        if dep == name:
            errors.append(f"{where}: lists {name} itself")
        elif dep not in dirs:
            errors.append(f"{where}: {dep} does not exist")

# The needs graph must be acyclic: the build and the recipe-list CI resolve
# needs transitively (scripts/experiment-needs.sh), so a cycle never ends.
# A file may list only its direct needs; it need not repeat a need's needs.
colour = {}  # experiment -> "grey" while on the current path, "black" when done


def check_acyclic(name, stack):
    colour[name] = "grey"
    stack = stack + [name]
    for dep in needs(name):
        if dep not in dirs:
            continue  # the missing-experiment error is reported above
        if colour.get(dep) == "grey":
            cycle = stack[stack.index(dep):] + [dep]
            errors.append(f"patches/experiments/{name}/needs: the needs form a cycle: {' -> '.join(cycle)}")
        elif dep not in colour:
            check_acyclic(dep, stack)
    colour[name] = "black"


for name in dirs:
    if name not in colour:
        check_acyclic(name, [])

# A recipe that more than one experiment overlays must be the same in each
# when a build may name them in any order: the one named last counts.
SHARED = {"libs/sdl1-mixer": ["orbital-apps", "tuxtype"],  # #903
          "libs/sdl1": ["sdl1-orbital", "orbital-apps"]}  # #1701


def files(d):
    out = {}
    for base, _, names in os.walk(d):
        for n in names:
            f = os.path.join(base, n)
            with open(f, "rb") as fh:
                out[os.path.relpath(f, d)] = fh.read()
    return out


for recipe, owners in SHARED.items():
    first = owners[0]
    want = files(os.path.join(exp_dir, first, "recipes", recipe))
    for other in owners[1:]:
        if files(os.path.join(exp_dir, other, "recipes", recipe)) != want:
            errors.append(f"patches/experiments/{other}/recipes/{recipe} differs from {first}'s: keep the two the same (#903)")

for e in errors:
    print(e)
if errors:
    sys.exit(1)
print(f"{len(dirs)} experiments, all on docs/experiments.md; needs files valid and acyclic")
