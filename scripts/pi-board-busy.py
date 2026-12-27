#!/usr/bin/env python3
"""Is a lab board taken in the pi-tests queue? (#1335)

The queue (queue.md on main of redox-rpi/pi-tests) marks the row that has a
board in its Status cell: **on the Pi** for the lab Pi 3B+, **on the Pi 400**,
**on the lab Zero**, **on the HomeNode Zero** for the others (queue rule 2).
The nightly needs the 3B+ only, so it must not stop for a row on another
board, and a mark nobody cleared must not stop it for days.

- Board of a row: from its marker. A plain **on the Pi** whose Needs cell
  names only another board (Pi 400, Zero) and not the 3B+ counts for that
  board: the old marker, used for Pi 400 rows before rule 2 named the boards
  (Test 1376 on 2026-12-26 stopped the 3B+ nightly).
- Age of a mark: from the queue's git history, the oldest commit in a row
  from now back in which the row still has the same marker. Older than
  --stale-hours: reported as stale and not counted.

Usage:
  scripts/pi-board-busy.py --clone <pi-tests clone> [--board 3b+]
                           [--ignore N] [--stale-hours H] [--ref origin/main]

Prints one line per row that takes the board and exits 1; 0 when the board is
free, 2 when the queue cannot be read. Notes (another board, stale marks) go
to stderr.
"""

import argparse
import re
import subprocess
import sys
import time

MARK = re.compile(r"\*\*on the ([^*]+?)\*\*")
ROW = re.compile(r"^\| *(\d+) *\|")
BOARDS = {"pi": "3b+", "pi 3b+": "3b+", "pi 400": "pi400", "lab zero": "zero", "homenode zero": "homenode-zero"}


def git(clone, *args):
    return subprocess.run(["git", "-C", clone, *args], capture_output=True, text=True, check=True).stdout


def cells(line):
    return [c.strip() for c in line.strip().strip("|").split(" | ")]


def marked_rows(queue):
    """{row number: (marker text, line)} for rows whose Status cell has a marker."""
    rows = {}
    for line in queue.splitlines():
        m = ROW.match(line)
        if not m:
            continue
        status = cells(line)[-1]
        mark = MARK.search(status)
        if mark:
            rows[m.group(1)] = (mark.group(1).strip(), line)
    return rows


def board_of(marker, line):
    board = BOARDS.get(marker.lower(), "other:" + marker)
    if board == "3b+" and marker.lower() == "pi":
        c = cells(line)
        needs = c[-2].lower() if len(c) >= 2 else ""
        others = [b for k, b in (("pi 400", "pi400"), ("zero", "zero")) if k in needs]
        if others and "3b+" not in needs:
            return others[0], True
    return board, False


def marked_since(clone, ref, number, marker, limit=400):
    """Commit time of the oldest commit, going back from ref, in which row
    `number` still carries `marker` (the oldest one looked at when the
    history runs out first)."""
    since = None
    for entry in git(clone, "log", f"-{limit}", "--format=%H %ct", ref, "--", "queue.md").split("\n"):
        if not entry:
            continue
        sha, ct = entry.split()
        text = git(clone, "show", f"{sha}:queue.md")
        row = marked_rows(text).get(number)
        if not row or row[0] != marker:
            return since
        since = int(ct)
    return since


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--clone", required=True)
    ap.add_argument("--board", default="3b+")
    ap.add_argument("--ignore", default="")
    ap.add_argument("--stale-hours", type=float, default=12)
    ap.add_argument("--ref", default="origin/main")
    ap.add_argument("--now", type=int, default=None, help=argparse.SUPPRESS)  # tests
    a = ap.parse_args()
    now = a.now or int(time.time())
    try:
        queue = git(a.clone, "show", f"{a.ref}:queue.md")
    except subprocess.CalledProcessError as e:
        print(f"cannot read queue.md at {a.ref} in {a.clone}: {e.stderr.strip()}", file=sys.stderr)
        return 2
    busy = 0
    for number, (marker, line) in sorted(marked_rows(queue).items(), key=lambda r: int(r[0])):
        if number == a.ignore:
            continue
        board, guessed = board_of(marker, line)
        if guessed:
            print(f"note: row {number} is marked **on the {marker}** but needs the {board};"
                  f" counted for the {board} (mark it **on the Pi 400** etc., queue rule 2)", file=sys.stderr)
        if board != a.board:
            print(f"note: row {number} is on another board ({board}), not the {a.board}", file=sys.stderr)
            continue
        since = marked_since(a.clone, a.ref, number, marker)
        if since is not None and now - since > a.stale_hours * 3600:
            print(f"warning: row {number} is marked **on the {marker}** since"
                  f" {time.strftime('%Y-%m-%d %H:%M UTC', time.gmtime(since))},"
                  f" {(now - since) / 3600:.1f} h, more than {a.stale_hours:g} h: stale, not counted",
                  file=sys.stderr)
            continue
        print(line[:200])
        busy += 1
    return 1 if busy else 0


if __name__ == "__main__":
    sys.exit(main())
