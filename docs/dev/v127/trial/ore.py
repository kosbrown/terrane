# Numbers of geology.md. Uses only random numbers, no data files. One thread.
import numpy as np, math
from statistics import NormalDist
N=NormalDist()
def quint(s):
    z=[-9]+[N.inv_cdf(k/5) for k in range(1,5)]+[9]
    return [(N.cdf(z[k+1]-s)-N.cdf(z[k]-s))*5 for k in range(5)]
F85=quint(.85); F12=quint(1.2)
print('F .85',np.round(F85,2),'F 1.2',np.round(F12,2))
KIN=['layered','limestone','volcanic','folded','granite']
B=np.array([[19,12,1,5,3],[44,7,6,15,8],[33,12,13,19,12]],float)
LO=[.6,.2,.11]
W=np.array([.25,.40,.35])
wm=(B*W[:,None]).sum(0)/100; print('world shares',dict(zip(KIN,np.round(wm,3))))
cum=np.cumsum(B/B.sum(1,keepdims=True),1)
D={ # small, large per 100000 km2 by rock
 'Cu':np.array([20,100,807.5,320,327.5]),'Sn':np.array([0,0,0,0,28.]),'Fe':np.array([320,0,0,325,0.])}
D['Cu']=np.array([20,100,807.5,320,327.5])
LARGE=np.array([0,0,7.5,5,7.5+5.])
h=lambda *a:0
class Lat:
    """square patches with random shift: value uniform; same scale as the cellular patches"""
    def __init__(s,rng,L,size): 
        s.L=L;s.o=rng.random(2)*L;n=int(size/L)+3;s.v=rng.random((n,n))
    def at(s,x,y): return s.v[((x+s.o[0])/s.L).astype(int),((y+s.o[1])/s.L).astype(int)]
def fields(rng,S,x,y):
    r=Lat(rng,30,S).at(x,y); rc=np.where(r<.25,0,np.where(r<.65,1,2))
    own=Lat(rng,11,S); par=Lat(rng,55,S); pick=Lat(rng,11,S); pick.o=own.o
    u=np.where(pick.at(x,y)<.5,par.at(x,y),own.at(x,y))
    k=(u[...,None]>=cum[rc]).sum(-1).clip(0,4)
    keep=1-np.array(LO)[rc]
    out={}
    for m,F in (('Cu',F85),('Sn',F12),('Fe',F85)):
        out[m]=D[m][k]*np.array(F)[(Lat(rng,150,S).at(x,y)*5).astype(int)]*keep
    out['Coal']=(k==0)*(Lat(rng,40,S).at(x,y)<.18)*2000*np.array([.25,1,1])[rc]*keep
    out['Salt']=(k==0)*(Lat(rng,100,S).at(x,y)<.35)*100*keep
    return out
names=['Cu','Sn','Fe','Coal','Salt']
rng=np.random.default_rng(1)
M={'Cu':D['Cu']@wm,'Sn':D['Sn']@wm,'Fe':D['Fe']@wm,'Coal':(B[:,0]*W*np.array([.25,1,1])).sum()/100*.18*2000,'Salt':wm[0]*.35*100}
print('mean per 100000 km2 of land',{k:round(v,1) for k,v in M.items()},round(sum(M.values()),1),'large',round(LARGE@wm,2))
for c,n in enumerate(['plains','hills','mountains']):
    b=B[c]/100; print(n,{'Cu':round(D['Cu']@b,1),'Sn':round(D['Sn']@b,1),'Fe':round(D['Fe']@b,1),'Coal':round(b[0]*360*(.25 if c==0 else 1),1),'Salt':round(b[0]*35,1)})
for S,n,R in ((2,16,20000),(16,48,8000),(100,100,1500),(200,128,1000),(500,250,300),(1000,300,150)):
    lam={k:[] for k in names}
    for _ in range(R):
        g=(np.arange(n)+.5)*S/n; x,y=np.meshgrid(g,g,indexing='ij'); f=fields(rng,S,x,y)
        for k in names: lam[k].append(f[k].mean()*S*S/1e5)
    for k in names: lam[k]=np.array(lam[k])
    lam['All']=sum(lam[k] for k in names)
    for A in (1,10,100):
        print(S,A,' | '.join(f"{k} E={(M[k] if k!='All' else sum(M.values()))*S*S/1e5*A:.3g} p0={100*np.exp(-A*lam[k]).mean():.1f}" for k in names+['All']))
    print('   sampled/exact mean',{k:round(lam[k].mean()/(M[k]*S*S/1e5),2) for k in names},'10-90% of All A=1',np.round(np.percentile(lam['All'],[10,90]),2))
