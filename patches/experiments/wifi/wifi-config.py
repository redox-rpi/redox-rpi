#!/usr/bin/env python3
"""Write a Wi-Fi settings file to a running Pi, without showing the network
name or passphrase.

Usage:
    patches/experiments/wifi/wifi-config.py [--apply] <host> <port> <file>
    patches/experiments/wifi/wifi-config.py [--apply] --serial <tty> <serial log> <file>

<file> is in the format of /etc/net/wifi (`ssid=…`, `psk=…`, one per line)
and stays on the build host, outside the repository (for the Pi tests:
~/.config/redox-rpi/wifi on homenodellm, which the user creates). The
script prints only byte counts, never the values.

Over devshd (<host> <port>) it sends the file as `ssid_hex=` and `psk_hex=`
lines to `cat` on its standard input, so no shell quoting can change it and
no value lands in the shell history; the terminal echoes what it is sent,
and that output is read and thrown away. The file is then made mode 600.

Over the serial console (--serial) a root shell must be at its prompt. The
script runs `net-setup wifi hidden` on the Pi (#1311), which reads both
values with the echo switched off, writes them with `wifi = "on"` into
/etc/net/config.toml and makes the Wi-Fi driver and dhcpd read them, so the
Pi joins without a reboot. The script sends each value only after its
prompt has appeared in the serial log: the logger keeps reading the
console, this script only writes to the tty and reads the log file. Without
the prompt it sends nothing. At the end it checks that neither value
reached the log. Images before v0.11.0 have no such option: use the script
of their version.

With --apply over devshd it then runs `net-setup apply` on the Pi, which
makes the Wi-Fi driver and dhcpd read the settings again. The output of
net-setup (it names the network) goes to a file on the Pi that is removed
again; only one line comes back. Over the serial console --apply changes
nothing. Both ways the script ends with `net-setup apply: applied` (Wi-Fi
driver and dhcpd), `partly` (one of them is not running, e.g. no Wi-Fi
driver in QEMU) or `failed`.
"""

import os
import re
import socket
import sys
import time

sys.path.insert(0, os.path.join(os.path.dirname(__file__), "../../../scripts"))

TARGET = "/etc/net/wifi"
SET_TARGET = "/etc/net/config.toml"
SSID_PROMPT = b"net-setup: network name (not shown): "
PSK_PROMPT = b"net-setup: passphrase (not shown, empty for an open network): "
TAKEN = re.compile(rb"net-setup: network name (\d+) bytes, passphrase (\d+) bytes")
# net-setup prints the new state after `Now:`; without the Wi-Fi driver and
# dhcpd there is none, only the two lines that say so.
DONE = re.compile(rb"(?:^|[\r\n])Now:|is not running.*is not running", re.S)
# The driver's state after it, first word only: `joined`, `joining`, `off`, …
WIFI_STATE = re.compile(rb"[\r\n]  Wi-Fi  (\w+)")
# net-setup waits up to 45 s for the join.
JOIN_WAIT = 60
WAIT = 20
APPLY_CMD = (
    "net-setup apply > /tmp/wifi-apply.out ^> /tmp/wifi-apply.out; "
    'if matches "$(cat /tmp/wifi-apply.out)" "is not running"; echo APPLY partly; '
    'else if matches "$(cat /tmp/wifi-apply.out)" " applied"; echo APPLY applied; '
    "else; echo APPLY failed; end; rm -f /tmp/wifi-apply.out"
)
# At a line start; devsh puts a NUL in front of each line. The echo of the
# command line has the words after "echo ", so it never matches.
# The Pi's console ends this line with "\r\r\n" (Test 968), so any number
# of carriage returns may come before the line end.
APPLY_RESULT = re.compile(rb"(?:^|[\n\x00])APPLY (applied|partly|failed)\r*$", re.M)


# Key names taken for the network name and the passphrase, compared in
# lower case with `-` read as `_`.
KEY_NAMES = {
    "ssid": ("ssid", "wifi_ssid", "wlan_ssid", "network", "network_name", "name"),
    "psk": ("psk", "wifi_psk", "wlan_psk", "password", "wifi_password", "wlan_password",
            "passphrase", "wpa_passphrase", "wifi_passphrase", "pass", "key", "wpa_psk"),
}


def read_settings(text):
    """The values as bytes; raises ValueError for a bad file.

    Accepts `ssid=...` and `psk=...` lines as in /etc/net/wifi, and also what
    a hand-written file often has: upper-case keys, spaces around `=`, an
    indented line, a value in double or single quotes (as in a
    wpa_supplicant `network={...}` block), a byte order mark, CRLF line ends
    and `#` comment lines, an `export ` in front (a shell file), and other
    common key names (KEY_NAMES). Errors name line counts only, never file
    text.
    """
    values = {}
    lines = text.lstrip("\ufeff").splitlines()
    for line in lines:
        line = line.strip()
        if not line or line.startswith("#") or "=" not in line:
            continue
        key, value = line.split("=", 1)
        key = key.strip().lower().replace("-", "_")
        if key.startswith("export "):
            key = key[len("export "):].strip()
        key = next((k for k, names in KEY_NAMES.items() if key in names), None)
        if key is None:
            continue
        value = value.strip()
        if len(value) >= 2 and value[0] == value[-1] and value[0] in "\"'":
            value = value[1:-1]
        values[key] = value.encode()
    if "ssid" not in values:
        with_eq = sum(1 for line in lines if "=" in line)
        raise ValueError(
            f"no ssid= line ({len(lines)} lines, {with_eq} with '='; "
            "expected ssid=<network name> and psk=<passphrase>; also taken: "
            + ", ".join(KEY_NAMES["ssid"][1:] + KEY_NAMES["psk"][1:]) + ")")
    if not 1 <= len(values["ssid"]) <= 32:
        raise ValueError(f"network name of {len(values['ssid'])} bytes, needs 1 to 32")
    if "psk" in values and not 8 <= len(values["psk"]) <= 63:
        raise ValueError(f"passphrase of {len(values['psk'])} characters, needs 8 to 63")
    if any(b in v for v in values.values() for b in b"\r\n"):
        raise ValueError("line break inside a value")
    return values


def over_devsh(host, port, values, apply=False):
    from devsh import SHELL_PROMPT, STEP_TIMEOUT, read_until  # noqa: E402

    lines = {k: v.hex() for k, v in values.items()}
    sock = socket.create_connection((host, port), timeout=10)
    read_until(sock, re.compile(rb"login: $"), STEP_TIMEOUT)
    sock.sendall(b"root\r")
    read_until(sock, re.compile(rb"password: $"), STEP_TIMEOUT)
    sock.sendall(b"password\r")
    read_until(sock, SHELL_PROMPT, STEP_TIMEOUT)
    # The values go to `cat` on its standard input, not on a command line:
    # the shell keeps command lines in its history and shows them again as
    # suggestions in later sessions, whose output may end up in a report.
    sock.sendall(f"cat > {TARGET}\r".encode())
    time.sleep(1)
    for key, value in lines.items():
        sock.sendall(f"{key}_hex={value}\r".encode())
        time.sleep(0.2)
    sock.sendall(b"\x04")
    read_until(sock, SHELL_PROMPT, STEP_TIMEOUT)
    sock.sendall(f"chmod 600 {TARGET}\r".encode())
    read_until(sock, SHELL_PROMPT, STEP_TIMEOUT)
    sock.sendall(f"wc -c {TARGET}\r".encode())
    out = read_until(sock, SHELL_PROMPT, STEP_TIMEOUT)
    applied = None
    if apply:
        sock.sendall(APPLY_CMD.encode() + b"\r")
        # devsh output comes as text, the serial log as bytes
        found = re.search(APPLY_RESULT.pattern.decode(), read_until(sock, SHELL_PROMPT, 60), re.M)
        applied = found.group(1) if found else "no answer"
    sock.sendall(b"exit\r")
    sock.close()
    written = re.search(rf"(\d+)\s+{re.escape(TARGET)}", out)
    expected = sum(len(f"{k}_hex={v}\n") for k, v in lines.items())
    names = ", ".join(f"{k} {len(v)} bytes" for k, v in values.items())
    print(f"{TARGET}: {names}; {written.group(1) if written else '?'} of {expected} bytes written")
    ok = bool(written) and int(written.group(1)) == expected
    return report_apply(applied, ok)


def report_apply(applied, ok):
    """Prints the --apply result; the exit status for main()."""
    if applied is not None:
        print(f"net-setup apply: {applied}")
        ok = ok and applied in ("applied", "partly")
    return 0 if ok else 1


class Log:
    """Reads what the logger appends to the serial log after `start`."""

    def __init__(self, path):
        self.path = path
        self.start = os.path.getsize(path)

    def since(self):
        with open(self.path, "rb") as f:
            f.seek(self.start)
            return f.read()

    def wait_for(self, pattern, timeout=WAIT):
        end = time.time() + timeout
        while time.time() < end:
            text = self.since()
            found = pattern.search(text) if hasattr(pattern, "search") else (pattern in text)
            if found:
                return text, found
            time.sleep(0.2)
        return self.since(), None


def send(fd, data):
    # Slowly: the Pi's serial input has lost characters in fast bursts.
    for i in range(0, len(data), 8):
        os.write(fd, data[i:i + 8])
        time.sleep(0.02)


def over_serial(tty, log_path, values):
    log = Log(log_path)
    fd = os.open(tty, os.O_WRONLY | os.O_NOCTTY)
    try:
        send(fd, b"net-setup wifi hidden\r")
        _, found = log.wait_for(SSID_PROMPT)
        if not found:
            print("net-setup did not ask for the network name; nothing sent (an image before v0.11.0?)")
            return 1
        send(fd, values["ssid"] + b"\r")
        _, found = log.wait_for(PSK_PROMPT)
        if not found:
            print("net-setup did not ask for the passphrase; passphrase not sent")
            send(fd, b"\x03")
            return 1
        send(fd, values.get("psk", b"") + b"\r")
        text, found = log.wait_for(TAKEN)
        applied = "failed"
        if found:
            text, done = log.wait_for(DONE, JOIN_WAIT)
            if done:
                applied = "partly" if b"is not running" in text else "applied"
                text, state = log.wait_for(WIFI_STATE, 2)
                print(f"Wi-Fi: {state.group(1).decode() if state else 'unknown'}")
    finally:
        os.close(fd)
    leaked = any(v in text for v in values.values())
    sizes = (len(values["ssid"]), len(values.get("psk", b"")))
    if not found:
        print(f"{SET_TARGET}: no confirmation from net-setup; values in the log: {'YES' if leaked else 'no'}")
        return 1
    got = (int(found.group(1)), int(found.group(2)))
    print(
        f"{SET_TARGET}: network name {got[0]} of {sizes[0]} bytes, passphrase {got[1]} of {sizes[1]} bytes; "
        f"values in the log: {'YES' if leaked else 'no'}"
    )
    return report_apply(applied, got == sizes and not leaked)


def main():
    args = sys.argv[1:]
    apply = "--apply" in args
    args = [a for a in args if a != "--apply"]
    if len(args) == 4 and args[0] == "--serial":
        _, tty, log_path, path = args
    elif len(args) == 3:
        host, port, path = args
    else:
        print(__doc__.strip().split("\n\n")[1], file=sys.stderr)
        return 2
    with open(path) as f:
        values = read_settings(f.read())
    if args[0] == "--serial":
        return over_serial(tty, log_path, values)
    return over_devsh(host, int(port), values, apply)


if __name__ == "__main__":
    sys.exit(main())
