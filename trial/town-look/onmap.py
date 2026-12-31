import re,csv,numpy as np
from draw import *
Image.MAX_IMAGE_PIXELS=None
W=16384.;ph=[{k:float(v) for k,v in a.items()} for a in csv.DictReader(open('../houses/places.csv'))]
hm=np.asarray(Image.open('../houses/h.png')).astype(float)/65535*3200-600
base=Image.open('../houses/map.png').convert('RGB');sc=4096/W;big=2;im=base.resize((4096*big,)*2,Image.BICUBIC);sc*=big;d=ImageDraw.Draw(im)
svg=open('roads.svg').read();paths=re.findall(r'(?:points|d)="([^"]+)"',svg);vb=[float(x) for x in re.search(r'viewBox="([^"]+)"',svg)[1].split()]
R=[]
for p in paths:
    n=[float(x) for x in re.findall(r'-?\d+\.?\d*(?:e-?\d+)?',p)];R.append([((n[i]-vb[0])/vb[2]*W*sc,(n[i+1]-vb[1])/vb[3]*W*sc) for i in range(0,len(n)-1,2)])
for q in R:
    if len(q)>1: d.line(q,fill=(92,70,50),width=26,joint='curve')
for q in R:
    if len(q)>1: d.line(q,fill=(236,226,198),width=16,joint='curve')
wet=lambda x,y:hm[min(4095,max(0,int(y/4)))][min(4095,max(0,int(x/4)))]<1
demo={0:('city',11,1.7),1:('town',5,2.2),3:('town',9,2.2)}
i=0
for k,a in enumerate(ph):
    if a['class']>303 or a['people']<1: continue
    kind,seed,m=demo.get(k,('village' if a['people']>=150 else 'hamlet',k+20,2.6 if a['people']>=150 else 3.2));x,y=a['x'],W-a['y']
    Rm={'hamlet':55,'village':105,'town':190,'city':330}[kind];c=Rm*3*m/44
    land=unary_union([box(u*c/m,v*c/m,(u+1.02)*c/m,(v+1.02)*c/m) for u in range(-22,22) for v in range(-22,22) if not wet(x+(u+.5)*c,y+(v+.5)*c)]).buffer(c/m).buffer(-c/m*1.4)
    land=max(polys(land),key=lambda z:z.area);ang=[]
    for q in R:
        for (x1,y1),(x2,y2) in zip(q,q[1:]):
            d1,d2=math.hypot(x1/sc-x,y1/sc-y),math.hypot(x2/sc-x,y2/sc-y);L=Rm*m*1.15
            if (d1<L)!=(d2<L):
                t=(L-d1)/(d2-d1);b=math.atan2((y1+(y2-y1)*t)/sc-y,(x1+(x2-x1)*t)/sc-x)
                if all(abs((b-e+math.pi)%(2*math.pi)-math.pi)>.45 for e in ang): ang.append(b)
    t=make(kind,seed,land,ang)
    n=len(ang);t['roads']=[LineString([c for c in l.coords if math.hypot(*c)<=t['R']*(1.18 if e<n else .98)]) for e,l in enumerate(t['roads'])];t['roads']=[l.intersection(land) if e>=n else l for e,l in enumerate(t['roads'])];t['roads']=[l for l in t['roads'] if l.geom_type=='LineString' and not l.is_empty]
    town(d,t,x*sc,y*sc,sc*m,1,2,line=False)
im.crop((0,1700*2//2,6800,1700+6000)).resize((1700,1500),Image.LANCZOS).save('onmap.png')
im.save('full.png');base.crop((0,850,3400,3850)).resize((1700,1500),Image.LANCZOS).save('before.png')
