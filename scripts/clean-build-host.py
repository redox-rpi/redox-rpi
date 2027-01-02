#!/usr/bin/env python3
"""Nightly clean-up for the build host: stale scratch and finished work copies (#1791).

The build host fills up with throwaway scratch directories and with git
checkouts of branches whose pull request is long merged. This removes them so
sessions no longer write delete lists by hand.

Only two folders under the root (default ``~/redox``) are ever touched:

  scratch/<topic>/<name>   removed when nothing inside it changed for 7 days.
  work/<topic>/...         a git checkout or worktree is removed when the pull
                           request of its branch is merged or closed AND it
                           holds no uncommitted change, no untracked file that
                           git does not ignore, no stash, and no commit that is
                           missing on GitHub. No pull request, or any doubt:
                           kept and listed.

Nothing outside scratch/ and work/ is ever touched.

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
Removing needs ``--remove``. Paths are printed relative to the root, so the
output carries no home or host name and can be pasted into an issue.

Usage:
  scripts/clean-build-host.py [--root ~/redox] [--remove]
                              [--queue PATH] [--scratch-days 7] [--trash-days 3]
"""
import argparse
import datetime
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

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
# trash
# ---------------------------------------------------------------------------


def trash_dir(root):
    return Path(root) / ".trash"


def log_line(root, path, size, reason, action, do_write):
    stamp = datetime.datetime.now().strftime("%Y-%m-%d %H:%M:%S")
    rel = relpath(root, path)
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
    ap = argparse.ArgumentParser(description="Nightly build-host clean-up (#1791).")
    ap.add_argument("--root", default="~/redox",
                    help="root folder to clean (default ~/redox)")
    ap.add_argument("--remove", action="store_true",
                    help="actually move finished paths to the trash "
                         "(default: dry run, list only)")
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

    protected = queue_protected_paths(queue_text, root) if queue_text else set()
    used = process_paths()

    removing = args.remove and not guard
    mode = "REMOVE" if removing else "DRY RUN"
    print(f"clean-build-host: root={args.root} mode={mode} "
          f"scratch-days={args.scratch_days} trash-days={args.trash_days}")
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
    return 0


if __name__ == "__main__":
    sys.exit(main())
