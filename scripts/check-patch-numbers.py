#!/usr/bin/env python3
"""Patch numbers that open pull requests add, against main and each other (#1470).

A pull request picks the next free patch number from main when it is made.
Two things go wrong later, and neither shows in the pull request's own CI,
which ran before:

- main gets the same number from another pull request (the branch is stale);
- two open pull requests take the same number (#1368, #1375 and #1346 all
  added patches/base/0267).

This script reads the open pull requests through the GitHub API (it never
checks out or runs their code) and, per patch directory (patches/<recipe>/,
patches/experiments/<name>/<recipe>/), compares the numbers each one adds:

- a number main already has, under another file name: conflict with main;
- a number another open pull request adds too, under another file name: the
  older pull request (lower number) keeps it, the newer one must move.

Usage:
  scripts/check-patch-numbers.py --pr N      check one pull request; exit 1 on
                                             a conflict (pull_request runs)
  scripts/check-patch-numbers.py --all       check every open pull request and
                                             main's own tree; exit 1 when any
                                             pull requests clash or main already
                                             carries a number twice (#1750)
  scripts/check-patch-numbers.py --all --report
                                             also set the commit status
                                             "patch-numbers" on each one's head
                                             and keep one comment on it current
                                             (push to main, schedule)
  scripts/check-patch-numbers.py --merge-next
                                             compare the open pull requests
                                             labeled merge-next with each other
                                             and main; names every clash in a
                                             job summary; exit 1 on a clash. Two
                                             that are fine alone still clash once
                                             both land (#1750); this checks the
                                             whole set about to merge
  scripts/check-patch-numbers.py --prs 1730,1731
                                             the same over an explicit list (a
                                             dry run of a known case)

Needs gh with a token (GH_TOKEN) and GITHUB_REPOSITORY or --repo. main's file
list comes from the API as well, so no checkout is needed.
"""

import argparse
import json
import os
import re
import subprocess
import sys

PATCH = re.compile(r"^(patches/(?:experiments/[^/]+/)?[^/]+)/(\d{4})-[^/]+\.patch$")
MARKER = "<!-- patch-numbers (#1470) -->"
CONTEXT = "patch-numbers"


def gh(*args, data=None):
    out = subprocess.run(["gh", "api", *args], input=data, capture_output=True, text=True)
    if out.returncode != 0:
        raise RuntimeError(f"gh api {' '.join(args)}: {out.stderr.strip()}")
    return out.stdout


def gh_json(*args):
    text = gh(*args)
    return json.loads(text) if text.strip() else None


def gh_pages(path):
    """All items of a paginated list endpoint."""
    text = gh("--paginate", "--slurp", path)
    return [item for page in json.loads(text) for item in page]


def numbers(paths):
    """{(directory, number): file name} for the patch files among paths.

    One path per number: a directory that already holds the same number twice
    keeps only the last here. Use duplicates() to see such a clash."""
    found = {}
    for path in paths:
        m = PATCH.match(path)
        if m:
            found[(m.group(1), m.group(2))] = path
    return found


def duplicates(paths):
    """{(directory, number): [file names]} for numbers used by more than one
    file. On main this means a clash has already landed (two pull requests
    each added the number while the other was not yet visible, #1750)."""
    found = {}
    for path in paths:
        m = PATCH.match(path)
        if m:
            found.setdefault((m.group(1), m.group(2)), []).append(path)
    return {key: sorted(paths) for key, paths in found.items() if len(paths) > 1}


def main_patches(repo):
    sha = gh_json(f"repos/{repo}/commits/main")["sha"]
    tree = gh_json(f"repos/{repo}/git/trees/{sha}?recursive=1")
    if tree.get("truncated"):
        raise RuntimeError("main's tree is too large for one API call")
    paths = [e["path"] for e in tree["tree"] if e["type"] == "blob"]
    return sha, numbers(paths), duplicates(paths)


def added_patches(repo, number):
    """Patch files the pull request adds (or renames to), against its base."""
    files = gh_pages(f"repos/{repo}/pulls/{number}/files?per_page=100")
    return numbers(f["filename"] for f in files if f["status"] in ("added", "renamed", "copied"))


def conflicts(prs, main):
    """{pr number: [message]} for every open pull request."""
    taken = {}  # (dir, number) -> [(pr, path)]
    for pr in sorted(prs):
        for key, path in prs[pr]["added"].items():
            taken.setdefault(key, []).append((pr, path))
    found = {pr: [] for pr in prs}
    for pr in prs:
        for key, path in sorted(prs[pr]["added"].items()):
            directory, num = key
            on_main = main.get(key)
            if on_main and on_main != path:
                found[pr].append(f"`{path}`: main already has `{on_main}`; take the next free number"
                                 f" in `{directory}/`")
                continue
            if on_main:
                continue  # the same file is on main already
            older = [(other, p) for other, p in taken[key] if other < pr and p != path]
            if older:
                other, p = older[0]
                found[pr].append(f"`{path}`: #{other} (older) adds `{p}` with the same number;"
                                 f" take another number in `{directory}/`")
    return found


def free_number(main, prs, directory):
    used = {int(n) for d, n in main if d == directory}
    for pr in prs.values():
        used |= {int(n) for d, n in pr["added"] if d == directory}
    return f"{max(used, default=0) + 1:04d}"


def body(pr, msgs, main, prs):
    lines = [MARKER, "**Patch numbers** (#1470): this pull request adds a patch number that is taken.", ""]
    lines += [f"- {m}" for m in msgs]
    dirs = sorted({d for (d, _n) in prs[pr]["added"]})
    lines += ["", "Next free number, counting main and all open pull requests: "
              + ", ".join(f"`{d}/` {free_number(main, prs, d)}" for d in dirs) + ".",
              "", "This comment is updated by `scripts/check-patch-numbers.py` on every push to main"
              " and twice a day, and removed once the conflict is gone."]
    return "\n".join(lines)


def report(repo, pr, info, msgs, main, prs):
    state = "failure" if msgs else "success"
    desc = (f"{len(msgs)} patch number(s) taken (#1470)" if msgs
            else "patch numbers free on main and among open pull requests")
    gh(f"repos/{repo}/statuses/{info['sha']}", "-f", f"state={state}", "-f", f"context={CONTEXT}",
       "-f", f"description={desc}", "--silent")
    comments = gh_pages(f"repos/{repo}/issues/{pr}/comments?per_page=100")
    mine = [c for c in comments if MARKER in (c.get("body") or "")]
    if msgs:
        text = body(pr, msgs, main, prs)
        if not mine:
            gh(f"repos/{repo}/issues/{pr}/comments", "-f", f"body={text}", "--silent")
        elif mine[0]["body"] != text:
            gh(f"repos/{repo}/issues/comments/{mine[0]['id']}", "-X", "PATCH", "-f", f"body={text}",
               "--silent")
    else:
        for c in mine:
            gh(f"repos/{repo}/issues/comments/{c['id']}", "-X", "DELETE", "--silent")


def merge_next_prs(repo):
    """Open pull request numbers labeled merge-next, the set about to land."""
    pulls = gh_pages(f"repos/{repo}/pulls?state=open&per_page=100")
    return sorted(p["number"] for p in pulls
                  if any(lbl["name"] == "merge-next" for lbl in p.get("labels", [])))


def summary(text):
    """Append to the GitHub job summary when running in Actions; else ignore."""
    path = os.environ.get("GITHUB_STEP_SUMMARY")
    if path:
        with open(path, "a") as f:
            f.write(text + "\n")


def cohort_report(repo, numbers, label):
    """Compare the patch numbers an explicit set of pull requests add, against
    main and each other, and name every clash in stdout and the job summary.
    #1730 and #1731 were each fine alone but both added base 0310 and merged
    seconds apart (#1750); this checks the whole set that is about to land.
    Exit 1 on a clash."""
    res = main_patches(repo)
    main_sha, main = res[0], res[1]  # tolerate a third value (#1753/#1752)
    prs = {n: {"sha": None, "added": added_patches(repo, n)} for n in numbers}
    found = conflicts(prs, main)
    named = ", ".join(f"#{n}" for n in numbers) or "none"
    print(f"{label} pull requests ({named}) vs main {main_sha[:8]}:")
    clashing = [pr for pr in numbers if found.get(pr)]
    if not clashing:
        print(f"no two of the {len(numbers)} add the same patch number")
        summary(f"### Patch numbers — {label} cohort\n\n"
                f"No two of the {len(numbers)} {label} pull requests ({named}) add the same "
                f"patch number.")
        return 0
    lines = []
    for pr in numbers:
        for m in found.get(pr, []):
            print(f"#{pr}: {m}")
            lines.append(f"- #{pr}: {m}")
    summary(f"### Patch numbers — {label} cohort: clash\n\n"
            f"Two or more {label} pull requests add the same patch number. Each marked "
            f"pull request must take the next free number before it merges — two that are "
            f"fine alone still clash once both land (#1470, #1750).\n\n" + "\n".join(lines))
    return 1


def main_():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    g = ap.add_mutually_exclusive_group(required=True)
    g.add_argument("--pr", type=int)
    g.add_argument("--all", action="store_true")
    g.add_argument("--merge-next", action="store_true",
                   help="compare the open pull requests labeled merge-next with each other")
    g.add_argument("--prs", help="compare an explicit comma-separated list of pull requests")
    ap.add_argument("--report", action="store_true")
    ap.add_argument("--repo", default=os.environ.get("GITHUB_REPOSITORY", "redox-rpi/redox-rpi"))
    a = ap.parse_args()
    if a.report and not a.all:
        ap.error("--report goes with --all")

    if a.merge_next or a.prs:
        numbers = (merge_next_prs(a.repo) if a.merge_next
                   else [int(x) for x in a.prs.replace(",", " ").split()])
        return cohort_report(a.repo, numbers, "merge-next" if a.merge_next else "listed")

    main_sha, main, main_dupes = main_patches(a.repo)
    pulls = gh_pages(f"repos/{a.repo}/pulls?state=open&per_page=100")
    prs = {p["number"]: {"sha": p["head"]["sha"], "added": added_patches(a.repo, p["number"])}
           for p in pulls}
    if a.pr is not None and a.pr not in prs:
        # A closed pull request, or one GitHub does not list yet: check it alone.
        prs[a.pr] = {"sha": None, "added": added_patches(a.repo, a.pr)}
    found = conflicts(prs, main)
    print(f"main {main_sha[:8]}: {len(main)} patch numbers; {len(pulls)} open pull requests,"
          f" {sum(1 for p in prs.values() if p['added'])} add patches")

    # main's own tree must hold each number once. Two pull requests that each
    # added it (while the other was not yet visible) can both merge and only
    # then clash; nothing re-checks on merge, so catch it here (#1750).
    for (directory, num), paths in sorted(main_dupes.items()):
        print(f"main: {' and '.join(paths)} both use number {num} in `{directory}/` — renumber one")

    todo = [a.pr] if a.pr is not None else sorted(prs)
    bad = 0
    for pr in todo:
        msgs = found[pr]
        for m in msgs:
            print(f"#{pr}: {m}")
        bad += bool(msgs)
        if a.report:
            try:
                report(a.repo, pr, prs[pr], msgs, main, prs)
            except RuntimeError as e:  # one pull request must not stop the others
                print(f"#{pr}: could not report: {e}", file=sys.stderr)
    if not bad and not main_dupes:
        print("no patch number is taken twice")
    # --pr: fail on this pull request's own conflict (the gating this-pr job).
    # --all (push to main, schedule): fail when any open pull request clashes
    # or main itself already carries a number twice, so the workflow goes red
    # right after the merge that creates the clash, not only on the next PR.
    if a.pr is not None:
        return 1 if found[a.pr] else 0
    return 1 if bad or main_dupes else 0


if __name__ == "__main__":
    sys.exit(main_())
