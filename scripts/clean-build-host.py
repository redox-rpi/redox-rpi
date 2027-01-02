#!/usr/bin/env python3
"""Nightly clean-up for the build host: stale scratch, finished work copies
(#1791) and old test files on the web server (#1810).

The build host fills up with throwaway scratch directories and with git
checkouts of branches whose pull request is long merged. This removes them so
sessions no longer write delete lists by hand.

Two folders under the root (default ``~/redox``) and three places in the web
root are looked at:

  scratch/<topic>/<name>   removed when nothing inside it changed for 7 days.
  work/<topic>/...         a git checkout or worktree is removed when the pull
                           request of its branch is merged or closed AND it
                           holds no uncommitted change, no untracked file that
                           git does not ignore, no stash, and no commit that is
                           missing on GitHub. No pull request, or any doubt:
                           kept and listed.

  web root                 ($REDOX_WEB_ROOT, default /srv/tftp) test package
                           repositories (pkg/test/*, and folders in pkg/ whose
                           repo.meta.json has no purpose), card images in
                           sdcard/ and the backup-* folders of the stable
                           images. The rules are at "web root" below.

Nothing else is ever touched.

A path stays (is never removed), whatever its age, when:
  * it is named in an open row of the pi-tests queue, or the row names a parent
    or a child of it;
  * a running process has it open, as its working directory, or on its command
    line;
  * it is, or is reached through, a symlink (the script never follows a symlink
    out of the root).
If the pi-tests queue or GitHub cannot be read, the script removes nothing and
says so: without them it cannot tell a protected or finished path from a live
one.

Safety net. "Remove" means move the path to ``<root>/.trash/<date>/`` with its
original location kept underneath, so it can be copied back. Trash dated more
than 3 days ago is deleted. Every move and every delete is one line in
``<root>/.trash/clean-build-host.log``: time, path, size, reason.

The default is a DRY RUN that only lists what it would do and changes nothing.
Removing needs ``--remove``, and for the web root ``--remove-web`` as well, so
that it can stay a list while scratch/ and work/ are cleaned. Paths are printed relative to the root, so the
output carries no home or host name and can be pasted into an issue.

Usage:
  scripts/clean-build-host.py [--root ~/redox] [--remove [--remove-web]]
                              [--web-root /srv/tftp]
                              [--queue PATH] [--scratch-days 7] [--trash-days 3]
"""
import argparse
import contextlib
import datetime
import fcntl
import importlib.util
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
# The names and dates of card images are read as in index.json.
_spec = importlib.util.spec_from_file_location(
    "sdcard_index", ROOT / "scripts/sdcard-index.py")
sdcard_index = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(sdcard_index)

# ---------------------------------------------------------------------------
# git / subprocess helpers
# ---------------------------------------------------------------------------


def git(root, *args):
    """(rc, stdout, stderr) for `git -C root <args>`; never raises."""
    p = subprocess.run(["git", "-C", str(root), *args],
                       capture_output=True, text=True)
    return p.returncode, p.stdout.strip(), p.stderr.strip()


def du_bytes(path):
    """Apparent size of a file or tree in bytes; symlinks counted, not followed."""
    path = Path(path)
    if path.is_symlink() or path.is_file():
        try:
            return path.lstat().st_size
        except OSError:
            return 0
    total = 0
    for dirpath, dirnames, filenames in os.walk(path, followlinks=False):
        for name in dirnames + filenames:
            try:
                total += os.lstat(os.path.join(dirpath, name)).st_size
            except OSError:
                pass
    return total


def human(n):
    n = float(n)
    for unit in ("B", "K", "M", "G", "T"):
        if n < 1024 or unit == "T":
            return f"{int(n)}B" if unit == "B" else f"{n:.1f}{unit}"
        n /= 1024.0


# ---------------------------------------------------------------------------
# symlink safety: a path counts as "reached through a symlink" when the entry
# itself is a symlink or any directory between the root and it is one.
# ---------------------------------------------------------------------------


def via_symlink(root, path):
    root = Path(root)
    path = Path(path)
    if path.is_symlink():
        return True
    try:
        rel = path.relative_to(root)
    except ValueError:
        return True  # outside the root entirely
    cur = root
    for part in rel.parts[:-1]:
        cur = cur / part
        if cur.is_symlink():
            return True
    return False


# ---------------------------------------------------------------------------
# scratch
# ---------------------------------------------------------------------------


def scratch_entries(scratch_dir):
    """Every scratch/<topic>/<name> entry (file or directory), sorted."""
    scratch_dir = Path(scratch_dir)
    entries = []
    if not scratch_dir.is_dir():
        return entries
    for topic in sorted(scratch_dir.iterdir()):
        if topic.is_symlink() or not topic.is_dir():
            continue
        for name in sorted(topic.iterdir()):
            entries.append(name)
    return entries


def _change_time(st):
    # The newer of mtime and ctime: `cp -p` and `rsync -a` keep the old mtime
    # but the copy's ctime is now, so a freshly copied old tree is not "stale".
    return max(st.st_mtime, st.st_ctime)


def newest_change(path):
    """Most recent mtime-or-ctime in a tree (symlinks not followed); 0 on error."""
    path = Path(path)
    try:
        newest = _change_time(path.lstat())
    except OSError:
        return 0.0
    if path.is_dir() and not path.is_symlink():
        for dirpath, dirnames, filenames in os.walk(path, followlinks=False):
            for name in dirnames + filenames:
                try:
                    c = _change_time(os.lstat(os.path.join(dirpath, name)))
                    if c > newest:
                        newest = c
                except OSError:
                    pass
    return newest


def scratch_stale(path, now, days):
    """True when nothing inside path changed in the last `days` days."""
    age = now - newest_change(path)
    return age >= days * 86400


# ---------------------------------------------------------------------------
# work checkouts
# ---------------------------------------------------------------------------


def find_work_checkouts(work_dir):
    """git checkouts/worktrees under work/: a directory that holds a .git.

    Does not descend into a checkout once found and never follows a symlink.
    """
    work_dir = Path(work_dir)
    found = []
    if not work_dir.is_dir():
        return found
    for dirpath, dirnames, filenames in os.walk(work_dir, followlinks=False):
        d = Path(dirpath)
        if (d / ".git").exists():
            found.append(d)
            dirnames[:] = []  # do not descend into the checkout
            continue
        # prune symlinked subdirectories
        dirnames[:] = [n for n in dirnames if not (d / n).is_symlink()]
    return sorted(found)


def checkout_branch(path):
    rc, out, _ = git(path, "symbolic-ref", "--quiet", "--short", "HEAD")
    return out if rc == 0 and out else None


def is_linked_worktree(path):
    """True when path is a linked worktree, not the main working tree."""
    _, gd, _ = git(path, "rev-parse", "--absolute-git-dir")
    _, cd, _ = git(path, "rev-parse", "--path-format=absolute", "--git-common-dir")
    return bool(gd) and bool(cd) and os.path.realpath(gd) != os.path.realpath(cd)


def linked_worktree_paths(path):
    """Worktree paths registered in this repository (main tree first)."""
    rc, out, _ = git(path, "worktree", "list", "--porcelain")
    if rc != 0:
        return []
    return [line[len("worktree "):] for line in out.splitlines()
            if line.startswith("worktree ")]


def local_branches(path):
    rc, out, _ = git(path, "for-each-ref", "--format=%(refname:short)", "refs/heads")
    return out.splitlines() if rc == 0 else []


def is_ancestor(path, commit, other):
    """True when `commit` is `other` or an ancestor of it (both resolvable)."""
    rc, _, _ = git(path, "merge-base", "--is-ancestor", commit, other)
    return rc == 0


def checkout_doubts(path, pr_head_oid):
    """Reasons a checkout is not safe to remove; empty list means clean.

    Covers uncommitted changes, untracked files git does not ignore, a stash,
    unpushed commits on this branch and (for a full clone) on any other local
    branch, and a clone that still has linked worktrees elsewhere.

    The branch's own push state is judged against the pull request head
    (pr_head_oid), not against a remote-tracking ref: a squash merge with the
    branch deleted drops the ref, so `HEAD --not --remotes` would wrongly call
    merged work unpushed. HEAD equal to or an ancestor of the PR head counts as
    pushed; otherwise the remote-tracking refs are the fallback.
    """
    reasons = []
    rc, out, _ = git(path, "status", "--porcelain", "--untracked-files=normal")
    if rc != 0:
        return ["git status failed"]
    if any(line and not line.startswith("??") for line in out.splitlines()):
        reasons.append("uncommitted changes")
    if any(line.startswith("??") for line in out.splitlines()):
        reasons.append("untracked files")

    rc, out, _ = git(path, "stash", "list")
    if rc == 0 and out:
        reasons.append("a stash is present")

    if not checkout_branch(path):
        return ["detached HEAD (no branch)"]

    worktree = is_linked_worktree(path)
    if not worktree and len(linked_worktree_paths(path)) > 1:
        # removing the main clone would break its linked worktrees.
        reasons.append("the clone still has linked worktrees")

    # Refresh remote-tracking refs; a failure is doubt, not "pushed".
    frc, _, _ = git(path, "fetch", "--prune", "--quiet", "origin")
    if frc != 0:
        reasons.append("could not fetch origin")
        return reasons

    # This branch: pushed if HEAD is the PR head or an ancestor of it (covers a
    # squash merge), else fall back to the remote-tracking refs.
    pushed = bool(pr_head_oid) and is_ancestor(path, "HEAD", pr_head_oid)
    if not pushed:
        rc, out, _ = git(path, "rev-list", "--count", "HEAD", "--not", "--remotes")
        if rc != 0:
            reasons.append("could not list unpushed commits")
        elif out.strip() not in ("", "0"):
            reasons.append(f"{out.strip()} commit(s) on this branch not on GitHub")

    # A full clone carries every local branch; a second branch with unpushed
    # commits must keep the clone. A linked worktree owns only its own branch.
    if not worktree:
        own = checkout_branch(path)
        for br in local_branches(path):
            if br == own:
                continue
            rc, out, _ = git(path, "rev-list", "--count", br, "--not", "--remotes")
            if rc == 0 and out.strip() not in ("", "0"):
                reasons.append(f"branch {br} has commit(s) not on GitHub")
                break
    return reasons


def pr_state_via_gh(path, branch):
    """(state, head_oid) for the branch's pull request, or (None, None).

    state is 'MERGED' | 'CLOSED' | 'OPEN'; head_oid is the PR head commit.
    (None, None) means no pull request was found or it could not be read; the
    caller keeps the checkout in that case.
    """
    p = subprocess.run(
        ["gh", "pr", "view", branch, "--json", "state,headRefOid",
         "-q", ".state + \" \" + .headRefOid"],
        cwd=str(path), capture_output=True, text=True)
    if p.returncode != 0:
        return None, None
    parts = p.stdout.split()
    if not parts:
        return None, None
    state = parts[0].upper()
    head = parts[1] if len(parts) > 1 else None
    return (state or None), head


# ---------------------------------------------------------------------------
# protection: pi-tests queue and running processes
# ---------------------------------------------------------------------------

# A path-like token: starts with ~, / or one of the known top folders, and
# holds at least one slash. Picked out of backtick spans and plain prose.
PATH_TOKEN = re.compile(
    r"(?<![\w./])((?:~|/|(?:scratch|work|image|repos|build|cache|test|archive)/)"
    r"[\w./+-]*[\w+-])")


def read_queue(queue_arg):
    """The pi-tests queue text, or None when it cannot be read.

    Uses --queue when given, else fetches redox-rpi/pi-tests queue.md with gh.
    """
    if queue_arg:
        try:
            return Path(queue_arg).expanduser().read_text()
        except OSError:
            return None
    p = subprocess.run(
        ["gh", "api", "repos/redox-rpi/pi-tests/contents/queue.md",
         "-H", "Accept: application/vnd.github.raw+json"],
        capture_output=True, text=True)
    if p.returncode != 0 or not p.stdout.strip():
        return None
    return p.stdout


def queue_open_text(text):
    """Only the open part of the queue: everything before a `## Done` heading."""
    out = []
    for line in text.splitlines():
        if re.match(r"^#{1,6}\s+done\b", line.strip(), re.I):
            break
        out.append(line)
    return "\n".join(out)


def token_to_path(tok, root, home):
    """A path token turned into a normalised absolute path, or None.

    Only a token that holds a slash is a path. ``~/x`` expands to the home,
    ``/x`` is absolute, ``work/x`` is read under the root; a bare ``~x`` (as in
    "~40 minutes") is not a path and gives None.
    """
    tok = tok.rstrip("/.")
    if "/" not in tok:
        return None
    if tok.startswith("~/"):
        return os.path.normpath(str(Path(home) / tok[2:]))
    if tok.startswith("~"):
        return None
    if tok.startswith("/"):
        return os.path.normpath(tok)
    return os.path.normpath(str(Path(root) / tok))


def too_broad(cand, root):
    """True for a token too wide to protect anything in particular.

    A row often mentions the root, a folder above it, or a bare top folder (a
    token like `/home`, `~/redox`, `work/`). Those match every entry through
    path_is_protected's parent/child rule and would keep the whole host, so
    they are ignored. A named topic folder (`scratch/<topic>`) or anything
    below it is specific and still protects.
    """
    root = os.path.normpath(str(root))
    if cand == root or root.startswith(cand + os.sep):
        return True  # the root itself or a folder above it
    if cand in (os.path.join(root, "scratch"), os.path.join(root, "work")):
        return True  # a bare top folder, not a topic under it
    return False


def queue_protected_paths(text, root):
    """Absolute paths named in open rows (with ~ and the root expanded).

    Tokens that are the root, a parent of it, or a bare top folder are dropped
    (see too_broad); they would otherwise protect every entry.
    """
    home = Path.home()
    protected = set()
    for m in PATH_TOKEN.finditer(queue_open_text(text)):
        cand = token_to_path(m.group(1), root, home)
        if cand and not too_broad(cand, root):
            protected.add(cand)
    return protected


def path_is_protected(path, protected):
    """True when path equals, contains, or sits under any protected path."""
    p = os.path.normpath(str(path))
    for q in protected:
        if p == q or p.startswith(q + os.sep) or q.startswith(p + os.sep):
            return True
    return False


def process_paths():
    """Absolute paths in use by a running process: cwd, open files, cmdline.

    Best effort from /proc; an empty set on a host without /proc means no
    process protection (the other guards still apply).
    """
    paths = set()
    proc = Path("/proc")
    if not proc.is_dir():
        return paths
    for entry in proc.iterdir():
        if not entry.name.isdigit():
            continue
        try:
            paths.add(os.path.realpath(entry / "cwd"))
        except OSError:
            pass
        fd = entry / "fd"
        if fd.is_dir():
            try:
                for f in fd.iterdir():
                    try:
                        paths.add(os.path.realpath(f))
                    except OSError:
                        pass
            except OSError:
                pass
        try:
            cmd = (entry / "cmdline").read_bytes().replace(b"\x00", b" ").decode(
                "utf-8", "replace")
            home = os.path.expanduser("~")
            for m in PATH_TOKEN.finditer(cmd):
                p = token_to_path(m.group(1), "/", home)
                if p:
                    paths.add(p)
        except OSError:
            pass
    return {p for p in paths if p and p != "/"}


def path_in_use(path, used):
    """True when a process is at the path or inside it.

    A process only *above* the path (a login shell in the home folder, say)
    does not count, or it would keep every entry.
    """
    p = os.path.normpath(str(path))
    for q in used:
        if q == p or q.startswith(p + os.sep):
            return True
    return False


def github_reachable():
    p = subprocess.run(["gh", "auth", "status"],
                       capture_output=True, text=True)
    return p.returncode == 0


# ---------------------------------------------------------------------------
# web root (#1810)
#
# Every entry is one of:
#   test repository  pkg/test/<name>, or pkg/<name> with a repo.toml and no
#                    purpose in repo.meta.json
#   card image       sdcard/<file>, with its side files; a standard card when
#                    its family is in the table of docs/standard-images.md
#   backup folder    backup-<build ID> or backup-pi400-<build ID>
# An entry goes when it is not among the builds kept (KEEP_*), no open
# pi-tests row and no open pull request names it, nothing in it changed for
# --web-days days, no link points to it and no process uses it.
# ---------------------------------------------------------------------------

KEEP_RELEASES = 2    # versions of the release card, each with its candidates
KEEP_STANDARD = 2    # builds of every other standard card
KEEP_BACKUPS = 2     # backup folders per board
RELEASE_FAMILY = "redox-rpi"
PKG_TARGET = "aarch64-unknown-redox"    # the general repository, never a test
SIDE_FILES = (".sha256", ".manifest.toml", ".meta.json")

PR_QUERY = """
query($endCursor: String) {
  search(query: "org:redox-rpi is:pr is:open", type: ISSUE, first: 25,
         after: $endCursor) {
    issueCount
    pageInfo { hasNextPage endCursor }
    nodes { ... on PullRequest {
      url title body
      comments(first: 100) { totalCount nodes { body } }
      reviews(first: 50) { totalCount nodes {
        body comments(first: 50) { totalCount nodes { body } } } }
    } }
  }
}"""


def gh_pages(*args):
    """The pages of `gh api <args> --paginate`, a list, or None.

    gh prints one JSON value per page, one after the other (--slurp needs a
    newer gh than the build host has).
    """
    p = subprocess.run(["gh", "api", *args, "--paginate"],
                       capture_output=True, text=True)
    if p.returncode != 0:
        return None
    pages, text = [], p.stdout.strip()
    try:
        while text:
            page, end = json.JSONDecoder().raw_decode(text)
            pages.append(page)
            text = text[end:].lstrip()
    except ValueError:
        return None
    return pages


def read_pull_requests():
    """Text and comments of the organisation's open pull requests, or None
    when they could not be read completely."""
    pages = gh_pages("graphql", "-f", "query=" + PR_QUERY)
    if not pages:
        return None
    texts = []
    try:
        found = [page["data"]["search"] for page in pages]
        if sum(len(f["nodes"]) for f in found) < found[-1]["issueCount"]:
            return None
        for page in pages:
            for pr in page["data"]["search"]["nodes"]:
                texts += [pr["title"], pr["body"]]
                lists = [pr["comments"], pr["reviews"]]
                lists += [r["comments"] for r in pr["reviews"]["nodes"]]
                for part in lists:
                    texts += [n["body"] for n in part["nodes"]]
                if all(p["totalCount"] <= len(p["nodes"]) for p in lists):
                    continue
                # A long discussion: all of it, page by page.
                repo, number = re.search(
                    r"github\.com/([^/]+/[^/]+)/pull/(\d+)", pr["url"]).groups()
                for what in (f"issues/{number}/comments",
                             f"pulls/{number}/comments",
                             f"pulls/{number}/reviews"):
                    more = gh_pages(f"repos/{repo}/{what}?per_page=100")
                    if more is None:
                        return None
                    texts += [n["body"] for sub in more for n in sub]
    except (KeyError, TypeError, AttributeError):
        return None
    return "\n".join(t for t in texts if t)


def names_word(text, name):
    """True when text holds name as a word of its own. "-" and "+" belong to
    a word: pi400-min is not named by pi400-min-direct."""
    return re.search(r"(?<![\w+-])" + re.escape(name) + r"(?![\w+-]|\.\d)",
                     text) is not None


def names_family(text, family):
    """True when text names a card family, alone or in one of its file names."""
    return re.search(r"(?<![\w+-])" + re.escape(family)
                     + r"(?=-v\d|-\d{8}|-latest|[^\w-]|$)", text) is not None


def standard_families(doc):
    """Card families in the table "Our images"; empty when it can't be read.

    An earlier name in the same cell counts too.
    """
    try:
        text = Path(doc).read_text(encoding="utf-8")
    except OSError:
        return set()
    table = text.partition("\n## Our images")[2].partition("\n## ")[0]
    found = set()
    for line in table.splitlines():
        cells = line.split("|")
        if line.startswith("| **") and len(cells) > 5:
            found.update(re.findall(r"`([^`]+)`", cells[4]))
    return found


def repo_purpose(folder):
    """The purpose in repo.meta.json: text, "" for none, None when the file is
    there but cannot be read."""
    path = Path(folder) / "repo.meta.json"
    if not path.exists():
        return ""
    try:
        return str(json.loads(path.read_text(encoding="utf-8")).get("purpose") or "")
    except (OSError, ValueError, AttributeError):
        return None


class WebEntry:
    """One thing in the web root that is kept or removed as a whole."""

    def __init__(self, paths, names, kept="", family="", version="", date=""):
        self.paths = paths        # the folder, or the image and its side files
        self.names = names        # what a row or a pull request calls it
        self.kept = kept          # the reason it stays whatever its age
        self.family = family
        self.version = version
        self.date = date


def web_repositories(web):
    """Entries under pkg/, without the lasting repositories' files."""
    pkg = web / "pkg"
    entries = []
    if pkg.is_symlink() or not pkg.is_dir():
        return entries
    for folder in sorted(pkg.iterdir()):
        if folder.name == "test" or folder.name.startswith(".") or not folder.is_dir():
            continue
        entry = WebEntry([folder], [folder.name])
        purpose = repo_purpose(folder)
        if folder.name == PKG_TARGET:
            entry.kept = "the general repository"
        elif not (folder / "repo.toml").is_file():
            entry.kept = "no repo.toml, only listed"
        elif purpose is None:
            entry.kept = "repo.meta.json cannot be read"
        elif purpose:
            entry.kept = "lasting repository"
        entries.append(entry)
    test = pkg / "test"
    if test.is_dir() and not test.is_symlink():
        entries += [WebEntry([p], [p.name]) for p in sorted(test.iterdir())
                    if not p.name.startswith(".")]
    return entries


def built(path, manifest, meta=None):
    """Build date as index.json has it: .meta.json, manifest, file time."""
    return str((meta or {}).get("date") or manifest.get("built")
               or sdcard_index.iso(path.stat().st_mtime))


def web_cards(web):
    """Entries for the card images under sdcard/, each with its side files."""
    top = web / "sdcard"
    entries = []
    if top.is_symlink() or not top.is_dir():
        return entries
    for path in sorted(top.iterdir()):
        if (path.name.startswith(".") or path.is_symlink() or not path.is_file()
                or not sdcard_index.IMAGE.search(path.name)):
            continue
        try:
            meta = json.loads(Path(f"{path}.meta.json").read_text(encoding="utf-8"))
        except (OSError, ValueError):
            meta = {}
        meta = meta if isinstance(meta, dict) else {}
        match = sdcard_index.NAME.match(path.name) or sdcard_index.HASH.match(path.name)
        family = str(meta.get("family") or (match and match["family"]) or "")
        version = str(meta.get("version") or (match and match["version"]) or "")
        sides = [Path(f"{path}{ext}") for ext in SIDE_FILES]
        entries.append(WebEntry(
            [path] + [p for p in sides if p.is_file() and not p.is_symlink()],
            [n for n in (path.name, sdcard_index.IMAGE.sub("", path.name), version,
                         str(meta.get("build_id") or "")) if n],
            family=family, version=version,
            kept="" if family else "no family in its name",
            date=built(path, sdcard_index.manifest_for(str(path)), meta)))
    return entries


def web_backups(web):
    """Entries for the backup folders of the stable images."""
    entries = []
    for path in sorted(web.glob("backup-*")):
        if path.is_symlink() or not path.is_dir():
            continue
        family = "backup-pi400" if path.name.startswith("backup-pi400-") else "backup"
        version = path.name[len(family) + 1:]
        try:
            manifest = tomllib.loads((path / "manifest.toml").read_text(encoding="utf-8"))
        except (OSError, ValueError):
            manifest = {}
        entries.append(WebEntry(
            [path], [path.name, version], family=family, version=version,
            date=built(path, manifest)))
    return entries


def by_family(entries):
    """family -> its entries, the newest first."""
    families = {}
    for entry in sorted(entries, key=lambda e: e.date, reverse=True):
        families.setdefault(entry.family, []).append(entry)
    return families


def keep_newest(entries, count, reason):
    for entry in entries[:count]:
        entry.kept = entry.kept or reason


def keep_card_builds(cards, standard, rows, pulls):
    """Mark the builds that stay because of their family."""
    for family, builds in by_family(cards).items():
        if family == RELEASE_FAMILY:
            versions = []
            for entry in builds:
                number = re.match(r"v\d+\.\d+(?:\.\d+)?", entry.version)
                number = number[0] if number else entry.version
                if number not in versions:
                    versions.append(number)
                if versions.index(number) < KEEP_RELEASES:
                    entry.kept = f"release card, one of the last {KEEP_RELEASES} versions"
        elif family in standard:
            keep_newest(builds, KEEP_STANDARD,
                        f"standard card, one of the last {KEEP_STANDARD} builds")
        elif names_family(rows, family):
            keep_newest(builds, 1, "newest build of a family in an open pi-tests row")
        elif names_family(pulls, family):
            keep_newest(builds, 1, "newest build of a family in an open pull request")


def link_targets(web):
    """Where the links in the web root's top folder, sdcard/ and pkg/ lead."""
    targets = set()
    for folder in (web, web / "sdcard", web / "pkg", web / "pkg/test"):
        if folder.is_dir():
            targets.update(os.path.realpath(p) for p in folder.iterdir()
                           if p.is_symlink())
    return targets


def web_verdicts(web, rows, pulls, used, now, days, standard):
    """(entry, reason to keep it or "") for everything in the web root.

    rows and pulls are the texts of the open pi-tests rows and of the open
    pull requests.
    """
    cards, backups = web_cards(web), web_backups(web)
    if standard:
        keep_card_builds(cards, standard, rows, pulls)
    else:
        for entry in cards:
            entry.kept = "docs/standard-images.md has no table of cards"
    for family, builds in by_family(backups).items():
        keep_newest(builds, KEEP_BACKUPS, f"one of the last {KEEP_BACKUPS} backups")
    targets = link_targets(web)
    for entry in web_repositories(web) + cards + backups:
        if entry.paths[0].is_symlink():
            reason = "symlink (not followed)"
        elif entry.kept:
            reason = entry.kept
        elif any(path_in_use(p, targets) for p in entry.paths):
            reason = "a link points to it"
        elif any(names_word(rows, n) for n in entry.names):
            reason = "named in an open pi-tests row"
        elif any(names_word(pulls, n) for n in entry.names):
            reason = "named in an open pull request"
        elif any(path_in_use(p, used) for p in entry.paths):
            reason = "in use by a running process"
        elif not all(scratch_stale(p, now, days) for p in entry.paths):
            reason = f"changed within the last {days} days"
        else:
            reason = ""
        yield entry, reason


@contextlib.contextmanager
def sdcard_lock(web):
    """The lock of scripts/publish-sdcard.sh: no card is published meanwhile."""
    if not (web / "sdcard").is_dir():
        yield
        return
    with open(web / "sdcard/.publish.lock", "a") as f:
        fcntl.flock(f, fcntl.LOCK_EX)
        yield


def write_indexes(web, queue_text):
    """index.json and the start page again after a removal. Returns problems."""
    jobs = []
    with tempfile.NamedTemporaryFile("w", suffix=".md") as plan:
        plan.write(queue_text)
        plan.flush()
        if (web / "sdcard").is_dir():
            jobs.append(["sdcard-index.py", str(web / "sdcard"), plan.name])
        if (ROOT / "scripts/web-index.py").is_file():    # with #1808
            jobs.append(["web-index.py", "page"])
        problems = []
        for script, *args in jobs:
            p = subprocess.run(
                [sys.executable, str(ROOT / "scripts" / script), *args],
                env={**os.environ, "REDOX_WEB_ROOT": str(web)},
                capture_output=True, text=True)
            if p.returncode != 0:
                last = (p.stderr.strip().splitlines() or ["no message"])[-1]
                problems.append(f"{script} failed: {last}")
    return problems


# ---------------------------------------------------------------------------
# trash
# ---------------------------------------------------------------------------


def trash_dir(root):
    return Path(root) / ".trash"


def log_line(root, path, size, reason, action, do_write, rel=None):
    stamp = datetime.datetime.now().strftime("%Y-%m-%d %H:%M:%S")
    rel = rel or relpath(root, path)
    line = f"{stamp}\t{action}\t{rel}\t{size}\t{reason}"
    if do_write:
        tdir = trash_dir(root)
        tdir.mkdir(parents=True, exist_ok=True)
        with open(tdir / "clean-build-host.log", "a") as f:
            f.write(line + "\n")
    return line


def move_to_trash(root, path, now_date):
    """Move path under <root>/.trash/<date>/<original path>. Returns dest."""
    path = Path(path)
    dest_base = trash_dir(root) / now_date
    # keep the original absolute location under the date folder
    sub = str(path.resolve()).lstrip("/")
    dest = dest_base / sub
    dest.parent.mkdir(parents=True, exist_ok=True)
    shutil.move(str(path), str(dest))
    return dest


def purge_trash(root, trash_days, now, do_write, report):
    tdir = trash_dir(root)
    if not tdir.is_dir():
        return
    for dated in sorted(tdir.iterdir()):
        if not dated.is_dir():
            continue
        try:
            day = datetime.datetime.strptime(dated.name, "%Y-%m-%d")
        except ValueError:
            continue  # not a date folder (e.g. the log)
        # Count the age from the END of that day, so something moved late in the
        # evening still gets its full `trash_days` before it is deleted.
        end_of_day = day.timestamp() + 86400
        if end_of_day + trash_days * 86400 <= now:
            size = du_bytes(dated)
            report.append(("purge", relpath(root, dated), size,
                          f"in trash since {dated.name}, older than {trash_days} days"))
            if do_write:
                log_line(root, dated, size,
                        f"older than {trash_days} days", "purge", True)
                shutil.rmtree(dated, ignore_errors=True)


def relpath(root, path):
    try:
        return os.path.relpath(str(path), str(root))
    except ValueError:
        return str(path)


# ---------------------------------------------------------------------------
# main
# ---------------------------------------------------------------------------


def main(argv=None):
    ap = argparse.ArgumentParser(description="Nightly build-host clean-up (#1791, #1810).")
    ap.add_argument("--root", default="~/redox",
                    help="root folder to clean (default ~/redox)")
    ap.add_argument("--remove", action="store_true",
                    help="actually move finished paths to the trash "
                         "(default: dry run, list only)")
    ap.add_argument("--web-root",
                    default=os.environ.get("REDOX_WEB_ROOT") or "/srv/tftp",
                    help="folder of the web server "
                         "(default $REDOX_WEB_ROOT or /srv/tftp)")
    ap.add_argument("--remove-web", action="store_true",
                    help="with --remove: also move old files of the web root "
                         "to the trash (without it they are only listed)")
    ap.add_argument("--web-days", type=int, default=7,
                    help="a test repository or card goes after this many days "
                         "unchanged")
    ap.add_argument("--queue", default=None,
                    help="path to a local pi-tests queue.md "
                         "(default: fetch with gh)")
    ap.add_argument("--scratch-days", type=int, default=7,
                    help="a scratch entry goes after this many days unchanged")
    ap.add_argument("--trash-days", type=int, default=3,
                    help="trash older than this many days is deleted")
    ap.add_argument("--now", type=float, default=None,
                    help=argparse.SUPPRESS)  # test hook: override the clock
    args = ap.parse_args(argv)
    if args.remove_web and not args.remove:
        ap.error("--remove-web needs --remove")

    root = Path(os.path.expanduser(args.root)).resolve()
    now = args.now if args.now is not None else datetime.datetime.now().timestamp()
    now_date = datetime.datetime.fromtimestamp(now).strftime("%Y-%m-%d")

    if not root.is_dir():
        print(f"root does not exist: {args.root}", file=sys.stderr)
        return 2

    # Read the guards first. Without either we remove nothing.
    queue_text = read_queue(args.queue)
    gh_ok = github_reachable()
    guard = []
    if queue_text is None:
        guard.append("the pi-tests queue could not be read")
    if not gh_ok:
        guard.append("GitHub could not be read")

    # The web root counts only when it is there, and never with the trash in
    # it: the server would still hand out what was removed.
    web = Path(os.path.expanduser(args.web_root)).resolve()
    web_note = web_guard = ""
    pulls_text = ""
    if not web.is_dir():
        web, web_note = None, "no such folder, nothing to do"
    elif trash_dir(root).resolve().is_relative_to(web):
        web, web_note = None, "the trash would be inside it, nothing to do"
    elif gh_ok:
        pulls_text = read_pull_requests()
        if pulls_text is None:
            web_guard = "the open pull requests could not be read"

    protected = queue_protected_paths(queue_text, root) if queue_text else set()
    used = process_paths()

    removing = args.remove and not guard
    web_guard = web_guard or "; ".join(guard)
    removing_web = removing and args.remove_web and not web_guard
    mode = "REMOVE" if removing else "DRY RUN"
    print(f"clean-build-host: root={args.root} mode={mode} "
          f"scratch-days={args.scratch_days} trash-days={args.trash_days}")
    print(f"web root: {args.web_root} "
          + (web_note or ("mode=" + ("REMOVE" if removing_web else "DRY RUN")
                          + f" web-days={args.web_days}")))
    if guard:
        print("GUARD: " + "; ".join(guard) + " -> removing nothing.")
        if args.remove:
            print("       --remove was given but is held back by the guard.")

    would_remove = []   # (kind, relpath, size, reason)
    kept = []           # (kind, relpath, reason)

    # --- scratch -----------------------------------------------------------
    for entry in scratch_entries(root / "scratch"):
        rel = relpath(root, entry)
        if via_symlink(root, entry):
            kept.append(("scratch", rel, "symlink (not followed)"))
            continue
        if path_is_protected(entry, protected):
            kept.append(("scratch", rel, "named in an open pi-tests row"))
            continue
        if path_in_use(entry, used):
            kept.append(("scratch", rel, "in use by a running process"))
            continue
        if scratch_stale(entry, now, args.scratch_days):
            would_remove.append(("scratch", rel, du_bytes(entry),
                                 f"no change for >= {args.scratch_days} days"))
        else:
            kept.append(("scratch", rel, "changed within the last "
                         f"{args.scratch_days} days"))

    # --- work --------------------------------------------------------------
    for co in find_work_checkouts(root / "work"):
        rel = relpath(root, co)
        if via_symlink(root, co):
            kept.append(("work", rel, "symlink (not followed)"))
            continue
        if path_is_protected(co, protected):
            kept.append(("work", rel, "named in an open pi-tests row"))
            continue
        if path_in_use(co, used):
            kept.append(("work", rel, "in use by a running process"))
            continue
        branch = checkout_branch(co)
        if not branch:
            kept.append(("work", rel, "detached HEAD (no branch)"))
            continue
        if guard:
            # Cannot judge the pull request without GitHub; list as kept.
            kept.append(("work", rel, f"branch {branch}: not judged (guard)"))
            continue
        state, head_oid = pr_state_via_gh(co, branch)
        if state not in ("MERGED", "CLOSED"):
            kept.append(("work", rel,
                         f"branch {branch}: PR {state or 'not found'}"))
            continue
        doubts = checkout_doubts(co, head_oid)
        if doubts:
            kept.append(("work", rel,
                         f"branch {branch}: PR {state} but " + ", ".join(doubts)))
            continue
        would_remove.append(("work", rel, du_bytes(co),
                             f"branch {branch}: PR {state}, clean and pushed"))

    # --- act ---------------------------------------------------------------
    for kind, rel, size, reason in would_remove:
        target = root / rel
        # A linked worktree leaves a stale entry in its clone once it is gone;
        # note the clone's git dir now so we can prune it after the move.
        prune_git_dir = None
        if kind == "work" and removing and is_linked_worktree(target):
            _, cd, _ = git(target, "rev-parse", "--path-format=absolute",
                           "--git-common-dir")
            prune_git_dir = cd or None
        log_line(root, target, size, reason, "remove", removing)
        if removing:
            move_to_trash(root, target, now_date)
            if prune_git_dir:
                subprocess.run(["git", "--git-dir", prune_git_dir,
                                "worktree", "prune"],
                               capture_output=True, text=True)
        print(("REMOVED " if removing else "would remove ")
              + f"[{kind}] {rel}  {human(size)}  — {reason}")

    # --- web root ------------------------------------------------------------
    web_gone = []       # (name, size), removed or to be removed
    if web and web_guard:
        kept.append(("web", "(all)", f"not judged, {web_guard}"))
    elif web:
        with sdcard_lock(web) if removing_web else contextlib.nullcontext():
            verdicts = list(web_verdicts(
                web, queue_open_text(queue_text), pulls_text, used, now,
                args.web_days, standard_families(ROOT / "docs/standard-images.md")))
            for entry, reason in verdicts:
                rel = relpath(web, entry.paths[0])
                if reason:
                    kept.append(("web", rel, reason))
                    continue
                size = sum(du_bytes(p) for p in entry.paths)
                reason = ("no open row or pull request names it, no change for "
                          f">= {args.web_days} days")
                if removing_web:
                    log_line(root, entry.paths[0], size, reason, "remove", True,
                             rel=f"web:{rel}")
                    # The image first: a card without its checksum is never seen.
                    for path in entry.paths:
                        move_to_trash(root, path, now_date)
                web_gone.append((rel, size))
                print(("REMOVED " if removing_web else "would remove ")
                      + f"[web] {rel}  {human(size)}  — {reason}")
            if removing_web and web_gone:
                for problem in write_indexes(web, queue_text):
                    print(f"WARNING: {problem}")

    purge_report = []
    purge_trash(root, args.trash_days, now, removing, purge_report)
    for _, rel, size, reason in purge_report:
        print(("PURGED " if removing else "would purge ")
              + f"[trash] {rel}  {human(size)}  — {reason}")

    # --- summary (safe to paste: relative paths, counts, reasons) ----------
    print()
    print("Kept:")
    if not kept:
        print("  (nothing)")
    for kind, rel, reason in kept:
        print(f"  [{kind}] {rel}  — {reason}")
    total = sum(s for _, _, s, _ in would_remove)
    print()
    verb = "Removed" if removing else "Would remove"
    print(f"SUMMARY: {verb} {len(would_remove)} path(s), {human(total)}; "
          f"kept {len(kept)}; trash purge {len(purge_report)}.")
    if web:
        verb = "Removed" if removing_web else "Would remove"
        print(f"WEB ROOT: {verb} {len(web_gone)} path(s), "
              f"{human(sum(s for _, s in web_gone))}.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
