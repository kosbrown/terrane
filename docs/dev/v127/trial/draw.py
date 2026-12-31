"""Draws the pictures. Usage: python3 draw.py [main dry small]"""
import os, sys, time
from resources import *
from PIL import Image, ImageDraw, ImageFont
HERE = os.path.dirname(os.path.abspath(__file__)); PICS = os.path.join(HERE, '..', 'pics')
F = '/usr/share/fonts/opentype/inter/Inter-%s.otf'
font = lambda s, w='Medium': ImageFont.truetype(F % w, s)
INK = (27, 31, 36); SOFT = (86, 94, 104); PAPER = (250, 250, 248)
SEVEN = [('water', '1 Water', (12, 84, 190)), ('food', '2 Food', (18, 120, 44)), ('fuel', '3 Fuel', (150, 62, 10)), ('building', '4 Building material', (176, 40, 60)),
         ('land', '5 Land', (170, 110, 0)), ('metals', '6 Metals and salt', (104, 48, 160)), ('trade', '7 Trade ways', (0, 116, 122))]
TOTAL = ('total', 'Total: best places to settle', (190, 24, 110))
MARK = {'spring': ('W', (12, 84, 190)), 'copper': ('Cu', (170, 82, 20)), 'tin': ('Sn', (90, 98, 110)), 'iron': ('Fe', (140, 30, 30)), 'coal': ('C', (30, 30, 34)), 'salt': ('Na', (70, 110, 150)),
        'harbour': ('H', (0, 96, 110)), 'pass': ('P', (110, 70, 30))}
NAME = {'spring': 'spring', 'copper': 'copper', 'tin': 'tin', 'iron': 'iron', 'coal': 'coal', 'salt': 'salt', 'harbour': 'harbour', 'pass': 'pass'}
WHICH = {'water': ('spring',), 'fuel': ('coal',), 'metals': ('copper', 'tin', 'iron', 'salt'), 'trade': ('harbour', 'pass')}
def big(a, N, mode=Image.BICUBIC): return np.asarray(Image.fromarray(a.astype(np.float32)).resize((N, N), mode))
def relief(m, N, colour=False):
    h = big(m['h'], N); px = m['side']/N; ex = 2.0 if m['side'] > 4000 else 1.6
    gy, gx = np.gradient(h, px); gx, gy = gx*ex, gy*ex; nz = 1/np.sqrt(1+gx*gx+gy*gy); s = (-gx*-.5+-gy*-.5)*nz+.707*nz
    s = np.clip(.62+.55*(s-.707)*1.3+.12, .25, 1)[..., None]; b = np.array([222, 221, 214])*s*1.12
    b = np.clip(b, 0, 250)
    sea = big(m['sea']*1., N)[..., None]; wl = big(m['lake']*1., N)[..., None]; st = np.clip(big(m['stream']*1., N)*1.2, 0, 1)[..., None]
    return b, sea, wl, st
def paint(m, v, hue, N=800):
    b, sea, wl, st = relief(m, N); v = np.clip(big(v, N, Image.BILINEAR), 0, 1)[..., None]; hue = np.array(hue, float)
    sh = b/235; light = 255-(255-hue)*.35; c = light+(hue-light)*v; al = np.clip(v*2.2, 0, .88)
    r = b*(1-al)+c*np.clip(.35+.68*sh, 0, 1.06)*al; r = r*(1-st*.75)+np.array([88, 150, 205])*st*.75
    r = r*(1-sea)+np.array([196, 214, 226])*sea; dl = np.array([150, 190, 220])
    r = r*(1-wl)+dl*wl; return Image.fromarray(np.clip(r, 0, 255).astype(np.uint8))
def mark(dr, x, y, m, s=1.0):
    t, c = MARK[m]; r = 11*s; dr.ellipse([x-r-2, y-r-2, x+r+2, y+r+2], fill=(255, 255, 255)); dr.ellipse([x-r, y-r, x+r, y+r], fill=c)
    dr.text((x, y), t, font=font(int(12*s), 'Bold'), fill=(255, 255, 255), anchor='mm')
def scalebar(dr, N, side, x, y):
    km = 4 if side > 4000 else .5; w = km*1000/side*N; dr.rectangle([x-8, y-24, x+w+8, y+10], fill=PAPER); dr.rectangle([x, y, x+w, y+4], fill=INK); dr.text((x, y-5), f'{km:g} km', font=font(13), fill=INK, anchor='ls')
def legend(im, hue, txt, x, y, w=150, lo='poor', hi='good'):
    dr = ImageDraw.Draw(im); a = np.linspace(0, 1, w)[None, :, None]; hue = np.array(hue, float); light = 255-(255-hue)*.35; al = np.clip(a*2.2, 0, .88)
    g = np.array([226, 225, 219])*(1-al)+(light+(hue-light)*a)*al; im.paste(Image.fromarray(np.repeat(g, 12, 0).astype(np.uint8)), (x, y)); dr.rectangle([x, y, x+w-1, y+11], outline=(150, 154, 158))
    dr.text((x-6, y+6), lo, font=font(13), fill=SOFT, anchor='rm'); dr.text((x+w+6, y+6), hi, font=font(13), fill=SOFT, anchor='lm')
def card(m, o, pts, key, title, hue, note, N=800, head=64):
    im = Image.new('RGB', (N, N), PAPER); M = N-head; mp = paint(m, o[key], hue, M+0); 
    # map is full width: crop nothing, use a square map under a header of the same picture
    im = Image.new('RGB', (N, N), PAPER); 
    if key == 'total': firsts(ImageDraw.Draw(mp), o, m, 0, 0, M/m['h'].shape[0], M)
    if key == 'trade':
        q = M/o['ways'].shape[0]; dm = ImageDraw.Draw(mp)
        for a, b in o['lines']: dm.line([(a[1]*q, a[0]*q), (b[1]*q, b[0]*q)], fill=(24, 60, 66), width=2)
    im.paste(mp, ((N-M)//2, head)); dr = ImageDraw.Draw(im); ox, oy = (N-M)//2, head; f = M/m['h'].shape[0]
    dr.text((ox, 12), title, font=font(24, 'SemiBold'), fill=INK); dr.text((ox, 43), note, font=font(13), fill=SOFT); legend(im, hue, '', N-ox-200, 18)
    for p, y, x, s in pts:
        if p in WHICH.get(key, ()): mark(dr, ox+x*f, oy+y*f, p)
    ks = [k for k in WHICH.get(key, ()) if any(p[0] == k for p in pts)]
    if ks:
        w = 18+sum(34+dr.textlength(NAME[k], font=font(13)) for k in ks); X, Y = ox+M-w-8, oy+M-34; dr.rectangle([X, Y, ox+M-8, oy+M-6], fill=PAPER); X += 18
        for k in ks: mark(dr, X, Y+14, k, .8); dr.text((X+14, Y+14), NAME[k], font=font(13), fill=INK, anchor='lm'); X += 34+dr.textlength(NAME[k], font=font(13))
    scalebar(dr, M, m['side'], ox+16, oy+M-20); return im
def firsts(dr, o, m, ox, oy, f, M, s=1.0):
    for i, (y, x) in enumerate(o['first']):
        X, Y = ox+x*f, oy+y*f; r = m['R']/m['px']*f; dr.ellipse([X-r, Y-r, X+r, Y+r], outline=(20, 20, 24), width=1)
        q = 12*s; dr.rounded_rectangle([X-q-2, Y-q-2, X+q+2, Y+q+2], 5, fill=(255, 255, 255)); dr.rounded_rectangle([X-q, Y-q, X+q, Y+q], 4, fill=(20, 20, 24)); dr.text((X, Y), str(i+1), font=font(int(15*s), 'Bold'), fill=(255, 255, 255), anchor='mm')
NOTE = {'water': 'Near a river, lake or spring, or where a well is not deep.', 'food': 'People that fields, animals and fish within reach can feed.',
  'fuel': 'Wood that grows again within reach, peat and coal.', 'building': 'Wood, stone and clay close by. Two kinds are better than one.', 'land': 'Flat, dry and safe ground for houses.',
  'metals': 'Near copper, tin, iron or salt.', 'trade': 'Near an easy way, a harbour, a pass or a boat river.', 'total': 'The scarcest of 1 to 5, a little better with 6 and 7. Boxes: first settlements.'}
ROCK = {1: ('granite', (214, 132, 128)), 2: ('old folded rock', (148, 124, 168)), 3: ('volcanic rock', (92, 92, 104)), 4: ('limestone', (120, 170, 200)), 5: ('layered rock', (206, 178, 116)), 6: ('loose ground', (240, 232, 190))}
def save(im, name):
    im.save(f'{PICS}/{name}.png', optimize=True); im.save(f'{PICS}/{name}.webp', quality=88, method=6)
def sheet(m, o, pts, title, N=800):
    c = 3; g = 8; w = (N-4*g)//3; hd = 22; H = 46+3*(w+hd+g)+4; im = Image.new('RGB', (N, H), PAPER); dr = ImageDraw.Draw(im); dr.text((g, 12), title, font=font(20, 'SemiBold'), fill=INK); legend(im, (90, 90, 96), '', N-g-190, 18, 110)
    for i, (k, t, hue) in enumerate(SEVEN+[TOTAL, ('rock', 'Rock kinds', None)]):
        x = g+(i%3)*(w+g); y = 46+(i//3)*(w+hd+g); t = 'Total and first places' if k == 'total' else t
        dr.text((x, y+2), t, font=font(14, 'SemiBold'), fill=INK); f = w/m['h'].shape[0]
        if k == 'rock': im.paste(rock(m, o, w), (x, y+hd))
        else: im.paste(paint(m, o[k], hue, w), (x, y+hd))
        for p, py, px_, s in pts:
            if p in WHICH.get(k, ()): mark(dr, x+px_*f, y+hd+py*f, p, .62)
        if k == 'total':
            for j, (py, px_) in enumerate(o['first']):
                X, Y = x+px_*f, y+hd+py*f; dr.rounded_rectangle([X-8, Y-8, X+8, Y+8], 3, fill=(20, 20, 24), outline=(255, 255, 255)); dr.text((X, Y), str(j+1), font=font(11, 'Bold'), fill=(255, 255, 255), anchor='mm')
    return im
def rock(m, o, N):
    b, sea, wl, st = relief(m, N); k = np.asarray(Image.fromarray(o['rock'].astype(np.uint8)).resize((N, N), 0)); c = np.zeros((N, N, 3))+200
    for i, (nm, col) in ROCK.items(): c[k == i] = col
    r = c*np.clip(.35+.68*b/235, 0, 1.06); r = r*(1-sea)+np.array([196, 214, 226])*sea; r = r*(1-wl)+np.array([150, 190, 220])*wl; return Image.fromarray(np.clip(r, 0, 255).astype(np.uint8))
def rockcard(m, o, N=800, head=64):
    M = N-head; im = Image.new('RGB', (N, N), PAPER); im.paste(rock(m, o, M), (head//2, head)); dr = ImageDraw.Draw(im); dr.text((32, 12), 'Rock kinds', font=font(24, 'SemiBold'), fill=INK); x = 32
    for nm, col in ROCK.values(): dr.rectangle([x, 45, x+12, 57], fill=col, outline=(120, 120, 120)); dr.text((x+17, 51), nm, font=font(13), fill=SOFT, anchor='lm'); x += 30+dr.textlength(nm, font=font(13))
    scalebar(dr, M, m['side'], 48, N-20); return im
def base(m, N=800):
    im = paint(m, np.zeros(m['h'].shape), (0, 0, 0), N); return im
TT = {'main': '16 km world: coast, plain, mountains', 'dry': '16 km dry world', 'small': '2 km world'}
if __name__ == '__main__':
    os.makedirs(PICS, exist_ok=True)
    for n in sys.argv[1:] or list(TT):
        d = np.load(f'{HERE}/data/{n}.npz'); t = time.time(); o, pts, m = rules(d); L = m['land']
        print(f'\n== {n}: reach {m["R"]:.0f} m, rules {time.time()-t:.1f} s, land {L.mean():.2f}, T {m["T"][L].mean():.1f} C, rain {m["P"][L].mean():.0f} mm, dryness {np.percentile(m["AI"][L],[5,50,95]).round(2)}, relief {m["h"].min():.0f}..{m["h"].max():.0f}, max area {m["area"].max():.0f} km2, max flow {m["dis"].max():.2f} m3/s')
        for k, tt, hue in SEVEN+[TOTAL]:
            v = o[k][L]; print('  %-9s mean %.2f  >0.5 %3.0f%%  <0.1 %3.0f%%' % (k, v.mean(), 100*(v > .5).mean(), 100*(v < .1).mean()))
        w = o['which'][L]; print('  scarcest need, share of land:', {k: round(float((w == i).mean()), 2) for i, k in enumerate(('water', 'food', 'fuel', 'building', 'land'))})
        print('  points', {k: sum(p[0] == k for p in pts) for k in MARK}); print('  rock', {ROCK[i][0]: round(float((o['rock'][L] == i).mean()), 2) for i in ROCK})
        for i, (y, x) in enumerate(o['first']):
            print('  settlement %d  %.2f' % (i+1, o['total'][y, x]), ' '.join('%s %.2f' % (k[:5], o[k][y, x]) for k, *_ in SEVEN), 'people %.0f' % o['people'][y, x], 'h %.0f' % m['h'][y, x])
        for i, (k, tt, hue) in enumerate(SEVEN): save(card(m, o, pts, k, tt, hue, NOTE[k]), f'{n}-{i+1}-{k}')
        save(card(m, o, pts, 'fields', '2 Food, at the place', SEVEN[1][2], 'The setting "At the place": how good the ground is for fields.'), f'{n}-2b-food-place'); save(card(m, o, pts, 'total', 'Total', TOTAL[2], NOTE['total']), f'{n}-8-total'); save(rockcard(m, o), f'{n}-9-rock'); save(sheet(m, o, pts, TT[n]), f'{n}-0-overview')
