#!/usr/bin/env python3
"""Pi row for redox-rpi #1332: spread of the benchmark bench1332.

Usage: run1332.py <redox-rpi clone> <pi address> [--port 2323] [--runs 10]
       [--out <file.json>] [--desktop]
Over devsh, as root. Blocks: A console (desktop not running), B with the
desktop (started here with `desktop --yes` when --desktop is given and it
is not running yet), C four copies at once (desktop still running).
Before and after each block: ARM clock, ARM clock from the clocks list,
throttle flags, SoC temperature, number of processes. Prints min, median,
max per block and writes everything as JSON.
"""
import argparse, importlib.util, json, re, statistics, sys, time

ap = argparse.ArgumentParser()
ap.add_argument("clone"); ap.add_argument("host")
ap.add_argument("--port", type=int, default=2323)
ap.add_argument("--runs", type=int, default=10)
ap.add_argument("--out", default="run1332.json")
ap.add_argument("--desktop", action="store_true", help="start the desktop for block B")
args = ap.parse_args()
sys.path.insert(0, args.clone + "/scripts")
spec = importlib.util.spec_from_file_location("pitest", args.clone + "/scripts/pi-test.py")
pitest = importlib.util.module_from_spec(spec); spec.loader.exec_module(pitest)
sh = pitest.Shell(args.host, args.port)
res = {"blocks": {}, "states": []}

def state(label):
    s = {"label": label, "time": time.strftime("%H:%M:%S")}
    for k, f in (("arm_clock", "arm_clock"), ("throttled", "throttled"), ("temperature", "temperature")):
        s[k] = " ".join(sh.run(f"cat /scheme/rpi-firmware/{f}"))
    s["clocks_arm"] = " ".join(l for l in sh.run("cat /scheme/rpi-firmware/clocks") if l.lower().startswith("arm"))
    s["processes"] = len(sh.run("ps")) - 1
    s["orbital"] = sum("orbital" in l for l in sh.run("ps"))
    res["states"].append(s); print("STATE", json.dumps(s), flush=True)

def parse(lines):
    v = [float(m.group(1)) for l in lines for m in [re.match(r"([0-9.eE+-]+) per millisecond", l)] if m]
    return v if len(v) == 2 else None

def block(name, n):
    state(name + " before"); runs = []
    for i in range(n):
        out = sh.run("bench1332", timeout=120)
        v = parse(out); runs.append({"run": i + 1, "loop1": v and v[0], "loop2": v and v[1], "out": out})
        print(name, i + 1, v, flush=True)
    state(name + " after"); res["blocks"][name] = runs

def summary(name, runs):
    for k in ("loop1", "loop2"):
        v = sorted(r[k] for r in runs if r.get(k) is not None)
        if v:
            print(f"{name:12} {k}: n={len(v)} min={v[0]:.1f} median={statistics.median(v):.1f} max={v[-1]:.1f} spread={(v[-1]-v[0])/statistics.median(v)*100:.1f}%")

print("build:", " ".join(sh.run("cat /etc/redox-rpi-release | head -3")), flush=True)
if any("orbital" in l for l in sh.run("ps")):
    print("WARNING: the desktop runs already before block A", flush=True)
block("A-console", args.runs)
if args.desktop and not any("orbital" in l for l in sh.run("ps")):
    print("starting the desktop:", sh.run("desktop --yes", timeout=60), flush=True)
    time.sleep(30)
block("B-desktop", args.runs)
state("C before")
for i in range(4):
    sh.run(f"bench1332 > /tmp/b1332-{i} &")
time.sleep(30)
runs = []
for i in range(4):
    out = sh.run(f"cat /tmp/b1332-{i}"); v = parse(out)
    runs.append({"copy": i + 1, "loop1": v and v[0], "loop2": v and v[1], "out": out}); print("C", i + 1, v, flush=True)
state("C after"); res["blocks"]["C-4copies"] = runs
json.dump(res, open(args.out, "w"), indent=1)
print("\nSUMMARY (passes per millisecond)")
for name, runs in res["blocks"].items():
    summary(name, runs)
for s in res["states"]:
    print(f"{s['label']:16} {s['time']} arm_clock={s['arm_clock']} clocks={s['clocks_arm']} throttled={s['throttled']} temp={s['temperature']} procs={s['processes']} orbital={s['orbital']}")
sh.close()
