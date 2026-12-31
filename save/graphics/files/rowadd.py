# Adds one queue row: takes N from "**Next number: N**", puts the row
# (file argv[2], "{n}" replaced) after the last row of "## Queue", raises N.
import re, sys
p, rowfile = sys.argv[1:3]
text = open(p).read()
m = re.search(r"^\*\*Next number: (\d+)\*\*$", text, re.M)
n = int(m.group(1))
text = text[:m.start()] + f"**Next number: {n + 1}**" + text[m.end():]
lines = text.split("\n")
rx = re.compile(r"^\| (20[0-9-]+ \| )?#?([0-9]+) ")
i = lines.index("## Queue")
last = max(j for j, l in enumerate(lines) if j > i and rx.match(l) and not any(lines[k].startswith("## ") for k in range(i + 1, j)))
lines.insert(last + 1, open(rowfile).read().strip().replace("{n}", str(n)))
open(p, "w").write("\n".join(lines))
print(n)
