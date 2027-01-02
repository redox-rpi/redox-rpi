#!/usr/bin/env python3
"""Take, list and release the shared build clones of a build host.

A build host has a few full clones of this repository with their build output
(build/1, build/2, ... under the root, default ~/redox) that all sessions
share. This script records who uses which one, so two sessions never work in
the same clone. The lock in build-image.sh only keeps two builds apart.

Usage:
  scripts/build-clone.py list
  scripts/build-clone.py take <holder> [--for TEXT] [--clone N]
  scripts/build-clone.py release <holder> [--clone N]
  scripts/build-clone.py release <holder> --clone N --force --reason TEXT

  take      reserves a free clone and prints its path (only that on stdout):
                cd "$(scripts/build-clone.py take kernel --for '#123')"
            A clone with a finished build comes first. Without --clone, a
            holder that already has one gets the same one back.
  release   gives it back. Refused while it has uncommitted changes, commits
            that are on no remote, or a running process.
  --force   releases a clone in any state, also one that <holder> does not
            hold (<holder> is who forces it). Only after the holder agreed or
            is known to be gone; it is logged with the reason.

take skips a clone that nobody holds but where somebody left uncommitted or
unpushed work or a running process, and says so. The script never resets,
cleans or switches anything in a clone.

Only numbered folders are shared clones. An empty one counts as free; clone
into it first. The records are in build/.clones/ under the root, outside the
clones, so no git command in a clone can remove them: N.json per held clone,
and log with every take and release.

Exit codes: 0 done, 1 refused or no clone free, 2 wrong arguments.
"""
import argparse
import contextlib
import datetime
import fcntl
import json
import os
import re
import subprocess
import sys
from pathlib import Path


class Refused(Exception):
    """The request cannot be met; the text says why."""


def git(clone, *args):
    p = subprocess.run(["git", "-C", str(clone), *args], capture_output=True, text=True)
    if p.returncode != 0:
        raise Refused(f"git {args[0]} failed in {clone}: {p.stderr.strip()}")
    return p.stdout.strip()


def own_processes():
    """This process and its parents: the shell that runs the script may be in the clone."""
    pids, pid = set(), os.getpid()
    while pid > 1 and pid not in pids:
        pids.add(pid)
        try:
            # The command name in parentheses may hold spaces: split after it.
            stat = Path(f"/proc/{pid}/stat").read_text()
            pid = int(stat.rpartition(")")[2].split()[1])
        except (OSError, ValueError, IndexError):
            break
    return pids


def processes_in(clone):
    """"<pid> <name>" of every other process whose working directory is in the clone."""
    top, skip, found = os.path.realpath(clone), own_processes(), []
    for entry in Path("/proc").glob("[0-9]*"):
        if int(entry.name) in skip:
            continue
        try:
            cwd = os.readlink(entry / "cwd")
            if cwd == top or cwd.startswith(top + "/"):
                found.append(f"{entry.name} {(entry / 'comm').read_text().strip()}")
        except OSError:
            continue    # gone, or another user's
    return sorted(found, key=lambda p: int(p.split()[0]))


def is_empty(clone):
    return not any(clone.iterdir())


def branch_of(clone):
    if is_empty(clone):
        return "(empty)"
    return git(clone, "branch", "--show-current") or "detached " + git(clone, "rev-parse", "--short", "HEAD")


def left_behind(clone):
    """What somebody would lose, or what still runs, in the clone: a list of texts."""
    found = []
    if not is_empty(clone):
        # Without its own .git, git would answer for a repository further up.
        if not (clone / ".git").exists():
            return ["files but no git clone"]
        changes = git(clone, "status", "--porcelain").splitlines()
        if changes:
            found.append(f"{len(changes)} uncommitted change(s)")
        ahead = git(clone, "rev-list", "--count", "HEAD", "--not", "--remotes")
        if ahead != "0":
            found.append(f"{ahead} commit(s) on no remote ({branch_of(clone)})")
    running = processes_in(clone)
    if running:
        more = f" and {len(running) - 3} more" if len(running) > 3 else ""
        found.append("running: " + ", ".join(running[:3]) + more)
    return found


class Clones:
    def __init__(self, root):
        self.build = Path(root).expanduser() / "build"
        self.records = self.build / ".clones"

    @contextlib.contextmanager
    def lock(self):
        """One take or release at a time, so the check and the record belong together."""
        self.records.mkdir(exist_ok=True)
        with open(self.records / "lock", "w") as f:
            fcntl.flock(f, fcntl.LOCK_EX)
            yield

    def all(self):
        found = [p for p in self.build.iterdir() if re.fullmatch(r"[0-9]+", p.name) and p.is_dir()]
        return sorted(found, key=lambda p: int(p.name))

    def get(self, number):
        for clone in self.all():
            if clone.name == str(number):
                return clone
        raise Refused(f"there is no shared clone {number}")

    def record(self, clone):
        """The clone's record, or None when nobody holds it."""
        try:
            text = (self.records / f"{clone.name}.json").read_text()
        except FileNotFoundError:
            return None
        try:
            rec = json.loads(text)
            return {key: str(rec[key]) for key in ("holder", "for", "since")}
        except (ValueError, KeyError, TypeError):
            # Never take a damaged record for a free clone.
            return {"holder": "(unreadable record)", "for": "", "since": "?"}

    def held_by(self, holder):
        return [c for c in self.all() if (self.record(c) or {}).get("holder") == holder]

    def log(self, text):
        now = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%MZ")
        with open(self.records / "log", "a") as f:
            f.write(f"{now} {text}\n")
        return now

    def take(self, holder, purpose="", number=None):
        """(path, note) of the clone that the holder now has."""
        with self.lock():
            mine = self.held_by(holder)
            if number is None and mine:
                return mine[0], f"{holder} already holds clone {mine[0].name}"
            if number is not None:
                candidates = [self.get(number)]
                if candidates[0] in mine:
                    return candidates[0], f"{holder} already holds clone {number}"
            else:
                # A finished build first: an empty or new clone builds everything.
                candidates = sorted(self.all(), key=lambda c: (
                    not (c / "upstream/redox/build").is_dir(), int(c.name)))
            why = []
            for clone in candidates:
                rec = self.record(clone)
                if rec:
                    why.append(f"clone {clone.name}: held by {rec['holder']} since {rec['since']} {rec['for']}".rstrip())
                    continue
                try:
                    left = left_behind(clone)
                except Refused as e:
                    left = [str(e)]
                if left:
                    why.append(f"clone {clone.name}: nobody holds it, but it has " + "; ".join(left))
                    continue
                since = self.log(f"take {clone.name} {holder} {purpose}".rstrip())
                tmp = self.records / f"{clone.name}.tmp"
                tmp.write_text(json.dumps({"holder": holder, "for": purpose, "since": since}) + "\n")
                tmp.rename(self.records / f"{clone.name}.json")
                note = f"clone {clone.name} is yours, on {branch_of(clone)}"
                if is_empty(clone):
                    note += ": clone the repository into it first"
                return clone, "\n".join(why + [note])
            raise Refused("\n".join(why + ["no clone is free"]))

    def release(self, holder, number=None, force=False, reason=""):
        with self.lock():
            if number is None:
                mine = self.held_by(holder)
                if len(mine) != 1:
                    raise Refused(f"{holder} holds {len(mine)} clones" + (": name one with --clone" if mine else ""))
                clone = mine[0]
            else:
                clone = self.get(number)
            rec = self.record(clone)
            if rec is None:
                raise Refused(f"nobody holds clone {clone.name}")
            if not force:
                if rec["holder"] != holder:
                    raise Refused(f"clone {clone.name} is held by {rec['holder']}, not {holder}")
                left = left_behind(clone)
                if left:
                    raise Refused(f"clone {clone.name} still has " + "; ".join(left) + "\n"
                                  "Commit and push, or go back to origin/main (git switch --detach origin/main; "
                                  "the branch stays), and end what runs there.")
            (self.records / f"{clone.name}.json").unlink()
            how = f" (forced, was held by {rec['holder']}: {reason})" if force else ""
            self.log(f"release {clone.name} {holder}{how}")
            return f"clone {clone.name} is free{how}"

    def list(self):
        lines = []
        for clone in self.all():
            rec = self.record(clone)
            try:
                branch, left = branch_of(clone), left_behind(clone)
            except Refused as e:
                branch, left = "?", [str(e)]
            if rec:
                state = f"held by {rec['holder']} since {rec['since']} {rec['for']}".rstrip()
            else:
                state = "not held, but in use or left behind" if left else "free"
            lines.append(f"{clone.name}  {state}  [{branch}]" + (f"  {'; '.join(left)}" if left else ""))
        return lines


def name(text):
    if not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9._-]*", text):
        raise argparse.ArgumentTypeError("a holder is one word: letters, digits, . _ -")
    return text


def line(text):
    return " ".join(text.split())


def main(argv=None):
    parser = argparse.ArgumentParser(description="Take, list and release the shared build clones.")
    parser.add_argument("--root", default=os.environ.get("REDOX_BUILD_ROOT", "~/redox"),
                        help="folder with build/1, build/2, ... (default: $REDOX_BUILD_ROOT, else ~/redox)")
    sub = parser.add_subparsers(dest="command", required=True)
    sub.add_parser("list", help="every clone with its holder, branch and state")
    p = sub.add_parser("take", help="reserve a free clone and print its path")
    p.add_argument("holder", type=name)
    p.add_argument("--for", dest="purpose", type=line, default="", help="what for, e.g. an issue number")
    p.add_argument("--clone", type=int, help="this clone, not any free one")
    p = sub.add_parser("release", help="give a clone back")
    p.add_argument("holder", type=name)
    p.add_argument("--clone", type=int)
    p.add_argument("--force", action="store_true", help="in any state, whoever holds it; needs --clone and --reason")
    p.add_argument("--reason", type=line, default="")
    args = parser.parse_args(argv)
    if args.command == "release" and args.force and (args.clone is None or not args.reason):
        parser.error("--force needs --clone and --reason")

    clones = Clones(args.root)
    if not clones.build.is_dir():
        print(f"no folder {clones.build}", file=sys.stderr)
        return 1
    try:
        if args.command == "list":
            print("\n".join(clones.list()) or "no shared clones")
        elif args.command == "take":
            path, note = clones.take(args.holder, args.purpose, args.clone)
            print(note, file=sys.stderr)
            print(path)
        else:
            print(clones.release(args.holder, args.clone, args.force, args.reason))
    except Refused as e:
        print(e, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
