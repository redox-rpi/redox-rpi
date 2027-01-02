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
import types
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


# The clock is set 30 days ahead of real time, so the real ctime of every file
# created here is already "old" (point 4: change = newer of mtime and ctime).
# A "fresh" entry then needs a future mtime to stay inside the window.
NOW = time.time() + 30 * 86400
OLD = NOW - 60 * 86400          # well past the 7-day window
RECENT = NOW - 1 * 86400        # inside the window


def rev(path, ref="HEAD"):
    p = subprocess.run(["git", "-C", str(path), "rev-parse", ref],
                       capture_output=True, text=True)
    return p.stdout.strip()


# --- pure helpers ------------------------------------------------------------
check(cb.queue_open_text("a\nb\n## Done\nc\n") == "a\nb",
      "queue_open_text: drops everything from the Done heading")
check(cb.path_is_protected("/r/work/foo", {"/r/work/foo/bar"}),
      "path_is_protected: a child named in a row protects the parent")
check(cb.path_is_protected("/r/work/foo/bar", {"/r/work/foo"}),
      "path_is_protected: a parent named in a row protects the child")
check(not cb.path_is_protected("/r/work/other", {"/r/work/foo"}),
      "path_is_protected: an unrelated path is not protected")

_qp = cb.queue_protected_paths("run `~/redox/work/keepme/` now", "/root")
check(os.path.join(os.path.expanduser("~"), "redox/work/keepme") in _qp,
      "queue_protected_paths: expands ~ in a backtick path")
check("/root/image/t1450" in cb.queue_protected_paths("img `image/t1450`", "/root"),
      "queue_protected_paths: recognises an image/ path (the host's test-image folder)")

# a token that is the root, above it, or a bare top folder must not protect
# everything below it (redoxdev: a row held `/home`, keeping every entry).
_R = "/home/zehrer/redox"
check(cb.queue_protected_paths("the layout under /home is ...", _R) == set(),
      "queue_protected_paths: /home (a parent of the root) is ignored")
check(cb.queue_protected_paths(f"see `{_R}` and `{_R}/scratch` and `{_R}/work`",
                               _R) == set(),
      "queue_protected_paths: the root and the bare top folders are ignored")
check(f"{_R}/scratch/relibc-ssh/1793" in
      cb.queue_protected_paths(f"keep `{_R}/scratch/relibc-ssh/1793`", _R),
      "queue_protected_paths: a named topic path is still protected")

# point 3: a process must be at or below the path, not above it
check(cb.path_in_use("/r/scratch/t/x", {"/r/scratch/t/x"}),
      "path_in_use: a process at the path counts (stays)")
check(cb.path_in_use("/r/scratch/t/x", {"/r/scratch/t/x/sub/file"}),
      "path_in_use: a process inside the path counts (stays)")
check(not cb.path_in_use("/r/scratch/t/x", {"/r", "/r/scratch/t"}),
      "path_in_use: a process only in a parent does not count (goes)")

# point 4: the change time is the newer of mtime and ctime
_st = lambda m, c: types.SimpleNamespace(st_mtime=m, st_ctime=c)
check(cb._change_time(_st(OLD, NOW)) == NOW,
      "change_time: a cp -p copy (old mtime, fresh ctime) reads as fresh (stays)")
check(cb._change_time(_st(OLD, OLD)) == OLD,
      "change_time: a genuinely old file reads as old (goes)")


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
    set_tree_mtime(s / "topicA" / "fresh", RECENT)   # future mtime -> inside window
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
    base = rev(seed)
    for br in ("feat-merged", "feat-wt", "feat-wthost", "feat-dirty",
               "feat-open", "feat-nopr"):
        git(seed, "branch", "-f", br, "main")
    # feat-squash and feat-advanced carry their own commit
    for br, f in (("feat-squash", "s"), ("feat-advanced", "adv")):
        git(seed, "checkout", "-q", "-b", br, "main")
        (seed / f).write_text("1")
        git(seed, "add", "-A")
        git(seed, "commit", "-q", "-m", br)
    git(seed, "checkout", "-q", "main")
    git(seed, "push", "-q", "origin", "--all")
    squash_tip = rev(seed, "feat-squash")
    adv_tip = rev(seed, "feat-advanced")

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

    # point 1 go: squash merge -> remote branch deleted, HEAD == PR head
    sq = clone("squash", "feat-squash")
    git(sq, "push", "-q", "origin", "--delete", "feat-squash")
    # point 1 stay: HEAD advanced past the PR head (a local commit after it)
    adv = clone("advanced", "feat-advanced")
    (adv / "more").write_text("2")
    git(adv, "add", "-A")
    git(adv, "commit", "-q", "-m", "local only")
    # point 2 stay: a full clone whose other local branch has unpushed commits
    ob = clone("other-branch", "feat-merged")
    git(ob, "checkout", "-q", "-b", "feat-extra")
    (ob / "x").write_text("3")
    git(ob, "add", "-A")
    git(ob, "commit", "-q", "-m", "unpushed on another branch")
    git(ob, "checkout", "-q", "feat-merged")

    prot = clone("keepme", "feat-merged")        # stays: named in the queue

    # point 5: a clone that still has a linked worktree stays; the linked
    # worktree (its own branch merged) goes, and the clone is pruned after.
    host = clone("wt-host", "feat-wthost")
    wt = root / "work" / "wt-merged"
    git(host, "worktree", "add", "-q", str(wt), "feat-wt")
    git(wt, "config", "user.email", "t@localhost")
    git(wt, "config", "user.name", "t")

    pr_map = {
        "feat-merged": ("MERGED", base),
        "feat-wt": ("MERGED", base),
        "feat-wthost": ("MERGED", base),
        "feat-dirty": ("MERGED", base),
        "feat-open": ("OPEN", base),
        "feat-nopr": (None, None),
        "feat-squash": ("MERGED", squash_tip),
        "feat-advanced": ("MERGED", adv_tip),
    }
    return root, prot, host, pr_map


def run(root, queue_text, gh_ok, used, pr_map, *extra):
    cb.read_queue = lambda q: queue_text
    cb.github_reachable = lambda: gh_ok
    cb.pr_state_via_gh = lambda path, branch: pr_map.get(branch, (None, None))
    cb.process_paths = lambda: set(used)
    buf = io.StringIO()
    with contextlib.redirect_stdout(buf):
        rc = cb.main(["--root", str(root), "--now", str(NOW), *extra])
    return rc, buf.getvalue()


def kept_reason(text, rel):
    for line in text.splitlines():
        if f"] {rel}  — " in line:
            return line.split("— ", 1)[1]
    return None


with tempfile.TemporaryDirectory() as tmp:
    tmp = os.path.realpath(tmp)   # match the script's root.resolve()
    root, prot, host, pr_map = build_root(tmp)
    # The last row carries over-broad tokens (a parent of the root and the bare
    # top folders); they must not keep topicA/old or merged-clean below.
    queue = (f"| 9 | test | me | img | `{prot}` | on the Pi |\n"
             f"| 8 | t2 | me | img | keep `{root}/scratch/topicB/protected` |"
             f" on the Pi |\n"
             f"| 7 | t3 | me | img | under `{Path(root).parent}`, `{root}/scratch`"
             f" and `{root}/work` | on the Pi |\n## Done\n")
    # topicC/inuse is held by a process; root and topicA are only parents of
    # other entries (the login-shell-in-home case of point 3).
    used = {str(root / "scratch" / "topicC" / "inuse"),
            str(root), str(root / "scratch" / "topicA")}

    # ---- dry run: correct verdicts, nothing changed on disk ----
    rc, out = run(root, queue, True, used, pr_map)
    check(rc == 0, "dry run exits 0")
    check("mode=DRY RUN" in out, "dry run announces DRY RUN")
    # go cases
    for rel, what in [("scratch/topicA/old", "stale scratch"),
                      ("work/merged-clean", "merged+clean+pushed clone"),
                      ("work/wt-merged", "merged worktree (.git file)"),
                      ("work/squash", "squash-merged branch")]:
        check(f"would remove [{rel.split('/')[0]}] {rel}" in out,
              f"{what} is listed to remove")
    check("would remove [scratch] scratch/topicA/fresh" not in out,
          "fresh scratch is not removed")
    # stay cases
    for rel, why in [("scratch/topicA/fresh", "changed within"),
                     ("scratch/topicB/protected", "open pi-tests row"),
                     ("scratch/topicC/inuse", "in use by a running process"),
                     ("scratch/topicD/link", "symlink")]:
        r = kept_reason(out, rel)
        check(r is not None and why in r, f"{rel} stays ({why})")
    for rel, why in [("work/merged-dirty", "uncommitted"),
                     ("work/open-pr", "PR OPEN"),
                     ("work/no-pr", "not found"),
                     ("work/advanced", "not on GitHub"),
                     ("work/other-branch", "branch feat-extra"),
                     ("work/wt-host", "linked worktrees"),
                     ("work/keepme", "open pi-tests row")]:
        r = kept_reason(out, rel)
        check(r is not None and why in r, f"{rel} stays ({why})")

    check((root / "scratch" / "topicA" / "old").exists() and
          (root / "work" / "merged-clean").exists() and
          not (root / ".trash").exists(),
          "dry run changed nothing on disk")

    # ---- guard: GitHub unreadable -> nothing removed ----
    rc, out = run(root, queue, False, used, pr_map, "--remove")
    check("GUARD" in out and "GitHub could not be read" in out,
          "guard trips when GitHub is unreadable")
    check("mode=DRY RUN" in out, "guard forces dry-run mode even with --remove")
    check((root / "work" / "merged-clean").exists() and
          not (root / ".trash").exists(), "guard removed nothing")

    # ---- guard: queue unreadable -> nothing removed ----
    rc, out = run(root, None, True, used, pr_map, "--remove")
    check("the pi-tests queue could not be read" in out,
          "guard trips when the queue is unreadable")

    # ---- real removal ----
    rc, out = run(root, queue, True, used, pr_map, "--remove")
    check(rc == 0 and "mode=REMOVE" in out, "remove run announces REMOVE")
    for rel in ("scratch/topicA/old", "work/merged-clean",
                "work/wt-merged", "work/squash"):
        check(not (root / rel).exists(), f"{rel} was moved out")
    for rel in ("scratch/topicA/fresh", "work/merged-dirty", "work/advanced",
                "work/other-branch", "work/wt-host", "work/keepme"):
        check((root / rel).exists(), f"{rel} stayed")
    check((root / "repos" / "untouchable").exists(),
          "nothing outside scratch/ and work/ was touched")
    # point 5: the clone's stale worktree entry was pruned after the move
    _, wtlist, _ = cb.git(root / "work" / "wt-host", "worktree", "list",
                          "--porcelain")
    check("wt-merged" not in wtlist,
          "the clone's stale worktree entry was pruned")
    # moved, not deleted: recoverable from the trash
    moved = list((root / ".trash").rglob("old/f"))
    check(moved and moved[0].read_text() == "x",
          "removed content is recoverable from the trash")
    logtext = (root / ".trash" / "clean-build-host.log").read_text()
    check("\tremove\tscratch/topicA/old\t" in logtext and
          "\tremove\twork/merged-clean\t" in logtext,
          "each move is one log line with path and reason")

    # ---- trash purge: counts from the end of the folder's date ----
    old_day = time.strftime("%Y-%m-%d", time.localtime(NOW - 10 * 86400))
    new_day = time.strftime("%Y-%m-%d", time.localtime(NOW))
    (root / ".trash" / old_day / "x").mkdir(parents=True, exist_ok=True)
    (root / ".trash" / new_day).mkdir(parents=True, exist_ok=True)
    rc, out = run(root, queue, True, used, pr_map, "--remove")
    check(not (root / ".trash" / old_day).exists(),
          "trash older than the window is purged")
    check((root / ".trash" / new_day).exists(),
          "trash inside the window stays")


print()
if fails:
    print(f"{fails} check(s) failed")
    sys.exit(1)
print("all checks passed")
