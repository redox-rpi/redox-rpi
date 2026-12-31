Quality save (checkin 2026-12-31) — uncommitted pkgutils source changes found in the
dormant Release & CI area, preserved per CHECKIN rule 3 (not pushed to the upstream fork).

pkgutils-pkgfix.patch  : working-tree diff in ~/rpi-project/release/pkgfix
                         (clone of gitlab.redox-os.org/redox-os/pkgutils.git, master @ fe21bfd).
pkgutils-pkgtest.patch : working-tree diff in ~/rpi-project/release/pkgtest/src
                         (a second working copy; differs slightly from pkgfix).

What it is: adds a blake3 dependency and reworks the pkgar backend replace_diff/install-skip
path (pkgar 0.2.4 listed every new file as changed, so without --nocheck nothing was replaced).
Not matched by any existing redox-rpi pkgutils patch. Owner: Release & CI / packaging.
