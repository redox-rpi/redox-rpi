import json, sys, collections
js, tsv = sys.argv[1], sys.argv[2]
x86 = {}
for l in open(tsv):
    p = l.rstrip('\n').split('\t')
    if len(p) >= 2: x86[p[0]] = (p[1], p[2] if len(p) > 2 else '')
GOOD = {'good'}
st = collections.OrderedDict()
only = []
for l in open(js):
    r = json.loads(l)
    top = r['suite'].split('/')[0]
    key = r['suite'] + '/' + r['test']
    s = st.setdefault(top, collections.Counter())
    s['total'] += 1
    o, j = r['outcome'], r['judgement']
    if o == 'none': s['notrun'] += 1; continue
    if j == 'good': s['pass'] += 1
    else:
        s['fail'] += 1
        xo = x86.get(key)
        if xo is None: s['x86?'] += 1
        elif xo[0] == 'good':
            s['arm_only'] += 1
            only.append((key, o, (r.get('result') or '').strip().replace('\n', ' | ')[:160]))
        else: s['x86_too'] += 1
    s['j_' + str(j)] += 1
for k, s in st.items(): print(k, dict(s))
print('--- fail on aarch64, good on x86:', len(only))
for k, o, res in only: print(k, o, res, sep='\t')
