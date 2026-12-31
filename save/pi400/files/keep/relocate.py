#!/usr/bin/env python3
"""relocate.py PATCH [SEARCHDIR]: apply each hunk where its old text occurs once
(in the named file or, if that is gone or lacks it, any .rs under SEARCHDIR).
Reports hunks it cannot place. New files are created."""
import sys, os, re, glob
patch = open(sys.argv[1]).read()
sdir = sys.argv[2] if len(sys.argv) > 2 else 'drivers/usb/xhcid/src'
files = re.split(r'^diff --git ', patch, flags=re.M)[1:]
fail = 0
for f in files:
    m = re.match(r'a/(\S+) b/(\S+)', f)
    path = m.group(2)
    if '\nnew file mode' in f.split('@@')[0]:
        body = f.split('@@', 2)[2].split('\n', 1)[1]
        os.makedirs(os.path.dirname(path) or '.', exist_ok=True)
        lines = [l[1:] for l in body.split('\n') if l.startswith('+')]
        open(path, 'w').write('\n'.join(lines) + '\n'); print('NEW', path); continue
    hunks = re.split(r'^@@ [^\n]*@@[^\n]*\n', f, flags=re.M)[1:]
    for i, h in enumerate(hunks):
        old, new = [], []
        for l in h.split('\n'):
            if l.startswith('-- ') and l.strip() == '--': break
            if l == '' : continue
            if l.startswith('\\'): continue
            c, t = l[0], l[1:]
            if c == ' ': old.append(t); new.append(t)
            elif c == '-': old.append(t)
            elif c == '+': new.append(t)
            else: break
        o, n = '\n'.join(old) + '\n', '\n'.join(new) + '\n'
        cands = [path] if os.path.exists(path) else []
        cands += [p for p in glob.glob(sdir + '/**/*.rs', recursive=True) if p != path]
        placed = None
        for p in cands:
            s = open(p).read()
            if s.count(o) == 1:
                open(p, 'w').write(s.replace(o, n)); placed = p; break
        if placed: print('OK  ', path, 'hunk', i + 1, '->', placed)
        else: print('FAIL', path, 'hunk', i + 1); fail += 1
sys.exit(1 if fail else 0)
