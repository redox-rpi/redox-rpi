#!/usr/bin/env python3
"""Check docs/experiments.md and the experiments' needs files (#1018).

Fails (exit 1) when:
- a directory under patches/experiments/ has no row in docs/experiments.md
  (a table row that links it, or its name in the "Now default patches"
  section);
- the page names an experiment that has no directory;
- a needs file names an experiment that does not exist, names one twice or
  itself, or is not complete: every experiment a needed one needs must be in
  the same file, before it (the files hold the whole list in build order,
  because CI reads them without following them further).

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
    for i, dep in enumerate(own):
        if dep == name:
            errors.append(f"{where}: lists {name} itself")
        elif dep not in dirs:
            errors.append(f"{where}: {dep} does not exist")
        else:
            for sub in needs(dep):
                if sub not in own[:i]:
                    errors.append(f"{where}: {dep} needs {sub}, so {sub} must come before {dep} here")

for e in errors:
    print(e)
if errors:
    sys.exit(1)
print(f"{len(dirs)} experiments, all on docs/experiments.md; needs files complete")
