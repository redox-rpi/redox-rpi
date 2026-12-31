#!/usr/bin/env python3
"""Serial logout/login check (#1732) in QEMU raspi3b.

Usage: relogin.py <clone> <image> <out-dir> [rounds]
Boots a copy of the image (own ports), then per round: log in as root on
the serial console, run `exit`, and wait up to 40 s for a new
"redox login:". Prints one line per round and PASS/FAIL. Stops only its
own QEMU.
"""
import os, re, shutil, subprocess, sys, time

clone, image, out = sys.argv[1:4]
rounds = int(sys.argv[4]) if len(sys.argv) > 4 else 3
os.makedirs(out, exist_ok=True)
img = os.path.join(out, "hd.img")
shutil.copy(image, img)
log_path = os.path.join(out, "serial.log")
log = open(log_path, "wb")
env = dict(os.environ, DEVSH_PORT="15423", SSH_PORT="15422")
q = subprocess.Popen(["timeout", "1500", "scripts/qemu-raspi3b.sh", "--usb-net", "--image", img],
                     cwd=clone, stdin=subprocess.PIPE, stdout=log, stderr=subprocess.STDOUT, env=env)

BOOT_MENU = rb"Arrow keys and enter select mode"
ANSI = re.compile(rb"\x1b\[[0-9;?]*[a-zA-Z]|\x1b\][^\x07]*\x07")


def text():
    return ANSI.sub(b"", open(log_path, "rb").read()).replace(b"\r", b"")


def wait_for(pattern, after, timeout):
    end = time.time() + timeout
    while time.time() < end:
        t = text()
        if re.search(pattern, t[after:]):
            return True
        time.sleep(0.5)
    return False


def send(s, delay=0.05):
    for ch in s:
        q.stdin.write(ch.encode())
        q.stdin.flush()
        time.sleep(delay)


def stop():
    subprocess.run(["pkill", "-f", "hostfwd=tcp::15423-"])
    try:
        q.wait(10)
    except Exception:
        q.kill()
    os.remove(img)


ok = True
try:
    # The bootloader waits for a resolution choice: Enter, once its menu shows.
    if not wait_for(BOOT_MENU, 0, 240):
        print("FAIL boot: no boot menu")
        sys.exit(1)
    time.sleep(1)
    send("\r")
    if not wait_for(rb"redox login:", 0, 240):
        print("FAIL boot: no login prompt")
        sys.exit(1)
    time.sleep(15)  # let the boot finish
    for r in range(1, rounds + 1):
        mark = len(text())
        send("\r")
        wait_for(rb"login: *$", mark, 20)
        mark = len(text())
        send("root\r")
        wait_for(rb"assword", mark, 20)
        send("password\r")
        if not wait_for(rb"# *$", mark, 30):
            print(f"round {r}: no shell prompt after login")
            ok = False
            break
        time.sleep(2)
        mark = len(text())
        send("exit\r")
        t0 = time.time()
        if wait_for(rb"redox login:", mark, 40):
            print(f"round {r}: new login prompt after {time.time() - t0:.1f} s")
        else:
            print(f"round {r}: NO new login prompt within 40 s")
            ok = False
            break
    print("PASS" if ok else "FAIL")
finally:
    stop()
sys.exit(0 if ok else 1)
