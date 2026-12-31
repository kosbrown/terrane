"""Prototype of the Resources group. Rules only, no terrane code. One process, numpy.
rules(d) returns the seven values 0..1, the total, the points, and the first settlements."""
import os
for k in ('OMP_NUM_THREADS','OPENBLAS_NUM_THREADS','MKL_NUM_THREADS'): os.environ[k] = '2'
import heapq
import numpy as np

SET = dict(reach=0.0, carry_water=1500.0, well_depth=20.0, farm_yield=90.0, farm_slope=25.0, build_slope=15.0, flood=4.0,
           people_full=60.0, fuel_full=100.0, wood_growth=3.0, irrigate=True, seed=0, sites=(3,1,4,2,2))   # copper tin iron coal salt at 16 km

def up(x, a, b): return np.clip((x-a)/(b-a), 0, 1)
def down(x, a, b): return 1-up(x, a, b)

def edt(mask, px):
    """Exact distance (m) to the True cells: two passes over rows."""
    n, m = mask.shape
    if not mask.any(): return np.full(mask.shape, 1e9)
    i = np.arange(n, dtype=np.float32)[:, None]
    g = np.where(mask, 0, 1e6).astype(np.float32)
    for y in range(1, n): g[y] = np.minimum(g[y], g[y-1]+1)
    for y in range(n-2, -1, -1): g[y] = np.minimum(g[y], g[y+1]+1)
    g2 = np.minimum(g, 1e4)**2; x = np.arange(m, dtype=np.float32); D = (x[:, None]-x[None])**2
    out = np.empty_like(g2)
    for y in range(n): out[y] = (g2[y][None]+D).min(1)
    return np.sqrt(out)*px

def _pad(a, r): return np.pad(a, r, mode='reflect')
def conv(a, k):
    r = k.shape[0]//2; p = _pad(a, r); s = [p.shape[0]+2*r, p.shape[1]+2*r]
    f = np.fft.irfft2(np.fft.rfft2(p, s)*np.fft.rfft2(k, s), s)
    return f[2*r:2*r+a.shape[0], 2*r:2*r+a.shape[1]]
def disc(a, R, px):
    r = max(1, int(round(R/px))); y, x = np.mgrid[-r:r+1, -r:r+1]; k = (x*x+y*y <= r*r+.5).astype(float)
    return conv(a, k/k.sum())
def disc_land(a, R, px):
    "Average over the circle. Outside the map nothing is known, so the map is mirrored. Sea counts as empty ground."
    return np.clip(disc(a, R, px), 0, None)
def gauss(a, s, px):
    s = max(s/px, .3); r = min(int(3*s)+1, a.shape[0]-1); x = np.arange(-r, r+1); g = np.exp(-x*x/2/s/s); k = np.outer(g, g)
    return conv(a, k/k.sum())
def noise(n, wl_px, seed, octaves=3):
    rng = np.random.default_rng(seed); o = np.zeros((n, n)); amp = 1
    for _ in range(octaves):
        c = int(np.ceil(n/wl_px))+3; g = rng.random((c, c)); t = np.arange(n)/wl_px
        i = t.astype(int); f = t-i; f = f*f*(3-2*f)
        a = g[np.ix_(i, i)]; b = g[np.ix_(i, i+1)]; cc = g[np.ix_(i+1, i)]; d = g[np.ix_(i+1, i+1)]
        fx = f[None]; fy = f[:, None]
        o += amp*((a*(1-fx)+b*fx)*(1-fy)+(cc*(1-fx)+d*fx)*fy); amp *= .5; wl_px = max(2, wl_px/2)
    return rank(o)
def rank(a, m=None):
    m = np.ones(a.shape, bool) if m is None else m; o = np.zeros(a.shape); v = a[m]; r = np.empty(len(v)); r[np.argsort(v, kind='stable')] = np.linspace(0, 1, len(v)); o[m] = r; return o

NB = [(-1,0),(1,0),(0,-1),(0,1),(-1,-1),(-1,1),(1,-1),(1,1)]
def flow(h, sea):
    """Lake fill from the edge and the sea; gives the parent of each cell and the order (outlet first)."""
    n, m = h.shape; H = h.ravel().tolist(); par = np.full(n*m, -1, np.int64); done = bytearray(n*m); q = []; order = []
    s = sea.ravel()
    for i in range(n*m):
        y, x = divmod(i, m)
        if s[i] or y in (0, n-1) or x in (0, m-1): done[i] = 1; q.append((H[i], i))
    heapq.heapify(q); fill = np.array(H)
    while q:
        z, i = heapq.heappop(q); order.append(i); y, x = divmod(i, m); fill[i] = z
        for dy, dx in NB:
            a, b = y+dy, x+dx
            if 0 <= a < n and 0 <= b < m:
                j = a*m+b
                if not done[j]: done[j] = 1; par[j] = i; heapq.heappush(q, (max(z, H[j]), j))
    # steepest lower neighbour where there is one, else the way of the fill
    f = fill.reshape(n, m); best = np.zeros((n, m)); P = par.reshape(n, m).copy(); idx = np.arange(n*m).reshape(n, m)
    for dy, dx in NB:
        t = np.full((n, m), np.inf); ti = np.zeros((n, m), np.int64)
        ys = slice(max(0, -dy), n-max(0, dy)); yt = slice(max(0, dy), n-max(0, -dy)); xs = slice(max(0, -dx), m-max(0, dx)); xt = slice(max(0, dx), m-max(0, -dx))
        t[ys, xs] = f[yt, xt]; ti[ys, xs] = idx[yt, xt]; g = (f-t)/np.hypot(dy, dx); w = (g > best) & (P >= 0); best[w] = g[w]; P[w] = ti[w]
    return P.ravel(), np.array(order), f
def accumulate(par, order, v):
    a = v.ravel().astype(float).tolist(); p = par.tolist()
    for i in order[::-1].tolist():
        if p[i] >= 0: a[p[i]] += a[i]
    return np.array(a)

def spaced(score, count, gap_px, floor=0.0, taken=()):
    s = score.copy(); out = []; n, m = s.shape; Y, X = np.mgrid[:n, :m]
    for (y, x) in taken: s[(Y-y)**2+(X-x)**2 < gap_px**2] = -1
    for _ in range(count):
        i = int(s.argmax()); y, x = divmod(i, m)
        if s[y, x] <= floor: break
        out.append((y, x)); s[(Y-y)**2+(X-x)**2 < gap_px**2] = -1
    return out

def rules(d, **kw):
    S = {**SET, **kw}; o = {}; pts = []
    side = float(d['side']); h = d['water_height'].astype(float); n = h.shape[0]; px = side/n
    sea = d['water_sea'] > .5; lake = d['water_lakes'] > .5; stream = d['water_streams'] > .02
    T = d['climate_temperature'].astype(float); P = d['climate_rainfall'].astype(float)
    T = np.where(np.isfinite(T), T, 10); land = ~sea & ~lake
    P = np.clip(P, 0, 4000); w = np.clip(side/200000, .3, 1); pm = P[land].mean(); P = pm+(P-pm)*w    # a small world has nearly one climate
    R = S['reach'] or min(max(side/4, 100.), 2000.); k = R/2000.          # small worlds: everything is nearer
    gy, gx = np.gradient(gauss(h, px*.6, px), px); slope = np.hypot(gx, gy); deg = np.degrees(np.arctan(slope)); pct = slope*100
    # --- shared terrain reader -----------------------------------------------------------------
    PET = 58.93*np.clip(T, 0, 30); AI = P/np.maximum(PET, 60)
    L = 300+25*np.clip(T, 0, 40)+.05*np.clip(T, 0, 40)**3; Q = np.maximum(0, P-P/np.sqrt(.9+(P/L)**2))
    par, order, fill = flow(h, sea); pits = fill > h+1.0
    area = accumulate(par, order, np.full(h.shape, px*px/1e6)).reshape(h.shape)
    dis = accumulate(par, order, Q*px*px/1e6*1000/86400/365).reshape(h.shape)     # m3 per second
    chan = stream | lake | sea; H = np.zeros(n*n); hv = h.ravel(); zb = hv.copy(); ch = chan.ravel()
    for i in order.tolist():
        if not ch[i] and par[i] >= 0: zb[i] = zb[par[i]]
    H = np.maximum(0, hv-zb).reshape(h.shape); H[chan] = 0
    mg = max(2, n//40); mm = np.zeros(h.shape, bool); mm[mg:-mg, mg:-mg] = True                    # no single place on the map edge
    # --- 1 water -------------------------------------------------------------------------------
    people_w = dis*86400*1000/50                                                    # people at 50 litres a day
    salt_lake = lake & (AI < .5); fresh = (stream & (people_w > 200)) | (lake & ~salt_lake)
    if stream.any(): fresh |= stream & (disc(np.where(stream, people_w, 0), 3*px, px) > 200)
    Df = edt(fresh, px); c = S['carry_water']*k; surface = down(Df, .15*c, c)
    # --- rock map (inside Mineral Deposits) ------------------------------------------------------
    RP = np.clip(side/16, 100, 25000); E = rank(gauss(h, RP, px), land)
    B = rank(.6*E+.4*noise(n, 4*RP/px, S['seed']+1), land); kind = np.full(h.shape, 5)   # 1 granite 2 folded 3 volcanic 4 limestone 5 layered 6 loose
    kind[B > .65] = 2; kind[B > .88] = 1; mid = (B > .15) & (B <= .65); kind[mid & (noise(n, 3*RP/px, S['seed']+2) > .7)] = 4
    kind[(noise(n, 3*RP/px, S['seed']+3) > .90) & np.isin(kind, (1, 2, 5))] = 3
    kind[(gauss(((deg < 2.5) & (H < 5) & land)*1., 3*px, px) > .5)] = 6; kind[(B <= .15) & (gauss(deg, 3*px, px) < 4)] = 6; kind[~land] = 0; o['rock'] = kind
    rf = np.array([0, .4, .4, .6, .8, .8, 1])[kind]
    dry_k = np.interp(AI, [.3, .65, 1], [2, 1, .7]); W = 1+.4*H*dry_k
    well = down(W, 5, S['well_depth'])*rf*np.where(AI < .2, up(people_w, 50, 500)*down(H, 3, 8), 1)
    steep_above = disc((deg > 10)*1., 200*max(k, .3), px)
    sp = ((area > .05*k*k) & (area < 2) & (deg < 7) & (steep_above > .25) & (people_w > 40) & land & (disc((deg < 8)*1., 300*k, px) > .4))*(steep_above+.5*(disc((kind == 4)*1., 200*k, px) > .1))
    spr = spaced(sp*mm*(1-.8*surface), max(1, int(side*side/2e7*land.mean())) if side > 4000 else 3, 1500*k/px, .2)
    pts += [('spring', y, x, .5) for y, x in spr]
    sm = np.zeros(h.shape, bool); [sm.__setitem__((y, x), True) for y, x in spr]
    o['water'] = np.where(land, np.maximum.reduce([surface, .7*well, .8*down(edt(sm, px), .15*c, .7*c)]), 0)
    # --- 2 food --------------------------------------------------------------------------------
    marsh = down(deg, .5, 3)*down(H, 1, 4)*up(rank(d['wet_wetness'].astype(float), land), .75, .95)*(area < 5)
    soil = np.clip(up(d['soil_mask'].astype(float), .15, .7)*np.array([0, .7, .9, 1.2, .9, 1, 1.2])[kind], 0, 1)
    soil = np.maximum(soil, .85*(kind == 6)*up(h, 1.5, 4))                             # river and coast flats hold deep soil
    warm = up(T, 2, 8)*(1-.5*up(T, 28, 34)); rain = up(AI, .2, .65)
    if S['irrigate']:
        big = fresh & (people_w > 5000); rain = np.maximum(rain, .9*down(edt(big, px), 400*max(k, .3), 1000*max(k, .3))*down(H, 6, 15))
    beach = up(h, 1.5, 4)
    fields = np.where(land, down(pct, 5, S['farm_slope'])*soil*warm*rain*(1-.8*marsh)*beach, 0)
    graze = np.where(land, down(deg, 20, 35)*up(AI, .1, .4)*warm, 0)
    shore = lambda m: (m & (disc(land*1., 1.5*px, px) > .05))*1.
    expo = d['fetch_exposure'].astype(float) if sea.any() else np.zeros(h.shape)
    calm = 1-.7*up(gauss(expo, 2*px, px), .2, .7)
    coastkm = disc(shore(sea)*calm, R, px)*(np.pi*R*R/px/px)*px/1000/(np.pi*R*R/1e6)   # km of shore per km2 in the circle
    fish = np.minimum(20, 10*coastkm)+6*disc_land((lake & ~salt_lake)*1., R, px)
    food_p = S['farm_yield']*disc_land(fields, R, px)+10*disc_land(graze, R, px)+fish    # people per km2 of the circle
    o['food'] = np.where(land, np.minimum(1, food_p/S['people_full']), 0); o['fields'] = fields
    # --- 3 fuel --------------------------------------------------------------------------------
    tall = d['split_trees'].astype(float); clear = 1-.8*up(fields, .3, .8); trees = tall*clear
    shrub = np.clip(d['plants_density']-tall, 0, 1)*.06*clear; need = np.clip(1+.1*(10-T), .5, 2.5)
    wood_p = 300*S['wood_growth']/3*(trees*up(AI, .3, .8)+shrub)*up(T, 0, 8)/need
    peat = np.where(land, marsh*up(P-.7*PET, 0, 300), 0); o['peat'] = peat
    fuel_p = 1.0*10*disc_land(graze, R, px)+disc_land(wood_p, R, px)+150*disc_land(peat, R, px)
    # --- minerals: fits, then places on a fixed grid -----------------------------------------------
    scale = (side/16384)**.5; cnt = [int(round(c*scale)) if side > 4000 else (0 if i in (1,) else int(side > 1000 and i == 2)) for i, c in enumerate(S['sites'])]
    vol = disc((kind == 3)*1., RP*.7, px); gran = disc((kind == 1)*1., RP*.7, px); district = .6+.8*noise(n, 4*RP/px, S['seed']+5)
    jit = np.random.default_rng(S['seed']+9).random(h.shape); inland = land & (H > 1.5); inland &= mm
    fit = {'copper': ((kind == 3)+.4*(kind == 2)+.4*(kind == 4)*(vol+gran > .1))*1.,
           'tin': (np.minimum(gran, 1-gran)*2*np.isin(kind, (1, 2))),
           'iron': ((kind == 2)*1.+.5*(kind == 5)),
           'coal': (kind == 5)*(vol < .05)*up(disc((kind == 5)*1., RP, px), .3, .7),
           'salt': np.maximum(d['stain_salt']*1.*(AI < .5)*(disc(pits*1., 3*px, px) > .3), .45*(kind == 5)*(E < .35))}
    if sea.any(): fit['salt'] = np.maximum(fit['salt'], .9*shore_flat(h, deg, sea, px)*up(PET-P, 300, 700)+.55*shore_flat(h, deg, sea, px)*calm)
    vis = .5+.5*up(deg, 3, 15); taken = []
    for i, m in enumerate(('copper', 'tin', 'iron', 'coal', 'salt')):
        f = fit[m]*district*(vis if m != 'salt' else 1)*(.5+.5*jit)*(inland if m != 'salt' else land & mm)
        got = spaced(f, cnt[i], 1400*max(k, .3)*(1.6 if m in ('coal', 'salt') else 1)/px, .12, taken)
        taken += got; pts += [(m, y, x, float(min(1, f[y, x]))) for y, x in got]
    def near(ms, a, b, need=None):
        z = np.zeros(h.shape, bool)
        for m, y, x, s in pts:
            if m in ms: z[y, x] = True
        return down(edt(z, px), a, b)
    coal_v = near(('coal',), .3*R, 1.5*R)
    o['fuel'] = np.where(land, np.minimum(1, fuel_p/S['fuel_full']+.6*coal_v), 0)
    # --- 4 building material --------------------------------------------------------------------
    cc = d['plants_canopy_height'].astype(float); rh = max(3*px, 40); ht = disc(cc, rh, px)/np.maximum(disc((cc > 1)*1., rh, px), .02)     # mean height of the crowns
    timber = trees*up(ht, 4, 10)*down(deg, 25, 40)
    bare = np.minimum(1, (1-up(d['soil_mask'].astype(float), .15, .7))*up(deg, 4, 12)+.5*(deg > 18)); stone = np.where(land, bare*np.array([0, .6, .5, .7, 1, .8, 0])[kind], 0)
    clay = np.where(land, np.maximum(down(deg, 1, 4)*down(H, 3, 10)*up(h, 1.5, 4)*np.where(edt(lake | (area > 5) & fresh, px) < 500*max(k, .3), 1, .5),
                    .6*(kind == 5)*(noise(n, RP/px, S['seed']+7) > .55)*down(deg, 10, 15)), 0)
    clay *= up(P, 80, 300)*.7+.3; o['clay'] = clay; o['stone'] = stone; o['timber'] = np.where(land, timber, 0)
    s3 = lambda a: up(disc_land(a, .5*R, px), .02, .30)
    ti, st, cl = s3(o['timber']), s3(stone), s3(clay)
    o['building'] = np.where(land, 1-(1-.75*ti)*(1-.65*st)*(1-.65*cl), 0)
    # --- 5 land --------------------------------------------------------------------------------
    danger = disc((deg > 32)*1., 250*max(k, .2), px) > .15
    flood = S['flood']*min(1, max(k, .35)); lnd = down(deg, 5*S['build_slope']/15, S['build_slope'])*np.maximum(up(H, .25*flood, flood), .15)*up(h, 2, 5)*(1-.8*marsh)*(1-.8*danger)
    o['land'] = np.where(land, np.minimum(1, 1.25*disc_land(np.where(land, lnd, 0), 250*max(k, .3), px))*np.minimum(1, lnd*3), 0)
    # --- 6 metals and salt ------------------------------------------------------------------------
    r1, r2 = .2*R, 1.6*R
    bog = .4*up(disc_land(peat, R, px), .02, .12)
    v = [near(('copper',), r1, r2), near(('tin',), r1, r2), np.maximum(near(('iron',), r1, r2), bog), .8*near(('salt',), r1, r2)]
    o['metals'] = np.where(land, 1-np.prod([1-.85*x for x in v], 0), 0)
    # --- 7 trade ways --------------------------------------------------------------------------------
    tr, more = trade(h, deg, sea, lake, stream, area, dis, H, expo, side, px, R, land, 1+1.5*down(AI, .2, .5)*(1-down(Df, 500*k, 3000*k)))
    pts += more; o['trade'] = np.where(land, tr[0], 0); o['ways'] = tr[1]; o['lines'] = tr[2]
    # --- total -----------------------------------------------------------------------------------------
    five = np.stack([o[x] for x in ('water', 'food', 'fuel', 'building', 'land')]); o['scarcest'] = five.min(0); o['which'] = five.argmin(0)
    o['total'] = o['scarcest']*(.7+.15*o['metals']+.15*o['trade'])
    o['food_p'] = food_p; o['fuel_p'] = fuel_p; area_r = np.pi*(R/1000)**2
    o['people'] = np.where(land, np.minimum(food_p, fuel_p+200*coal_v)*area_r*np.minimum(1, o['water']*2)*(o['land'] > .2), 0)
    # --- first settlements: the best place, then the next at least two reaches away --------------------
    beside = down(edt(fresh | sm, px), 150*max(k, .3), 700*max(k, .3))
    score = gauss(o['total'], 1.5*px, px)*(.55+.25*beside+.2*o['trade'])*(o['land'] > .35)*(o['water'] > .3)*(o['people'] >= 30)                 # fewer than 30 people is a farm, not a settlement
    e = int(max(2, 0.05*n)); edge = np.zeros(h.shape, bool); edge[e:-e, e:-e] = True
    first = spaced(score*edge, 8, 2*R/px, .15)
    o['first'] = first
    return o, pts, dict(R=R, px=px, side=side, h=h, sea=sea, lake=lake, stream=stream, fresh=fresh, salt_lake=salt_lake, land=land, AI=AI, P=P, T=T, deg=deg, H=H, area=area, dis=dis)

def shore_flat(h, deg, sea, px): return (~sea)*(deg < 2.5)*(h < 6)*(disc(sea*1., 3*px, px) > .1)*1.

def trade(h, deg, sea, lake, stream, area, dis, H, expo, side, px, R, land, thirst):
    """Easiest ways between gates: edge gates and harbours. A pass is the top of a way."""
    n = h.shape[0]; g = 128; f = n//g; q = px*f
    cut = lambda a, fn: fn(a.reshape(g, f, g, f), (1, 3))
    hh = cut(h, np.mean); ss = cut(sea*1., np.mean) > .5; ll = cut(lake*1., np.mean) > .5
    # harbour: calm coast with low land, best near a river mouth
    coast = land & (disc(sea*1., 2.5*px, px) > .12); mouth = coast*up(disc(np.where(stream, area, 0), 4*px, px)*40, 5, 60)
    hs = coast*(1-.7*up(gauss(expo, 2*px, px), .15, .7))*down(deg, 4, 12)*(.7+.5*mouth)*(h < 15)
    e = n//40; mask = np.zeros(h.shape); mask[e:-e, e:-e] = 1
    hb = spaced(gauss(hs, px, px)*mask, 4 if side > 4000 else 1, 3500*min(1, side/16384)/px, .25)
    pts = [('harbour', y, x, .8) for y, x in hb]
    # edge gates: lowest, flattest land on each third of each edge
    dg = cut(deg, np.mean); gates = []
    for sd in range(4):
        for t in range(2):
            a = np.arange(t*g//2+g//12, (t+1)*g//2-g//12); cells = [(0, i) if sd == 0 else (g-1, i) if sd == 1 else (i, 0) if sd == 2 else (i, g-1) for i in a]
            c = [(dg[y, x]*8+hh[y, x]*.1, y, x) for y, x in cells if not ss[y, x] and not ll[y, x]]
            if len(c) > len(a)//3: gates.append(min(c)[1:])
    gates += [(y//f, x//f) for y, x in hb]
    gates = [((y, x) if not ss[y, x] else min(((yy-y)**2+(xx-x)**2, yy, xx) for yy in range(max(0, y-4), min(g, y+5)) for xx in range(max(0, x-4), min(g, x+5)) if not ss[yy, xx])[1:]) for y, x in gates]
    big = cut(np.where(stream, area, 0), np.max); blocked = ss | ll
    # a pass: the ground rises on two opposite sides
    rel = h.max()-max(0., h.min()); rr = max(2, int(.6*R/q)); hp = np.pad(hh, rr, mode='edge'); rise = []
    for dy, dx in NB: rise.append(np.max([hp[rr+t*dy:rr+t*dy+g, rr+t*dx:rr+t*dx+g] for t in range(1, rr+1)], 0)-hh)
    saddle = np.zeros((g, g), bool)
    for a, b in ((0, 1), (2, 3), (4, 7), (5, 6)): saddle |= np.minimum(rise[a], rise[b]) > .06*rel
    HH = hh.tolist(); BL = blocked.tolist(); BG = big.tolist(); DR = cut(thirst, np.mean).tolist(); use = np.zeros((g, g)); passes = {}; segs = set()
    for a, src in enumerate(gates):
        D = np.full((g, g), np.inf).tolist(); prev = {}; D[src[0]][src[1]] = 0; hq = [(0, src)]
        while hq:
            c, (y, x) = heapq.heappop(hq)
            if c > D[y][x]: continue
            for dy, dx in NB:
                yy, xx = y+dy, x+dx
                if 0 <= yy < g and 0 <= xx < g and not BL[yy][xx]:
                    L = q*(1.414 if dy and dx else 1); s = abs(HH[yy][xx]-HH[y][x])/L
                    w = L/1000/(6*np.exp(-3.5*(s+.05)))*(1+(s/.12)**2)*DR[yy][xx]*(.5 if use[yy, xx] else 1)+(.03*min(3, BG[yy][xx]/20) if BG[yy][xx] > 2 else 0)
                    if c+w < D[yy][xx]: D[yy][xx] = c+w; prev[(yy, xx)] = (y, x); heapq.heappush(hq, (c+w, (yy, xx)))
        for b in gates[a+1:]:
            if b not in prev or np.hypot(b[0]-src[0], b[1]-src[1]) < g/9: continue
            way = [b]
            while way[-1] != src: way.append(prev[way[-1]])
            for y, x in way: use[y, x] += 1
            segs |= {tuple(sorted(z)) for z in zip(way, way[1:])}
            z = [HH[y][x] for y, x in way]; sd = [t for t in range(len(z)) if saddle[way[t]]]
            if not sd: continue
            i = max(sd, key=lambda t: z[t]); y, x = way[i]
            if min(z[i]-min(z[:i+1]), z[i]-min(z[i:])) > max(40*min(1, side/16384), .10*(h.max()-max(0, h.min()))): passes[(y, x)] = passes.get((y, x), 0)+1
    got = []
    for (y, x), c in sorted(passes.items(), key=lambda t: -t[1]):
        if all(np.hypot(y-a, x-b) > g/5 for a, b in got) and len(got) < 4: got.append((y, x)); pts.append(('pass', y*f+f//2, x*f+f//2, .7))
    way = (use > 0); full = np.kron(use, np.ones((f, f))); wayf = full > 0
    major = np.kron(up(np.log1p(use), 0, np.log1p(max(use.max(), 1))), np.ones((f, f)))
    dw = edt(wayf, px); w1 = down(dw, .1*R, .6*R); mj = gauss(major, .15*R, px); mj = mj/max(mj.max(), 1e-6)
    ways = w1*(.2+.65*np.clip(mj*1.5, 0, 1))
    zz = lambda nm: edt(_pts(pts, nm, n), px) if any(p[0] == nm for p in pts) else np.full((n, n), 1e9)
    boat = stream & (dis > 3); rv = .8*down(edt(boat, px), .1*R, .6*R) if boat.any() else 0
    t = np.maximum.reduce([ways, .95*down(zz('harbour'), .15*R, .9*R), .7*down(zz('pass'), .1*R, .5*R), np.zeros((n, n))+rv])
    return (t, wayf, [((a*f+f/2, b*f+f/2), (c*f+f/2, e*f+f/2)) for (a, b), (c, e) in segs]), pts
def _pts(pts, nm, n):
    z = np.zeros((n, n), bool)
    for m, y, x, s in pts:
        if m == nm: z[y, x] = True
    return z
