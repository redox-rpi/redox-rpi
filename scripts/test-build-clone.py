#!/usr/bin/env python3
"""Host test for scripts/build-clone.py: real git clones in a throwaway root, no network.

    scripts/test-build-clone.py
"""
import os
import subprocess
import sys
import tempfile
from pathlib import Path

SCRIPT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "build-clone.py")
fails = 0


def check(cond, msg):
    global fails
    print(("PASS " if cond else "FAIL ") + msg)
    if not cond:
        fails += 1


def git(where, *args):
    subprocess.run(["git", "-C", str(where), "-c", "user.name=t", "-c", "user.email=t@example.com", *args],
                   check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


with tempfile.TemporaryDirectory() as tmp:
    tmp = os.path.realpath(tmp)
    root = Path(tmp) / "root"
    build = root / "build"
    origin = Path(tmp) / "origin"
    origin.mkdir()
    git(origin, "init", "-q", "-b", "main")
    (origin / ".gitignore").write_text("/upstream/\n")
    (origin / "file").write_text("one\n")
    git(origin, "add", ".")
    git(origin, "commit", "-q", "-m", "one")
    build.mkdir(parents=True)
    for n in ("1", "2"):
        git(tmp, "clone", "-q", str(origin), str(build / n))
    for other in ("3", "nightly", "logs"):
        (build / other).mkdir()

    def run(*args, cwd=tmp):
        p = subprocess.run([sys.executable, SCRIPT, "--root", str(root), *args],
                           capture_output=True, text=True, cwd=cwd)
        return p.returncode, p.stdout.strip(), p.stderr.strip()

    def release(holder, *args):
        return run("release", holder, *args)

    # --- take ---
    rc, out, _ = run("list")
    check(rc == 0 and [x.split()[:2] for x in out.splitlines()] == [["1", "free"], ["2", "free"], ["3", "free"]],
          "list: the numbered folders only, all free")
    (build / "2/upstream/redox/build").mkdir(parents=True)
    rc, out, err = run("take", "kernel", "--for", "#123")
    check((rc, out) == (0, str(build / "2")), "take: the clone with a finished build first, only its path on stdout")
    check("on main" in err, "take: says which branch the clone is on")
    check("held by kernel" in run("list")[1] and "#123" in run("list")[1], "list: names the holder and the purpose")
    check(run("take", "kernel")[:2] == (0, str(build / "2")), "take: a holder gets the clone it has back")
    rc, out, err = run("take", "usb", "--clone", "2")
    check((rc, out) == (1, "") and "held by kernel" in err, "take: a held clone is refused, with its holder")
    check(run("take", "usb")[:2] == (0, str(build / "1")), "take: the next holder gets another clone")
    rc, out, err = run("take", "net")
    check((rc, out) == (0, str(build / "3")) and "clone the repository into it first" in err,
          "take: an empty folder comes last and says so")
    rc, out, err = run("take", "apps")
    check((rc, out) == (1, "") and "no clone is free" in err, "take: none free is exit 1")
    check(run("take", "apps", "--clone", "9")[0] == 1, "take: an unknown clone is refused")
    check(run("take", "two words")[0] == 2, "take: a holder must be one word")

    # --- release ---
    check(release("usb", "--clone", "2")[0] == 1, "release: only by the holder")
    (build / "2/file").write_text("two\n")
    rc, _, err = release("kernel")
    check(rc == 1 and "uncommitted" in err, "release: refused with an uncommitted change")
    git(build / "2", "switch", "-q", "-c", "topic")
    git(build / "2", "commit", "-q", "-a", "-m", "two")
    rc, _, err = release("kernel")
    check(rc == 1 and "on no remote" in err, "release: refused with an unpushed commit")
    git(build / "2", "push", "-q", "origin", "topic")
    sleeper = subprocess.Popen(["sleep", "60"], cwd=build / "2/upstream")
    try:
        rc, _, err = release("kernel")
        check(rc == 1 and f"{sleeper.pid} sleep" in err, "release: refused while a process runs in the clone")
    finally:
        sleeper.kill()
        sleeper.wait()
    rc, out, err = run("release", "kernel", cwd=build / "2")
    check(rc == 0, "release: pushed and idle, from a shell inside the clone")
    check((build / "2/file").read_text() == "two\n", "release: leaves the branch as it is")
    check(release("kernel")[0] == 1, "release: a second time is refused")

    # --- work that somebody left without holding the clone ---
    (build / "2/new").write_text("x\n")
    rc, _, err = run("take", "apps")
    check(rc == 1 and "nobody holds it, but it has 1 uncommitted" in err, "take: skips a clone with work left in it")
    check("left behind" in run("list")[1], "list: shows that work was left behind")
    check((build / "2/new").exists(), "take: removes nothing")
    (build / "2/new").unlink()
    release("net")
    (build / "3/stray").write_text("x\n")
    check(run("take", "apps", "--clone", "3")[0] == 1, "take: a folder with files but no clone is refused")
    (build / "3/stray").unlink()

    # --- force ---
    check(release("lead", "--clone", "1", "--force")[0] == 2, "force: needs a reason")
    (build / "1/file").write_text("dirty\n")
    check(release("lead", "--clone", "1", "--force", "--reason", "usb is gone")[0] == 0, "force: releases any clone")
    log = (build / ".clones/log").read_text()
    check("forced, was held by usb: usb is gone" in log, "force: is logged with the old holder and the reason")
    check((build / "1/file").read_text() == "dirty\n", "force: leaves the changes alone")
    check(run("take", "apps", "--clone", "1")[0] == 1, "force: the work left there still keeps the clone back")
    git(build / "1", "checkout", "-q", "--", "file")

    # --- a damaged record, and many at once ---
    (build / ".clones/1.json").write_text("{")
    check(run("take", "apps", "--clone", "1")[0] == 1, "take: a damaged record does not count as free")
    (build / ".clones/1.json").unlink()
    procs = [subprocess.Popen([sys.executable, SCRIPT, "--root", str(root), "take", f"s{i}"], cwd=tmp,
                              stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True) for i in range(12)]
    got = [p.communicate()[0].strip() for p in procs]
    check(sorted(g for g in got if g) == [str(build / n) for n in ("1", "2", "3")],
          "take: 12 at the same time share out 3 clones, each once")

print("ok" if fails == 0 else f"{fails} failed")
sys.exit(1 if fails else 0)
