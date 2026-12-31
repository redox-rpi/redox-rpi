#!/usr/bin/env python3
"""Test scripts/check-pi400-images.py (#1779): a Pi 400 image config that drops
a board experiment is caught, and a complete one passes. No build or boot."""

import os
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
CHECK = os.path.join(HERE, "check-pi400-images.py")


def run(root):
    return subprocess.run([sys.executable, CHECK, root], capture_output=True, text=True)


def root_with(tmp, conf, visit=None):
    os.makedirs(os.path.join(tmp, "config"))
    with open(os.path.join(tmp, "config", "stable-image-pi400.conf"), "w") as f:
        f.write(conf)
    if visit is not None:
        with open(os.path.join(tmp, "config", "visit-images.conf"), "w") as f:
            f.write(visit)
    return tmp


fails = []

# A complete Pi 400 config passes.
with tempfile.TemporaryDirectory() as tmp:
    r = run(root_with(tmp, "--experiment pi400\n--experiment pi400-mem\n--experiment rpi-fb\n"))
    if r.returncode != 0:
        fails.append("complete config should pass, rc=%d: %s" % (r.returncode, r.stderr))

# Missing pi400-mem is caught and named.
with tempfile.TemporaryDirectory() as tmp:
    r = run(root_with(tmp, "--experiment pi400  # comment\n--experiment rpi-fb\n"))
    if r.returncode == 0:
        fails.append("config missing pi400-mem should fail, but passed")
    elif "pi400-mem" not in r.stderr:
        fails.append("error should name pi400-mem: " + r.stderr)

# Missing both is caught.
with tempfile.TemporaryDirectory() as tmp:
    r = run(root_with(tmp, "--experiment rpi-fb\n"))
    if r.returncode == 0:
        fails.append("config missing both should fail, but passed")

# A pi400 visit-images line missing the experiments is caught; a non-pi400
# line is ignored.
with tempfile.TemporaryDirectory() as tmp:
    r = run(root_with(tmp,
                      "--experiment pi400\n--experiment pi400-mem\n",
                      visit="deadline 07:00\n"
                            "desktop graphics --experiment rpi-fb\n"
                            "pi400-demo boards --experiment rpi-fb\n"))
    if r.returncode == 0:
        fails.append("pi400 visit line missing the experiments should fail, but passed")
    elif "pi400-demo" not in r.stderr:
        fails.append("error should name the pi400-demo visit line: " + r.stderr)

if fails:
    for f in fails:
        print("FAIL:", f)
    sys.exit(1)
print("test-check-pi400-images: PASS")
