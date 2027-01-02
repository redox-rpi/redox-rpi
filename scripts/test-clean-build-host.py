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

The web root (#1810) is a sample folder of its own: test repositories, cards
and backup folders, each rule with one that goes and one that stays.

The pull-request lookup, the queue read, the GitHub probe and the process scan
are replaced with fakes, so the test needs no network and no gh.
"""
import contextlib
import importlib.util
import io
import json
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
    if "--web-root" not in extra:     # never the real one of a build host
        extra = ("--web-root", str(Path(root) / "no-web"), *extra)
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


# --- web root (#1810) ---------------------------------------------------------
check(cb.names_word("see pkg/ns1230.", "ns1230") and
      cb.names_word("`/pkg/test/ns1230`", "ns1230"),
      "names_word: a repository in a path or at the end of a sentence")
check(not cb.names_word("pi400-min-direct and ns12301", "pi400-min") and
      not cb.names_word("ns12301", "ns1230"),
      "names_word: part of a longer name does not count")
check(not cb.names_word("v0.11.0-dev-372-gab", "v0.11.0-dev-37"),
      "names_word: part of a longer build ID does not count")
check(cb.names_family("`swiftflash redox:redox-rpi-foo`", "redox-rpi-foo") and
      cb.names_family("redox-rpi-foo-v0.11.0-dev-1.img.xz", "redox-rpi-foo") and
      not cb.names_family("redox-rpi-foo-bar", "redox-rpi-foo"),
      "names_family: the family alone or in a file name, not a longer family")
_real = cb.standard_families(cb.ROOT / "docs/standard-images.md")
check({"redox-rpi", "redox-rpi-pi400-desktop"} <= _real,
      "standard_families: reads the table of docs/standard-images.md")
check(cb.standard_families("/no/such/file") == set(),
      "standard_families: empty when the file cannot be read")

_pr = {"url": "https://github.com/o/r/pull/7", "title": "T", "body": "B",
       "comments": {"totalCount": 1, "nodes": [{"body": "C"}]},
       "reviews": {"totalCount": 1, "nodes": [
           {"body": "", "comments": {"totalCount": 1, "nodes": [{"body": "R"}]}}]}}


def pull_requests(pr, count=1, more=None):
    answers = {"graphql": [{"data": {"search": {"issueCount": count, "nodes": [pr]}}}]}
    real, cb.gh_pages = cb.gh_pages, lambda *a: answers.get(a[0], more)
    try:
        return cb.read_pull_requests()
    finally:
        cb.gh_pages = real


_long = {**_pr, "comments": {"totalCount": 101, "nodes": []}}
check(pull_requests(_pr) == "T\nB\nC\nR",
      "pull requests: title, text, comments and review comments")
check("page 2" in pull_requests(_long, more=[[{"body": "page 1"}], [{"body": "page 2"}]]),
      "pull requests: a long discussion is read to its end")
check(pull_requests(_long) is None and pull_requests(_pr, count=2) is None,
      "pull requests: an incomplete answer counts as unreadable")
with tempfile.TemporaryDirectory() as tmp:
    gh = Path(tmp) / "gh"
    gh.write_text("#!/bin/sh\necho '[1]'; echo '[2]'\n")
    gh.chmod(0o755)
    path = os.environ["PATH"]
    os.environ["PATH"] = f"{tmp}:{path}"
    check(cb.gh_pages("x") == [[1], [2]], "gh_pages: one JSON value per page")
    gh.write_text("#!/bin/sh\nexit 1\n")
    check(cb.gh_pages("x") is None, "gh_pages: None when gh fails")
    os.environ["PATH"] = path


def card(web, family, version, day, t=OLD):
    """A card with its side files, built on 2026-12-<day>."""
    name = f"{family}-{version}.img.xz"
    for ext, text in (("", "x"), (".sha256", "x"), (".manifest.toml", ""),
                      (".meta.json", json.dumps({
                          "family": family, "version": version,
                          "date": f"2026-12-{day:02}T00:00:00Z"}))):
        f = web / "sdcard" / (name + ext)
        f.write_text(text)
        os.utime(f, (t, t))
    return f"sdcard/{name}"


def build_web(tmp):
    """The sample web root, and name -> path for what the checks look at."""
    web = Path(tmp) / "web"
    (web / "sdcard").mkdir(parents=True)
    for name, purpose in (("aarch64-unknown-redox", None), ("lasting", "For cards"),
                          ("oldtest", None), ("rowtest", None), ("broken", None),
                          ("norepo", None), ("test/old1", None), ("test/row2", None),
                          ("test/pr3", None), ("test/fresh4", None),
                          ("test/linked5", None), ("test/used6", None)):
        d = web / "pkg" / name
        d.mkdir(parents=True)
        if name != "norepo":
            (d / "repo.toml").write_text("[packages]\n")
        if purpose:
            (d / "repo.meta.json").write_text(json.dumps({"purpose": purpose}))
        if name == "broken":
            (d / "repo.meta.json").write_text("{")
        set_tree_mtime(d, RECENT if "fresh" in name else OLD)
    (web / "pkg/alias").symlink_to("test/linked5")
    c = {
        "old": card(web, "redox-rpi-old1", "v0.11.0-dev-1-gaa", 1),
        "fresh": card(web, "redox-rpi-fresh1", "v0.11.0-dev-2-gaa", 2, RECENT),
        "in-pr": card(web, "redox-rpi-inpr1", "v0.11.0-dev-3-gaa", 3),
        "fam-oldest": card(web, "redox-rpi-fam1", "v0.11.0-dev-4-gaa", 4),
        "fam-named": card(web, "redox-rpi-fam1", "v0.11.0-dev-5-gaa", 5),
        "fam-newest": card(web, "redox-rpi-fam1", "v0.11.0-dev-6-gaa", 6),
        "std-3": card(web, "redox-rpi-pi400-desktop", "v0.11.0-dev-7-gaa", 7),
        "std-2": card(web, "redox-rpi-pi400-desktop", "v0.11.0-dev-8-gaa", 8),
        "std-1": card(web, "redox-rpi-pi400-desktop", "v0.11.0-dev-9-gaa", 9),
        "rel-3": card(web, "redox-rpi", "v0.9.0", 10),
        "rel-2": card(web, "redox-rpi", "v0.10.0", 11),
        "rel-1rc": card(web, "redox-rpi", "v0.11.0-rc1", 12),
        "rel-1": card(web, "redox-rpi", "v0.11.0", 13),
    }
    for name, day in (("backup-v0.1-a", 1), ("backup-v0.1-b", 2), ("backup-v0.1-c", 3),
                      ("backup-v0.1-d", 4), ("backup-pi400-v0.1-a", 1)):
        d = web / name
        d.mkdir()
        (d / "manifest.toml").write_text(f'built = "2026-12-{day:02}T00:00:00Z"\n')
        set_tree_mtime(d, OLD)
    (web / "stable").symlink_to("backup-v0.1-b")     # an older one is the stable one
    (web / "models/big").mkdir(parents=True)         # not ours to judge
    set_tree_mtime(web / "models", OLD)
    return web, c


with tempfile.TemporaryDirectory() as tmp:
    tmp = os.path.realpath(tmp)
    root = Path(tmp) / "redox"
    root.mkdir()
    web, c = build_web(tmp)
    rows = ("| 1 | `flat http://192.0.2.1:8080/pkg/rowtest` and `/pkg/test/row2` |\n"
            "| 2 | `swiftflash redox:redox-rpi-fam1`, build `v0.11.0-dev-5-gaa` |\n"
            "## Done\n| 3 | `pkg/oldtest`, redox-rpi-old1 |\n")
    pulls = "Packages in `pkg/test/pr3`, card redox-rpi-inpr1."
    used = {str(web / "pkg/test/used6/repo.toml")}
    cb.read_pull_requests = lambda: pulls
    everything = sorted(str(p) for p in web.rglob("*"))
    gone = ["pkg/oldtest", "pkg/test/old1", c["old"], c["fam-oldest"], c["std-3"],
            c["rel-3"], "backup-v0.1-a"]
    stays = {"pkg/aarch64-unknown-redox": "general repository",
             "pkg/lasting": "lasting repository",
             "pkg/rowtest": "open pi-tests row",
             "pkg/broken": "cannot be read",
             "pkg/norepo": "only listed",
             "pkg/alias": "symlink",
             "pkg/test/row2": "open pi-tests row",
             "pkg/test/pr3": "open pull request",
             "pkg/test/fresh4": "changed within",
             "pkg/test/linked5": "a link points to it",
             "pkg/test/used6": "running process",
             c["fresh"]: "changed within",
             c["in-pr"]: "open pull request",
             c["fam-named"]: "open pi-tests row",
             c["fam-newest"]: "newest build of a family",
             c["std-2"]: "standard card", c["std-1"]: "standard card",
             c["rel-2"]: "release card", c["rel-1rc"]: "release card",
             c["rel-1"]: "release card",
             "backup-v0.1-b": "a link points to it",
             "backup-v0.1-c": "last 2 backups", "backup-v0.1-d": "last 2 backups",
             "backup-pi400-v0.1-a": "last 2 backups"}

    def web_run(queue, *extra, gh_ok=True):
        return run(root, queue, gh_ok, used, {}, "--web-root", str(web), *extra)

    def untouched():
        return sorted(str(p) for p in web.rglob("*")) == everything

    rc, out = web_run(rows)
    check(rc == 0, "web root: dry run exits 0")
    listed = {line.split()[3] for line in out.splitlines()
              if line.startswith("would remove [web]")}
    check(listed == set(gone), f"web root: exactly the old test files go {listed ^ set(gone)}")
    for rel, why in stays.items():
        r = kept_reason(out, rel)
        check(r is not None and why in r, f"web root: {rel} stays ({why})")
    check("models" not in out, "web root: other folders are not even listed")
    check(untouched(), "web root: a dry run changes nothing")

    rc, out = web_run(rows, "--remove")
    check("web root: " in out and "would remove [web] pkg/oldtest" in out and untouched(),
          "web root: --remove alone only lists it")
    for what, (rc, out) in {
            "the test list": web_run(None, "--remove", "--remove-web"),
            "GitHub": web_run(rows, "--remove", "--remove-web", gh_ok=False)}.items():
        check("GUARD" in out and "remove [web]" not in out and untouched(),
              f"web root: nothing is removed when {what} is unreadable")
    cb.read_pull_requests = lambda: None
    rc, out = web_run(rows, "--remove", "--remove-web")
    check("pull requests could not be read" in out and untouched(),
          "web root: nothing is removed when the pull requests are unreadable")
    cb.read_pull_requests = lambda: pulls
    real, cb.standard_families = cb.standard_families, lambda doc: set()
    rc, out = web_run(rows)
    check("would remove [web] sdcard/" not in out,
          "web root: every card stays when the table of cards is unreadable")
    cb.standard_families = real
    rc, out = run(web, rows, True, used, {}, "--web-root", str(web),
                  "--remove", "--remove-web")
    check("trash would be inside it" in out and untouched(),
          "web root: nothing is removed when the trash would be in the web root")

    rc, out = web_run(rows, "--remove", "--remove-web")
    check(all(not (web / g).exists() for g in gone) and
          all((web / s).exists() for s in stays) and (web / "models/big").exists(),
          "web root: --remove --remove-web moves exactly the listed files")
    check(not list((web / "sdcard").glob("redox-rpi-old1-*")),
          "web root: a card goes with its side files")
    trash = root / ".trash"
    check(len(list(trash.rglob("redox-rpi-old1-*"))) == 4 and
          len(list(trash.rglob("oldtest/repo.toml"))) == 1,
          "web root: what was removed is in the trash")
    check("\tremove\tweb:pkg/oldtest\t" in (trash / "clean-build-host.log").read_text(),
          "web root: each move is one log line")
    index = json.loads((web / "sdcard/index.json").read_text())["images"]
    check({f"sdcard/{i['file']}" for i in index} ==
          {s for s in stays if s.startswith("sdcard/")} and "WARNING" not in out,
          "web root: index.json lists the cards that are left")
    check("rowtest" in (web / "index.html").read_text(),
          "web root: the start page is written again")


print()
if fails:
    print(f"{fails} check(s) failed")
    sys.exit(1)
print("all checks passed")
