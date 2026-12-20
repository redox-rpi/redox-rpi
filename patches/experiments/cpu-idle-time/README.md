# Experiment: a CPU that runs one program alone counts as busy (#1332)

Kernel patch for `switch_inner` (`src/context/switch.rs`). When no other
context should run, `schedule()` returns `AllContextsIdle` also while the
current context runs on. The CPU state was then set to idle, so the time of
a program that runs alone on its CPU counted as idle in `/scheme/sys/stat`
until the next real switch. The `ondemand` governor in `rpi-firmwared` reads
the load from there; it left the ARM clock at its minimum (600 MHz on the
3B+) for seconds while a benchmark ran (Pi tests 1166 and 1167). The patch
sets the CPU idle only when the idle context runs.

```bash
scripts/build-image.sh --experiment cpu-idle-time
```

**Check** (`check.py`): starts one busy loop in ion over devsh and reads the
per-CPU times in `sys:stat` 3 s apart. Pass: one CPU is at least 90 % busy.

```bash
DEVSH_PORT=12398 scripts/qemu-raspi3b.sh --usb-net --test --timeout 380 --expect NEVER_SEEN &
python3 patches/experiments/cpu-idle-time/check.py . 127.0.0.1 12398
```
