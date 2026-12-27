#!/usr/bin/env python3
"""A RedoxFS file never shows content it had before (#1275).

Writes files on a RedoxFS mounted through FUSE and the same bytes into a
model in memory, and compares the two: right after the writes, and again
after an unmount and a new mount. Cases:

  overwrite   zeros, and data with zeros at its end, over random bytes, for
              sizes below, at and above a record (128 KiB)
  grow        a file shortened, then made longer with ftruncate
  gap         a file shortened, then written behind its end (lseek)
  space       removed and emptied files give their blocks back (#197),
              also more than 1000 files removed while they are open
  random      writes, truncates and gaps at random places (fixed seed)

Usage:
  scripts/test-redoxfs-overwrite.py [--work DIR] [--ops N] [--seed N]

Needs FUSE, and redoxfs and redoxfs-mkfs built with patches/redoxfs/: from
REDOXFS / REDOXFS_MKFS, the fstools of a build in this clone, or the PATH.
Run in CI by .github/workflows/image-tools.yml.
"""

import argparse
import os
import random
import resource
import shutil
import subprocess
import sys
import tempfile
import time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
RECORD = 128 * 1024
# Files up to about this size are stored in the node itself.
INLINE = 3000
OPEN_FILES = 3000
SIZES = [1, 100, INLINE, 4096, 5000, RECORD - 1, RECORD, RECORD + 1,
         RECORD + 5000, 3 * RECORD, 6220817]


def tool(name, variable):
    path = os.environ.get(variable)
    if not path:
        path = os.path.join(ROOT, "upstream/redox/build/fstools/bin", name)
        if not os.access(path, os.X_OK):
            path = shutil.which(name)
    if not path:
        sys.exit(f"{name} not found: build the fstools or set {variable}")
    return path


class Mount:
    def __init__(self, work):
        self.image = os.path.join(work, "test.fs")
        self.dir = os.path.join(work, "mnt")
        self.log = open(os.path.join(work, "redoxfs.log"), "w")
        self.redoxfs = tool("redoxfs", "REDOXFS")
        self.process = None
        os.makedirs(self.dir, exist_ok=True)
        with open(self.image, "wb") as f:
            f.truncate(256 * 1024 * 1024)
        subprocess.run([tool("redoxfs-mkfs", "REDOXFS_MKFS"), self.image],
                       check=True, stdout=self.log, stderr=self.log)

    def mount(self):
        # -d: stay in the foreground
        self.process = subprocess.Popen([self.redoxfs, "-d", self.image, self.dir],
                                        stdout=self.log, stderr=self.log)
        for _ in range(100):
            if os.path.ismount(self.dir):
                return
            if self.process.poll() is not None:
                break
            time.sleep(0.1)
        sys.exit(f"redoxfs did not mount, see {self.log.name}")

    def unmount(self):
        command = shutil.which("fusermount3") or "fusermount"
        for _ in range(50):
            if subprocess.run([command, "-u", self.dir], stderr=self.log).returncode == 0:
                break
            time.sleep(0.1)
        self.process.wait(timeout=60)

    def again(self):
        self.unmount()
        self.mount()


class Check:
    def __init__(self, mount):
        self.mount = mount
        self.model = {}
        self.case = {}
        self.failed = 0
        self.passed = 0

    def path(self, name):
        return os.path.join(self.mount.dir, name)

    def write(self, name, data, offset=0, truncate=False):
        """Writes `data`, like `cat >` with truncate=True."""
        flags = os.O_CREAT | os.O_WRONLY | (os.O_TRUNC if truncate else 0)
        fd = os.open(self.path(name), flags, 0o644)
        try:
            done = 0
            while done < len(data):
                done += os.pwrite(fd, data[done:], offset + done)
        finally:
            os.close(fd)
        old = bytearray() if truncate else self.model.get(name, bytearray())
        if len(old) < offset:
            old.extend(bytes(offset - len(old)))
        old[offset:offset + len(data)] = data
        self.model[name] = old

    def truncate(self, name, size):
        os.truncate(self.path(name), size)
        old = self.model[name]
        if size < len(old):
            del old[size:]
        else:
            old.extend(bytes(size - len(old)))

    def compare(self, when):
        for name, want in self.model.items():
            with open(self.path(name), "rb") as f:
                got = f.read()
            if got == want:
                self.passed += 1
                continue
            self.failed += 1
            if len(got) != len(want):
                what = f"{len(got)} bytes long, not {len(want)}"
            else:
                bad = [i for i in range(len(want)) if got[i] != want[i]]
                what = f"{len(bad)} bytes wrong, first at {bad[0]}"
            print(f"FAIL {self.case.get(name, name)}, {when}: {what}")

    def ok(self, text, good, detail=""):
        if good:
            self.passed += 1
        else:
            self.failed += 1
            print(f"FAIL {text}: {detail}")


def fill(rng, size):
    """Random bytes without a zero, so every old byte is seen."""
    return rng.randbytes(size).replace(b"\0", b"\1")


def fixed_cases(check, rng):
    for size in SIZES:
        # The new data: zeros; the second half zeros; only the last byte not.
        for kind, data in (
            ("zeros", bytes(size)),
            ("half zeros", fill(rng, size // 2) + bytes(size - size // 2)),
            ("zeros and one byte", bytes(size - 1) + b"x"),
        ):
            name = f"over-{size}-{kind.replace(' ', '-')}"
            check.case[name] = f"overwrite {size} bytes with {kind}"
            check.write(name, fill(rng, size), truncate=True)
            check.write(name, data, truncate=True)

        for short in sorted({0, 1, size // 2, size - 1, size // RECORD * RECORD}):
            if short >= size:
                continue
            for target in sorted({size, size + 10, size + RECORD}):
                name = f"grow-{size}-{short}-{target}"
                check.case[name] = f"{size} bytes shortened to {short}, ftruncate to {target}"
                check.write(name, fill(rng, size), truncate=True)
                check.truncate(name, short)
                check.truncate(name, target)

                name = f"gap-{size}-{short}-{target}"
                check.case[name] = f"{size} bytes shortened to {short}, write at {target}"
                check.write(name, fill(rng, size), truncate=True)
                check.truncate(name, short)
                check.write(name, b"end", offset=target)


def free_bytes(check):
    """Free space, after a new mount has replayed the allocation log."""
    check.mount.again()
    st = os.statvfs(check.mount.dir)
    return st.f_bfree * st.f_frsize


def space_cases(check, rng):
    # A few blocks of the allocation log and the directory may differ.
    slack = 512 * 1024
    names = [f"space-{i}" for i in range(200)]
    for size in (5000, RECORD + 5000):
        data = fill(rng, size)
        before = free_bytes(check)
        for name in names:
            check.write(name, data, truncate=True)
        for name in names:
            check.truncate(name, 0)
        for name in names:
            os.unlink(check.path(name))
            del check.model[name]
        lost = before - free_bytes(check)
        check.ok(f"200 files of {size} bytes removed", lost <= slack, f"{lost} bytes lost")

    # Removed while open: more files than one block of the release list
    # holds (about 1000).
    soft, hard = resource.getrlimit(resource.RLIMIT_NOFILE)
    resource.setrlimit(resource.RLIMIT_NOFILE, (min(OPEN_FILES + 100, hard), hard))
    data = fill(rng, 5000)
    before = free_bytes(check)
    fds = []
    for i in range(OPEN_FILES):
        path = check.path(f"open-{i}")
        fd = os.open(path, os.O_CREAT | os.O_RDWR, 0o644)
        os.write(fd, data)
        fds.append(fd)
        os.unlink(path)
    for fd in fds:
        os.close(fd)
    lost = before - free_bytes(check)
    check.ok(f"{OPEN_FILES} files removed while open", lost <= slack, f"{lost} bytes lost")


def random_cases(check, rng, ops):
    names = [f"random-{i}" for i in range(6)]
    for name in names:
        check.case[name] = f"{name} after random writes and truncates"
        check.write(name, b"", truncate=True)
    failed_before = check.failed
    limits = [2 * INLINE, 20000, 3 * RECORD]
    for n in range(ops):
        name = rng.choice(names)
        limit = rng.choice(limits)
        kind = rng.randrange(5)
        if kind == 0:
            check.truncate(name, rng.randrange(limit))
        elif kind == 1:
            check.truncate(name, 0)
        else:
            size = rng.randrange(1, limit // 2)
            data = bytes(size) if kind == 2 else fill(rng, size)
            check.write(name, data, offset=rng.randrange(limit))
        if n % 100 == 99:
            check.mount.again()
            check.compare(f"random operation {n + 1}")
            if check.failed > failed_before:
                return


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--work", help="directory for the image and the mount point")
    parser.add_argument("--ops", type=int, default=2000, help="random operations")
    parser.add_argument("--seed", type=int, default=1275)
    args = parser.parse_args()
    work = args.work or tempfile.mkdtemp(prefix="redoxfs-overwrite.")
    os.makedirs(work, exist_ok=True)
    rng = random.Random(args.seed)

    mount = Mount(work)
    mount.mount()
    check = Check(mount)
    try:
        fixed_cases(check, rng)
        check.compare("at once")
        mount.again()
        check.compare("after a new mount")
        for name in check.model:
            os.unlink(check.path(name))
        check.model.clear()
        space_cases(check, rng)
        random_cases(check, rng, args.ops)
    finally:
        mount.unmount()
    if not args.work:
        shutil.rmtree(work)
    print(f"{check.passed} checks passed, {check.failed} failed")
    sys.exit(1 if check.failed else 0)


if __name__ == "__main__":
    main()
