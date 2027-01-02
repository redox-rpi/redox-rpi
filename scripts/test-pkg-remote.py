#!/usr/bin/env python3
"""#1141: a package that pkg installs again from another repository records
that repository, so the next update checks its header with the right key.

    scripts/test-pkg-remote.py <host> [--port 2323] [--package zlib]

Runs against a booted image with the experiments pkg-hold and pkg-repo
(/etc/pkg.d/40_redox-rpi names our repository), through devshd, in QEMU or
on a Pi. Needs both repositories reachable: ours on the build host and
static.redox-os.org. The package must be in the image and differ between
the two repositories (zlib: the image has our build, upstream a newer one).

1. Move /etc/pkg.d/40_redox-rpi away, `pkg --yes update <package>`: the
   package now comes from static.redox-os.org. Its entry in
   /etc/pkg/packages.toml must name that repository (without the fix it
   keeps "local").
2. Put the file back, `pkg --yes update <package>`: pkg takes our build
   again. Without the fix it checks the installed header with the key of
   "local" and fails with "authentication failed".

The file is put back in any case. Exit status 0: pass, 1: fail, 2: skip
(no /etc/pkg.d/40_redox-rpi, or the package is not installed or is the same
in both repositories).
"""
import argparse
import importlib.util
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location("pi_test", os.path.join(HERE, "pi-test.py"))
pi_test = importlib.util.module_from_spec(spec)
spec.loader.exec_module(pi_test)

OURS = "/etc/pkg.d/40_redox-rpi"
AWAY = "/tmp/40_redox-rpi.away"


def state(sh, package):
    """remote and blake3 of the package in /etc/pkg/packages.toml."""
    out = sh.run(f"grep -A 3 '^\\[installed.{package}\\]' /etc/pkg/packages.toml", 30)
    text = "\n".join(out)
    remote = re.search(r'^remote = "([^"]*)"', text, re.M)
    blake3 = re.search(r'^blake3 = "([0-9a-f]{12})', text, re.M)
    return (remote.group(1) if remote else None, blake3.group(1) if blake3 else None)


def update(sh, package):
    out = sh.run(f"pkg --yes update {package}; echo PKG-RC=$?", 600)
    rc = next((l.split("=", 1)[1].strip() for l in out if l.startswith("PKG-RC=")), "?")
    return rc, out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("host")
    ap.add_argument("--port", type=int, default=2323)
    ap.add_argument("--package", default="zlib")
    args = ap.parse_args()
    p = args.package
    sh = pi_test.Shell(args.host, args.port)

    if not any(l.strip() == "yes" for l in sh.run(f"exists -f {OURS} && echo yes", 30)):
        print(f"SKIP pkg-remote: no {OURS} (experiments pkg-hold, pkg-repo)")
        return 2
    remote0, hash0 = state(sh, p)
    if remote0 is None:
        print(f"SKIP pkg-remote: {p} is not installed")
        return 2
    print(f"start: {p} remote {remote0}, blake3 {hash0}")

    try:
        sh.run(f"mv {OURS} {AWAY}", 30)
        rc1, out1 = update(sh, p)
        remote1, hash1 = state(sh, p)
    finally:
        sh.run(f"mv {AWAY} {OURS}", 30)
    print(f"step 1, without our repository: pkg rc {rc1}; {p} remote {remote1}, blake3 {hash1}")
    if rc1 != "0":
        print("FAIL pkg-remote: step 1 failed: " + "; ".join(out1[-4:]))
        return 1
    if hash1 == hash0:
        print(f"SKIP pkg-remote: {p} is the same in both repositories (blake3 {hash0})")
        return 2

    rc2, out2 = update(sh, p)
    remote2, hash2 = state(sh, p)
    print(f"step 2, with our repository: pkg rc {rc2}; {p} remote {remote2}, blake3 {hash2}")
    failed = [l for l in out2 if "authentication failed" in l]

    ok = rc2 == "0" and not failed and remote1 != remote0 and hash2 == hash0
    detail = (f"remote after step 1 {remote1} (was {remote0}); step 2 rc {rc2}, "
              f"{p} back to blake3 {hash2} (image {hash0})")
    if failed:
        detail += f"; {failed[0].strip()}"
    print(("PASS" if ok else "FAIL") + f" pkg-remote: {detail} (#1141)")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
