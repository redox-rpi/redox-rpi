import re, sys, glob
marks = [
    ("kernel: 4 CPUs online", r"CPU activation complete"),
    ("init: switchroot initfs", r"init: switchroot to /scheme/initfs"),
    ("sdhostd: controller", r"bcm2835-sdhostd: controller"),
    ("sdhostd: serving disk.mmc", r"serving /scheme/disk.mmc"),
    ("Disk(0) handle closed", r"removing handle: id: \d+, Some\(Disk\(0\)\)"),
    ("init: switchroot /usr (root mounted)", r"init: switchroot to /usr"),
    ("first root unit line", None),
    ("getty size query", r"\[size query 2\]"),
    ("login prompt", r"redox login:"),
]
rows = {}
for f in sorted(glob.glob(sys.argv[1] + "/without-*.log")):
    t = {}
    lines = open(f, errors="replace").read().splitlines()
    after_root = False
    for l in lines:
        m = re.match(r"\s*(\d+\.\d+)\s+(.*)", l)
        if not m: continue
        ts, txt = float(m.group(1)), m.group(2)
        for name, pat in marks:
            if pat and name not in t and re.search(pat, txt):
                t[name] = ts
                if name.startswith("init: switchroot /usr"): after_root = True
                break
        else:
            if after_root and "first root unit line" not in t and txt.strip():
                t["first root unit line"] = ts
    rows[f.split("/")[-1]] = t
names = [n for n, _ in marks]
files = list(rows)
print("| Step | " + " | ".join(files) + " | mean gap (ms) |")
print("|---|" + "---|" * (len(files) + 1))
for i, n in enumerate(names):
    vals = []
    for f in files:
        t = rows[f]
        vals.append((t.get(n), t.get(names[i - 1]) if i else None))
    gaps = [round((a - b) * 1000) for a, b in vals if a is not None and b is not None]
    cells = [f"+{round((a-b)*1000)}" if (a is not None and b is not None) else ("0" if a is not None else "-") for a, b in vals]
    mean = round(sum(gaps) / len(gaps)) if gaps else ""
    print(f"| {n} | " + " | ".join(cells) + f" | {mean} |")
for f in files:
    t = rows[f]
    print(f, "kernel->root", round((t[names[5]] - t[names[0]]) * 1000), "ms; root->login", round((t[names[8]] - t[names[5]]) * 1000), "ms; of it query->login", round((t[names[8]] - t[names[7]]) * 1000))
