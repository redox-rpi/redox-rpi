#!/usr/bin/env python3
"""Experiments that name only closed issues (#693, part 2). Report only.

An issue closes when its fix is in the default build (PMP, #692). An
experiment whose README.md and config.toml comments name issues that are all
closed is therefore a candidate: fold what it still carries into the default
patches, keep it as a test-only helper, or drop it. Bug #205 stayed closed
while its fix lived only in experiment sig-pipe (#690); this list finds such
cases every week.

For each directory under patches/experiments/ the script collects the issue
references of this repository (#N, .../redox-rpi/redox-rpi/issues/N; not
other-repo forms such as apps#3 or rof#59) from README.md and the comment
lines of config.toml, asks GitHub for their state, and prints a Markdown
report:

- experiments whose issue references are all closed (the candidates), with
  the image configs that use them;
- experiments that name no issue at all.

Experiments that docs/experiments.md lists under "Now default patches"
(stubs kept so old build commands work; also "Now part of", "Retired") are
counted apart, not as candidates: their fold is done.

Never changes anything and always exits 0 (2 when GitHub cannot be asked).

Usage: scripts/report-closed-experiments.py [--repo owner/name] [<repository root>]
Needs gh with a token (GH_TOKEN).
"""

import argparse
import json
import os
import re
import subprocess
import sys

REF = re.compile(r"(?<![\w/#])#(\d{1,5})\b|github\.com/redox-rpi/redox-rpi/issues/(\d+)")
IMAGE_CONFIGS = ["config/stable-image.conf", "config/stable-image-pi400.conf",
                 "config/visit-images.conf", "config/test-experiments.conf"]


def refs(exp_path):
    texts = []
    readme = os.path.join(exp_path, "README.md")
    if os.path.exists(readme):
        texts.append(open(readme, encoding="utf-8").read())
    config = os.path.join(exp_path, "config.toml")
    if os.path.exists(config):
        texts.append("\n".join(l for l in open(config, encoding="utf-8") if l.lstrip().startswith("#")))
    found = []
    for text in texts:
        for m in REF.finditer(text):
            n = int(m.group(1) or m.group(2))
            if n not in found:
                found.append(n)
    return found


def issue_states(repo):
    """Issue number -> (state, state reason). Pull requests are not in it."""
    res = subprocess.run(["gh", "issue", "list", "-R", repo, "--state", "all", "-L", "10000",
                          "--json", "number,state,stateReason"], capture_output=True, text=True)
    if res.returncode != 0:
        print(f"gh issue list: {res.stderr.strip()}", file=sys.stderr)
        sys.exit(2)
    return {i["number"]: (i["state"], i.get("stateReason") or "") for i in json.loads(res.stdout)}


def default_stubs(root):
    """Names docs/experiments.md lists in its "Now default patches" section."""
    names, inside = set(), False
    for line in open(os.path.join(root, "docs", "experiments.md"), encoding="utf-8"):
        if line.startswith("## "):
            inside = line.startswith("## Now default patches")
        elif inside:
            found = re.findall(r"`([\w.-]+)`", line)
            if line.startswith("Now part of"):
                found = found[1:]  # "Now part of `sound`: ...": sound itself is no stub
            names |= set(found)
    return names


def used_in(root):
    """Experiment -> config files that name it with --experiment (or as a line
    of test-experiments.conf)."""
    users = {}
    for rel in IMAGE_CONFIGS:
        path = os.path.join(root, rel)
        if not os.path.exists(path):
            continue
        text = re.sub(r"#.*", "", open(path, encoding="utf-8").read())
        names = re.findall(r"--experiment[ =]+([\w.-]+)", text)
        if rel.endswith("test-experiments.conf"):
            names += [l.split()[0] for l in text.splitlines() if l.split()]
        for name in set(names):
            users.setdefault(name, []).append(os.path.basename(rel))
    return users


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("root", nargs="?", default=os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
    ap.add_argument("--repo", default=os.environ.get("GITHUB_REPOSITORY", "redox-rpi/redox-rpi"))
    a = ap.parse_args()
    exp_dir = os.path.join(a.root, "patches", "experiments")
    states = issue_states(a.repo)
    users = used_in(a.root)
    parked = set()
    parked_path = os.path.join(exp_dir, "parked.txt")
    if os.path.exists(parked_path):
        parked = {l.split()[0] for l in open(parked_path) if l.split() and not l.startswith("#")}

    stubs = default_stubs(a.root)
    candidates, unnamed, folded = [], [], []
    names = sorted(d for d in os.listdir(exp_dir) if os.path.isdir(os.path.join(exp_dir, d)))
    for name in names:
        issues = [n for n in refs(os.path.join(exp_dir, name)) if n in states]
        if name in stubs:
            folded.append(name)
        elif not issues:
            unnamed.append(name)
        elif all(states[n][0] == "CLOSED" for n in issues):
            candidates.append((name, issues))

    print("## Experiments that name only closed issues (#693)")
    print()
    print(f"{len(names)} experiments; {len(candidates)} name only closed issues, {len(unnamed)} name no issue,"
          f" {len(folded)} are default already (docs/experiments.md, not counted)."
          " Each candidate: fold what it carries into the default patches, keep it as a test-only"
          " helper (say so in its README), or drop it. Report only; nothing is changed.")
    print()
    if candidates:
        print("| Experiment | Closed issues it names | Used by | Note |")
        print("|---|---|---|---|")
        for name, issues in candidates:
            closed = ", ".join(f"#{n}" + (" (not planned)" if states[n][1] == "NOT_PLANNED" else "")
                               for n in issues)
            used = ", ".join(sorted(users.get(name, []))) or "-"
            notes = []
            if os.path.exists(os.path.join(exp_dir, name, "test-only")):
                notes.append("test-only")
            if name in parked:
                notes.append("parked")
            print(f"| [{name}](https://github.com/{a.repo}/tree/main/patches/experiments/{name}) | {closed} | {used} | {', '.join(notes) or ''} |")
        print()
    if unnamed:
        print("**Naming no issue:** " + ", ".join(f"`{n}`" for n in unnamed))
    return 0


if __name__ == "__main__":
    sys.exit(main())
