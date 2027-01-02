#!/usr/bin/env python3
"""Measure the Pi 400 mouse-move video stutter (redox-rpi#1614) without a
person: vidplay on vc4d with the cursor still vs moving, from vc4d's trace
(/var/log/vc4d-trace.csv) and vidplay's own frame stats.

Needs an image built with the experiments vc4d, vc4d-trace, pointer-bench,
video-player and a desktop (orbital, orbital-apps), booted with
DISPLAY_DRIVER=vc4d, on a real Pi: the HVS is real there. QEMU's raspi3b has
a fake HVS with no frames, so this is a Pi-only measurement.

    patches/experiments/vc4d/video-cursor-bench.py --host <pi> [--port 2323]
        [--clip /usr/share/vidplay/sync-720p.mp4] [--seconds 20]
        [--hz 125 250 500 1000] [--screen 1920 1080] [--out <dir>]

What it does, over devsh as the desktop user (Orbital already running):

  still          vidplay --window plays the clip, mouse untouched
  over <hz>      the same, while pointer-bench circles the cursor over the
                 window at <hz> (the player gets the events too)
  beside <hz>    the same, with the cursor circling beside the window (only
                 Orbital/vc4d move the hardware cursor, the player does not
                 get the events) -- the two separate Orbital/vc4d from the
                 player (Graphics, #1614)

pointer-bench injects through inputd at a fixed rate, as a mouse would, so it
drives the Orbital->vc4d cursor-plane path (suspects 1-3). It does NOT wake
xhcid/usbhidd (suspect 4): a real mouse also does that, so treat these numbers
as the Orbital/vc4d part of the stutter.

Per phase, from the trace window (the pointer-bench interval, or the same span
with the mouse still): damage events (a new video frame on the primary plane),
cursor moves, display lists, deferred flips (a primary frame that waited --
#1614 suspect 2), HVS frame gaps and HVS error lines; and derived lists and
cursor moves per video frame. Plus vidplay's own "frames shown, late, skipped,
off the clock". Writes a CSV and a text summary to --out.

All trace and stats go to files on the guest and are read over devsh/nc: a
line on the serial console costs about 9 ms at 115200 baud and would measure
the console, not Orbital (Test 1351). Nothing here writes to the console.
"""

import argparse
import importlib.util
import os
import re
import socket
import threading
import time

ROOT = os.getcwd()
spec = importlib.util.spec_from_file_location("pi_test", os.path.join(ROOT, "scripts", "pi-test.py"))
pi_test = importlib.util.module_from_spec(spec)
spec.loader.exec_module(pi_test)

TRACE = "/var/log/vc4d-trace.csv"
# vidplay: PASS: 600 of 605 frames shown in 20.01 s, 0 late, 0 skipped, off the
# clock by 9.9 ms (at most 14.1 ms), 0 gaps in the sound, paused for 0.0 s
VP_PASS = re.compile(
    r"vidplay: (PASS|FAIL): (\d+) of (\d+) frames shown in ([\d.]+) s, "
    r"(\d+) late, (\d+) skipped, off the clock by ([\d.]+) ms \(at most ([\d.]+) ms\), "
    r"(\d+) gaps")
# vidplay: window 960x580: 30.0 frames a second, 5.9 ms a frame to convert and scale
VP_WINDOW = re.compile(r"window .*?: ([\d.]+) frames a second, ([\d.]+) ms a frame")
# Real HVS errors only: ESFRAME, ESLINE, EUFLOW of any channel and the DMA
# error (as desktop-check.py); EOLN and COBLOW are events, not errors.
HVS_ERROR_BITS = 0x0e0e0e80


def fetch(sh, path, dest, host_ip, magic=b"t_us"):
    """Copies a file from the guest over nc (not the serial console).
    Returns the bytes; nothing reliable follows nc in the same devsh session,
    so a fresh login is made afterwards. Modelled on desktop-check.py."""
    srv = socket.socket()
    srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    srv.bind(("0.0.0.0", 0))
    srv.listen(1)
    srv.settimeout(180)
    port = srv.getsockname()[1]
    data = bytearray()

    def serve():
        try:
            conn, _ = srv.accept()
            with conn:
                conn.settimeout(60)
                while chunk := conn.recv(1 << 16):
                    data.extend(chunk)
        except OSError:
            pass
        finally:
            srv.close()

    t = threading.Thread(target=serve, daemon=True)
    t.start()
    try:
        sh.run(f"nc {host_ip}:{port} < {path}", 240)
    except (RuntimeError, OSError):
        pass
    t.join(220)
    start = data.find(magic)
    data = bytes(data[start:]) if start >= 0 else b""
    with open(dest, "wb") as f:
        f.write(data)
    sh.close()
    sh.login()
    return data


def trace_tail_us(sh):
    """The newest trace timestamp (t_us), one line over devsh. 0 if none."""
    out = sh.run(f"tail -1 {TRACE}", 30)
    for line in reversed(out):
        field = line.split(",", 1)[0].strip()
        if field.isdigit():
            return int(field)
    return 0


def ensure_desktop(sh):
    """Orbital running and logged in. Starts desktop if needed (as
    desktop-check.py does) and accepts the login (user, no password)."""
    ps = sh.run("ps", 60)
    if not any(l.endswith("/usr/bin/orbital") or "orbital orblogin" in l for l in ps):
        sh.run("desktop --yes > /tmp/vcb-desktop.out ^> /tmp/vcb-desktop.err &!; sleep 25", 90)
    # Enter at the login window: default user, no password.
    sh.run("pointer-bench --keys enter; sleep 3; pointer-bench --keys enter; sleep 3", 60)


def run_phase(sh, label, moving, hz, center, fullscreen, args, host_ip):
    """One vidplay run. Returns (label, hz, t0, t1, vp_text)."""
    vp = f"/tmp/vcb-vp-{label}.txt"
    # The window is centred; --fullscreen fills the screen, so every cursor
    # position is over it and a move shows the control bar for 2.5 s
    # (Graphics): fullscreen is measured only "over".
    flag = "--fullscreen" if fullscreen else "--window"
    # vidplay outlasts the measured (pointer-bench) interval so its PASS line
    # covers it; --no-audio makes the system clock pace it (reproducible).
    sh.run(f"vidplay {flag} --no-audio --seconds {args.seconds + 6} {args.clip} "
           f"> {vp} ^> /tmp/vcb-vp-{label}.err &!", 30)
    sh.run("sleep 3", 10)  # the window opens and decoding settles
    t0 = trace_tail_us(sh)
    if moving:
        cx, cy = center
        sh.run(f"pointer-bench {args.seconds} --hz {hz} --screen {args.screen[0]} {args.screen[1]} "
               f"--center {cx} {cy} --radius {args.radius} > /tmp/vcb-pb-{label}.out "
               f"^> /tmp/vcb-pb-{label}.err", args.seconds + 60)
    else:
        sh.run(f"sleep {args.seconds}", args.seconds + 30)
    t1 = trace_tail_us(sh)
    sh.run("sleep 6", 20)  # vidplay reaches --seconds, prints PASS, flushes
    vp_text = "\n".join(sh.run(f"cat {vp}", 30))
    return (label, hz, t0, t1, vp_text)


def parse_vp(text):
    m = VP_PASS.search(text)
    w = VP_WINDOW.search(text)
    d = {}
    if m:
        d.update(verdict=m.group(1), shown=int(m.group(2)), total=int(m.group(3)),
                 secs=float(m.group(4)), late=int(m.group(5)), skipped=int(m.group(6)),
                 off_ms=float(m.group(7)), off_max_ms=float(m.group(8)), sound_gaps=int(m.group(9)))
    if w:
        d.update(fps=float(w.group(1)), convert_ms=float(w.group(2)))
    return d


def analyze(rows, t0, t1):
    """Counts and rates in [t0, t1] (trace microseconds)."""
    window = [r for r in rows if t0 <= int(r[0]) <= t1]
    secs = max((t1 - t0) / 1e6, 1e-6)
    kinds = ("damage", "cursor", "list", "defer", "copy", "frame")
    n = {k: 0 for k in kinds}
    gaps, copy_us, errors = [], 0, 0
    for r in window:
        ev = r[1]
        if ev in n:
            n[ev] += 1
        if ev == "frame":
            gaps.append(int(r[10]))
        elif ev == "copy":
            copy_us += int(r[10])
        elif ev == "errors" and int(r[5], 16) & HVS_ERROR_BITS:
            errors += 1
    per = lambda c: c / secs
    damage = n["damage"] or 1  # avoid /0 for the per-video-frame ratios
    res = dict(secs=round(secs, 1), lines=len(window),
               damage_s=round(per(n["damage"]), 1), cursor_s=round(per(n["cursor"]), 1),
               list_s=round(per(n["list"]), 1), defer_s=round(per(n["defer"]), 1),
               copy_s=round(per(n["copy"]), 1), copy_ms=copy_us // 1000,
               frame_s=round(per(n["frame"]), 1), hvs_errors=errors,
               lists_per_frame=round(n["list"] / damage, 2),
               cursor_per_frame=round(n["cursor"] / damage, 2),
               defer_per_frame=round(n["defer"] / damage, 2))
    if gaps:
        gaps.sort()
        res["gap_med_us"] = gaps[len(gaps) // 2]
        res["gap_max_us"] = gaps[-1]
    return res


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--host", required=True)
    ap.add_argument("--port", type=int, default=2323)
    ap.add_argument("--clip", default="/usr/share/vidplay/sync-720p.mp4")
    ap.add_argument("--seconds", type=int, default=20)
    ap.add_argument("--hz", type=int, nargs="+", default=[500],
                    help="mouse report rates to sweep (default 500; real mice 125-1000)")
    ap.add_argument("--screen", type=int, nargs=2, default=[1920, 1080])
    ap.add_argument("--radius", type=int, default=90,
                    help="cursor circle radius in px (small enough to stay over/off the window)")
    ap.add_argument("--no-fullscreen", action="store_true",
                    help="only the windowed phases (skip fullscreen-over)")
    ap.add_argument("--out", default="build/vc4d-video-cursor/" + time.strftime("%Y%m%dT%H%M%S", time.gmtime()))
    args = ap.parse_args()
    os.makedirs(args.out, exist_ok=True)

    sw, sh_ = args.screen
    over = (sw // 2, sh_ // 2)                       # window is centred
    beside = (max(args.radius + 20, sw // 8), sh_ // 2)  # left of the window

    sh = pi_test.Shell(args.host, args.port)
    host_ip = pi_test.local_ip(sh)
    phases = []
    try:
        ensure_desktop(sh)
        # Windowed: a still baseline, then the cursor over and beside the
        # window at each rate.
        phases.append(run_phase(sh, "window-still", False, 0, over, False, args, host_ip))
        for hz in args.hz:
            phases.append(run_phase(sh, f"window-over-{hz}hz", True, hz, over, False, args, host_ip))
            phases.append(run_phase(sh, f"window-beside-{hz}hz", True, hz, beside, False, args, host_ip))
        # Fullscreen: a still baseline and the cursor over the video (beside is
        # not possible fullscreen). Skip with --no-fullscreen.
        if not args.no_fullscreen:
            phases.append(run_phase(sh, "fullscreen-still", False, 0, over, True, args, host_ip))
            for hz in args.hz:
                phases.append(run_phase(sh, f"fullscreen-over-{hz}hz", True, hz, over, True, args, host_ip))
        data = fetch(sh, TRACE, os.path.join(args.out, "vc4d-trace.csv"), host_ip)
    finally:
        sh.close()

    rows = [l.split(",") for l in data.decode("utf-8", "replace").splitlines()[1:] if l.count(",") == 10]
    report(args, phases, rows)


def report(args, phases, rows):
    cols = ["damage_s", "cursor_s", "list_s", "defer_s", "frame_s", "gap_med_us", "gap_max_us",
            "copy_ms", "hvs_errors", "lists_per_frame", "cursor_per_frame", "defer_per_frame"]
    vp_cols = ["shown", "total", "late", "skipped", "off_ms", "off_max_ms", "fps"]
    lines = ["# redox-rpi#1614 Pi 400 video + cursor measurement",
             f"# clip {args.clip}, {args.seconds}s per phase, screen {args.screen[0]}x{args.screen[1]}",
             "phase," + ",".join(cols) + "," + ",".join("vp_" + c for c in vp_cols)]
    print("\n".join(lines))
    for label, hz, t0, t1, vp_text in phases:
        tr = analyze(rows, t0, t1) if t1 > t0 else {}
        vp = parse_vp(vp_text)
        row = [label] + [str(tr.get(c, "")) for c in cols] + [str(vp.get(c, "")) for c in vp_cols]
        print(",".join(row))
        lines.append(",".join(row))
    summary = os.path.join(args.out, "summary.csv")
    with open(summary, "w") as f:
        f.write("\n".join(lines) + "\n")
    print(f"\nTrace and summary in {args.out}")
    # A reminder of what to look for, for the #1614 write-up.
    print("Expect, mouse moving vs still: cursor_s and list_s rise (one list "
          "per cursor move -> lists_per_frame up), defer_s and gap_max_us rise, "
          "and vp_late/vp_skipped rise -- most over the window.")


if __name__ == "__main__":
    import sys
    sys.exit(main())
