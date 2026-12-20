#!/usr/bin/env python3
"""clippy for our Redox drivers, report-only (#272).

Our drivers build only for aarch64-unknown-redox inside the cookbook, so CI's
clippy (code-quality.yml, tools/ only) never sees them. This runs
`cargo clippy --target aarch64-unknown-redox` on base with our default
patches, one crate at a time, with `-W clippy::undocumented_unsafe_blocks`,
and counts the warnings in each crate's own directory. Lints that are
errors by default are counted as warnings (--cap-lints warn).

The toolchain is the one base's rust-toolchain.toml names (rustup, with the
clippy and rust-src components); std for the target is built from source
(-Zbuild-std), because the cookbook's prebuilt std does not match its
clippy-driver. Nothing is linked, so relibc is not needed.

Usage:
  scripts/clippy-redox.py [--source <base source> | --fetch] [--crates <file>]
                          [--json <file>] [--out <dir>] [--baseline <file>]
                          [--write-baseline]

  --source    patched base source (default: the last build's,
              upstream/redox/recipes/core/base/source)
  --fetch     instead: base at the commit in config/upstream.lock with
              patches/base applied (git am), in <out>/base; matches the
              checked-out commit whether or not it was built (the nightly)
  --crates    crate list (default config/clippy-redox.txt)
  --json      counts as {crate: {warnings, undocumented_unsafe, upstream,
              failed}} (default build/clippy-redox.json), read by
              scripts/quality-kpis.py --clippy
  --out       raw clippy output per crate and summary.md
              (default build/clippy-redox)
  --baseline  counts to compare with (default config/clippy-redox-baseline.json)
  --write-baseline  write this run's counts to --baseline

Prints the summary (Markdown table with the change against the baseline).
Exits 0 even when clippy finds warnings or a crate does not build: the
check is report-only. Exit status 2 only for wrong arguments or a missing
source, 1 when --fetch cannot prepare base.
"""

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TARGET = "aarch64-unknown-redox"
WARNING = re.compile(r"^(?P<path>[^\s:]+):\d+:\d+: warning: (?P<msg>.*)$")
# Both messages of clippy::undocumented_unsafe_blocks.
UNDOCUMENTED = ("unsafe block missing a safety comment", "unsafe impl missing a safety comment")
BASE_URL = "https://gitlab.redox-os.org/redox-os/base.git"


def prepare(work):
    """base at the pinned commit with patches/base applied, in work/base."""
    rev = next(line.split()[1] for line in (ROOT / "config/upstream.lock").read_text().splitlines()
               if line.split()[:1] == ["base"])
    src = work / "base"
    shutil.rmtree(src, ignore_errors=True)
    src.mkdir(parents=True)
    # A stalled server gives up after 2 minutes, as in the build scripts (#1079).
    env = dict(os.environ, GIT_HTTP_LOW_SPEED_LIMIT=os.environ.get("GIT_HTTP_LOW_SPEED_LIMIT", "1000"),
               GIT_HTTP_LOW_SPEED_TIME=os.environ.get("GIT_HTTP_LOW_SPEED_TIME", "120"))
    patches = sorted(str(p) for p in (ROOT / "patches/base").glob("*.patch"))
    for cmd in (["git", "init", "-q"],
                ["git", "fetch", "-q", "--depth", "1", BASE_URL, rev],
                ["git", "checkout", "-q", "FETCH_HEAD"],
                ["git", "-c", "user.name=clippy-redox", "-c", "user.email=clippy-redox@localhost",
                 "am", "-q", *patches]):
        r = subprocess.run(cmd, cwd=src, env=env, capture_output=True, text=True)
        if r.returncode != 0:
            print(f"{' '.join(cmd[:3])}: {r.stderr.strip()[-400:]}", file=sys.stderr)
            return None
    return src


def read_crates(path):
    crates = []
    for line in Path(path).read_text().splitlines():
        words = line.split("#", 1)[0].split()
        if not words:
            continue
        if len(words) < 2:
            raise SystemExit(f"{path}: needs <package> <directory>: {line}")
        crates.append((words[0], words[1].rstrip("/"), "upstream" in words[2:]))
    return crates


def run_clippy(source, package, target_dir):
    env = dict(os.environ, CARGO_TARGET_DIR=str(target_dir))
    env.pop("RUSTUP_TOOLCHAIN", None)  # base's rust-toolchain.toml decides
    cmd = ["cargo", "clippy", "-Zbuild-std=std,panic_abort", "--target", TARGET,
           "-p", package, "--message-format", "short", "--",
           "-W", "clippy::undocumented_unsafe_blocks",
           # Lints that are errors by default (deny) would stop the crate;
           # report-only counts them as warnings.
           "--cap-lints", "warn"]
    try:
        p = subprocess.run(cmd, cwd=source, env=env, capture_output=True, text=True, timeout=1800)
    except subprocess.TimeoutExpired:
        return False, "timeout after 1800 s\n"
    return p.returncode == 0, p.stderr + p.stdout


def count(output, directory):
    warnings = undocumented = 0
    seen = set()
    for line in output.splitlines():
        m = WARNING.match(line)
        if not m or not (m["path"] + "/").startswith(directory + "/"):
            continue
        if line in seen:  # the same finding from a second build of the crate
            continue
        seen.add(line)
        warnings += 1
        if m["msg"].startswith(UNDOCUMENTED):
            undocumented += 1
    return warnings, undocumented


def delta(now, before):
    if before is None:
        return "new"
    d = now - before
    return "±0" if d == 0 else f"{d:+d}"


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    ap.add_argument("--source", default=str(ROOT / "upstream/redox/recipes/core/base/source"))
    ap.add_argument("--fetch", action="store_true")
    ap.add_argument("--crates", default=str(ROOT / "config/clippy-redox.txt"))
    ap.add_argument("--json", default=str(ROOT / "build/clippy-redox.json"))
    ap.add_argument("--out", default=str(ROOT / "build/clippy-redox"))
    ap.add_argument("--baseline", default=str(ROOT / "config/clippy-redox-baseline.json"))
    ap.add_argument("--write-baseline", action="store_true")
    args = ap.parse_args()

    out = Path(args.out)
    if args.fetch:
        source = prepare(out)
        if source is None:
            return 1
    else:
        source = Path(args.source)
    if not (source / "Cargo.toml").is_file():
        print(f"no base source at {source} (build an image first)", file=sys.stderr)
        return 2
    crates = read_crates(args.crates)
    (out / "raw").mkdir(parents=True, exist_ok=True)
    try:
        baseline = json.loads(Path(args.baseline).read_text())
    except (OSError, ValueError):
        baseline = {}

    result = {}
    for package, directory, upstream in crates:
        if not (source / directory / "Cargo.toml").is_file():
            result[package] = {"warnings": 0, "undocumented_unsafe": 0, "upstream": upstream,
                               "failed": True, "note": "not in the source"}
            continue
        ok, output = run_clippy(source, package, out / "target")
        (out / "raw" / f"{package}.txt").write_text(output)
        w, u = count(output, directory)
        result[package] = {"warnings": w, "undocumented_unsafe": u, "upstream": upstream, "failed": not ok}

    Path(args.json).parent.mkdir(parents=True, exist_ok=True)
    Path(args.json).write_text(json.dumps(result, indent=1, sort_keys=True) + "\n")
    if args.write_baseline:
        base = {c: {"warnings": v["warnings"], "undocumented_unsafe": v["undocumented_unsafe"]}
                for c, v in result.items() if not v["failed"]}
        Path(args.baseline).write_text(json.dumps(base, indent=1, sort_keys=True) + "\n")

    rows = ["| Crate | clippy warnings | of them undocumented unsafe | change since baseline |",
            "|---|---|---|---|"]
    total_w = total_u = 0
    for package, _, _ in crates:
        v = result[package]
        b = baseline.get(package)
        name = package + (" (upstream)" if v["upstream"] else "")
        if v["failed"]:
            rows.append(f"| {name} | – | – | {v.get('note', 'clippy did not finish')} |")
            continue
        total_w += v["warnings"]
        total_u += v["undocumented_unsafe"]
        rows.append(f"| {name} | {v['warnings']} | {v['undocumented_unsafe']} | "
                    f"{delta(v['warnings'], b and b.get('warnings'))} |")
    failed = [p for p, v in result.items() if v["failed"]]
    summary = [f"clippy for {TARGET} on {len(crates)} driver crates of base "
               f"(`-W clippy::undocumented_unsafe_blocks`, report-only, #272): "
               f"**{total_w} warnings, {total_u} undocumented unsafe**"
               + (f"; did not finish: {', '.join(failed)}" if failed else "") + ".", ""] + rows
    text = "\n".join(summary) + "\n"
    (out / "summary.md").write_text(text)
    print(text, end="")
    return 0


if __name__ == "__main__":
    sys.exit(main())
