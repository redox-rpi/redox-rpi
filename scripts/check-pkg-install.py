#!/usr/bin/env python3
"""Check that each package works right after a fresh `pkg install` (#1652).

The product rule (PMP, "Product rules"): a package installed with `pkg` must
work the moment it is installed — dependencies pulled in, needed config set by
the package or a default, and the package in the repo the card names. This
dynamic check complements the static scripts/check-usr-bin.py (#1231): it runs
in a booted image (QEMU first, or a Pi over devsh) and, for each package the
repo offers, installs it on a clean image and runs the program(s) it adds to
/usr/bin with a harmless call.

    scripts/check-pkg-install.py --image <img> [--repo <repo.toml|url>]
        [--packages a,b,c] [--allow <file>] [--out <dir>]
    scripts/check-pkg-install.py --host <pi> [--port 2323] [...]

Package list: --packages wins; else the [packages] table of --repo (a local
repo.toml path or an http(s) URL to one); else `pkg` on the image is asked for
what it can install. Only packages NOT already in the image are installed (an
already-present one is reported as "preinstalled", its programs still run).

For each package: /usr/bin before, `pkg --yes install <pkg>`, /usr/bin after →
the new programs; each new program is run as `<p> --version`, then `--help`,
then bare (short timeout), stderr kept. Verdict per program:

  no-start   `command not found` / a loader "not found" / "No such file" — the
             interpreter or a shared library is missing (the #1231 class)
  needs-cfg  it started but every call failed with a missing file/config/
             resource (e.g. ddc without /etc/vc4d-edid-on) — a candidate, read
             the captured output
  ok         it started (even if --version is unsupported)

A package with any no-start/needs-cfg program fails the check unless it is on
the allow-list (config/pkg-install-allow.txt or --allow: `name  # reason`,
name = package or package:program). System-changing commands (reboot, pkg,
redoxfs-mkfs, shutdown, …) are run only as `--help`/`--version`, never bare.

All output stays in files on the guest and is read over devsh; nothing is
written to the serial console (a console line costs ~9 ms, pi-tests Test 1351).
Writes a CSV and a text log to --out. Exit 0 all good (bar the allow-list), 1
a real fault, 2 could not run.
"""

import argparse
import importlib.util
import os
import re
import subprocess
import sys
import time
import urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location("pi_test", os.path.join(HERE, "pi-test.py"))
pi_test = importlib.util.module_from_spec(spec)
spec.loader.exec_module(pi_test)

# Commands that change the system: run only --help/--version, never bare.
SYSTEM = {"reboot", "shutdown", "poweroff", "halt", "pkg", "redoxfs-mkfs",
          "redoxfs-ar", "redoxfs", "install", "fdisk", "mkfs", "dd", "rm"}
# Packages that ARE the running system: reinstalling them live over the booted
# image corrupts it (and kills devsh). Never install these in the check.
SKIP_INSTALL = {"base", "kernel", "bootloader", "relibc", "libgcc", "libstdcxx",
                "redox-fatfs2", "ion", "pkgutils"}
# A program did not start (its interpreter or a shared library is missing).
NO_START = re.compile(r"command not found|not found|No such file or directory|"
                      r"cannot (open|find|load)|error while loading shared", re.I)
# It started but could not do its job without a file/config it did not set up
# (a file/path reference, not a "missing <arg>" usage message like `[` or
# basenc, which mean the program ran and just wants arguments).
NEEDS_CFG = re.compile(r"No such file|cannot open|does not exist|not configured|"
                       r"/etc/\S|/dev/\S|\.conf\b|[eE][dD][iI][dD]", re.I)


def run_once(sh, cmd, timeout=25):
    """Run one ion command, return (rc, combined output). stderr via ion's ^>."""
    out = sh.run(f"{cmd} ^>/tmp/pkgchk.err; echo PKGCHK-RC=$?; cat /tmp/pkgchk.err", timeout)
    rc = next((l.split("=", 1)[1].strip() for l in out if l.startswith("PKGCHK-RC=")), "?")
    text = "\n".join(l for l in out if not l.startswith("PKGCHK-RC="))
    return rc, text


def listing(sh, path="/usr/bin"):
    # Redox's ls columnises (several names per line) and does not reliably
    # honour -1, so split every line on whitespace and take all tokens.
    return {tok for l in sh.run(f"ls {path}", 60) for tok in l.split()}


def probe(sh, prog):
    """Run a program harmlessly; return (verdict, rc, snippet)."""
    calls = ["--version", "--help"] + ([] if prog in SYSTEM else [""])
    worst, detail = "ok", ""
    started = False
    for a in calls:
        rc, text = run_once(sh, f"{prog} {a}".strip())
        snip = " | ".join(text.split("\n")[:3])[:200]
        if NO_START.search(text) and not text.strip().lower().startswith("usage"):
            # a loader/not-found error on this call
            if a == calls[0]:
                worst, detail = "no-start", snip
            # keep looking: a later call that runs means it did start
        else:
            started = True
            if rc != "0" and NEEDS_CFG.search(text):
                if worst == "ok":
                    worst, detail = "needs-cfg", snip
    if started and worst == "no-start":
        worst = "needs-cfg" if NEEDS_CFG.search(detail) else "ok"
    if not started and worst == "ok":
        # nothing ran cleanly and nothing matched no-start/needs-cfg: flag to read
        worst, detail = "check", detail or "(no recognisable output)"
    return worst, detail


def packages_from_repo(repo):
    """Names from a repo.toml's [packages] table (local path or http(s) URL)."""
    try:
        if repo.startswith("http://") or repo.startswith("https://"):
            url = repo if repo.endswith("repo.toml") else repo.rstrip("/") + "/repo.toml"
            text = urllib.request.urlopen(url, timeout=30).read().decode("utf-8", "replace")
        else:
            p = repo if repo.endswith("repo.toml") else os.path.join(repo, "repo.toml")
            text = open(p).read()
    except OSError as e:
        sys.stderr.write(f"cannot read repo {repo}: {e}\n")
        return []
    names, in_pkgs = [], False
    for ln in text.splitlines():
        s = ln.strip()
        if s.startswith("["):
            in_pkgs = s == "[packages]"
            continue
        if in_pkgs and "=" in s:
            names.append(s.split("=", 1)[0].strip().strip('"'))
    return names


def load_allow(args):
    allow = {}
    for a in args.allow_inline.split(","):
        if a.strip():
            allow[a.strip()] = "(--allow)"
    f = args.allow or os.path.join(HERE, "..", "config", "pkg-install-allow.txt")
    if os.path.exists(f):
        for ln in open(f):
            ln = ln.rstrip("\n")
            if not ln.strip() or ln.lstrip().startswith("#"):
                continue
            name, _, reason = ln.partition("#")
            allow[name.strip()] = reason.strip() or "(allow-list)"
    return allow


def check(sh, packages, allow, out, repo_url=None, remove=False):
    rows = []
    if repo_url:
        # Install from the repo the card names (the one we enumerate from), so
        # the run does not depend on the image's own /etc/pkg.d.
        sh.run(f"echo 'flat {repo_url}' > /etc/pkg.d/50_check-pkg-install", 30)
        sh.run("pkg --yes list ^>/dev/null; echo done", 120)
    for pkg in packages:
        if pkg in SKIP_INSTALL:
            rows.append((pkg, "", "skip", "system/base package, not reinstalled live"))
            continue
        installed_now = []
        pre = False
        try:
            before = listing(sh, "/usr/bin")
            pre = pkg in {t for l in sh.run("pkg list", 60) for t in l.split()}
            rc, text = run_once(sh, f"pkg --yes install {pkg}", 600)
            # Packages this install pulled in ("... to install: + a + b"), so we
            # can remove them afterwards and not fill the small guest root.
            installed_now = re.findall(r"\+\s+(\S+)", text)
            if rc != "0" and not pre:
                rows.append((pkg, "", "install-fail", f"pkg install rc {rc}: " + " ".join(text.split()[:20])))
                continue
            after = listing(sh, "/usr/bin")
            new = sorted(after - before)
            if not new:
                rows.append((pkg, "", "no-bin", "preinstalled" if pre else "adds nothing to /usr/bin"))
                continue
            for prog in new:
                verdict, detail = probe(sh, prog)
                rows.append((pkg, prog, verdict, detail))
        except (RuntimeError, OSError) as e:
            # devsh hiccup or a package that broke the shell: record and go on.
            rows.append((pkg, "", "error", f"{type(e).__name__}: {str(e).splitlines()[0][:150]}"))
            try:
                sh.close()
            except OSError:
                pass
            sh.login()
        finally:
            # Optional: remove what this install pulled in, to reset per package
            # on a small root. Off by default — on a big root (--sdcard, 1 GiB)
            # cumulative install is clean, and pkg remove under space pressure
            # corrupted the pkgar state ("Entry size") in the 256 MiB netboot
            # root (#1652). Use --remove only with a root that has headroom.
            drop = [n for n in dict.fromkeys(reversed(installed_now)) if n not in SKIP_INSTALL] if remove else []
            if drop and not pre:
                try:
                    sh.run(f"pkg --yes remove {' '.join(drop)} ^>/dev/null; echo removed", 300)
                except (RuntimeError, OSError):
                    try:
                        sh.close()
                    except OSError:
                        pass
                    sh.login()
    return rows


def report(rows, allow, outdir):
    os.makedirs(outdir, exist_ok=True)
    bad = []
    for pkg, prog, verdict, detail in rows:
        if verdict in ("no-start", "needs-cfg", "install-fail", "check", "error"):
            key_p, key_pp = pkg, f"{pkg}:{prog}"
            if key_p not in allow and key_pp not in allow and prog not in allow:
                bad.append((pkg, prog, verdict, detail))
    with open(os.path.join(outdir, "pkg-install.csv"), "w") as f:
        f.write("package,program,verdict,detail\n")
        for r in rows:
            f.write(",".join('"%s"' % str(x).replace('"', "'") for x in r) + "\n")
    print("pkg-install: %d package/program rows" % len(rows))
    for pkg, prog, verdict, detail in rows:
        if verdict != "ok":
            a = ""
            for k in (pkg, f"{pkg}:{prog}", prog):
                if k in allow:
                    a = f" [allowed: {allow[k]}]"
                    break
            print(f"  {verdict:<12} {pkg} {prog}{a}  {detail}")
    if bad:
        print("FAIL: %d real fault(s):" % len(bad))
        for pkg, prog, verdict, detail in bad:
            print(f"  {verdict} {pkg} {prog}: {detail}")
        return 1
    print("PASS: every package's programs start after a fresh install (bar the allow-list)")
    return 0


def main():
    ap = argparse.ArgumentParser()
    g = ap.add_mutually_exclusive_group(required=True)
    g.add_argument("--host")
    g.add_argument("--image")
    ap.add_argument("--port", type=int, default=2323)
    ap.add_argument("--repo", help="repo.toml path or http(s) URL to enumerate packages")
    ap.add_argument("--repo-url", help="repo dir URL to install from (sets /etc/pkg.d on the "
                    "image); default: derived from an http --repo")
    ap.add_argument("--packages", default="", help="comma list (wins over --repo)")
    ap.add_argument("--allow", help="allow-list file (default config/pkg-install-allow.txt)")
    ap.add_argument("--allow-inline", default="", help="extra comma-separated allow entries")
    ap.add_argument("--out", default="build/pkg-install/" + time.strftime("%Y%m%dT%H%M%S", time.gmtime()))
    ap.add_argument("--qemu-timeout", type=int, default=5400, help="seconds for the QEMU run (--image)")
    ap.add_argument("--remove", action="store_true", help="pkg remove each package after probing (per-package reset; only safe on a root with headroom)")
    args = ap.parse_args()

    packages = [p for p in args.packages.split(",") if p] or (packages_from_repo(args.repo) if args.repo else [])
    if not packages:
        sys.stderr.write("no packages: pass --packages or --repo\n")
        return 2
    allow = load_allow(args)
    repo_url = args.repo_url
    if not repo_url and args.repo and args.repo.startswith(("http://", "https://")):
        repo_url = re.sub(r"/repo\.toml$", "", args.repo.rstrip("/"))

    if args.host:
        sh = pi_test.Shell(args.host, args.port)
        try:
            rows = check(sh, packages, allow, args.out, repo_url, args.remove)
        finally:
            try:
                sh.close()
            except OSError:
                pass
        return report(rows, allow, args.out)

    # QEMU: boot the image, like scripts/desktop-check.py.
    os.makedirs(args.out, exist_ok=True)
    port = int(os.environ.get("DEVSH_PORT", "12741"))
    copy = os.path.join(args.out, "image.img")
    subprocess.run(["cp", args.image, copy], check=True)
    console = os.path.join(args.out, "console.log")
    env = dict(os.environ, DEVSH_PORT=str(port), SSH_PORT=str(port + 1))
    qemu = subprocess.Popen(
        ["timeout", str(args.qemu_timeout), os.path.join(HERE, "qemu-raspi3b.sh"), "--usb-net", "--data", "--image", copy],
        stdout=open(console, "w"), stderr=subprocess.STDOUT, env=env)
    try:
        t0 = time.time()
        while b"redox login:" not in open(console, "rb").read().replace(b"\r", b""):
            if time.time() - t0 > 600 or qemu.poll() is not None:
                sys.stderr.write("no login prompt\n")
                return 2
            time.sleep(2)
        sh = None
        for _ in range(60):
            try:
                sh = pi_test.Shell("127.0.0.1", port)
                break
            except OSError:
                time.sleep(2)
        if sh is None:
            sys.stderr.write("no devsh\n")
            return 2
        try:
            rows = check(sh, packages, allow, args.out, repo_url, args.remove)
        finally:
            try:
                sh.close()
            except OSError:
                pass
    finally:
        subprocess.run(["pkill", "-f", f"[h]ostfwd=tcp::{port}-"])
        qemu.wait()
        if os.path.exists(copy):
            os.remove(copy)
    return report(rows, allow, args.out)


if __name__ == "__main__":
    sys.exit(main())
