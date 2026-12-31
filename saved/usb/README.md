# Saved base patches of the USB session (2026-12-31)

Patches for Redox base from scratch clones on the old build host. They
were never part of a PR. Kept here so they are not lost; not applied by
any build.

- `0001-dbg.patch`, `0002-dbg2.patch`: dwc2d debug lines for root port
  interrupts and the hub loop, and a first try of the root port timer
  (#798). The fix went into PR #1400; these are the debug steps before it.
- `0003-fixup-order.patch`: dwc2d notes the timeout before it stops the
  channel (#840). Made for an earlier version of the #840 code; main has
  no `note_timeout` any more.
