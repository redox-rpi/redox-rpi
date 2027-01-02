#!/usr/bin/env python3
"""Record of the nightly TinyCC VC4 track (#410, format in #411).

  scripts/tcc-track-record.py --host <dir>/host.json [--pi <dir>/pi.json]
                              --build <id> --out <file>

Appends one JSON line to --out (scripts/update-stable.sh appends it to
tcc.jsonl in redox-rpi/pi-tests, as network.jsonl):

  {"date", "build", "source": "nightly", "kind": "tcc-night", "tinycc",
   "fat_boot", "gcc", "resim_pass", "pi_pass", "size_g", "size_t",
   "fl_g_s", "fl_t_s", "pi_back", "host_error"}

pi_back is false when the Pi part could not bring the Pi back to Redox
(scripts/update-stable.sh then opens or updates an issue for the Pi test
agent); null without a Pi run. Without host.json (the host part failed in
its setup) the record has resim_pass false and null sizes, and host_error
holds the short reason (--host-error, e.g. "no vc4emul at ...", #1335);
host_error is null when host.json was written.

--host is scripts/tcc-track.sh's host.json. --pi is the Pi part's result
(scripts/tcc-track-pi.py): {"pi_pass": bool,
"fl_g_s": float, "fl_t_s": float, ...}; without it, or when it is missing
or unreadable, pi_pass, fl_g_s and fl_t_s are null (no Pi run that night).
"""

import argparse
import datetime
import json
import sys


def load(path):
    if not path:
        return None
    try:
        with open(path) as f:
            return json.load(f)
    except FileNotFoundError:
        # Expected when the host (or Pi) part failed in its setup and wrote no
        # JSON; the caller passes --host-error so the record still says why.
        # Not an error to report here (it printed a bare "No such file" line
        # on every failed night, #1335).
        return None
    except (OSError, ValueError) as e:
        print(f"{path}: {e}", file=sys.stderr)
        return None


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--host", required=True)
    ap.add_argument("--pi")
    ap.add_argument("--build", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--host-error",
                    help="short reason the host part failed in its setup, "
                         "recorded as host_error when there is no host.json")
    args = ap.parse_args()
    # No host.json: the host part failed before its checks (setup); the
    # night still gets a record, with resim_pass false and the reason in
    # host_error when --host-error was given.
    host_raw = load(args.host)
    host = host_raw or {"resim_pass": False}
    pi = load(args.pi) or {}
    rec = {"date": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%d"),
           "build": args.build, "source": "nightly", "kind": "tcc-night",
           "tinycc": host.get("tinycc"), "fat_boot": host.get("fat_boot"), "gcc": host.get("gcc"),
           "resim_pass": bool(host.get("resim_pass")),
           "pi_pass": pi.get("pi_pass") if isinstance(pi.get("pi_pass"), bool) else None,
           "size_g": host.get("size_g"), "size_t": host.get("size_t"),
           "fl_g_s": pi.get("fl_g_s"), "fl_t_s": pi.get("fl_t_s"),
           "pi_back": pi.get("pi_back") if isinstance(pi.get("pi_back"), bool) else None,
           "host_error": (args.host_error or None) if host_raw is None else None}
    line = json.dumps(rec)
    with open(args.out, "a") as f:
        f.write(line + "\n")
    print(line)
    return 0


if __name__ == "__main__":
    sys.exit(main())
