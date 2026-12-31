from PIL import Image,ImageDraw
import random
from gen import *
C=dict(ground=(214,200,166),road=(236,226,198),house=(150,98,72),h2=(166,112,82),h3=(134,88,68),line=(58,40,32),wall=(66,58,54),green=(150,158,104),special=(92,84,92),square=(238,229,204))
def town(d,T,cx,cy,s,lw=1.0,ss=3,line=True):
    P=lambda g:[(cx+x*s,cy+y*s) for x,y in g.exterior.coords]
    f=lambda g,c,o=None,w=1:[d.polygon(P(p),fill=c,outline=o,width=max(1,int(w))) for p in polys(g)]
    if T['wall']: f(T['wall'],C['ground'])
    else: f(unary_union([h.buffer(9) for h in T['houses']]).buffer(3),C['ground'])
    for g in T['green']: f(g,C['green'] if T['wall'] else (190,186,136))
    if T['square'] is not None: f(T['square'],C['square'])
    for l in T['roads']: d.line([(cx+x*s,cy+y*s) for x,y in l.coords],fill=C['road'],width=max(2,int(5.4*s)),joint='curve')
    r=random.Random(3);o=C['line'] if line else None
    for h in T['houses']: f(h,r.choice([C['house'],C['h2'],C['h3']]),o,lw*ss*.45)
    for h in T['special']: f(h,C['special'],o,lw*ss*.6)
    if T['keep']:
        k,b=T['keep'];d.line(P(k),fill=C['wall'],width=max(2,int(4*s)),joint='curve')
        for q in b: f(q,C['special'],o,lw*ss*.6)
        for x,y in list(k.exterior.coords)[:-1]: R=4.4*s;d.ellipse([cx+x*s-R,cy+y*s-R,cx+x*s+R,cy+y*s+R],fill=C['wall'])
    if T['wall']:
        d.line(P(T['wall']),fill=C['wall'],width=max(2,int(5*s)),joint='curve')
        for p in T['towers']: R=5.4*s;d.ellipse([cx+p.x*s-R,cy+p.y*s-R,cx+p.x*s+R,cy+p.y*s+R],fill=C['wall'])
        for g in T['gates']:
            R=7.5*s;d.rectangle([cx+g.x*s-R,cy+g.y*s-R,cx+g.x*s+R,cy+g.y*s+R],fill=C['wall']);R*=.5;d.rectangle([cx+g.x*s-R,cy+g.y*s-R,cx+g.x*s+R,cy+g.y*s+R],fill=C['road'])
if __name__=='__main__':
    ss=2;W=760;im=Image.new('RGB',(W*4*ss//2*1,W*ss//2*1),(182,184,140));im=Image.new('RGB',(W*2*ss,W*2*ss),(182,184,140));d=ImageDraw.Draw(im)
    for i,(k,sd) in enumerate([('hamlet',4),('village',7),('town',5),('city',11)]):
        T=make(k,sd);t=Image.new('RGB',(W*ss,W*ss),(182,184,140));town(ImageDraw.Draw(t),T,W*ss/2,W*ss/2,W*ss/2/(T['R']*1.3),1,ss);im.paste(t,((i%2)*W*ss,(i//2)*W*ss));print(k,len(T['houses']))
    im.resize((W*2,W*2),Image.LANCZOS).save('kinds.png')
