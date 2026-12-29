#!/usr/bin/env python3
"""Checks the guide pages: python3 check.py [file.md ...]   (no file: A.md to G.md).
Registry: nodes112.json (`terrane nodes` of 1.1.2). Tour values: ../nodes/all-nodes-103.terrane."""
import collections,json,os,re,sys
H=os.path.dirname(os.path.abspath(__file__))
N={n['type_id']:n for n in json.load(open(H+'/nodes112.json'))['nodes']}
TOUR=collections.defaultdict(list)
for n in json.load(open(H+'/../nodes/all-nodes-103.terrane'))['graph']['nodes']: TOUR[n['type']].append(n)
FILES=sys.argv[1:] or [f'{H}/{c}.md' for c in 'ABCDEFG']
MAXW=25
# Other terrain products, clean-room sources, persons, hosts and paths. Game engines and 3D programs that are options of
# a node (Unity, Godot, Unreal, Blender) are allowed only when the help of that node names them.
BANNED=r"/home/|/tmp/|/root/|https?:|www\.|@|TODO|FIXME"
ENGINE=r'Unity|Unreal|Godot|Blender|Maya|Tempestarium'
err=[];warn=[];seen=collections.Counter();tot=collections.Counter()
def E(*a): err.append(' '.join(map(str,a)))
def sents(v): return [z for z in re.split(r'(?<=[.!?])\s+',v) if z]
def ident(p): return p['kind'] in('LayerList','ColorLayerList') or p['default']['t']=='List'
def try_ok(t,p,v):
    k=p['default']['t'];d=p['default']['v']
    if k=='Enum':
        if v not in p['options']: return 'not an option'
        val=v
    elif k=='Bool':
        if v not in('true','false'): return 'not true or false'
        val=v=='true'
    elif k in('Float','Int','Angle','Seed'):
        try: val=float(v)
        except ValueError: return 'not a number'
        if k in('Int','Seed') and val!=int(val): return 'not a whole number'
        r=p.get('range')
        if r and not r[0]<=val<=r[1]: return f'outside {r}'
        d=float(d) if isinstance(d,(int,float)) else d
    elif k=='Text': val=v
    else: return f'kind {k} cannot be a try value'
    if val==d: return 'same as the default'
    if TOUR[t]:
        c=TOUR[t][0]['params'].get(p['id'],p['default'])['v']
        if val==c: return 'same as the tour value'
for f in FILES:
    s=open(f).read()
    for i,c in enumerate(s):
        if ord(c)>126 and c not in '°²': E(os.path.basename(f),'odd character',repr(c),repr(s[max(0,i-20):i+20]))
    for b in re.split(r'(?m)^## ',s)[1:]:
        t,body=b.split('\n',1);t=t.strip();seen[t]+=1
        if t not in N: E('unknown type',t);continue
        n=N[t];L=[l for l in re.split(r'(?m)^# ',body)[0].splitlines() if l.strip()]
        if L[0]!='<!-- guide-page -->' or L[-1]!='<!-- /guide-page -->': E(t,'block marks');continue
        ent=[]
        for l in L[1:-1]:
            m=re.fullmatch(r'(how|when|not|look|(?:effect|port|similar|try) \S+): (\S.*)',l)
            if m: ent.append(m.groups())
            else: E(t,'line not legal:',l[:80])
        by=collections.defaultdict(list)
        for k,v in ent:
            a,_,i=k.partition(' ');by[a].append((i,v))
        for r in('how','when','not','look'):
            if len(by[r])!=1: E(t,r,len(by[r]),'times')
        if not 1<=len(by['similar'])<=4: E(t,len(by['similar']),'similar nodes')
        want=[p['id'] for p in n['params']];got=[i for i,_ in by['effect']]
        if want!=got: E(t,'effects: missing',set(want)-set(got),'unknown',set(got)-set(want),'or order/double')
        want=[i['id'] for i in n['inputs']]+(['fx.mask'] if n['maskable'] else [])+[o['id'] for o in n['outputs']]
        got=[i for i,_ in by['port']]
        if want!=got: E(t,'ports: want',want,'got',got)
        for i,_ in by['similar']:
            if i not in N or i==t: E(t,'similar',i)
        if len({i for i,_ in by['similar']})!=len(by['similar']): E(t,'similar twice')
        P={p['id']:p for p in n['params']}
        for i,v in by['try']:
            if i not in P: E(t,'try of unknown setting',i);continue
            why=try_ok(t,P[i],v)
            if why: E(t,'try',i,v,why)
        if len(set(by['try']))!=len(by['try']) or len(by['try'])>3: E(t,'try values: double or more than 3')
        if not by['try']: warn.append(f'{t}: no try value')
        order=['how','effect','port','when','not','similar','look','try'];k=[order.index(k.split(' ')[0]) for k,_ in ent]
        if k!=sorted(k): E(t,'order of the lines')
        labels={p['label'] for p in n['params']}|{i['label'] for i in n['inputs']+n['outputs']}
        for k,v in ent:
            if k.startswith('try '): continue
            if not re.search(r'[.!?]$',v): E(t,k,'no full stop')
            for z in sents(v):
                if len(z.split())>MAXW: E(t,k,len(z.split()),'words:',z)
                if not re.match(r'[A-Z0-9{]',z): E(t,k,'small first letter:',z)
            for m in re.findall(BANNED,v,re.I): E(t,k,'banned:',m)
            for m in re.findall(ENGINE,v):
                if m not in json.dumps(n): E(t,k,'program name that the node does not have:',m)
            if re.search(r'(?<![A-Za-z])(gr[e]y|colou?rs?\b(?<!color)(?<!colors)|center|centre)',v):
                for m in re.findall(r'\b[Gg]reys?\b|\b[Cc]olours?\w*|\b[Cc]enters?\b',v):
                    if m not in ' '.join(labels) and not any(m in ' '.join(x['label'] for x in o['params']+o['inputs']+o['outputs']) for o in N.values()): E(t,k,'spelling:',m)
            if re.match(r'((Input|Output):|(Only visible|Not for|Needs) )',v): E(t,k,'form:',v[:40])
            m=re.match(r'Only (?:when|with) (.*?)\.',v) if k.startswith('effect') else None
            if m and not any(x in m[1] for x in labels) and 'finer than' not in m[1]: warn.append(f'{t} {k}: condition without a label: {m[0]}')
        for a,b2 in by.items(): tot[a]+=len(b2)
        if n['maskable']: tot['fx.mask']+=1
if not sys.argv[1:] or len(FILES)==1 and FILES[0].endswith('pages.md'):
    for t in N:
        if seen[t]!=1: E(t,'has',seen[t],'blocks')
print('\n'.join(['ERROR '+e for e in err]+['note  '+w for w in warn]))
print(f'{len(seen)} of {len(N)} nodes, {dict(tot)}, settings in the program: {sum(len(n["params"]) for n in N.values())}; {len(err)} errors, {len(warn)} notes')
sys.exit(bool(err))
