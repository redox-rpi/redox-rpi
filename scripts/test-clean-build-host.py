#!/usr/bin/env python3
"""Host test for scripts/clean-build-host.py (#1791).

    scripts/test-clean-build-host.py

Builds a throwaway build-host root (scratch/ and work/ with real git clones of a
local bare "origin", no network) and drives clean-build-host over it. Every rule
of the issue gets one case that is removed and one that stays:

  * scratch stale vs changed within the window
  * a path named in an open pi-tests row stays
  * a path in use by a process stays
  * a symlink entry stays (old on purpose, to prove the guard beats the clock)
  * a work checkout whose PR is merged, clean and pushed goes; one with
    uncommitted changes, an open/absent PR, or an unpushed commit stays
  * a dry run changes nothing on disk
  * with the queue or GitHub unreadable the guard removes nothing
  * trash older than the window is purged; newer trash stays

The pull-request lookup, the queue read, the GitHub probe and the process scan
are replaced with fakes, so the test needs no network and no gh.
"""
import contextlib
import importlib.util
import io
import os
import subprocess
import sys
import tempfile
import time
from pathlib import Path

HERE = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location(
    "clean_build_host", os.path.join(HERE, "clean-build-host.py"))
cb = importlib.util.module_from_spec(spec)
spec.loader.exec_module(cb)

fails = 0


def check(cond, msg):
    global fails
    print(("PASS " if cond else "FAIL ") + msg)
    if not cond:
        fails += 1


def git(root, *args):
    subprocess.run(["git", "-C", str(root), *args], check=True,
                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def set_tree_mtime(path, t):
    os.utime(path, (t, t))
    for dirpath, dirnames, filenames in os.walk(path):
        for name in dirnames + filenames:
            p = os.path.join(dirpath, name)
            if not os.path.islink(p):
                os.utime(p, (t, t))


NOW = 1_800_000_000.0          # fixed clock for the run
OLD = NOW - 30 * 86400         # well past the 7-day window
RECENT = NOW - 1 * 86400       # inside the window


# --- pure helpers ------------------------------------------------------------
check(cb.queue_open_text("a\nb\n## Done\nc\n") == "a\nb",
      "queue_open_text: drops everything from the Done heading")
check(cb.path_is_protected("/r/work/foo",
                           {"/r/work/foo/bar"}),
      "path_is_protected: a child named in a row protects the parent")
check(cb.path_is_protected("/r/work/foo/bar",
                           {"/r/work/foo"}),
      "path_is_protected: a parent named in a row protects the child")
check(not cb.path_is_protected("/r/work/other", {"/r/work/foo"}),
      "path_is_protected: an unrelated path is not protected")

_qp = cb.queue_protected_paths("run `~/redox/work/keepme/` now", "/root")
check(os.path.join(os.path.expanduser("~"), "redox/work/keepme") in _qp,
      "queue_protected_paths: expands ~ in a backtick path")


# --- end to end --------------------------------------------------------------
def build_root(tmp):
    root = Path(tmp) / "redox"
    (root / "scratch").mkdir(parents=True)
    (root / "work").mkdir(parents=True)
    # folders that must never be touched
    (root / "repos" / "untouchable").mkdir(parents=True)
    set_tree_mtime(root / "repos" / "untouchable", OLD)

    # scratch entries
    s = root / "scratch"
    (s / "topicA" / "old").mkdir(parents=True)
    (s / "topicA" / "old" / "f").write_text("x")
    set_tree_mtime(s / "topicA" / "old", OLD)
    (s / "topicA" / "fresh").mkdir(parents=True)
    (s / "topicA" / "fresh" / "f").write_text("x")
    set_tree_mtime(s / "topicA" / "fresh", RECENT)
    (s / "topicB" / "protected").mkdir(parents=True)   # named in the queue
    set_tree_mtime(s / "topicB" / "protected", OLD)
    (s / "topicC" / "inuse").mkdir(parents=True)       # held by a process
    set_tree_mtime(s / "topicC" / "inuse", OLD)
    (s / "topicD").mkdir(parents=True)
    os.symlink("/etc", s / "topicD" / "link")          # symlink entry
    os.utime(s / "topicD" / "link", (OLD, OLD), follow_symlinks=False)

    # a bare "origin" with the branches the work clones track
    origin = Path(tmp) / "origin.git"
    git(Path(tmp), "init", "-q", "--bare", str(origin))
    seed = Path(tmp) / "seed"
    git(Path(tmp), "init", "-q", "-b", "main", str(seed))
    git(seed, "config", "user.email", "t@localhost")
    git(seed, "config", "user.name", "t")
    (seed / "a").write_text("1")
    git(seed, "add", "-A")
    git(seed, "commit", "-q", "-m", "base")
    git(seed, "remote", "add", "origin", str(origin))
    for br in ("feat-merged", "feat-wt", "feat-dirty",
               "feat-open", "feat-nopr", "feat-unpushed"):
        git(seed, "branch", "-f", br, "main")
    git(seed, "push", "-q", "origin", "--all")

    def clone(name, branch):
        d = root / "work" / name
        git(Path(tmp), "clone", "-q", str(origin), str(d))
        git(d, "config", "user.email", "t@localhost")
        git(d, "config", "user.name", "t")
        git(d, "checkout", "-q", branch)
        return d

    clone("merged-clean", "feat-merged")         # goes
    dirty = clone("merged-dirty", "feat-dirty")  # stays: uncommitted
    (dirty / "a").write_text("changed")
    clone("open-pr", "feat-open")                # stays: PR open
    clone("no-pr", "feat-nopr")                  # stays: no PR
    unp = clone("unpushed", "feat-unpushed")     # stays: commit not pushed
    (unp / "b").write_text("2")
    git(unp, "add", "-A")
    git(unp, "commit", "-q", "-m", "local only")
    prot = clone("keepme", "feat-merged")        # stays: named in the queue
    # a linked worktree (.git file, not a dir) on a merged branch -> goes
    wt = root / "work" / "wt-merged"
    git(root / "work" / "merged-clean", "worktree", "add", "-q",
        str(wt), "feat-wt")
    git(wt, "config", "user.email", "t@localhost")
    git(wt, "config", "user.name", "t")
    return root, prot


PR = {
    "feat-merged": "MERGED",
    "feat-wt": "MERGED",
    "feat-dirty": "MERGED",
    "feat-open": "OPEN",
    "feat-nopr": None,
    "feat-unpushed": "CLOSED",
}


def run(root, queue_text, gh_ok, used, *extra):
    cb.read_queue = lambda q: queue_text
    cb.github_reachable = lambda: gh_ok
    cb.pr_state_via_gh = lambda path, branch: PR.get(branch)
    cb.process_paths = lambda: set(used)
    buf = io.StringIO()
    with contextlib.redirect_stdout(buf):
        rc = cb.main(["--root", str(root), "--now", str(NOW), *extra])
    return rc, buf.getvalue()


with tempfile.TemporaryDirectory() as tmp:
    tmp = os.path.realpath(tmp)   # match the script's root.resolve()
    root, prot = build_root(tmp)
    queue = (f"| 9 | test | me | img | `{prot}` | on the Pi |\n"
             f"| 8 | t2 | me | img | keep `{root}/scratch/topicB/protected` |"
             f" on the Pi |\n## Done\n")
    used = {str(root / "scratch" / "topicC" / "inuse")}

    # ---- dry run: correct verdicts, nothing changed on disk ----
    rc, out = run(root, queue, True, used)
    check(rc == 0, "dry run exits 0")
    check("mode=DRY RUN" in out, "dry run announces DRY RUN")
    check("would remove [scratch] scratch/topicA/old" in out,
          "scratch stale is listed to remove")
    check("would remove [work] work/merged-clean" in out,
          "merged+clean+pushed work is listed to remove")
    check("would remove [work] work/wt-merged" in out,
          "merged+clean worktree (.git file) is listed to remove")

    def kept_reason(text, rel):
        for line in text.splitlines():
            if f"] {rel}  — " in line:
                return line.split("— ", 1)[1]
        return None

    check("would remove [scratch] scratch/topicA/fresh" not in out,
          "fresh scratch is not removed")
    for rel, why in [("scratch/topicA/fresh", "changed within"),
                     ("scratch/topicB/protected", "open pi-tests row"),
                     ("scratch/topicC/inuse", "in use by a running process"),
                     ("scratch/topicD/link", "symlink")]:
        r = kept_reason(out, rel)
        check(r is not None and why in r, f"{rel} stays ({why})")
    for rel, why in [("work/merged-dirty", "uncommitted"),
                     ("work/open-pr", "PR OPEN"),
                     ("work/no-pr", "not found"),
                     ("work/unpushed", "not on GitHub"),
                     ("work/keepme", "open pi-tests row")]:
        r = kept_reason(out, rel)
        check(r is not None and why in r, f"{rel} stays ({why})")

    check((root / "scratch" / "topicA" / "old").exists(),
          "dry run left the stale scratch entry in place")
    check((root / "work" / "merged-clean").exists(),
          "dry run left the merged checkout in place")
    check(not (root / ".trash").exists(),
          "dry run created no trash")

    # ---- guard: GitHub unreadable -> nothing removed ----
    rc, out = run(root, queue, False, used, "--remove")
    check("GUARD" in out and "GitHub could not be read" in out,
          "guard trips when GitHub is unreadable")
    check("mode=DRY RUN" in out,
          "guard forces dry-run mode even with --remove")
    check((root / "work" / "merged-clean").exists() and
          not (root / ".trash").exists(),
          "guard removed nothing")

    # ---- guard: queue unreadable -> nothing removed ----
    rc, out = run(root, None, True, used, "--remove")
    check("the pi-tests queue could not be read" in out,
          "guard trips when the queue is unreadable")

    # ---- real removal ----
    rc, out = run(root, queue, True, used, "--remove")
    check(rc == 0 and "mode=REMOVE" in out, "remove run announces REMOVE")
    check(not (root / "scratch" / "topicA" / "old").exists(),
          "stale scratch entry was moved out")
    check(not (root / "work" / "merged-clean").exists(),
          "merged checkout was moved out")
    check(not (root / "work" / "wt-merged").exists(),
          "merged worktree was moved out")
    check((root / "scratch" / "topicA" / "fresh").exists(),
          "fresh scratch entry stayed")
    check((root / "work" / "merged-dirty").exists() and
          (root / "work" / "unpushed").exists() and
          (root / "work" / "keepme").exists(),
          "dirty, unpushed and queue-named checkouts stayed")
    check((root / "repos" / "untouchable").exists(),
          "nothing outside scratch/ and work/ was touched")
    # moved, not deleted: recoverable from the trash
    moved = list((root / ".trash").rglob("old/f"))
    check(moved and moved[0].read_text() == "x",
          "removed content is recoverable from the trash")
    logtext = (root / ".trash" / "clean-build-host.log").read_text()
    check("\tremove\tscratch/topicA/old\t" in logtext and
          "\tremove\twork/merged-clean\t" in logtext,
          "each move is one log line with path and reason")

    # ---- trash purge: old date goes, recent date stays ----
    old_day = time.strftime("%Y-%m-%d", time.localtime(NOW - 10 * 86400))
    new_day = time.strftime("%Y-%m-%d", time.localtime(NOW))
    (root / ".trash" / old_day / "x").mkdir(parents=True, exist_ok=True)
    (root / ".trash" / new_day).mkdir(parents=True, exist_ok=True)
    rc, out = run(root, queue, True, used, "--remove")
    check(not (root / ".trash" / old_day).exists(),
          "trash older than the window is purged")
    check((root / ".trash" / new_day).exists(),
          "trash inside the window stays")


print()
if fails:
    print(f"{fails} check(s) failed")
    sys.exit(1)
print("all checks passed")
