#!/usr/bin/env python3
"""Check that a published pkg repository is whole and its packages find their
shared libraries.

Three sessions publish into /srv/tftp/pkg/pi400-min (Game, Graphics, Apps),
so one broken library link reaches the maintainer's daily card (#1418). This
runs two checks over such a repository (one made by scripts/publish-pkg-repo.sh):

- repo.toml lists every package file and has no stale entries: every name in
  its [packages] table has both <name>.pkgar and <name>.toml next to it, and
  every <name>.pkgar in the directory has an entry. A listed package whose
  file is gone (a stale entry) and a file no `pkg` client can see (not listed)
  both fail.

- system.toml, when the repository has one (publish-pkg-repo.sh --system,
  #1518): a version, exactly the eight packages of the system set, and for
  each the hash that repo.toml lists and that its .pkgar carries. A package
  missing from the repository, or one changed after system.toml was
  written, fails: `sysupdate stage` would refuse that system.

- with --image: scripts/check-pkg-libs.py over the repository against that
  image, so every shared library a package asks for is in the image or in the
  repository. The image may be an .img, or an .img.xz / .img.gz, which is
  decompressed to a temporary file first.

Usage:
  scripts/check-pkg-repo.py [--image <image>] [--pkgar <tool>] <repository>

  <repository>  directory with repo.toml or aarch64-unknown-redox/repo.toml
                (the flat layout publish-pkg-repo.sh --flat writes has
                repo.toml and the package files straight in <repository>)
  <image>       a card image (or harddrive.img), optionally .xz / .gz
  --pkgar       passed through to check-pkg-libs.py

Exit status: 0 all good, 1 the repository is broken (stale/unlisted files or a
missing library), 2 the check could not run (no repo.toml, no pkgar, the image
or a tool is missing).
"""

import argparse
import shutil
import subprocess
import sys
import tempfile
import tomllib
from pathlib import Path

HERE = Path(__file__).resolve().parent
TARGET = "aarch64-unknown-redox"


def repo_toml(repository):
    """The repo.toml of <repository>, flat or under the target directory."""
    for candidate in (repository / "repo.toml", repository / TARGET / "repo.toml"):
        if candidate.is_file():
            return candidate
    return None


def check_contents(toml_path):
    """Problems with repo.toml's completeness: stale entries and files that no
    client can see. Returns a list of human-readable lines, empty when whole.

    The package files sit next to repo.toml (both layouts). id_ed25519.pub.toml
    is the repository key, not a package, so it is never a package .toml."""
    directory = toml_path.parent
    with open(toml_path, "rb") as f:
        listed = list(tomllib.load(f).get("packages", {}))

    present = {p.stem for p in directory.glob("*.pkgar")}
    problems = []

    for name in listed:
        missing = [
            ext
            for ext in (f"{name}.pkgar", f"{name}.toml")
            if not (directory / ext).is_file()
        ]
        if missing:
            problems.append(
                f"stale entry: repo.toml lists {name}, but {', '.join(missing)} "
                f"{'is' if len(missing) == 1 else 'are'} missing"
            )

    for name in sorted(present - set(listed)):
        problems.append(
            f"not listed: {name}.pkgar is in the repository, but repo.toml has "
            f"no [packages] entry for it, so no pkg client installs it"
        )

    return listed, present, problems


# The system set (tools/sysupdate/README.md): the packages pkg protects in
# our builds, plus the boot files.
SYSTEM_SET = ["kernel", "base", "relibc", "ion", "pkgutils", "libgcc", "libstdcxx", "rpi-boot-stub"]


def pkgar_blake3(path):
    """The blake3 a .pkgar's header carries, as in repo.toml: bytes 96..128
    (signature 64, public key 32, blake3 32)."""
    with open(path, "rb") as f:
        head = f.read(128)
    return head[96:128].hex() if len(head) == 128 else None


def check_system(toml_path):
    """Problems with the system.toml next to repo.toml; None when there is
    none. Returns (version, problems)."""
    directory = toml_path.parent
    system_path = directory / "system.toml"
    if not system_path.is_file():
        return None
    with open(toml_path, "rb") as f:
        repo = tomllib.load(f).get("packages", {})
    problems = []
    try:
        with open(system_path, "rb") as f:
            system = tomllib.load(f)
    except tomllib.TOMLDecodeError as err:
        return None, [f"system.toml: not TOML: {err}"]
    version = system.get("version")
    if not isinstance(version, str) or not version:
        problems.append("system.toml: no version")
    packages = system.get("packages", {})
    for name in SYSTEM_SET:
        want = packages.get(name)
        if want is None:
            problems.append(f"system.toml: {name} of the system set is missing")
            continue
        if name not in repo:
            problems.append(f"system.toml: {name} is not in repo.toml")
            continue
        if repo[name] != want:
            problems.append(f"system.toml: {name} {want[:12]}, but repo.toml has {repo[name][:12]}")
        pkgar = directory / f"{name}.pkgar"
        if pkgar.is_file() and pkgar_blake3(pkgar) != want:
            problems.append(f"system.toml: {name}.pkgar carries another hash than {want[:12]}")
    for name in sorted(set(packages) - set(SYSTEM_SET)):
        problems.append(f"system.toml: {name} is not in the system set")
    return version, problems


def decompress(image, work):
    """A path to a mountable image: <image> itself, or its decompressed copy."""
    suffixes = {".xz": "xz", ".gz": "gzip"}
    tool = suffixes.get(image.suffix)
    if tool is None:
        return image
    if shutil.which(tool) is None:
        exit2(f"{tool} is not installed, cannot decompress {image}")
    out = Path(work, image.with_suffix("").name)
    with open(out, "wb") as g:
        subprocess.run([tool, "-dc", str(image)], stdout=g, check=True)
    return out


def main():
    ap = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    ap.add_argument("--image")
    ap.add_argument("--pkgar")
    ap.add_argument("repository", type=Path)
    args = ap.parse_args()

    toml_path = repo_toml(args.repository)
    if toml_path is None:
        exit2(f"{args.repository}: no repo.toml or {TARGET}/repo.toml")

    listed, present, problems = check_contents(toml_path)
    for line in problems:
        print(f"BROKEN {line}")
    print(
        f"repo.toml: {len(listed)} packages listed, {len(present)} .pkgar files"
        f"{'' if not problems else f', {len(problems)} problem(s)'}"
    )

    system = check_system(toml_path)
    if system is not None:
        version, system_problems = system
        for line in system_problems:
            print(f"BROKEN {line}")
        print(
            f"system.toml: {version}, {len(SYSTEM_SET)} packages"
            f"{'' if not system_problems else f', {len(system_problems)} problem(s)'}"
        )
        problems += system_problems

    libs_rc = 0
    if args.image:
        image = Path(args.image)
        if not image.is_file():
            exit2(f"{image}: no such file")
        checker = HERE / "check-pkg-libs.py"
        if not checker.is_file():
            exit2(f"{checker}: not found")
        with tempfile.TemporaryDirectory() as work:
            mountable = decompress(image, work)
            cmd = [sys.executable, str(checker), "--image", str(mountable)]
            if args.pkgar:
                cmd += ["--pkgar", args.pkgar]
            cmd.append(str(args.repository))
            print(f"--- check-pkg-libs.py --image {image.name} ---", flush=True)
            libs_rc = subprocess.run(cmd).returncode
        if libs_rc == 2:
            # The library check could not run (e.g. no pkgar, mount failed).
            raise SystemExit(2)

    return 1 if problems or libs_rc else 0


def exit2(message):
    print(message, file=sys.stderr)
    raise SystemExit(2)


if __name__ == "__main__":
    sys.exit(main())
