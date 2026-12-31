#!/usr/bin/env python3
"""#92: long network stall in QEMU, like chaos row 237 part B.

Starts qemu-raspi3b.sh with a monitor socket; the guest pings the host every
5 s. A devsh connection from the host sends a command every 3 s. After 60 s
the fault starts (blackout: set_link off; delay: filter-buffer on rx), ends
after --seconds, and then devsh and ping must come back within 180 s.
"""
import argparse, os, socket, subprocess, sys, time, threading

ap = argparse.ArgumentParser()
ap.add_argument("--image", required=True)
ap.add_argument("--fault", choices=["blackout", "delay", "jitter"], default="delay")
ap.add_argument("--seconds", type=int, default=85)
ap.add_argument("--tag", default="stall")
ap.add_argument("--repeat", type=int, default=1, help="fault rounds, 60 s apart")
a = ap.parse_args()

root = os.path.expanduser("~/redox-rpi-zrtl")
mon = f"{root}/logs/{a.tag}.mon"
DEVSH = 12391
try:
    os.unlink(mon)
except FileNotFoundError:
    pass
env = dict(os.environ, DEVSH_PORT=str(DEVSH), SSH_PORT="12392")
guest = "sleep 10; for i in 1..2000; echo PING-ROUND $i; ping -c 1 10.0.2.2; sleep 4; end"
q = subprocess.Popen([f"{root}/scripts/with-build-lock.sh", f"{root}/scripts/qemu-raspi3b.sh",
                      "--image", a.image, "--usb-net", "--timeout", str(600 + a.repeat * (a.seconds + 60)), "--monitor", mon,
                      "--run", guest], cwd=root, env=env,
                     stdout=open(f"{root}/logs/{a.tag}-qemu.log", "w"), stderr=subprocess.STDOUT)

def t():
    return time.strftime("%H:%M:%S")

def hmp(cmd):
    s = socket.socket(socket.AF_UNIX)
    s.connect(mon)
    s.settimeout(2)
    try:
        s.recv(4096)
    except OSError:
        pass
    s.sendall((cmd + "\n").encode())
    time.sleep(0.5)
    try:
        out = s.recv(4096).decode(errors="replace")
    except OSError:
        out = ""
    s.close()
    print(f"{t()} monitor: {cmd} -> {out.strip()[-120:]!r}", flush=True)

# Wait for the guest login and devsh.
deadline = time.time() + 300
conn = None
while time.time() < deadline and conn is None:
    try:
        conn = socket.create_connection(("127.0.0.1", DEVSH), timeout=5)
    except OSError:
        time.sleep(5)
if conn is None:
    print("devsh never came up"); q.kill(); sys.exit(1)
print(f"{t()} devsh connected", flush=True)
time.sleep(20)

state = {"last_ok": time.time(), "sent": 0, "ok": 0}
def devsh_loop():
    global conn
    conn.settimeout(3)
    while q.poll() is None:
        state["sent"] += 1
        try:
            conn.sendall(f"echo DEVSH-{state['sent']}\n".encode())
            data = conn.recv(4096)
            if b"DEVSH-" in data:
                state["ok"] += 1
                state["last_ok"] = time.time()
        except OSError:
            # The connection may be dead after the stall: try a new one.
            try:
                conn.close()
                conn = socket.create_connection(("127.0.0.1", DEVSH), timeout=5)
                conn.settimeout(3)
            except OSError:
                pass
        time.sleep(3)
threading.Thread(target=devsh_loop, daemon=True).start()

time.sleep(40)
for rnd in range(a.repeat):
    print(f"{t()} round {rnd + 1}: fault {a.fault} for {a.seconds} s", flush=True)
    if a.fault == "blackout":
        hmp("set_link usbnet off")
    elif a.fault == "delay":
        hmp(f"object_add filter-buffer,id=stall,netdev=usbnet,queue=rx,interval={a.seconds * 1000000}")
    else:
        # Every packet waits up to 400 ms, both ways (netem-delay 400ms in row 237).
        hmp("object_add filter-buffer,id=stall,netdev=usbnet,queue=all,interval=400000")
    time.sleep(a.seconds)
    if a.fault == "blackout":
        hmp("set_link usbnet on")
    else:
        hmp("object_del stall")
    if rnd + 1 < a.repeat:
        time.sleep(60)
end = time.time()
print(f"{t()} fault over", flush=True)
back = None
while time.time() - end < 180:
    if state["last_ok"] > end:
        back = state["last_ok"] - end
        break
    time.sleep(2)
print(f"{t()} devsh after the fault: " + (f"back after {back:.0f} s" if back is not None else "NOT BACK in 180 s"), flush=True)
time.sleep(30)
print(f"{t()} devsh sent {state['sent']} ok {state['ok']}", flush=True)
q.terminate()
try:
    q.wait(30)
except subprocess.TimeoutExpired:
    q.kill()
