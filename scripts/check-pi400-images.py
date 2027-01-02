#!/usr/bin/env python3
"""A Pi 400 image must be built with the pi400 and pi400-mem experiments (#1779).

Test 1360's payload (#1614) was built without them, so it carried no Pi 400
board support and hung while booting on the Pi 400 -- a hang needs a person to
cut the power. This lints the project's Pi 400 image definitions so a config
that drops the board experiments is caught in CI, not on the hardware.

Checked:
- each config/*pi400*.conf (scripts/build-image.sh option files, e.g.
  config/stable-image-pi400.conf);
- each line of config/visit-images.conf whose image name contains "pi400".

Fails (exit 1) when such an image does not pass both --experiment pi400 and
--experiment pi400-mem. It does not build or boot anything.

Usage: scripts/check-pi400-images.py [<repository root>]
"""

import glob
import os
import sys

REQUIRED = ("pi400", "pi400-mem")

root = sys.argv[1] if len(sys.argv) > 1 else os.path.join(os.path.dirname(__file__), "..")
config_dir = os.path.join(root, "config")
errors = []


def experiments_of(tokens):
    """The names passed with --experiment in a build-image.sh token list."""
    exps = []
    i = 0
    while i < len(tokens):
        if tokens[i] in ("--experiment", "--pkg-only") and i + 1 < len(tokens):
            exps.append(tokens[i + 1])
            i += 2
        else:
            i += 1
    return exps


def check(name, exps):
    missing = [e for e in REQUIRED if e not in exps]
    if missing:
        errors.append(name + ": a Pi 400 image, but missing "
                      + " ".join("--experiment " + e for e in missing))


# config/*pi400*.conf: one build-image.sh option per line, # starts a comment.
for path in sorted(glob.glob(os.path.join(config_dir, "*pi400*.conf"))):
    tokens = []
    for line in open(path, encoding="utf-8"):
        tokens += line.split("#", 1)[0].split()
    check(os.path.relpath(path, root), experiments_of(tokens))

# config/visit-images.conf: "<name> <owner> [opts] <build-image.sh options>".
visit = os.path.join(config_dir, "visit-images.conf")
if os.path.isfile(visit):
    for line in open(visit, encoding="utf-8"):
        tokens = line.split("#", 1)[0].split()
        if not tokens or tokens[0] == "deadline":
            continue
        if "pi400" in tokens[0]:
            check("config/visit-images.conf (" + tokens[0] + ")", experiments_of(tokens[1:]))

if errors:
    sys.stderr.write("Pi 400 images missing the board experiments (#1779, #1614):\n")
    for e in errors:
        sys.stderr.write("  " + e + "\n")
    sys.exit(1)

print("Pi 400 image configs list the pi400 and pi400-mem experiments")
