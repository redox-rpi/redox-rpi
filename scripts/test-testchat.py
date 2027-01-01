#!/usr/bin/env python3
"""Host test for scripts/testchat.py (#1373).

    scripts/test-testchat.py

Runs the daemon, stands in for the Pi with a plain TCP socket, and drives the
send / wait / history CLI: a step sent before the Pi connects is replayed on
connect, a live step is delivered, an answer comes back with a Pi and a host
timestamp, wait times out with exit 2 when there is no answer, answers are
consumed in order, and the log file holds the whole exchange. No network
beyond localhost.
"""
import json
import os
import socket
import subprocess
import sys
import tempfile
import threading
import time

HERE = os.path.dirname(os.path.abspath(__file__))
SCRIPT = os.path.join(HERE, "testchat.py")
fails = 0


def check(cond, msg):
    global fails
    print(("PASS " if cond else "FAIL ") + msg)
    if not cond:
        fails += 1


def free_port():
    s = socket.socket()
    s.bind(("127.0.0.1", 0))
    port = s.getsockname()[1]
    s.close()
    return port


def main():
    tmp = tempfile.mkdtemp()
    control = os.path.join(tmp, "control.sock")
    log = os.path.join(tmp, "chat.jsonl")
    port = free_port()
    daemon = subprocess.Popen(
        [sys.executable, SCRIPT, "--control", control, "serve",
         "--port", str(port), "--log", log],
        stderr=subprocess.PIPE, text=True)
    threading.Thread(target=lambda: [None for _ in daemon.stderr], daemon=True).start()

    def cli(*args):
        return subprocess.run([sys.executable, SCRIPT, "--control", control, *args],
                              capture_output=True, text=True)

    try:
        for _ in range(50):
            if os.path.exists(control):
                break
            time.sleep(0.1)

        r = cli("send", "Step 1: press any key")
        check(r.returncode == 0 and "queued" in r.stderr, "send before the Pi connects is queued")

        pi = socket.create_connection(("127.0.0.1", port), timeout=5)
        pi.settimeout(3)
        pi.sendall(b"HELLO\tqemu-raspi3b\n")

        def recv_line(sock):
            buf = b""
            while b"\n" not in buf:
                buf += sock.recv(4096)
            return buf.split(b"\n", 1)[0].decode()

        line = recv_line(pi)
        check(line.startswith("MSG\t1\t") and line.endswith("Step 1: press any key"),
              "the queued step is replayed on connect")

        r = cli("send", "Step 2: LED on? Ja/Nein")
        line = recv_line(pi)
        check(r.returncode == 0 and line.startswith("MSG\t2\t") and "Step 2" in line,
              "a live step is delivered")

        pi.sendall(("ANS\t%f\tJa\n" % time.time()).encode())
        r = cli("wait", "--timeout", "5")
        ans = json.loads(r.stdout) if r.returncode == 0 else {}
        check(r.returncode == 0 and ans.get("text") == "Ja"
              and ans.get("ts_pi") and ans.get("ts_host"),
              "wait returns the answer with a Pi and a host timestamp")

        r = cli("wait", "--timeout", "1")
        check(r.returncode == 2, "wait with no answer times out with exit 2")

        pi.sendall(("ANS\t%f\tjetzt\n" % time.time()).encode())
        r = cli("wait", "--timeout", "5")
        check(r.returncode == 0 and json.loads(r.stdout)["text"] == "jetzt",
              "answers are consumed in order")

        r = cli("history")
        entries = [json.loads(line) for line in r.stdout.splitlines()]
        check([e["dir"] for e in entries] == ["host", "host", "pi", "pi"],
              "history holds the steps and the answers in order")

        pi.close()
        with open(log) as f:
            check(len([line for line in f if line.strip()]) == 4,
                  "the log file holds the whole exchange")
    finally:
        daemon.terminate()
        try:
            daemon.wait(timeout=5)
        except subprocess.TimeoutExpired:
            daemon.kill()

    if fails:
        print(f"{fails} failed")
        sys.exit(1)
    print("all passed")


if __name__ == "__main__":
    main()
