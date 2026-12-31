#!/usr/bin/env python3
"""Follow-up Pi row for redox-rpi #1332: why one copy of the benchmark runs
at about half the speed of each of four copies.

Usage: run1332b.py <folder with scripts/pi-test.py> <pi address> [--port 2323] [--out <file.json>]
Over devsh, as root. Each run goes to the background; every 2 s the script
reads the measured and the set ARM clock (bench1332-fwclock), the core the
program is on (the CPU column of ps) and the governor's state. Before and
after each run it reads the governor's time at the minimum clock, so the
share of the run spent at the minimum needs no sampling.
Blocks: (1) the benchmark alone, (2) the benchmark next to 3 busy loops,
(3) the plain loop alone and next to 3 busy loops, (4) the same with the
governor in mode performance; at the end the governor goes back to ondemand.
"""
import argparse, importlib.util, json, re, statistics, sys, time

ap = argparse.ArgumentParser()
ap.add_argument("clone"); ap.add_argument("host")
ap.add_argument("--port", type=int, default=2323)
ap.add_argument("--out", default="run1332b.json")
args = ap.parse_args()
sys.path.insert(0, args.clone + "/scripts")
spec = importlib.util.spec_from_file_location("pitest", args.clone + "/scripts/pi-test.py")
pitest = importlib.util.module_from_spec(spec); spec.loader.exec_module(pitest)
sh = pitest.Shell(args.host, args.port)
res = []

def gov():
    return dict(l.split(None, 1) for l in sh.run("cat /scheme/rpi-firmware/governor") if " " in l)

def values(lines):
    return [float(m.group(1)) for l in lines for m in [re.match(r"([0-9.eE+-]+) per millisecond", l)] if m]

def run(label, prog, spinners=0):
    for i in range(spinners):
        sh.run(f"bench1332-spin 40 > /dev/null &")
    if spinners:
        time.sleep(3)
    g0 = gov(); t0 = time.time()
    sh.run(f"{prog} > /tmp/r1332 &")
    samples = []
    while True:
        time.sleep(2)
        clk = " ".join(sh.run("bench1332-fwclock"))
        cpu = [l.split()[4] for l in sh.run("ps") if l.rstrip().endswith("/usr/bin/" + prog.split()[0]) and "#" in l]
        g = gov()
        samples.append({"t": round(time.time() - t0, 1), "clock": clk, "cpu": cpu, "target": g.get("target"), "load": g.get("load")})
        print(f"  {label} {samples[-1]}", flush=True)
        if not cpu or time.time() - t0 > 30:
            break
    out = sh.run("cat /tmp/r1332")
    g1 = gov(); wall = time.time() - t0
    at_min = (int(g1.get("time_min_ms", 0)) - int(g0.get("time_min_ms", 0))) / 1000
    r = {"label": label, "prog": prog, "spinners": spinners, "values": values(out), "out": out,
         "wall_s": round(wall, 1), "at_min_s": round(at_min, 1), "mode": g1.get("mode"), "samples": samples}
    res.append(r); print(label, r["values"], f"at min clock {at_min:.1f} s of {wall:.1f} s", flush=True)
    if spinners:
        time.sleep(max(0, 45 - wall))  # let the busy loops end

print("build:", " ".join(sh.run("cat /etc/redox-rpi-release | head -3")), flush=True)
print("governor:", gov(), flush=True)
for i in range(3): run("1 bench alone", "bench1332")
for i in range(2): run("2 bench + 3 busy", "bench1332", 3)
for i in range(2): run("3 plain alone", "bench1332-plain")
run("3 plain + 3 busy", "bench1332-plain", 3)
sh.run("echo performance > /scheme/rpi-firmware/governor"); time.sleep(2)
for i in range(3): run("4 bench, performance", "bench1332")
for i in range(2): run("4 plain, performance", "bench1332-plain")
sh.run("echo ondemand > /scheme/rpi-firmware/governor")
print("governor at the end:", gov(), flush=True)
json.dump(res, open(args.out, "w"), indent=1)
print("\nSUMMARY (passes per millisecond; for bench loop 1 and loop 2, for plain the one value)")
for r in res:
    clocks = sorted({s["clock"] for s in r["samples"]})
    cpus = [c for s in r["samples"] for c in s["cpu"]]
    print(f"{r['label']:22} {[round(v) for v in r['values']]}  at min {r['at_min_s']} s of {r['wall_s']} s  cores {cpus}  {clocks}")
sh.close()
