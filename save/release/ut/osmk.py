import sys, os, shutil, re
logs, outroot, build = sys.argv[1].split(','), sys.argv[2], sys.argv[3]
red = os.path.join(outroot, "redox")
if os.path.exists(outroot): shutil.rmtree(outroot)
shutil.copytree(build, outroot)  # compile-time outputs (include, namespace, not-built tests)
cur = {}
done = set()
ansi = re.compile(r'\x1b\[[0-9;?]*[A-Za-z]|\x1b\][^\x07]*\x07')
for raw in [r for log in logs for r in open(log, 'rb').read().decode('utf-8', 'replace').replace('\r', '').split('\n')]:
  if 1:
    l=raw
#.read().decode('utf-8', 'replace').replace('\r', '').split('\n'):
    l = ansi.sub('', raw)
    if l.startswith('OSL '):
        b, _, rest = l[4:].partition(': ')
        if rest.startswith('[WARN sh@'): continue
        cur.setdefault(b, []).append(rest)
    elif l.startswith('OSE '):
        b = l[4:].strip()
        lines = cur.pop(b, [])
        if not lines: lines = ['exit: 0']; print('empty after WARN strip:', b)
        p = os.path.join(red, b + '.out')
        os.makedirs(os.path.dirname(p), exist_ok=True)
        open(p, 'w').write(''.join(x + '\n' for x in lines))
        done.add(b)
print("runtime outputs:", len(done))
