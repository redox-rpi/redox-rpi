#!/usr/bin/env python3
"""Check that the packages of our repository find their shared libraries.

For every package in a repository made by scripts/publish-pkg-repo.sh: reads
the libraries its programs and libraries ask for (DT_NEEDED) and looks for
each one

- with --image: in what `pkg install` leaves on that image. `pkg` does not
  replace a dependency the image already has, even when the image's build has
  no shared library (#1319, zlib built from source). So such a dependency
  counts as the image has it, every other one as the repository has it;
- without --image: in the package and its dependencies in the repository, and
  in relibc, libgcc and libstdcxx, which every image has.

A library that should come from a dependency that is neither in the image nor
in the repository (pkg takes it from static.redox-os.org) cannot be checked;
these are listed, but do not fail. Libraries opened at run time (dlopen) are
not seen.

Usage:
  scripts/check-pkg-libs.py [--image <image>] [--pkgar <tool>] <repository> [<package>...]

  <repository>  directory with repo.toml or aarch64-unknown-redox/repo.toml
  <image>       a card image or harddrive.img, mounted read-only with
                scripts/mount-image.sh (FUSE)
  --pkgar       default build/tools/bin/pkgar (publish-pkg-repo.sh installs it)

Exit status: 0 all found, 1 a library is missing, 2 the check did not run.
"""

import argparse
import os
import struct
import subprocess
import sys
import tempfile
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TARGET = "aarch64-unknown-redox"
LIB_DIRS = ("lib", "usr/lib")
# In every image: relibc, libgcc and libstdcxx.
BASE = {"libc.so", "libc.so.6", "libgcc_s.so.1", "libstdc++.so.6"}


def needed(path):
    """The DT_NEEDED names of a 64-bit little-endian ELF file, [] for others."""
    with open(path, "rb") as f:
        head = f.read(64)
        if len(head) < 64 or head[:6] != b"\x7fELF\x02\x01":
            return []
        phoff = struct.unpack_from("<Q", head, 32)[0]
        phentsize, phnum = struct.unpack_from("<HH", head, 54)
        f.seek(phoff)
        table = f.read(phentsize * phnum)
        loads, dynamic = [], None
        for i in range(phnum):
            kind, _, offset, vaddr, _, filesz = struct.unpack_from("<IIQQQQ", table, i * phentsize)
            if kind == 1:
                loads.append((vaddr, offset, filesz))
            elif kind == 2:
                dynamic = (offset, filesz)
        if dynamic is None:
            return []
        f.seek(dynamic[0])
        data = f.read(dynamic[1])
        names, strtab = [], None
        for tag, value in struct.iter_unpack("<qQ", data[: len(data) // 16 * 16]):
            if tag == 0:
                break
            if tag == 1:
                names.append(value)
            elif tag == 5:
                strtab = value
        for vaddr, offset, filesz in loads:
            if strtab is not None and vaddr <= strtab < vaddr + filesz:
                f.seek(offset + strtab - vaddr)
                strings = f.read(filesz - (strtab - vaddr))
                return [strings[n : strings.index(b"\0", n)].decode() for n in names]
    if names:
        raise ValueError(f"{path}: no string table for its libraries")
    return []


def libraries(root):
    """File names in the library directories; a broken link does not count."""
    found = set()
    for d in LIB_DIRS:
        base = root / d
        if not base.is_dir():
            continue
        for entry in base.iterdir():
            target = entry
            for _ in range(8):
                if not target.is_symlink():
                    break
                link = os.readlink(target)
                # an absolute link starts at the root of the image
                target = root / link.lstrip("/") if link.startswith("/") else target.parent / link
            if target.is_file():
                found.add(entry.name)
    return found


def wanted(root):
    """Library name -> one file that asks for it."""
    result = {}
    for path, _, files in os.walk(root):
        for name in files:
            full = Path(path, name)
            if full.is_symlink() or not full.is_file():
                continue
            for lib in needed(full):
                result.setdefault(lib, str(full.relative_to(root)))
    return result


class Image:
    def __init__(self, image, work):
        self.dir = Path(work, "image")
        self.mount = [ROOT / "scripts/mount-image.sh"]
        subprocess.run([*self.mount, image, "--dir", self.dir], check=True, stdout=subprocess.DEVNULL)
        try:
            with open(self.dir / "etc/pkg/packages.toml", "rb") as f:
                self.packages = set(tomllib.load(f)["installed"])
            self.libs = libraries(self.dir)
        finally:
            subprocess.run([*self.mount, "--unmount", self.dir], check=True, stdout=subprocess.DEVNULL)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--image")
    ap.add_argument("--pkgar", default=str(ROOT / "build/tools/bin/pkgar"))
    ap.add_argument("repository", type=Path)
    ap.add_argument("package", nargs="*")
    args = ap.parse_args()

    repo = args.repository
    if not (repo / "repo.toml").is_file():
        repo = repo / TARGET
    keys = [p for p in (args.repository / "id_ed25519.pub.toml", repo / "id_ed25519.pub.toml") if p.is_file()]
    if not (repo / "repo.toml").is_file() or not keys:
        exit2(f"{args.repository}: no repo.toml or no id_ed25519.pub.toml")
    with open(repo / "repo.toml", "rb") as f:
        names = list(tomllib.load(f)["packages"])
    for name in args.package:
        if name not in names:
            exit2(f"{name} is not in {repo}")

    depends, wants, has = {}, {}, {}
    with tempfile.TemporaryDirectory() as work:
        image = Image(args.image, work) if args.image else None
        for name in names:
            with open(repo / f"{name}.toml", "rb") as f:
                depends[name] = [d.split(":")[0] for d in tomllib.load(f).get("depends", [])]
            with tempfile.TemporaryDirectory(dir=work) as stage:
                subprocess.run(
                    [args.pkgar, "extract", "--pkey", keys[0], "--archive", repo / f"{name}.pkgar", stage],
                    check=True, stdout=subprocess.DEVNULL,
                )
                wants[name] = wanted(Path(stage))
                has[name] = libraries(Path(stage))

    owners = {}
    for name in names:
        for lib in has[name]:
            owners.setdefault(lib, []).append(name)

    missing, unknown, count = {}, {}, 0
    for name in args.package or names:
        closure, queue, outside = set(), [name], set()
        while queue:
            n = queue.pop()
            if n in closure:
                continue
            if image and n in image.packages and n != name:
                continue
            if n not in depends:
                outside.add(n)
                continue
            closure.add(n)
            queue += depends[n]
        there = set(image.libs if image else BASE)
        for n in closure:
            there |= has[n]
        for n in sorted(closure):
            for lib, user in sorted(wants[n].items()):
                count += 1
                if lib in there:
                    continue
                if outside:
                    unknown.setdefault(name, set()).add(f"{lib} (from {', '.join(sorted(outside))}?)")
                    continue
                hint = ""
                if lib in owners:
                    owner = owners[lib][0]
                    hint = (f"; the image's {owner} does not have it, the repository's does"
                            if image and owner in image.packages
                            else f"; {owner} has it, but is not a dependency")
                missing.setdefault(f"{lib}, for {n}'s {user}{hint}", []).append(name)
    for text, roots in missing.items():
        print(f"MISSING {text}\n        breaks: {', '.join(roots)}")
    for name, libs in sorted(unknown.items()):
        print(f"not checked {name}: {', '.join(sorted(libs))}")
    if not count:
        exit2("no program or library found in the packages")
    print(f"{'FAIL' if missing else 'ok'}: {len(args.package or names)} packages, {count} library references"
          + (f", on {args.image}" if args.image else ""))
    return 1 if missing else 0


def exit2(message):
    print(message, file=sys.stderr)
    raise SystemExit(2)


if __name__ == "__main__":
    sys.exit(main())
