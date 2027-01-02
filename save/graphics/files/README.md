# Saved files: graphics

Scripts from the old build host, saved when it was cleared (2026-12-31).
They ran in a redox-rpi clone at `~/redox-rpi-graphics` and are kept as a
record of how the payloads were built; paths need adjusting before reuse.

- `orbbase2.sh`, `orb1650b.sh`: the Pi 400 payloads of pi-tests Tests 1378
  and 1376 (#1651), experiments pi400 and pi400-mem first.
- `r1781.sh`: the Pi 3B+ payload of Test 1451 (PR #1781).
- `rowadd.py`, `row-*-push.sh`: append a row file (with `{n}`) to pi-tests'
  queue.md under the next free number and push it.
- `pi400-desktop.sh`: the card `redox-rpi-pi400-desktop` dev-437 (2027-01-01),
  from branch `pi400-daily-20270101` (`pi400-daily-0101` in the script).
- `pi400-min-direct.sh`: the card `redox-rpi-pi400-min-direct` dev-426
  (2027-01-01), from main 6554ba99.
