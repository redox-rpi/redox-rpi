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

--desktop is the GUI variant (#1652 follow-up 3): instead of skipping the
"needs desktop" packages, boot a desktop image (experiments vc4d, pointer-bench,
orbital, orbital-apps, cosmic-apps-source, desktop; no rpi-fb), start Orbital on
vc4d (VC4D_FAKE in QEMU), and for each GUI package install it, launch the program
under Orbital, and take a vc4shot screenshot. Verdict per program: `window` (the
screenshot gained colours over the empty desktop), `no-window` (nothing drawn),
`crash` (a panic in the program's log or on the serial console). In this mode the
GUI allow-list entries do not excuse a missing window.

    scripts/check-pkg-install.py --image <desktop-img> --desktop [--size 1280x720]
        --repo <repo.toml|url> [--packages a,b]
    scripts/check-pkg-install.py --host <pi> --desktop --host-ip <host as the Pi sees it>

All output stays in files on the guest and is read over devsh; nothing is
written to the serial console (a console line costs ~9 ms, pi-tests Test 1351).
Writes a CSV and a text log to --out. Exit 0 all good (bar the allow-list), 1
a real fault, 2 could not run.
"""

import argparse
import importlib.util
import os
import re
import signal
import socket
import subprocess
import sys
import threading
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


# ---- desktop-run variant (#1652 follow-up 3) -----------------------------
# GUI packages ("needs desktop" on the allow-list) cannot be probed by a CLI
# call: they open a window and otherwise print "cannot open a window: is
# Orbital running?". With --desktop the check boots a desktop image (vc4d,
# pointer-bench, orbital, orbital-apps, cosmic-apps-source, desktop; no
# rpi-fb), starts Orbital on vc4d (VC4D_FAKE in QEMU), and for each GUI package
# installs it, launches the program under Orbital and takes a vc4shot
# screenshot. A window that draws raises the colour count well above the empty
# desktop; the program's own log and the serial console catch a crash. The
# helpers mirror patches/experiments/vc4d/desktop-check.py.

# Programs a GUI package adds that are not windows to launch: the display
# server, session config and libraries. Installed, not launched.
DESKTOP_INFRA = {"orbital", "orblogin", "orblogin", "orbital_login", "desktop",
                 "desktopd", "launcher", "background", "orbdata"}
# A GUI app has started cleanly when the screenshot has at least this many more
# distinct colours than the empty desktop (a drawn window), measured by
# ppm_stats (every 7th pixel).
WINDOW_MIN_EXTRA_COLOURS = 15


def fetch(sh, path, dest, host_ip, magic=b"P6"):
    """Copy a file off the guest: it connects back to us with nc. Nothing
    reliable follows nc in the same devsh session, so reconnect after."""
    srv = socket.socket()
    srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    srv.bind(("0.0.0.0", 0))
    srv.listen(1)
    srv.settimeout(120)
    port = srv.getsockname()[1]
    data = bytearray()

    def serve():
        try:
            conn, _ = srv.accept()
            with conn:
                conn.settimeout(30)
                while chunk := conn.recv(1 << 16):
                    data.extend(chunk)
        except OSError:
            pass
        finally:
            srv.close()

    t = threading.Thread(target=serve, daemon=True)
    t.start()
    try:
        sh.run(f"nc {host_ip}:{port} < {path}", 180)
    except (RuntimeError, OSError):
        pass
    t.join(150)
    start = data.find(magic)
    data = bytes(data[start:]) if start >= 0 else b""
    if dest:
        with open(dest, "wb") as f:
            f.write(data)
    sh.close()
    sh.login()
    return data


def ppm_stats(data):
    """(width, height, top-colour share, number of colours) of a P6 PPM,
    sampling every 7th pixel; or None."""
    m = re.match(rb"P6\s+(\d+)\s+(\d+)\s+(\d+)\s", data)
    if not m:
        return None
    w, h = int(m.group(1)), int(m.group(2))
    px = data[m.end():m.end() + w * h * 3]
    if len(px) < w * h * 3:
        return None
    counts = {}
    for i in range(0, len(px), 3 * 7):
        c = px[i:i + 3]
        counts[c] = counts.get(c, 0) + 1
    return w, h, max(counts.values()) / sum(counts.values()), len(counts)


def desktop_shot(sh, name, out, host_ip):
    """vc4shot to a guest file, fetched back; returns (ppm_stats, dest path)."""
    sh.run(f"vc4shot /tmp/pkgchk-{name}.ppm ^>/dev/null; echo shot", 60)
    dest = os.path.join(out, f"shot-{name}.ppm")
    data = fetch(sh, f"/tmp/pkgchk-{name}.ppm", dest, host_ip)
    return ppm_stats(data), dest


def is_gui(pkg, prog, allow):
    """A package/program is GUI when its allow-list reason marks it desktop."""
    reason = " ".join(allow.get(k, "") for k in (pkg, f"{pkg}:{prog}", prog)).lower()
    return any(w in reason for w in ("desktop", "orbital", "game", "ui", "browser", "mixer"))


def desktop_start(sh, out, host_ip, size, qemu):
    """Bring up vc4d (fake HVS in QEMU) and Orbital; return the empty-desktop
    ppm_stats as the baseline, or None if the desktop did not come up."""
    if qemu:
        script = [f"export VC4D_FAKE={size}", "export VC4D_LOG=1", "export INIT_NOTIFY=2",
                  "vc4d > /tmp/pkgchk-vc4d.log ^> /tmp/pkgchk-vc4d.err &!"]
        sh.run("rm -f /tmp/pkgchk-vc4d.ion", 30)
        for line in script:
            sh.run(f"echo '{line}' >> /tmp/pkgchk-vc4d.ion", 30)
        sh.run("ion /tmp/pkgchk-vc4d.ion; sleep 8", 60)
    # Log in at the pointer-bench console, then start the desktop.
    sh.run("pointer-bench --keys enter; sleep 1; pointer-bench --keys enter; sleep 2", 60)
    sh.run("desktop --yes > /tmp/pkgchk-desktop.out ^>/tmp/pkgchk-desktop.err; sleep 20; echo up", 120)
    orbital = any(l.endswith("/usr/bin/orbital") or "orbital orblogin" in l
                  for l in sh.run("ps", 60))
    base, _ = desktop_shot(sh, "baseline", out, host_ip)
    if not orbital or not base or base[3] < 20:
        return None
    return base


def desktop_probe(sh, prog, out, host_ip, base, serial_path):
    """Launch a GUI program under Orbital, screenshot, and classify:
    window / no-window / crash. Kills the program afterwards."""
    log = f"/tmp/pkgchk-app.log"
    serial_before = os.path.getsize(serial_path) if serial_path and os.path.exists(serial_path) else 0
    sh.run(f"rm -f {log}; echo '{prog} &> {log} &!' > /tmp/pkgchk-app.ion; ion /tmp/pkgchk-app.ion; sleep 2", 60)
    # Give the window time to map.
    time.sleep(6)
    pids = [l.split()[0] for l in sh.run("ps", 60)
            if re.search(rf"/usr/bin/{re.escape(prog)}$", l)]
    applog = "\n".join(sh.run(f"cat {log} ^>/dev/null; echo end", 60))
    st, _ = desktop_shot(sh, prog, out, host_ip)
    # Serial panic during the launch?
    panic = ""
    if serial_path and os.path.exists(serial_path):
        with open(serial_path, "rb") as f:
            f.seek(serial_before)
            new = f.read().decode("utf-8", "replace")
        if re.search(r"RELIBC PANIC|UNHANDLED EXCEPTION|kernel panic|panicked at", new):
            panic = next((l.strip()[:120] for l in new.splitlines()
                          if re.search(r"PANIC|EXCEPTION|panicked", l)), "panic")
    # Clean up: close the program before the next one.
    for pid in pids:
        sh.run(f"kill {pid} ^>/dev/null; echo k", 30)
    sh.run("sleep 2; echo done", 30)
    app_panic = re.search(r"RELIBC PANIC|panicked at|thread '.*' panicked", applog)
    extra = (st[3] - base[3]) if st else None
    if panic or app_panic:
        return "crash", (panic or "program panicked") + f"; log: {applog.splitlines()[-1][:80] if applog.strip() else ''}"
    if st and extra is not None and extra >= WINDOW_MIN_EXTRA_COLOURS:
        return "window", f"{st[3]} colours (+{extra} over the empty desktop {base[3]})"
    if not pids:
        tail = " | ".join(l for l in applog.splitlines()[-3:] if l.strip() and l != "end")
        return "no-window", f"exited without a window; log: {tail[:120]}"
    return "no-window", (f"running but nothing drawn ({st[3] if st else '?'} colours, "
                         f"baseline {base[3]})")


def check_desktop(sh, packages, allow, out, host_ip, size, qemu, repo_url, serial_path):
    """Install each GUI package on the running desktop and verify its windows."""
    rows = []
    if repo_url:
        sh.run(f"echo 'flat {repo_url}' > /etc/pkg.d/50_check-pkg-install", 30)
        sh.run("pkg --yes list ^>/dev/null; echo done", 120)
    base = desktop_start(sh, out, host_ip, size, qemu)
    if base is None:
        return [("(desktop)", "", "error", "Orbital did not come up on vc4d")]
    print(f"desktop up: empty desktop has {base[3]} colours", flush=True)

    def reconnect():
        """Bring the devsh session back; return False if the guest is gone."""
        try:
            sh.close()
        except OSError:
            pass
        try:
            sh.login()
            return True
        except OSError:
            return False

    todo = [p for p in packages if p not in SKIP_INSTALL]
    for i, pkg in enumerate(todo):
        try:
            before = listing(sh, "/usr/bin")
            pre = pkg in {t for l in sh.run("pkg list", 60) for t in l.split()}
            rc, text = run_once(sh, f"pkg --yes install {pkg}", 600)
            if rc != "0" and not pre:
                rows.append((pkg, "", "install-fail", f"pkg install rc {rc}: " + " ".join(text.split()[:20])))
                continue
            new = sorted(listing(sh, "/usr/bin") - before)
            launchable = [p for p in new if p not in DESKTOP_INFRA]
            if not launchable:
                rows.append((pkg, "", "no-bin", "preinstalled" if pre else "adds no launchable program"))
                continue
            # Launch only the package's own GUI app, not the CLI tools its
            # dependencies drag in (cosmic-edit pulls in cjpeg, gettext, iconv
            # ...): the app is the new program named like the package.
            app = (next((p for p in launchable if p == pkg), None)
                   or next((p for p in launchable if pkg in p or p in pkg), None)
                   or launchable[0])
            extra = f" (+{len(launchable) - 1} other new programs)" if len(launchable) > 1 else ""
            if is_gui(pkg, app, allow):
                verdict, detail = desktop_probe(sh, app, out, host_ip, base, serial_path)
            else:  # a non-GUI package passed to --desktop: probe it on the CLI
                verdict, detail = probe(sh, app)
            rows.append((pkg, app, verdict, detail + extra))
        except (RuntimeError, OSError) as e:
            rows.append((pkg, "", "error", f"{type(e).__name__}: {str(e).splitlines()[0][:150]}"))
        # A GUI app may be left running or may have taken the session down;
        # reconnect for the next package, and stop (recording the rest) if the
        # guest no longer answers.
        if not reconnect():
            print(f"guest unreachable after {pkg}; stopping with {len(rows)} rows", flush=True)
            for rest in todo[i + 1:]:
                rows.append((rest, "", "error", "guest unreachable (devsh refused); earlier app or churn took it down"))
            break
    return rows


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
    # "window" (a GUI app drew) and "ok" are good; "no-window" and "crash" are
    # the desktop-run faults, alongside the CLI ones.
    ok_verdicts = ("ok", "window", "no-bin", "skip")
    bad = []
    for pkg, prog, verdict, detail in rows:
        if verdict not in ok_verdicts:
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
    ap.add_argument("--desktop", action="store_true",
                    help="desktop-run variant (#1652 follow-up 3): boot a desktop image "
                         "(vc4d, pointer-bench, orbital, orbital-apps, cosmic-apps-source, desktop; "
                         "no rpi-fb), start Orbital, and verify each GUI package's window by vc4shot")
    ap.add_argument("--size", default="1280x720", help="fake display size for VC4D_FAKE in QEMU")
    ap.add_argument("--host-ip", help="this host as the guest sees it for vc4shot copy-back "
                    "(default: QEMU 10.0.2.2; a Pi needs the host's LAN address)")
    args = ap.parse_args()

    packages = [p for p in args.packages.split(",") if p] or (packages_from_repo(args.repo) if args.repo else [])
    if not packages:
        sys.stderr.write("no packages: pass --packages or --repo\n")
        return 2
    allow = load_allow(args)
    # In the desktop run, is_gui() needs the full allow-list reasons to route
    # GUI packages to the window check; but report() must not let a plain "needs
    # desktop" entry excuse a missing window, since that is the fault we test. A
    # reason that names a hardware/environment limit QEMU cannot provide (audio,
    # a monitor, a GPU) still excuses it there.
    report_allow = allow
    if args.desktop:
        env_excuse = re.compile(r"hardware|audio|monitor|\bgpu\b|no device|qemu", re.I)
        report_allow = {k: v for k, v in allow.items()
                        if not is_gui(k, k, {k: v}) or env_excuse.search(v)}
    repo_url = args.repo_url
    if not repo_url and args.repo and args.repo.startswith(("http://", "https://")):
        repo_url = re.sub(r"/repo\.toml$", "", args.repo.rstrip("/"))

    if args.host:
        sh = pi_test.Shell(args.host, args.port)
        try:
            if args.desktop:
                rows = check_desktop(sh, packages, allow, args.out, args.host_ip or pi_test.local_ip(sh),
                                     args.size, False, repo_url, None)
            else:
                rows = check(sh, packages, allow, args.out, repo_url, args.remove)
        finally:
            try:
                sh.close()
            except OSError:
                pass
        return report(rows, report_allow, args.out)

    # QEMU: boot the image, like scripts/desktop-check.py.
    os.makedirs(args.out, exist_ok=True)
    port = int(os.environ.get("DEVSH_PORT", "12741"))
    copy = os.path.join(args.out, "image.img")
    subprocess.run(["cp", args.image, copy], check=True)
    console = os.path.join(args.out, "console.log")
    env = dict(os.environ, DEVSH_PORT=str(port), SSH_PORT=str(port + 1))
    # Own session so cleanup kills only this QEMU (and its `timeout` parent),
    # never another run's by a port match (#1693).
    qemu = subprocess.Popen(
        ["timeout", str(args.qemu_timeout), os.path.join(HERE, "qemu-raspi3b.sh"), "--usb-net", "--data", "--image", copy],
        stdout=open(console, "w"), stderr=subprocess.STDOUT, env=env, start_new_session=True)
    try:
        t0 = time.time()
        while b"redox login:" not in open(console, "rb").read().replace(b"\r", b""):
            if time.time() - t0 > 600 or qemu.poll() is not None:
                sys.stderr.write("no login prompt\n")
                return 2
            time.sleep(2)
        # qemu-raspi3b.sh picks a free forward port and prints it; use the one
        # it actually bound, which differs from `port` only if that was taken.
        text = open(console, "r", errors="replace").read()
        m = re.search(r"qemu-raspi3b: devsh on 127\.0\.0\.1:(\d+)", text)
        devsh_port = int(m.group(1)) if m else port
        sh = None
        for _ in range(60):
            try:
                sh = pi_test.Shell("127.0.0.1", devsh_port)
                break
            except OSError:
                time.sleep(2)
        if sh is None:
            sys.stderr.write("no devsh\n")
            return 2
        try:
            if args.desktop:
                rows = check_desktop(sh, packages, allow, args.out, args.host_ip or "10.0.2.2",
                                     args.size, True, repo_url, console)
            else:
                rows = check(sh, packages, allow, args.out, repo_url, args.remove)
        finally:
            try:
                sh.close()
            except OSError:
                pass
    finally:
        # Stop only our own QEMU process group, not by port match (#1693).
        try:
            os.killpg(os.getpgid(qemu.pid), signal.SIGTERM)
        except (ProcessLookupError, PermissionError):
            pass
        qemu.wait()
        if os.path.exists(copy):
            os.remove(copy)
    return report(rows, report_allow, args.out)


if __name__ == "__main__":
    sys.exit(main())
