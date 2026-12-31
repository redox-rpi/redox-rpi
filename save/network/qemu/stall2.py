#!/usr/bin/env python3
"""#92: chaos row 237 round 20 in QEMU.

usb-net talks UDP to a relay here, and the relay to QEMU's slirp (dgram
netdevs and a hub), so frames toward the guest can get netem's
"delay 400ms 200ms distribution normal", reordering included. devsh runs
like chaos-host.py: a new connection per command, 20 s timeout, 1 s apart.
"""
import argparse, os, random, socket, subprocess, sys, threading, time, heapq

ap = argparse.ArgumentParser()
ap.add_argument("--image", required=True)
ap.add_argument("--seconds", type=int, default=85)
ap.add_argument("--repeat", type=int, default=1)
ap.add_argument("--tag", default="stall2")
a = ap.parse_args()

root = os.path.expanduser("~/redox-rpi-zrtl")
mon = f"{root}/logs/{a.tag}.mon"
DEVSH, P1, R1, P2, R2 = 12391, 12393, 12394, 12395, 12396
try:
    os.unlink(mon)
except FileNotFoundError:
    pass

def t():
    return time.strftime("%H:%M:%S")

# Relay: R1 <-> guest (QEMU port P1), R2 <-> slirp side (QEMU port P2).
g = socket.socket(socket.AF_INET, socket.SOCK_DGRAM); g.bind(("127.0.0.1", R1))
s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM); s.bind(("127.0.0.1", R2))
fault = {"on": False, "frames": 0, "delayed": 0}
queue, qlock, qcv = [], threading.Lock(), threading.Condition(threading.Lock())

def up():
    while True:
        data = g.recv(65536)
        s.sendto(data, ("127.0.0.1", P2))

def down():
    while True:
        data = s.recv(65536)
        fault["frames"] += 1
        if fault["on"]:
            d = max(0.0, random.gauss(0.4, 0.2))
            fault["delayed"] += 1
            with qcv:
                heapq.heappush(queue, (time.time() + d, fault["frames"], data))
                qcv.notify()
        else:
            g.sendto(data, ("127.0.0.1", P1))

def sender():
    while True:
        with qcv:
            while not queue:
                qcv.wait()
            due, _, data = queue[0]
            now = time.time()
            if due > now:
                qcv.wait(due - now)
                continue
            heapq.heappop(queue)
        g.sendto(data, ("127.0.0.1", P1))

for f in (up, down, sender):
    threading.Thread(target=f, daemon=True).start()

env = dict(os.environ, DEVSH_PORT=str(DEVSH), SSH_PORT="12392",
           RELAY_PORTS=f"{P1},{R1},{P2},{R2}")
guest = "sleep 10; for i in 1..2000; echo PING-ROUND $i; ping -c 1 10.0.2.2; sleep 4; end"
q = subprocess.Popen([f"{root}/scripts/with-build-lock.sh", f"{root}/keep/qemu-relay.sh",
                      "--image", a.image, "--usb-net", "--timeout", str(700 + a.repeat * (a.seconds + 60)),
                      "--monitor", mon, "--run", guest], cwd=root, env=env,
                     stdout=open(f"{root}/logs/{a.tag}-qemu.log", "w"), stderr=subprocess.STDOUT,
                     start_new_session=True)

def stop():
    # QEMU runs below the lock wrapper: stop the whole group, not just the wrapper.
    import signal
    try:
        os.killpg(q.pid, signal.SIGTERM)
        q.wait(30)
    except (ProcessLookupError, subprocess.TimeoutExpired):
        try:
            os.killpg(q.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass

import importlib.util
_spec = importlib.util.spec_from_file_location("pi_test", f"{root}/scripts/pi-test.py")
pi_test = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(pi_test)

def run_cmd(cmd, timeout):
    """True when devsh answered, like chaos-host.py run_on_pi."""
    try:
        sh = pi_test.Shell("127.0.0.1", DEVSH)
    except OSError:
        return False
    try:
        out = sh.run(cmd, timeout=timeout)
        return any("chaos-alive" in l for l in out)
    except (OSError, RuntimeError):
        return False
    finally:
        try:
            sh.sock.close()
        except OSError:
            pass

deadline = time.time() + 300
while time.time() < deadline and not run_cmd("echo chaos-alive", 5):
    time.sleep(5)
if time.time() >= deadline:
    print("devsh never came up"); stop(); sys.exit(1)
print(f"{t()} devsh up", flush=True)
time.sleep(30)

for rnd in range(a.repeat):
    print(f"{t()} round {rnd + 1}: netem-delay for {a.seconds} s", flush=True)
    fault["on"] = True
    end, tries, ok = time.time() + a.seconds, 0, 0
    while time.time() < end:
        tries += 1
        ok += run_cmd("echo chaos-alive", 20)
        time.sleep(1)
    fault["on"] = False
    print(f"{t()}   {ok} of {tries} devsh commands answered during the fault "
          f"({fault['delayed']} frames delayed)", flush=True)
    t0, back = time.time(), None
    while time.time() - t0 < 180:
        if run_cmd("echo chaos-alive", 10):
            back = time.time() - t0
            break
        time.sleep(2)
    print(f"{t()}   devsh after the fault: " + (f"back after {back:.0f} s" if back is not None else "NOT BACK in 180 s"), flush=True)
    if back is None:
        break
    time.sleep(30)
time.sleep(30)
stop()
