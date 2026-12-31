import subprocess, sys, time, os, select
# tsq.py <out> -- cmd...: run cmd, stamp each output line with seconds since start
out = open(sys.argv[1], "w")
cmd = sys.argv[3:]
t0 = time.monotonic()
p = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, start_new_session=True)
buf = b""
deadline = t0 + 240
while time.monotonic() < deadline:
    r, _, _ = select.select([p.stdout], [], [], 1)
    if r:
        d = os.read(p.stdout.fileno(), 4096)
        if not d: break
        buf += d
        while b"\n" in buf:
            l, buf = buf.split(b"\n", 1)
            out.write(f"{time.monotonic()-t0:8.3f}  {l.decode(errors='replace').rstrip()}\n"); out.flush()
            if b"redox login:" in l:
                deadline = min(deadline, time.monotonic() + 3)
    if p.poll() is not None: break
import signal
try:
    os.killpg(p.pid, signal.SIGTERM)
except ProcessLookupError:
    pass
time.sleep(2)
try:
    os.killpg(p.pid, signal.SIGKILL)
except ProcessLookupError:
    pass
