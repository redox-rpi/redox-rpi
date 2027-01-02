#!/usr/bin/env python3
"""Check a change to the channel files of redox-rpi/pkg (#1295).

channel/v0.11 in redox-rpi/pkg holds one line, the newest patch release of
that minor version, such as v0.11.1. Every release card with a v0.11 reads it
on `pkg update` (patches/pkgutils/0012), so a wrong file reaches all of them.
redox-rpi/pkg runs this check on every pull request (the workflow is in
docs/packages.md, "The channel file").

For every file under channel/ that differs between the two commits:
- the file is channel/v<major>.<minor>, and it is not deleted;
- it holds exactly one line, a release of that minor version;
- the number goes up (a new file may start at any release);
- the package release exists in redox-rpi/pkg and is no pre-release;
- the release has a repo.toml, and its public key is the one release cards
  hold (patches/experiments/pkg-repo/id_ed25519.pub.toml).

Usage: scripts/check-pkg-channel.py <clone of redox-rpi/pkg> <base> <head>
GH_TOKEN, if set, is used for the GitHub API. Exit status: 0 all good or no
channel file changed, 1 a check failed, 2 the check could not run.
"""

import json
import os
import re
import subprocess
import sys
import urllib.error
import urllib.request
from pathlib import Path

REPO = "redox-rpi/pkg"
KEY = Path(__file__).resolve().parent.parent / "patches/experiments/pkg-repo/id_ed25519.pub.toml"
RELEASE = re.compile(r"(v(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*))\.(0|[1-9][0-9]*)", re.ASCII)


def number(text, minor):
    """The patch number of a channel file's content, None if it is not exactly
    one line with a release of `minor`."""
    match = RELEASE.fullmatch(text.removesuffix("\n"))
    return int(match[2]) if match and match[1] == minor else None


def problems(path, old, new, release, key):
    """What is wrong with the change of one file, as a list of lines.

    old, new: its content before and after, None where there is no file.
    release(tag): the package release as (pre-release?, asset names, key
    text), or None if there is none. key: the key release cards hold."""
    minor = path.removeprefix("channel/")
    if not re.fullmatch(r"v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)", minor, re.ASCII):
        return [f"{path}: not a channel file, its name must be like channel/v0.11"]
    if new is None:
        return [f"{path}: deleted, but cards with {minor} read it"]
    after = number(new, minor)
    if after is None:
        return [f"{path}: must hold one line with a release of {minor}, like {minor}.1"]
    found = []
    before = number(old, minor) if old is not None else None
    if before is not None and after <= before:
        found.append(f"{path}: {minor}.{after} is not higher than {minor}.{before}")
    tag = f"{minor}.{after}"
    info = release(tag)
    if info is None:
        return found + [f"{path}: {REPO} has no published release {tag}"]
    prerelease, assets, release_key = info
    if prerelease:
        found.append(f"{path}: {tag} is a pre-release")
    if "repo.toml" not in assets:
        found.append(f"{path}: the release {tag} has no repo.toml")
    if (release_key or "").strip() != key.strip():
        found.append(f"{path}: the public key of {tag} is not the one release cards hold")
    return found


def fetch(url, token=None):
    """The body of `url` as text, None if it does not exist."""
    request = urllib.request.Request(url)
    if token:
        request.add_header("Authorization", f"Bearer {token}")
    try:
        with urllib.request.urlopen(request, timeout=60) as answer:
            return answer.read().decode()
    except urllib.error.HTTPError as e:
        if e.code == 404:
            return None
        raise


def github_release(tag):
    """The release as problems() wants it. A draft has no tag to ask for."""
    text = fetch(f"https://api.github.com/repos/{REPO}/releases/tags/{tag}", os.environ.get("GH_TOKEN"))
    if text is None:
        return None
    data = json.loads(text)
    key = fetch(f"https://github.com/{REPO}/releases/download/{tag}/id_ed25519.pub.toml")
    return data["prerelease"] or data["draft"], [a["name"] for a in data["assets"]], key


def main():
    if len(sys.argv) != 4:
        print(__doc__, file=sys.stderr)
        return 2
    clone, base, head = sys.argv[1:]

    def git(*args):
        return subprocess.run(["git", "-C", clone, *args], capture_output=True, text=True, check=True).stdout

    def content(commit, path):
        return git("show", f"{commit}:{path}") if git("ls-tree", commit, "--", path) else None

    try:
        changed = git("diff", "--name-only", "--no-renames", "-z", base, head, "--", "channel").split("\0")[:-1]
        found = []
        for path in changed:
            found += problems(path, content(base, path), content(head, path), github_release, KEY.read_text())
    except (OSError, ValueError, subprocess.CalledProcessError) as e:
        print(f"cannot check: {e}", file=sys.stderr)
        return 2
    for line in found:
        print(line)
    print(f"{len(changed)} channel files changed, {len(found)} problems")
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main())
