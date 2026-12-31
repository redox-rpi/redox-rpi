#!/usr/bin/env python3
"""TCP connections that cannot come about end, and normal ones stay open (redox-rpi #1325).

    conn-check.py <pi> [--port 2323] --free-addr <address in the same network that nobody uses>

Run it on the build host. It talks to the Pi over devsh, takes the default
route away for some seconds and puts it back. Prints PASS or FAIL per check.
"""
import argparse, importlib.util, os, re, socket, sys, threading, time

here = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, here)
spec = importlib.util.spec_from_file_location("pitest", os.path.join(here, "pi-test.py"))
pitest = importlib.util.module_from_spec(spec); spec.loader.exec_module(pitest)

ap = argparse.ArgumentParser()
ap.add_argument("host"); ap.add_argument("--port", type=int, default=2323)
ap.add_argument("--free-addr", required=True)
ap.add_argument("--tcp-host", help="this host as the Pi sees it (QEMU: 10.0.2.2)")
ap.add_argument("--silence", type=int, default=180, help="seconds without data on the open connection")
a = ap.parse_args()
sh = pitest.Shell(a.host, a.port)
me = a.tcp_host or sh.sock.getsockname()[0]
failed = 0

def result(ok, name, text):
    global failed
    failed += not ok
    print(("PASS " if ok else "FAIL ") + name + ": " + text, flush=True)

def secs(out):
    m = re.search(r"real\s+(?:(\d+)m)?([\d.]+)s", "\n".join(out))
    return int(m.group(1) or 0) * 60 + float(m.group(2)) if m else None

def hide(lines):
    return " | ".join(re.sub(r"\b\d+\.\d+\.\d+\.\d+\b", "x.x.x.x", l) for l in lines)[-400:]

def default_route():
    for l in sh.run("cat /scheme/netcfg/route/list"):
        m = re.match(r"default via (\d+\.\S+)", l)
        if m:
            return m.group(1)

# 1. a connection without any data for longer than the connect limit
srv = socket.socket(); srv.bind(("", 0)); srv.listen(1); srv.settimeout(60)
state = {}
def serve():
    try:
        c, _ = srv.accept(); state["open"] = True
        time.sleep(a.silence); c.sendall(b"STILL-OPEN\n"); time.sleep(5); c.close()
    except OSError as e:
        state["error"] = str(e)
t = threading.Thread(target=serve, daemon=True); t.start()
sh.run(f"nc {me}:{srv.getsockname()[1]} > /tmp/cc-open ^> /dev/null &"); t0 = time.time()

# 2. pkg without a default route ends, and works with the route back
via = default_route()
if not via:
    sys.exit("no IPv4 default route at the start")
try:
    out = sh.run("echo 0.0.0.0/0 > /scheme/netcfg/route/rm; echo ::/0 > /scheme/netcfg/route/rm; "
                 "time pkg --yes install nano", 120)
finally:
    sh.run(f"echo default via {via} > /scheme/netcfg/route/add")
s = secs(out)
result(s is not None and s <= 30 and any("rror" in l for l in out), "pkg-no-route", f"ended after {s} s: {hide(out)}")
result(default_route() == via, "route", "default route is back")
out = sh.run("time pkg --yes install nano; nano --version", 300)
result(any("GNU nano" in l for l in out), "pkg-again", f"{secs(out)} s: {hide(out[-5:])}")

# 3. a host that does not answer: 75 s
out = sh.run(f"time nc {a.free_addr}:9", 200)
s = secs(out)
result(s is not None and 70 <= s <= 95, "silent-host", f"ended after {s} s (expected about 75 s)")

# 1. again
time.sleep(max(0, a.silence + 3 - (time.time() - t0)))
out = sh.run("cat /tmp/cc-open")
result("STILL-OPEN" in " ".join(out), "open-connection", f"data after {a.silence} s without any: {hide(out)} {state}")
print("ALL PASS" if not failed else f"{failed} FAILED")
sys.exit(1 if failed else 0)
