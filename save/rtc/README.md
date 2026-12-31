# Saved scripts of the Time & Smart Home area (2026-12-31)

Kept from the build host before it was freed. Not built or tested in this
form; paths point to the old build clone layout under `~/rpi-project/`.

- `run1332.py`, `run1332b.py`: the runners of Pi tests 1166 and 1167 (#1332):
  benchmark spread, CPU clock, throttling and the core of the program, over devsh.
- `bench1332-plain.rs`, `bench1332-spin.rs`, `bench1332-fwclock.rs`: the helper
  programs of Test 1167: a plain loop, a busy loop, and the ARM clock as the
  firmware measures it (tag `0x00030047`). The benchmark itself was a tester's
  program and is not part of this repository.
- `ga.py`: drives QEMU over its serial console: boot, log in, run a list of
  commands (`@sleep`, `@keys`, `@shot`); `raw.py` filters its raw log.
- `ts-repro.sh`: many `timesync` runs in a row in QEMU (#859).

The check for #1332 is `scripts/check-cpu-idle-time.py` on main.
