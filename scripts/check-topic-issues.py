#!/usr/bin/env python3
"""Warn about closed issues and merged PRs still under In progress or Next.

Usage:
    scripts/check-topic-issues.py [--repo owner/name] [pages ...]

Reads the docs/topics/ pages (default: all but README.md), takes every
link to an issue or pull request of the repository under the sections
"In progress" and "Next", and asks GitHub (through `gh`) which of them are
closed or merged. Bare "#123" is not counted: in these pages it is often a
Pi test row or a number in another repository.

The rule: when an issue closes, it leaves In progress and Next of its topic
page (CONTRIBUTING.md, "Topics and issues"). Prints one warning per item (a
GitHub annotation in Actions) and a table to $GITHUB_STEP_SUMMARY when that
is set. Always exits 0 for warnings; exits 1 only if GitHub can't be read.
"""

import argparse
import glob
import json
import os
import re
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SECTIONS = ("In progress", "Next")


def links(path, repo):
    """(line number, kind, number) for each issue/PR link under SECTIONS."""
    pat = re.compile(r"github\.com/" + re.escape(repo) + r"/(issues|pull)/(\d+)")
    found, section, seen = [], None, set()
    with open(path, encoding="utf-8") as f:
        for num, line in enumerate(f, 1):
            if line.startswith("## "):
                section = line[3:].strip()
                continue
            if section not in SECTIONS:
                continue
            for kind, n in pat.findall(line):
                if int(n) not in seen:
                    seen.add(int(n))
                    found.append((num, section, int(n)))
    return found


def states(repo):
    """Number -> (state, title) for every issue and PR that is not open."""
    out = {}
    for cmd, closed in ((["issue", "list", "--state", "closed"], "CLOSED"),
                        (["pr", "list", "--state", "merged"], "MERGED"),
                        (["pr", "list", "--state", "closed"], None)):
        res = subprocess.run(["gh", *cmd, "-R", repo, "-L", "5000",
                              "--json", "number,state,title"],
                             capture_output=True, text=True)
        if res.returncode != 0:
            sys.exit(f"gh {' '.join(cmd)}: {res.stderr.strip()}")
        for item in json.loads(res.stdout):
            out.setdefault(item["number"], (closed or item["state"], item["title"]))
    return out


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--repo", default="redox-rpi/redox-rpi")
    ap.add_argument("pages", nargs="*")
    args = ap.parse_args()
    pages = args.pages or sorted(
        p for p in glob.glob(os.path.join(ROOT, "docs", "topics", "*.md"))
        if os.path.basename(p) != "README.md")
    done = states(args.repo)
    gh = os.environ.get("GITHUB_ACTIONS") == "true"
    rows = []
    for page in pages:
        rel = os.path.relpath(page, ROOT)
        for line, section, n in links(page, args.repo):
            if n in done:
                state, title = done[n]
                rows.append((rel, line, section, n, state, title))
                msg = f"#{n} is {state.lower()} but still under {section}: {title}"
                print(f"::warning file={rel},line={line},title=Topic page::{msg}"
                      if gh else f"{rel}:{line}: {msg}")
    print(f"{len(rows)} closed or merged items under {' / '.join(SECTIONS)}"
          f" in {len({r[0] for r in rows})} pages")
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary and rows:
        with open(summary, "a", encoding="utf-8") as f:
            f.write("### Closed issues still on topic pages\n\n"
                    "| Page | Line | Section | Item | State |\n|---|---|---|---|---|\n")
            for rel, line, section, n, state, title in rows:
                f.write(f"| {rel} | {line} | {section} | #{n} {title} | {state} |\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
