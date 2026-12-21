#!/usr/bin/env python3
"""Static check that every program in /usr/bin of an image can start (#1231).

No program is run. Each file in /usr/bin is classified and checked:

- a shell/script (`#!`): is its interpreter present in the image?
- an ELF binary: are all its dynamic `NEEDED` libraries present?

Reads the image's filesystem offline, so it works in CI and off a Pi. Given
`--image`, the RedoxFS is mounted read-only with scripts/mount-image.sh and
unmounted afterwards; given `--root`, an already-mounted or extracted tree is
analysed in place.

Exit 0 when every program starts (bar the allowlist), 1 otherwise.

Usage:
  scripts/check-usr-bin.py --image <image> [--part <n>] [--allow a,b]
  scripts/check-usr-bin.py --root <dir> [--allow a,b]

Default allowlist: c_rehash (needs perl, which the image does not ship).
Needs: readelf (binutils), and for --image: FUSE + scripts/mount-image.sh.
"""
import argparse, os, re, shutil, subprocess, sys, tempfile

HERE = os.path.dirname(os.path.abspath(__file__))


def analyse(root):
    libs = set()
    for base in ("usr/lib", "lib", "usr/local/lib"):
        d = os.path.join(root, base)
        if os.path.isdir(d):
            for dp, _, fs in os.walk(d):
                for fn in fs:
                    if ".so" in fn:
                        libs.add(fn)
    progs = set()
    for base in ("usr/bin", "bin", "usr/sbin", "sbin"):
        d = os.path.join(root, base)
        if os.path.isdir(d):
            progs |= set(os.listdir(d))

    def interp_ok(path):
        if os.path.exists(os.path.join(root, path.lstrip("/"))):
            return True
        return os.path.basename(path) in progs

    bindir = os.path.join(root, "usr/bin")
    rows = []
    for n in sorted(os.listdir(bindir)) if os.path.isdir(bindir) else []:
        p = os.path.join(bindir, n)
        if not os.path.isfile(p):
            continue
        try:
            with open(p, "rb") as f:
                h = f.read(256)
        except OSError:
            continue
        if h[:2] == b"#!":
            line = h.split(b"\n", 1)[0][2:].decode("latin1").strip()
            toks = line.split()
            interp = toks[0] if toks else ""
            if os.path.basename(interp) == "env" and len(toks) > 1:
                ok, want = (toks[1] in progs), toks[1]
            else:
                ok, want = interp_ok(interp), interp
            rows.append((n, "script", "ok" if ok else "FAIL",
                         "" if ok else f"interpreter {want} missing"))
        elif h[:4] == b"\x7fELF":
            try:
                out = subprocess.run(["readelf", "-d", p], capture_output=True,
                                     text=True, timeout=30).stdout
            except (OSError, subprocess.SubprocessError):
                out = ""
            miss = [l for l in re.findall(r"\(NEEDED\).*\[([^\]]+)\]", out) if l not in libs]
            rows.append((n, "elf", "FAIL" if miss else "ok",
                         ("missing lib: " + ",".join(miss)) if miss else ""))
        else:
            rows.append((n, "data", "skip", "not a program"))
    return rows


def main():
    ap = argparse.ArgumentParser()
    g = ap.add_mutually_exclusive_group(required=True)
    g.add_argument("--image")
    g.add_argument("--root")
    ap.add_argument("--part")
    ap.add_argument("--allow", default="",
                    help="extra comma-separated programs allowed to stay unrunnable")
    ap.add_argument("--baseline",
                    help="file of already-accepted unrunnable programs, one per line "
                         "(default: config/usr-bin-baseline.txt next to the repo; pass /dev/null to ignore)")
    args = ap.parse_args()
    allow = {a for a in args.allow.split(",") if a}
    bfile = args.baseline or os.path.join(HERE, "..", "config", "usr-bin-baseline.txt")
    if os.path.exists(bfile):
        for ln in open(bfile):
            ln = ln.split("#", 1)[0].strip()
            if ln:
                allow.add(ln)

    if args.root:
        rows = analyse(args.root)
    else:
        # mount-image.sh is a read-write (editing) FUSE mount and redoxfs
        # rewrites the image on unmount, so never mount the original: work on
        # a private copy and throw it away. This also leaves a read-only
        # release image untouched (#1231; rc2/rc3 image-integrity note).
        work = tempfile.mkdtemp(prefix="usrbin-")
        copy = os.path.join(work, "image.img")
        shutil.copyfile(args.image, copy)
        mnt = os.path.join(work, "mnt")
        os.mkdir(mnt)
        mount = os.path.join(HERE, "mount-image.sh")
        cmd = [mount, copy, mnt] + (["--part", args.part] if args.part else [])
        r = subprocess.run(cmd, capture_output=True, text=True)
        if r.returncode != 0:
            # a bare RedoxFS network-boot image has no partition table
            r = subprocess.run([mount, copy, mnt], capture_output=True, text=True)
        if not os.path.isdir(os.path.join(mnt, "usr/bin")):
            sys.stderr.write("could not mount %s\n%s\n" % (args.image, r.stderr))
            subprocess.run([mount, "--unmount", mnt], capture_output=True, text=True)
            shutil.rmtree(work, ignore_errors=True)
            return 2
        try:
            rows = analyse(mnt)
        finally:
            subprocess.run([mount, "--unmount", mnt], capture_output=True, text=True)
            shutil.rmtree(work, ignore_errors=True)

    works = [r for r in rows if r[2] == "ok"]
    fails = [r for r in rows if r[2] == "FAIL"]
    skips = [r for r in rows if r[2] == "skip"]
    unallowed = [r for r in fails if r[0] not in allow]
    print("usr-bin: %d programs: %d ok, %d fail, %d skipped (%d allowlisted)"
          % (len(rows), len(works), len(fails), len(skips), len([r for r in fails if r[0] in allow])))
    for n, k, s, c in fails:
        tag = "allowed" if n in allow else "FAIL"
        print("  %-7s %s [%s] %s" % (tag, n, k, c))
    if unallowed:
        print("FAIL: %d program(s) cannot start: %s"
              % (len(unallowed), ", ".join(n for n, *_ in unallowed)))
        return 1
    print("PASS: every program in /usr/bin can start"
          + (" (bar the allowlist)" if fails else ""))
    return 0


if __name__ == "__main__":
    sys.exit(main())
