# Saved scripts: relibc & SSH Server

Test scripts from the build host, kept when it was freed (2026-12-31). They are not maintained.

- `t1777.sh`: pi-tests Test 1450 (#1777), the host side of the 3B+ row. It runs IPv6 logins with and without routes and checks IPv4 ssh logins throughout. It masks addresses in its log. Usage: `t1777.sh <Pi IPv4> <host LAN interface>`; needs a test key pair `test-key`/`test-key.pub` next to it and `REPO` with `scripts/devsh.py`.
- `r1777.sh`: QEMU repro for #1777: silent TCP connections to sshd, then checks whether a login still works after LoginGraceTime.
- `run1775.sh`: QEMU tests for the pkg lock (#1775, pkgutils 0011): parallel installs, a killed run, empty and future-dated lock files.
