#!/usr/bin/env python3
"""Check for #1332: a CPU that runs one busy program alone must count as
busy in /scheme/sys/stat, and the ondemand governor must see the load.

Usage: scripts/check-cpu-idle-time.py <redox-rpi clone> <address> <devsh port>
Needs an image with devshd; in QEMU:
  DEVSH_PORT=12398 scripts/qemu-raspi3b.sh --usb-net --test --timeout 380 --expect NEVER_SEEN &
  scripts/check-cpu-idle-time.py . 127.0.0.1 12398
Kernel patch 0100 makes it pass; without it no CPU counts the loop as busy.
Starts one busy loop in ion, then reads the per-CPU times in sys:stat twice,
3 s apart. Pass: one CPU is at least 90 % busy over the 3 s. On the 3B+
it also prints the governor's load and target (rpi-firmwared).
"""
import importlib.util, sys, time

spec = importlib.util.spec_from_file_location("pitest", sys.argv[1] + "/scripts/pi-test.py")
pt = importlib.util.module_from_spec(spec); spec.loader.exec_module(pt)
sh = pt.Shell(sys.argv[2], int(sys.argv[3]))

def cpus():
    out = {}
    for l in sh.run("cat /scheme/sys/stat"):
        f = l.split()
        if f and f[0].startswith("cpu") and f[0] != "cpu":
            v = [int(x) for x in f[1:5]]
            out[f[0]] = (sum(v[:3]), sum(v))
    return out

def ion_pids():
    return {l.split()[0] for l in sh.run("ps") if l.rstrip().endswith("/usr/bin/ion")}

before = ion_pids()
sh.run("ion -c 'while true; end' > /dev/null &")
time.sleep(2)
loop = ion_pids() - before
a = cpus(); time.sleep(3); b = cpus()
busy = {k: round(100 * (b[k][0] - a[k][0]) / max(1, b[k][1] - a[k][1])) for k in a}
print("busy % per CPU over 3 s:", busy)
print("governor:", [l for l in sh.run("cat /scheme/rpi-firmware/governor") if l.startswith(("load", "target"))])
# ps shows no arguments, so stop the loop by its process id.
for pid in loop:
    sh.run(f"kill {pid}")
time.sleep(1)
if ion_pids() & loop:
    print("warning: the busy loop still runs:", ion_pids() & loop)
ok = max(busy.values()) >= 90
print("PASS" if ok else "FAIL: no CPU counts the busy loop as busy")
sys.exit(0 if ok else 1)
