#!/usr/bin/env python3
"""Copy a small text file, such as a PEM certificate, onto Redox over devshd.

Usage:
    scripts/devsh-put-file.py <host> <port> <file> <target> [--private]

Writes <target> line by line with echo; --private makes it readable by root
only (for keys). Only lines Ion does not expand are allowed: letters,
digits, spaces and "+/=-", which covers PEM. Used for the test CA and client
certificate of scripts/mqtt-test-broker.sh, which never go into an image
config.
"""

import os
import subprocess
import sys

DEVSH = os.path.join(os.path.dirname(os.path.abspath(__file__)), "devsh.py")


def main():
    args = [a for a in sys.argv[1:] if a != "--private"]
    if len(args) != 4:
        sys.exit(__doc__)
    host, port, path, target = args
    lines = [line.strip() for line in open(path) if line.strip()]
    for line in lines:
        if not all(c.isalnum() or c in "+/= -" for c in line):
            sys.exit(f"{path}: line with other characters: {line!r}")
    commands = [f"rm -f {target}"]
    commands += [f'echo "{line}" >> {target}' for line in lines]
    if "--private" in sys.argv:
        commands.append(f"chmod 600 {target}")
    commands.append(f"wc -l {target}")
    subprocess.run([sys.executable, DEVSH, host, port, *commands], check=True)


if __name__ == "__main__":
    main()
