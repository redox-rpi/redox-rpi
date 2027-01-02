#!/usr/bin/env python3
"""#1252: card without data partition; growfs grows the root. grow.py normal <GiB> | cut <GiB> <name> <spec>...
spec: part:<s> or fs:<s> = SIGKILL of QEMU <s> seconds after that growfs line."""
import hashlib, os, pty, re, shutil, stat, subprocess, sys, time
H = os.path.expanduser("~"); C = H + "/redox-rpi-rel"; G = H + "/rpi-project/release/grow"
mode, gib, rest = sys.argv[1], int(sys.argv[2]), sys.argv[3:]
name = mode if mode == "normal" else rest[0]
W = f"{G}/{name}"; shutil.rmtree(W, ignore_errors=True); os.makedirs(W + "/f")
def sh(c): return subprocess.run(c, shell=True, check=True, capture_output=True, text=True).stdout
def out(*a): print(time.strftime("%H:%M:%S"), *a, flush=True)
def part(img, n, to):
    s, c = sh(f"partx -g -o START,SECTORS -n {n} {img}").split()
    sh(f"dd if={img} of={to} bs=4M iflag=skip_bytes,count_bytes skip=$(({s}*512)) count=$(({c}*512)) conv=sparse status=none")
part(G + "/card.img", 1, W + "/p1"); sh(f"mcopy -s -n -i {W}/p1 ::/ {W}/f/")
card = W + "/run.img"
def fresh(): sh(f"cp {G}/card.img {card}; chmod u+w {card}; truncate -s {gib}G {card}")
class Q:
    def __init__(s, net=False):
        a = ["qemu-system-aarch64", "-M", "raspi3b", "-smp", "4", "-m", "1024", "-kernel", W + "/f/kernel8.img", "-initrd", W + "/f/initramfs",
             "-dtb", C + "/images/qemu-3bp.dtb", "-append", open(W + "/f/cmdline.txt").read().strip(), "-drive", f"file={card},if=sd,format=raw",
             "-display", "none", "-monitor", "none", "-usb", "-device", "usb-kbd", "-serial", "stdio"]
        if net: a += ["-netdev", "user,id=n", "-device", "usb-net,netdev=n"]
        s.t = ""; s.pos = 0; s.start = time.time(); s.log = open(W + "/serial.log", "a")
        s.p = subprocess.Popen(a, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT); os.set_blocking(s.p.stdout.fileno(), False)
    def pump(s):
        d = s.p.stdout.read()
        if d:
            d = re.sub(r"\x1b\[[0-9;?]*[a-zA-Z]|\x1b\][^\a]*\a|\r", "", d.decode(errors="replace")); s.t += d; s.log.write(d); s.log.flush()
    def wait(s, rx, timeout=300):
        end = time.time() + timeout
        while time.time() < end:
            s.pump(); m = re.compile(rx).search(s.t, s.pos)
            if m: s.pos = m.end(); return m
            if s.p.poll() is not None: raise SystemExit(f"qemu ended waiting for {rx}")
            time.sleep(0.02)
        raise SystemExit(f"TIMEOUT {rx}: ...{s.t[-600:]}")
    def send(s, x): s.p.stdin.write((x + "\r").encode()); s.p.stdin.flush()
    def login(s):
        s.wait("redox login:"); time.sleep(3); s.send("root"); s.wait("assword"); time.sleep(2); s.send("password"); s.wait("root:")
    def run(s, c, timeout=600):
        i = s.pos; s.send(c + "; echo DONE-$((40 + 2))"); s.wait("DONE-42", timeout); return s.t[i:s.pos]
    def kill(s): s.p.kill(); s.p.wait(); s.log.write("\n### killed\n")
def scan(p2):
    m = p2 + ".d"; os.makedirs(m, exist_ok=True); f = subprocess.Popen([C + "/upstream/redox/build/fstools/bin/redoxfs", p2, m], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    for _ in range(40):
        if os.path.exists(m + "/etc/passwd"): break
        time.sleep(0.5)
    r = {}
    for d, ds, fs in os.walk(m):
        for n in fs:
            p = os.path.join(d, n); st = os.lstat(p)
            if stat.S_ISREG(st.st_mode): r[os.path.relpath(p, m)] = hashlib.sha256(open(p, "rb").read()).hexdigest()
    sh(f"fusermount -u {m}"); f.wait(20); return r
bad = lambda t: len(re.findall(r"(?i)panicked|kernel panic|UNHANDLED|EXCEPTION RAISED", t))
if mode == "normal":
    fresh(); q = Q(net=True); t0 = time.time()
    q.wait("growfs: partition 2.*"); out("partition line", round(time.time() - t0, 1)); q.wait("growfs: RedoxFS on.*"); a = time.time(); out("fs line", round(a - t0, 1))
    q.wait("redoxfs-resize: resized|login:"); out("resize took", round(time.time() - a, 1), "s")
    q.login(); time.sleep(40); out(q.run("df -h; free; ls /scheme; ls /usr/lib/init.d/60_data.service"))
    out(q.run("pkg --yes install rpi-desktop rpi-games netsurf &> /tmp/i.txt; echo INSTALL $?; tail -2 /tmp/i.txt; grep -i error /tmp/i.txt; ls /usr/bin/netsurf-fb /usr/bin/Ri_li /usr/bin/sopwith; df -h /; volume 40; tz; ls /etc/audio-volume /var/lib", 1500))
    q.send("reboot"); i = q.pos; b = time.time(); q.login(); out("second boot to login", round(time.time() - b, 1), "growfs lines:", re.findall("growfs.*", q.t[i:]))
    out(q.run("df -h /; ls /usr/bin/netsurf-fb; cat /etc/audio-volume; free")); out("bad lines", bad(q.t)); q.kill()
else:
    part(card if False else G + "/card.img", 2, W + "/orig"); orig = scan(W + "/orig")
    for spec in rest[1:]:
        kind, delay = spec.split(":"); fresh(); q = Q()
        q.wait({"part": "growfs: partition 2", "fs": "growfs: RedoxFS on"}[kind]); time.sleep(float(delay)); done = "resized" in q.t or "login:" in q.t; q.kill()
        sz = sh(f"partx -g -o SECTORS -n 2 {card}").strip()
        q = Q(); i = 0; q.login(); g = re.findall("growfs: (?:partition|RedoxFS).*", q.t); df = re.findall(r"\n/ .*", q.run("df -h /")); time.sleep(5); b = bad(q.t); q.kill()
        part(card, 2, W + "/p2"); now = scan(W + "/p2"); diff = [k for k in orig if now.get(k) != orig[k]]
        out(spec, "already done" if done else "", "p2 sectors after cut", sz, "| next boot:", g, df, "bad", b, "| files", len(now), "changed:", diff[:8]); os.remove(W + "/p2")
out("GROW-END"); os.remove(card)
