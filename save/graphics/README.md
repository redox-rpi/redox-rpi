# Saved patches: graphics

Changes in clones of upstream sources that are not a patch in redox-rpi
elsewhere, saved when the build host was cleared (2026-12-31). Nothing here
is built; each file is a `git format-patch` against the named upstream commit.

- `orbital/0001-Turn-the-screen-off-after-ORBITAL_IDLE_BLANK-seconds.patch`:
  Orbital blanks the screen after `ORBITAL_IDLE_BLANK` seconds without input
  (#1503 draft). On Orbital 56620bba plus experiment orbital's 0001 and 0002.
- `orbital/0001-Deliver-input-batch-by-batch-notify-windows-and-move.patch`:
  the first version of the input batching for #1647, on Orbital 56620bba.
  The current version is experiment desktop's 0003 in PR #1651 (Orbital
  2e3a4157).
