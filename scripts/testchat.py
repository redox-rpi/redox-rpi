#!/usr/bin/env python3
"""Test chat for person tests (#1373): the Pi Tests agent sends test steps and
reads the person's answers, each answer stamped on the Pi and on the host.

The daemon listens on a LAN TCP port; the Pi app (tools/testchat) dials in and
shows the steps, and the person answers. The agent drives the daemon through a
local control socket with the send / wait / history subcommands.

    scripts/testchat.py serve   [--port P] [--control PATH] [--log FILE]
    scripts/testchat.py send    [--control PATH] TEXT
    scripts/testchat.py wait    [--control PATH] [--timeout S]
    scripts/testchat.py history [--control PATH]

LAN only and unencrypted, the same stance as devshd: for the lab network during
a person test, never on an open network. Only the chat itself is recorded.

Wire protocol to the Pi (tab-separated lines, UTF-8, one record per line):
    Pi  -> host   HELLO\\t<node>
    host -> Pi    MSG\\t<seq>\\t<ts_host>\\t<text>
    Pi  -> host   ANS\\t<ts_pi>\\t<text>
The host adds ts_host when an answer arrives; a step's text is a single line
(tabs and newlines in it are turned into spaces).
"""
import argparse
import json
import os
import socket
import sys
import threading
import time

DEFAULT_PORT = 7070
DEFAULT_CONTROL = "/tmp/testchat.sock"


def clean(text):
    """A step or answer is one line: no tab or newline to break the protocol."""
    return text.replace("\t", " ").replace("\r", " ").replace("\n", " ")


class Daemon:
    def __init__(self, port, log_path):
        self.port = port
        self.log_path = log_path
        self.lock = threading.Lock()
        self.answered = threading.Condition(self.lock)
        self.log = []          # every entry, in order (messages and answers)
        self.messages = []     # the MSG entries, to replay to a new Pi
        self.answers = []      # the ANS entries, consumed by wait
        self.wait_cursor = 0
        self.seq = 0
        self.pi = None         # the current Pi socket, latest wins

    def note(self, *msg):
        print("testchat:", *msg, file=sys.stderr, flush=True)

    def record(self, entry):
        self.log.append(entry)
        if self.log_path:
            try:
                with open(self.log_path, "a") as f:
                    f.write(json.dumps(entry) + "\n")
            except OSError as err:
                self.note(f"cannot write {self.log_path}: {err}")

    # --- the Pi side -----------------------------------------------------
    def serve_lan(self):
        srv = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        srv.bind(("0.0.0.0", self.port))
        self.port = srv.getsockname()[1]  # resolve port 0 to the chosen one
        srv.listen(1)
        self.note(f"listening for the Pi on port {self.port}")
        while True:
            conn, addr = srv.accept()
            threading.Thread(target=self.handle_pi, args=(conn, addr), daemon=True).start()

    def handle_pi(self, conn, addr):
        who = f"{addr[0]}:{addr[1]}"
        with self.lock:
            self.pi = conn
        self.note(f"Pi connected from {who}")
        # Replay the steps sent so far, so a late or reconnecting Pi catches up.
        with self.lock:
            backlog = list(self.messages)
        for entry in backlog:
            self.send_line(conn, f"MSG\t{entry['seq']}\t{entry['ts_host']}\t{entry['text']}")
        buf = b""
        try:
            while True:
                chunk = conn.recv(4096)
                if not chunk:
                    break
                buf += chunk
                while b"\n" in buf:
                    line, buf = buf.split(b"\n", 1)
                    self.from_pi(line.decode("utf-8", "replace").rstrip("\r"), who)
        except OSError:
            pass
        finally:
            with self.lock:
                if self.pi is conn:
                    self.pi = None
            conn.close()
            self.note(f"Pi {who} disconnected")

    def from_pi(self, line, who):
        if not line:
            return
        parts = line.split("\t")
        kind = parts[0]
        if kind == "HELLO":
            node = parts[1] if len(parts) > 1 else "?"
            self.note(f"Pi says hello: {node}")
        elif kind == "ANS" and len(parts) >= 3:
            ts_pi = parts[1]
            text = "\t".join(parts[2:])
            with self.answered:
                entry = {
                    "dir": "pi", "aseq": len(self.answers),
                    "text": text, "ts_pi": self._float(ts_pi), "ts_host": time.time(),
                }
                self.answers.append(entry)
                self.record(entry)
                self.answered.notify_all()
            self.note(f"answer: {text!r} (ts_pi={ts_pi})")
        else:
            self.note(f"line from {who} not understood: {line!r}")

    @staticmethod
    def _float(s):
        try:
            return float(s)
        except ValueError:
            return None

    def send_line(self, conn, line):
        try:
            conn.sendall((line + "\n").encode("utf-8"))
            return True
        except OSError:
            return False

    def send_step(self, text):
        text = clean(text)
        with self.lock:
            self.seq += 1
            entry = {"dir": "host", "seq": self.seq, "text": text, "ts_host": time.time()}
            self.messages.append(entry)
            self.record(entry)
            pi = self.pi
        delivered = False
        if pi is not None:
            delivered = self.send_line(pi, f"MSG\t{entry['seq']}\t{entry['ts_host']}\t{text}")
        self.note(f"step {entry['seq']} {'delivered' if delivered else 'queued (no Pi)'}: {text!r}")
        return {"ok": True, "seq": entry["seq"], "delivered": delivered}

    def wait_answer(self, timeout):
        deadline = None if timeout is None else time.time() + timeout
        with self.answered:
            while self.wait_cursor >= len(self.answers):
                remaining = None if deadline is None else deadline - time.time()
                if remaining is not None and remaining <= 0:
                    return {"ok": False, "timeout": True}
                self.answered.wait(remaining)
            entry = self.answers[self.wait_cursor]
            self.wait_cursor += 1
            return {"ok": True, "answer": entry}

    # --- the CLI side (local control socket) -----------------------------
    def serve_control(self, control_path):
        try:
            os.unlink(control_path)
        except FileNotFoundError:
            pass
        srv = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        srv.bind(control_path)
        srv.listen(8)
        self.note(f"control socket at {control_path}")
        while True:
            conn, _ = srv.accept()
            threading.Thread(target=self.handle_control, args=(conn,), daemon=True).start()

    def handle_control(self, conn):
        try:
            buf = b""
            while b"\n" not in buf:
                chunk = conn.recv(4096)
                if not chunk:
                    return
                buf += chunk
            req = json.loads(buf.split(b"\n", 1)[0].decode("utf-8"))
            cmd = req.get("cmd")
            if cmd == "send":
                reply = self.send_step(req.get("text", ""))
            elif cmd == "wait":
                reply = self.wait_answer(req.get("timeout"))
            elif cmd == "history":
                with self.lock:
                    reply = {"ok": True, "log": list(self.log)}
            else:
                reply = {"ok": False, "error": f"unknown command {cmd!r}"}
            conn.sendall((json.dumps(reply) + "\n").encode("utf-8"))
        except (OSError, ValueError) as err:
            try:
                conn.sendall((json.dumps({"ok": False, "error": str(err)}) + "\n").encode("utf-8"))
            except OSError:
                pass
        finally:
            conn.close()


def control_call(control_path, request):
    sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    try:
        sock.connect(control_path)
    except OSError as err:
        sys.exit(f"testchat: no daemon at {control_path} ({err}); start it with `testchat.py serve`")
    sock.sendall((json.dumps(request) + "\n").encode("utf-8"))
    buf = b""
    while b"\n" not in buf:
        chunk = sock.recv(4096)
        if not chunk:
            break
        buf += chunk
    sock.close()
    if not buf:
        sys.exit("testchat: the daemon closed the connection without a reply")
    return json.loads(buf.split(b"\n", 1)[0].decode("utf-8"))


def cmd_serve(args):
    daemon = Daemon(args.port, args.log)
    threading.Thread(target=daemon.serve_control, args=(args.control,), daemon=True).start()
    try:
        daemon.serve_lan()
    except KeyboardInterrupt:
        pass


def cmd_send(args):
    reply = control_call(args.control, {"cmd": "send", "text": args.text})
    if not reply.get("ok"):
        sys.exit(f"testchat: {reply.get('error', 'send failed')}")
    if not reply.get("delivered"):
        print(f"queued (no Pi connected yet), step {reply['seq']}", file=sys.stderr)


def cmd_wait(args):
    reply = control_call(args.control, {"cmd": "wait", "timeout": args.timeout})
    if reply.get("timeout"):
        sys.exit(2)
    if not reply.get("ok"):
        sys.exit(f"testchat: {reply.get('error', 'wait failed')}")
    print(json.dumps(reply["answer"]))


def cmd_history(args):
    reply = control_call(args.control, {"cmd": "history"})
    if not reply.get("ok"):
        sys.exit(f"testchat: {reply.get('error', 'history failed')}")
    for entry in reply["log"]:
        print(json.dumps(entry))


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--control", default=DEFAULT_CONTROL, help="control socket path")
    sub = ap.add_subparsers(dest="cmd", required=True)

    s = sub.add_parser("serve", help="run the daemon")
    s.add_argument("--port", type=int, default=DEFAULT_PORT)
    s.add_argument("--log", help="append the chat to this file, as JSON lines")
    s.set_defaults(func=cmd_serve)

    s = sub.add_parser("send", help="send a step to the Pi")
    s.add_argument("text")
    s.set_defaults(func=cmd_send)

    s = sub.add_parser("wait", help="wait for the next answer, print it as JSON")
    s.add_argument("--timeout", type=float, default=None)
    s.set_defaults(func=cmd_wait)

    s = sub.add_parser("history", help="print the whole exchange as JSON lines")
    s.set_defaults(func=cmd_history)

    args = ap.parse_args()
    args.func(args)


if __name__ == "__main__":
    main()
