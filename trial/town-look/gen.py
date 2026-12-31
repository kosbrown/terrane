import math,random,numpy as np
from shapely.geometry import Polygon,LineString,Point,MultiPolygon,box
from shapely.ops import unary_union
from shapely import affinity
from scipy.spatial import Voronoi
def polys(g):
    if g.is_empty: return []
    if g.geom_type=='Polygon': return [g]
    return [p for p in getattr(g,'geoms',[]) if p.geom_type=='Polygon']
def blob(R,r,k=.16,n=72):
    ph=[r.uniform(0,6.28) for _ in range(4)]
    return Polygon([((R*(1+k*math.sin(2*a+ph[0])*.6+k*math.sin(3*a+ph[1])*.6+k*.4*math.sin(5*a+ph[2])))*math.cos(a),(R*(1+k*math.sin(2*a+ph[0])*.6+k*math.sin(3*a+ph[1])*.6+k*.4*math.sin(5*a+ph[2])))*math.sin(a)) for a in np.linspace(0,2*math.pi,n,endpoint=False)])
def cut(p,area,gap,r,depth=0):
    if p.area<area*r.uniform(.7,1.5) or depth>9: return [p]
    q=p.minimum_rotated_rectangle
    if q.geom_type!='Polygon': return [p]
    c=list(q.exterior.coords);e=[(math.dist(c[i],c[i+1]),i) for i in range(2)];L,i=max(e)
    a,b=np.array(c[i]),np.array(c[i+1]);d=(b-a)/max(L,1e-6);n=np.array([-d[1],d[0]]);t=r.uniform(.38,.62)
    ang=r.uniform(-.1,.1);n=np.array([n[0]*math.cos(ang)-n[1]*math.sin(ang),n[0]*math.sin(ang)+n[1]*math.cos(ang)])
    m=np.array(p.centroid.coords[0]);m=m+d*(np.dot(a+d*L*t-m,d));l=LineString([m-n*999,m+n*999])
    g=gap if p.area>area*6 else gap*.12
    from shapely.ops import split
    out=[]
    for s in polys(split(p,l)) if True else []:
        s=s.buffer(-g/2,join_style=2)
        for z in polys(s): out+=cut(z,area,gap,r,depth+1)
    return out
def rect(x,y,l,w,a): return affinity.translate(affinity.rotate(box(-l/2,-w/2,l/2,w/2),a),x,y)
def cross(x,y,s,a): return unary_union([rect(x,y,s*2,s*.72,a),affinity.translate(affinity.rotate(box(-s*.05,-s*.8,s*.6,s*.8),a,origin=(0,0)),x,y)])
def roads(kind,R,r,ang=None):
    k={'hamlet':r.choice([1,2,2]),'village':r.choice([2,2,3,3,4]),'town':3,'city':5}[kind];a0=r.uniform(0,6.28);out=[]
    A=list(ang or []);fix=len(A)
    for i in range(max(0,k-fix)):
        c=[a0+j*.2 for j in range(32)];A.append(max(c,key=lambda q:min([abs((q-b+math.pi)%(2*math.pi)-math.pi) for b in A] or [r.random()]))+r.uniform(-.25,.25))
    for i,a in enumerate(A):
        w=0 if i<fix else r.uniform(-.35,.35);pts=[(0,0)]
        for t in np.linspace(.15,2.6,14): pts.append((R*t*math.cos(a+w*math.sin(t*2)),R*t*math.sin(a+w*math.sin(t*2))))
        out.append(LineString(pts))
    return out
def make(kind,seed,land=None,ang=None):
    r=random.Random(seed);R={'hamlet':55,'village':105,'town':190,'city':330}[kind]
    T=dict(R=R,kind=kind,houses=[],special=[],wall=None,towers=[],gates=[],keep=None,green=[],roads=roads(kind,R,r,ang),square=None)
    if kind in('hamlet','village'):
        used=[];n={'hamlet':9,'village':46}[kind];ways=unary_union([l.buffer(3.2) for l in T['roads']])
        sq=blob(R*(.13 if kind=='village' else .16),r);T['square']=sq
        if kind=='village':
            ch=cross(R*.24,R*.1,8,r.uniform(0,180));
            for k in range(60):
                a=r.uniform(0,6.28);ch=cross(math.cos(a)*R*.27,math.sin(a)*R*.27,8,r.uniform(0,180))
                if not ch.intersects(ways): break
            T['special'].append(ch);used.append(ch.buffer(4))
        tr=0
        while len(T['houses'])<n and tr<6000:
            tr+=1;l=r.choice(T['roads']);s=abs(r.gauss(0,.5))*R+R*.12
            if s>R*1.05: continue
            p,q=l.interpolate(s),l.interpolate(s+1);a=math.degrees(math.atan2(q.y-p.y,q.x-p.x));sd=r.choice([-1,1]);row=r.choice([0,0,1]) if kind=='village' else 0
            o=(9.5+row*14+r.uniform(-1,2))*sd;L,W=r.uniform(9,14),r.uniform(6,8)
            h=rect(p.x-math.sin(math.radians(a))*o,p.y+math.cos(math.radians(a))*o,L,W,a+r.choice([0,0,90])+r.uniform(-7,7));b=h.buffer(1.6)
            if land is not None and not land.contains(b): continue
            if b.intersects(ways) or b.intersects(sq) or any(b.intersects(u) for u in used): continue
            used.append(h);T['houses'].append(h)
        T['green']=[h.buffer(7,join_style=2) for h in T['houses'][::2]]
        return T
    B=blob(R,r,.12)
    if land is not None:
        q=polys(B.intersection(land.buffer(-R*.03)));B=max(q,key=lambda z:z.area)
    k={'town':17,'city':40}[kind];pts=[(0,0)]
    ga=math.pi*(3-5**.5);o=r.uniform(0,6)
    for i in range(1,int(k*2.6)):
        d=R*math.sqrt(i/k)*.93;pts.append((d*math.cos(i*ga+o)+r.gauss(0,R*.035),d*math.sin(i*ga+o)+r.gauss(0,R*.035)))
    V=Voronoi(np.array(pts));W=[]
    for i in range(len(pts)):
        g=V.regions[V.point_region[i]]
        if -1 in g or not g: continue
        p=Polygon(V.vertices[g])
        if p.is_valid and Point(pts[i]).within(B): W.append((i,p.intersection(B.buffer(R*.06) if land is None else B.buffer(R*.06).intersection(land.buffer(-R*.02)))))
    town=unary_union([p for _,p in W]).buffer(.01);town=max(polys(town),key=lambda z:z.area);wall=Polygon(town.exterior).buffer(R*.3).buffer(-R*.3);wall=max(polys(wall if land is None else wall.intersection(land)),key=lambda z:z.area);wall=Polygon(wall.exterior).simplify(R*.035);T['wall']=wall
    ways=unary_union([l.buffer(3.4) for l in T['roads']]);inner=wall.buffer(-9)
    W.sort(key=lambda w:Point(0,0).distance(w[1].centroid));sq=W[0][1].buffer(-3);T['square']=sq.buffer(-R*.012)
    order=[w for w in W[1:]];ci=1
    keep=None
    if kind=='city': keep=max(order,key=lambda w:w[1].centroid.distance(Point(0,0))-abs(w[1].area-R*R*.07)/R/3);order.remove(keep)
    tem=order.pop(0)
    c=tem[1].centroid;s=math.sqrt(tem[1].area)*.24;T['special'].append(cross(c.x,c.y,s,r.uniform(0,180)));T['green'].append(tem[1].buffer(-5).difference(ways))
    if kind=='town': pass
    for i,p in order:
        p=p.intersection(inner).buffer(-2.6,join_style=2).difference(ways);d=p.centroid.distance(Point(0,0))/R if not p.is_empty else 1
        for z in polys(p):
            for h in cut(z,70+90*d*r.uniform(.6,1.3),3.2,r):
                if h.area<16 or r.random()<.03+.12*max(0,d-.45): continue
                T['houses'].append(h)
    if keep:
        kp=keep[1].buffer(-3).intersection(wall);T['green'].append(kp);c=kp.centroid;s=math.sqrt(kp.area)*.2
        T['keep']=(kp.buffer(-5).simplify(3),[rect(c.x,c.y,s*1.5,s*1.5,r.uniform(0,90)),rect(c.x+s*1.3,c.y+s*.5,s*1,s*.6,20)])
    ex=wall.exterior;L=ex.length
    T['gates']=[ex.intersection(l) for l in T['roads']];T['gates']=[g if g.geom_type=='Point' else g.geoms[0] for g in T['gates'] if not g.is_empty]
    T['towers']=[Point(c) for c in list(ex.coords)[:-1]]
    n=0;used=[]
    ow=ways.union(wall.buffer(10))
    for l in T['roads']:
        for _ in range(60):
            s=r.uniform(1.12,1.55)*R;p,q=l.interpolate(s),l.interpolate(s+1);a=math.degrees(math.atan2(q.y-p.y,q.x-p.x));o=r.choice([-1,1])*r.uniform(9,13)
            h=rect(p.x-math.sin(math.radians(a))*o,p.y+math.cos(math.radians(a))*o,r.uniform(9,14),r.uniform(6,8),a+r.uniform(-6,6))
            if land is not None and not land.contains(h): continue
            if h.buffer(1.5).intersects(ow) or any(h.buffer(2).intersects(u) for u in used) or len(used)>k*1.2: continue
            used.append(h)
    T['houses']+=used
    return T
