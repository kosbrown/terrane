/* Terrane roadmap land: a WebGL2 compositor for one photographic side view that grows. See ENGINE.md.
   makeScene(canvas, onFrame, basePath) -> {P,G,set,home,pause,at,kick,ready} or null without WebGL2.
   basePath: folder with parts.json, or {base:'folder/', parts:[...]} when the table is already in the page. */
window.makeScene=function(cv,onFrame,basePath){
'use strict';
const O=window.makeScene.options||{},gl=cv.getContext('webgl2',{alpha:false,antialias:false,depth:false,powerPreference:'high-performance',preserveDrawingBuffer:!!O.keep});
if(!gl)return null;
const calm=matchMedia('(prefers-reduced-motion:reduce)').matches,cl=(x,a=0,b=1)=>Math.min(b,Math.max(a,x)),ss=(a,b,x)=>{x=cl((x-a)/(b-a));return x*x*(3-2*x)},mix=(a,b,t)=>a+(b-a)*t;
/* ---------- world ---------- */
const WX0=8,WX1=1912,WY0=-20,WY1=1400,PC=[960,2852],PR=2200;
/* ---------- values: critically damped, so every move starts and ends softly ---------- */
const P={lava:1,wave:1,swift:0,years:0,plates:0,drift:0,hour:15,cloud:0,look:0,water:.68,bend:0,ma:0,x:960,y:540,w:1920,h:1080},G={...P},V={};
const SP={x:3.4,y:3.4,w:3.2,h:3.2,years:1.5,hour:3.2,drift:2.4,ma:1.5,look:2.2,water:3,bend:2.3,swift:4,plates:2.6,cloud:2,lava:2.6,wave:3},LG={w:1,h:1};
for(const k in P)V[k]=0;
function move(dt){let busy=false;for(const k in P){const lg=LG[k],g=lg?Math.log(G[k]):G[k];let p=lg?Math.log(P[k]):P[k];const w=SP[k],d=p-g;
  if(Math.abs(d)<1e-4*(k==='x'||k==='y'?100:1)&&Math.abs(V[k])<1e-3){P[k]=G[k];V[k]=0;continue}
  busy=true;const e=Math.exp(-w*dt),c=V[k]+w*d;p=g+(d+c*dt)*e;V[k]=(V[k]-w*c*dt)*e;P[k]=lg?Math.exp(p):p}return busy}
/* ---------- shaders ---------- */
const VS=`#version 300 es
precision highp float;layout(location=0)in vec2 a;layout(location=1)in vec2 b;
uniform vec4 uR,uE,uC;uniform vec3 uBend;uniform vec2 uPar,uRise;uniform float uStrip;out vec2 v,w;
vec2 pt(vec2 p){float k=uBend.x/${PR}.;if(k<1e-7)return p;float cy=652.+1./k,t=(p.x-960.)*k,r=1./k+(652.-p.y);return vec2(960.+r*sin(t),cy-r*cos(t));}
void main(){vec2 p;if(uStrip>.5){p=a;v=b;w=a;}else{p=mix(uR.xy-uE.xy,uR.zw+uE.zw,a);v=(p-uR.xy)/(uR.zw-uR.xy);w=p;}
 if(uRise.y>.0)p.y=uRise.x-(uRise.x-p.y)*mix(1.,uRise.y,smoothstep(1180.,1470.,p.x));
 p=pt(p+uPar);gl_Position=vec4((p-uC.xy)*uC.zw,0,1);}`;
const FH=`#version 300 es
precision highp float;precision highp int;in vec2 v,w;out vec4 o;
uniform sampler2D uA,uB1,uB2,uB3,uD,uX,uN;uniform vec4 uHas,uW,uR,uZ,uV,uU,uF;uniform vec3 uSun,uSky,uGrow;uniform vec4 uDR;uniform vec3 uTi[3];uniform float uHT,uFe,T,uPx,uDark,uEmit,uNite;
/* uHas: dawn, dusk, night, data   uW: day, dawn, dusk, night   uZ: lod of the lights, fade, flash, flash x   uV,uU,uF: effect values */
float hs(vec2 p){p=fract(p*vec2(.1031,.1030));p+=dot(p,p.yx+33.33);return fract((p.x+p.y)*p.x*7.13);}
float n2(vec2 p){vec2 i=floor(p),f=p-i;f=f*f*(3.-2.*f);return texture(uN,(i+f+.5)/256.).r;}
float fb(vec2 p){return n2(p)*.5+n2(p*2.03+17.3)*.25+n2(p*4.1+5.1)*.14+n2(p*8.3+9.7)*.11;}
float ss(float a,float b,float x){x=clamp((x-a)/(b-a),0.,1.);return x*x*(3.-2.*x);}
/* data pictures may cover another rectangle than their color picture */
vec2 dq(vec2 p){return (p-uDR.xy)/(uDR.zw-uDR.xy);}
float inq(vec2 q){return step(0.,min(min(q.x,q.y),min(1.-q.x,1.-q.y)));}
float lum(vec3 c){return dot(c,vec3(.3,.59,.11));}
vec3 grade(vec3 x){x=max(x,0.)*.72;x=clamp(x*(2.51*x+.03)/(x*(2.43*x+.59)+.14),0.,1.);x=pow(x,vec3(1./2.2));return mix(vec3(lum(x)),x,.94);}
/* the light of another hour made from the day picture, used while the real one is missing */
vec3 dawn(vec3 d){return d*mix(vec3(.60,.60,.76),vec3(1.0,.80,.74),ss(.2,.7,lum(d)))*.92;}
vec3 dusk(vec3 d){return d*mix(vec3(.50,.45,.60),vec3(1.20,.80,.54),ss(.12,.60,lum(d)))*.98;}
vec3 nite(vec3 d){float l=lum(d);return mix(vec3(l),d,.45)*vec3(.17,.24,.40)*(.55+.75*l);}
vec4 lay(vec2 q){vec4 c=texture(uA,q);vec3 d=c.rgb/max(c.a,.004),r=d*uW.x;
 if(uW.x<.999){vec4 l=textureLod(uA,q,uZ.x);vec3 k=clamp((d+.03)/(l.rgb/max(l.a,.004)+.03),.35,2.6);
  if(uW.y>0.){vec4 t=texture(uB1,q);r+=uW.y*(uHas.x>.5?t.rgb/max(t.a,.004)*k:uHT>.5?d*uTi[0]:dawn(d));}
  if(uW.z>0.){vec4 t=texture(uB2,q);r+=uW.z*(uHas.y>.5?t.rgb/max(t.a,.004)*k:uHT>.5?d*uTi[1]:dusk(d));}
  if(uW.w>0.){vec4 t=texture(uB3,q);r+=uW.w*(uHas.z>.5?t.rgb/max(t.a,.004)*k:uHT>.5?d*uTi[2]:mix(d,nite(d),uNite));}}
 return vec4(r,c.a);}
vec3 env(vec3 c){float g=lum(c);c=mix(c,vec3(g)*vec3(.93,1.,1.07),uDark*.35)*(1.-uDark*.30);return c+(mix(c,vec3(g),.65)*1.5+.05*g)*uZ.z*vec3(.75,.85,1.1)*(.35+.65*exp(-pow((w.x-uZ.w)/520.,2.)));}
/* measured in look.png: deep red, dull orange, amber; only the hottest cores get near white */
vec3 fire(float h){vec3 c=mix(vec3(.13,.030,.020),vec3(.23,.020,.012),ss(.05,.16,h));c=mix(c,vec3(.50,.046,.012),ss(.13,.27,h));c=mix(c,vec3(.75,.225,.022),ss(.23,.42,h));c=mix(c,vec3(.875,.47,.036),ss(.36,.64,h));c=mix(c,vec3(.945,.68,.10),ss(.60,.90,h));return mix(c,vec3(1.,.88,.46),ss(.88,1.,h));}
/* moving heat: the baked crust pattern is carried along the flow in two phases that hide each other's jump */
vec2 heat(sampler2D D,vec2 q,vec2 sz){vec3 b=texture(D,q).rgb;vec2 f=(b.yz*255.-128.)/127.;float sp=length(f);
 float t=T*.21+n2(w/70.)*2.,a=fract(t),c=fract(t+.5),m=abs(1.-2.*a);vec2 L=f*30./sz;
 float h=mix(texture(D,q-L*(a-.5)).r,texture(D,q-L*(c-.5)).r,m);
 vec2 fw=f*30.;float cr=mix(fb((w-fw*(a-.5))/7.),fb((w-fw*(c-.5))/7.+31.),m),bg=mix(fb((w-fw*(a-.5))/26.+7.),fb((w-fw*(c-.5))/26.+47.),m);
 float M=ss(.12,.34,b.r);h=max(h,b.r*.55);
 h*=1.+.9*(cr-.5)*(1.-.5*h)+.55*(bg-.5);h-=.16*ss(.54,.68,cr)*ss(.75,.3,h)*min(1.,sp*2.+.35);
 h*=1.+.05*sin(T*1.7+w.x*.02+bg*9.);return vec2(clamp(h,.05,1.),M);}
/* while the land bends into the planet its borders dissolve */
float edge(){return uFe<=0.?1.:mix(1.,ss(0.,330.,w.x)*ss(1920.,1590.,w.x)*ss(1300.,820.,w.y),uFe);}
#define OUT(c,al) {float A_=(al)*uZ.y*edge();o=vec4((c)*A_,A_);}
`;
const FS={
layer:`void main(){vec2 q=v;if(v.y>1.){float h=uR.w-uR.y,k=abs(mod(w.y-uR.w,190.)-95.);q.y=1.-(95.-k+1.)/h;}/* below the picture only its lowest 95 units go on, folded */vec4 c=lay(q);vec3 r=env(c.rgb);if(v.y>1.)r*=exp(-(w.y-uR.w)/130.);if(uEmit>.5)r*=0.;OUT(r,c.a)}`,
sky:`uniform vec4 uQ;vec3 g3(vec3 a,vec3 b,vec3 c,float y){return mix(mix(a,b,ss(0.,.62,y)),c,ss(.45,1.,y));}
void main(){vec2 p=uQ.xy+(v-.5)*uQ.zw,q=(p-uR.xy)/(uR.zw-uR.xy);float up=max(0.,-p.y);q.y=clamp(q.y,.002,.998);q.x=clamp(q.x,.001,.999);
 vec3 d=mix(texture(uA,q).rgb,textureLod(uA,vec2(q.x,.004),5.).rgb,ss(0.,90.,up))*exp(-up/900.);float y=clamp(p.y/460.,0.,1.),sx=exp(-pow((p.x+60.)/900.,2.));vec3 dt=d-textureLod(uA,q,6.).rgb,r=d*uW.x;
 r+=uW.y*(uHas.x>.5?texture(uB1,q).rgb:g3(vec3(.17,.26,.40),vec3(.50,.50,.60),mix(vec3(.80,.66,.62),vec3(1.,.80,.62),sx),y)+dt*.7);
 r+=uW.z*(uHas.y>.5?texture(uB2,q).rgb:g3(vec3(.10,.14,.27),vec3(.42,.31,.38),mix(vec3(.72,.44,.36),vec3(1.,.66,.34),sx),y)+dt*.8);
 r+=uW.w*(uHas.z>.5?texture(uB3,q).rgb:g3(vec3(.012,.018,.042),vec3(.035,.055,.105),vec3(.085,.115,.175),y)+dt*.12);
 float st=0.;vec2 sp=p;for(int i=0;i<2;i++){float gz=(i==0?19.:31.)*max(1.,uPx/.9);vec2 g=sp/gz,id=floor(g);float h=hs(id+float(i)*71.);vec2 c=.2+.6*vec2(hs(id+3.1),hs(id+7.7));float R=length(fract(g)-c)*gz,e=max(uPx,.55);st+=step(.80,h)*exp(-pow(R/e,2.))*(.35+.65*hs(id+9.))*(.75+.25*sin(T*(1.+2.*h)+h*90.));}
 vec3 sr=st*vec3(.80,.87,1.);float cv=uDark;r=mix(r,vec3(lum(r))*vec3(.60,.69,.80),cv*.72*ss(1.05,.15,y))*(1.-.18*cv);
 r+=uZ.z*vec3(.06,.075,.11)*exp(-pow((p.x-uZ.w)/600.,2.));r+=sr*uW.w*(uHas.z>.5?0.:1.)*(1.-.85*cv)*ss(1.,.35,y)*.8;
 vec3 space=vec3(.010,.014,.024)+sr*.55;r=mix(r,space,uV.x);o=vec4(r,0.);}`,
sea:`void main(){vec2 dv=dq(w);vec3 D=texture(uD,dv).rgb;D.r*=inq(dv);float g=uHas.w>.5?D.b:clamp((652.-w.y)/194.,0.,1.),ps=mix(1.,.34,sqrt(g)),am=uV.x,far=ss(1.,.35,g);
 vec2 a=vec2(w.x-960.,(w.y-452.)*3.2)/ps;a.x+=a.y*.10;/* wave rows get smaller to the horizon */
 float s1=n2(vec2(a.x/19.+T*.42,a.y/17.-T*.50)),s2=n2(vec2(a.x/12.-T*.38,a.y/8.-T*.72)+40.),s3=n2(vec2(w.x/90.+T*.07,w.y/16.-T*.09)+90.),sl=(s1-.5)*.6+(s2-.5)*.4;
 vec2 q=v+vec2(sl*4.2,(s1-s2)*1.7)*ps*am/(uR.zw-uR.xy);vec4 c=lay(q);float A=texture(uA,v).a*(uV.y>.5?D.r:1.);if(A<.004)discard;vec3 r=c.rgb*(1.+am*(sl*.62*far+(s3-.5)*.20*far));
 float px=max(1.,uPx*1.3),col=exp(-pow((w.x-62.)/mix(92.,165.,g),2.)),gl=n2(vec2(w.x/max(3.6*ps,px)+T*.9,w.y/max(1.5*ps,px)-T*.8))*n2(vec2(w.x/max(5.3*ps,px)-T*.7,w.y/max(2.1*ps,px)+T*.6)+11.);
 gl=ss(.47,.70,gl+.20*(s3-.5)+.24*sl+.10*(col-.75));vec3 lc=uW.x*vec3(1.,.93,.80)*.8+uW.y*vec3(1.,.74,.60)*.9+uW.z*vec3(1.,.60,.30)*1.15+uW.w*vec3(.42,.52,.70)*.35;
 r+=lc*gl*col*.70*mix(.35,1.,am)*mix(.45,1.,far)*(1.-.8*uDark)+lc*col*.07*(uW.y+uW.z);
 if(uHas.w>.5){float b=exp(-D.g*160./7.)*ss(0.,.10,w.x/1920.),fn=n2(w/vec2(5.,2.4)+vec2(T*.12,0.)),wv=sin(b*7.+T*.75+n2(w/vec2(30.,12.))*4.);r=mix(r,mix(vec3(.86,.90,.90),vec3(.16,.21,.30),uW.w)*(1.-.4*uDark),am*b*ss(.25,.95,wv*.5+fn)*.55*ss(.12,.7,b));}
 if(uEmit>.5)r*=0.;OUT(env(r),A)}`,
water:`float cau(vec2 p,float t){vec2 i=p;float c=1.;for(int n=0;n<4;n++){float s=t*(1.-3.5/float(n+1));i=p+vec2(cos(s-i.x)+sin(s+i.y),sin(s-i.y)+cos(s+i.x));c+=1./length(vec2(p.x/(sin(i.x+s)/.005),p.y/(cos(i.y+s)/.005)));}c/=4.;c=1.17-pow(c,1.4);return pow(abs(c),8.);}
void main(){vec3 D;float dw=max(0.,w.y-652.);D=uHas.w>.5?texture(uD,dq(w)).rgb:vec3(1.,.16,exp(-dw/45.)*.75);float ex=uHas.w>.5?1.:texture(uA,v).a,am=.35+.65*uV.x,zd=D.g*255.;vec4 c=lay(v+vec2(sin(w.y*.13+T*.8),0.)*.5*am*ss(4.,30.,dw)/(uR.zw-uR.xy));vec3 r=c.rgb;
 float sx=w.x-.62*dw,ry=n2(vec2(sx/21.+T*.10,T*.13))*.6+n2(vec2(sx/8.5-T*.13,T*.21+7.))*.4;float li=uW.x+uW.y*.7+uW.z*.75+uW.w*.12;
 r*=1.+(ry-.48)*1.5*exp(-dw/75.)*am;r+=vec3(.16,.42,.44)*ss(.52,.80,ry)*exp(-dw/60.)*.45*li*am;
 if(w.x>420.){OUT(env(c.rgb)*(uEmit>.5?0.:1.),D.r*ex)return;}float k=cau(mod(vec2(w.x+zd*.35,(w.y+zd*.5)*1.6)/7.5,6.2832)-250.,T*.55);r+=vec3(.55,.80,.72)*min(k,1.2)*D.b*.62*li*am;
 float ln=652.6+uV.x*(n2(vec2(w.x/16.+T*.8,T*.4))-.5)*2.6;float e=max(uPx,.55);r=mix(r,mix(vec3(.70,.88,.88),vec3(.16,.24,.33),uW.w),exp(-pow((w.y-ln)/e,2.))*.85);r+=vec3(.18,.38,.38)*li*exp(-max(0.,w.y-ln)/3.2)*.5;
 if(uEmit>.5)r*=0.;OUT(env(r),D.r*ex)}`,
lava:`void main(){vec2 h=heat(uD,v,uR.zw-uR.xy);float L=ss(0.,.85,uV.x),H=h.x*mix(.10,1.,L);vec3 c=fire(H);c=mix(vec3(.075,.062,.060)*(1.+.5*n2(w/3.))*(1.-.7*uW.w),c,ss(.0,.35,L));
 if(uEmit>.5){o=vec4(c*vec3(1.,.74,.45)*ss(.16,.60,H)*h.y*L*uZ.y,h.y*h.y*uZ.y);return;}OUT(c,h.y*mix(.72,1.,L))}`,
/* lava streams: color picture + data (R way from the crater 0..1, G 1 in the middle, B crust) */
stream:`void main(){vec4 c=texture(uA,v);if(c.a<.004)discard;vec3 b=c.rgb/c.a,D=texture(uD,dq(w)).rgb;float h=dot(b,vec3(.32,.85,0.)),s=D.r*406.,L=ss(0.,.85,uV.x);
 float t=T*mix(9.,3.2,D.r),n=fb(vec2((s-t)/7.,D.g*2.2+n2(w/9.)*1.4)),m=n2(vec2((s-t*1.25)/19.,3.));h*=1.+(1.1*(n-.5)+.55*(m-.5))*ss(.0,.35,D.g);h-=.12*ss(.56,.70,n)*ss(.9,.3,h);h=clamp(h,.05,1.)*(1.+.04*sin(T*1.9+s*.06));
 float fr=ss(D.r-.10,D.r+.02,uV.x*1.15);vec3 k=mix(vec3(.085,.070,.066)*(.7+.6*n)*(1.-.7*uW.w),fire(h),fr);if(uEmit>.5){o=vec4(k*vec3(1.,.74,.45)*ss(.16,.60,h)*c.a*fr*uZ.y,c.a*c.a*uZ.y);return;}OUT(k,c.a*mix(.8,1.,fr))}`,
/* magma: color picture + data (RG flow, B heat); its dark contact rock stays as it is */
magma:`void main(){vec2 sz=uR.zw-uR.xy;vec4 c=texture(uA,v);if(c.a<.004)discard;vec3 b=c.rgb/c.a,D=texture(uD,dq(w)).rgb;vec2 f=(D.rg*255.-128.)/127.;f*=30.;float t=T*.20+n2(w/70.)*2.,a=fract(t),e=fract(t+.5),m=abs(1.-2.*a);
 vec4 q0=texture(uA,v-f*(a-.5)/sz),q1=texture(uA,v-f*(e-.5)/sz);const vec3 K=vec3(.32,.85,0.);float h0=dot(b,K),h=mix(dot(q0.rgb/max(q0.a,.05),K),dot(q1.rgb/max(q1.a,.05),K),m);h=mix(h,h0,.42);
 float cr=mix(fb((w-f*(a-.5))/8.),fb((w-f*(e-.5))/8.+31.),m),bg=mix(fb((w-f*(a-.5))/30.+7.),fb((w-f*(e-.5))/30.+47.),m);h*=.97+.75*(cr-.5)+.95*(bg-.5);h=clamp(h,.04,1.)*(1.+.04*sin(T*1.5+bg*9.));
 float M=ss(.10,.24,h0),L=ss(0.,.85,uV.x);vec3 k=mix(vec3(.075,.062,.060)*(.7+.6*cr)*(1.-.7*uW.w),fire(h),L);k=mix(b*mix(vec3(1.),vec3(.95,.62,.55),uW.w)+vec3(.13,.022,.004)*uW.w*L*ss(.5,1.,c.a),k,M);if(uEmit>.5){o=vec4(k*vec3(1.,.74,.45)*ss(.16,.60,h)*M*c.a*L*uZ.y,M*c.a*uZ.y);return;}OUT(k,c.a)}`,
/* a cave with its water in one picture, data R opening, G water, B way in from the wall */
cave2:`void main(){vec2 sz=uR.zw-uR.xy;vec3 D=texture(uD,dq(w)).rgb;float op=mix(uV.x,ss(1.-uV.x*1.12,1.-uV.x*1.12+.12,D.b+.001),step(.5,D.r));vec2 q=v;float wv=n2(vec2(w.x/9.+T*.35,w.y*.9-T*.5))-.5;q.x+=wv*2.2*D.g/sz.x;vec4 c=lay(q);vec3 r=c.rgb;r+=D.g*vec3(.08,.30,.34)*max(0.,n2(vec2((w.x-.5*(w.y-846.))/12.+T*.12,T*.15))-.42)*.9+vec3(.30,.70,.76)*exp(-pow((w.y-846.4)/max(uPx,.6),2.))*step(.3,D.r)*(.35+wv*.6);if(uEmit>.5)r*=0.;OUT(r,c.a*op)}`,
/* fields and roads spread from the village */
grow:`void main(){vec4 c=lay(v);float d=length((w-vec2(1128.,612.))*vec2(1.,2.6))/330.,k=clamp(d*.75+n2(w/vec2(26.,9.))*.25,0.,1.)*.62;if(uEmit>.5)c.rgb*=0.;OUT(env(c.rgb),c.a*ss(k,k+.12,uV.x*.86))}`,
/* finished smoke picture instead of a light picture */
plume:`void main(){vec2 sz=uR.zw-uR.xy;float hy=clamp((uR.w-w.y)/sz.y,0.,1.);vec2 f=normalize(mix(vec2(.10,-1.),vec2(1.,-.62),ss(.05,.75,hy)))*30.;f+=(vec2(fb(w/55.+T*.03),fb(w/55.+50.-T*.03))-.5)*46.;float t=T*.13,a=fract(t),b=fract(t+.5),m=abs(1.-2.*a);
 vec4 c=mix(texture(uA,v-f*(a-.5)/sz),texture(uA,v-f*(b-.5)/sz),m);if(c.a<.003)discard;vec3 k=c.rgb/c.a,r=k*(uW.x+(uHT>.5?uW.y*uTi[0]+uW.z*uTi[1]+uW.w*uTi[2]:uW.y*vec3(.86,.72,.78)+uW.z*vec3(1.,.70,.54)+uW.w*vec3(.24,.31,.44)));r+=vec3(1.,.24,.05)*uV.x*exp(-hy*7.)*mix(.05,.55,uW.w)*(1.+.12*sin(T*2.3)*sin(T*1.31));if(uEmit>.5)r*=0.;OUT(r+uZ.z*.12,c.a*mix(.30,1.,uV.x))}`,
smoke:`void main(){vec2 sz=uR.zw-uR.xy;float hy=clamp((uR.w-w.y)/sz.y,0.,1.);vec2 f=normalize(mix(vec2(.10,-1.),vec2(1.,-.62),ss(.05,.75,hy)))*30.;f+=(vec2(fb(w/55.+T*.03),fb(w/55.+50.-T*.03))-.5)*46.;
 float t=T*.13,a=fract(t),b=fract(t+.5),m=abs(1.-2.*a);vec4 c=mix(texture(uA,v-f*(a-.5)/sz),texture(uA,v-f*(b-.5)/sz),m);float al=c.a;if(al<.003)discard;c.rgb/=al;
 float am=mix(.30,1.,uV.x);al=ss(.0,1.,al*1.25)*.92*am;vec3 r=grade(pow(c.r,1.25)*uSun+c.g*uSky*.95+c.b*uV.x*vec3(1.5,.30,.045)*(.25+.5*c.g)*(1.+.12*sin(T*2.3)*sin(T*1.31)));
 if(uEmit>.5)r*=0.;OUT(r+uZ.z*.12,al)}`,
storm:`void main(){vec2 sz=uR.zw-uR.xy,q=v;vec2 cu=vec2(fb(w/120.+vec2(T*.020,0.))-.5,fb(w/120.+vec2(40.,T*.018))-.5);q+=cu*vec2(26.,16.)/sz;vec4 c=texture(uA,q);float a=c.a;if(a<.004)discard;c.rgb/=a;
 float ev=fb(w/70.+vec2(-T*.035,T*.012)),lo=(1.-uV.x)*1.05;a=ss(lo,lo+.75,a*(.80+.45*ev));a*=ss(0.,.10,v.x)*ss(1.,.90,v.x);
 float dt=fb(w/22.+cu*3.+T*.015)-.5;float by=ss(.35,.95,v.y);vec3 r=pow(clamp(c.r*(1.+.35*dt),0.,1.),1.35)*uSun*1.45*(1.-.55*by)+c.g*(1.+.5*dt)*uSky*(1.15-.35*by)+vec3(.004,.005,.007);
 float fl=uZ.z*exp(-pow((w.x-uZ.w)/330.,2.));r+=fl*(c.b*.9+.12)*vec3(.62,.74,1.05)*1.25;r=grade(r);if(uEmit>.5)r=vec3(.5,.6,.9)*fl*c.b*.14;OUT(r,a*uV.y)}`,
rain:`float vl(vec2 p,float s){float g=n2(vec2(p.x/s,p.y/(s*26.)-T*(5.2/s)*.55));return g;}
void main(){float sl=.15;vec2 p=vec2(w.x+sl*w.y,w.y);float c=uV.x,near=uV.y;float ms=ss(.36,.70,n2(vec2((w.x-uV.z)/260.,3.))*.55+n2(vec2((w.x-uV.z)/95.,8.))*.25+c*.34)*ss(uR.y,uR.y+70.,w.y)*ss(uR.w,uR.w-150.,w.y);
 float k;if(near<.5)k=.30+.55*vl(p,34.)+.28*(vl(p,6.)-.5)+.22*(vl(p,2.6)-.5);else{k=0.;for(int i=0;i<3;i++){float s=1.6+float(i)*1.1,L=34.+float(i)*20.;float id=floor(p.x/s),h=hs(vec2(id,float(i)*7.+1.));float y=p.y/L-T*(6.5+2.5*h)-h*40.;float r=hs(vec2(id,floor(y)));float f=fract(y);k+=step(.80,r)*ss(0.,.75,f)*ss(1.,.93,f)*exp(-pow((fract(p.x/s)-.5)*s/max(uPx*.6,.30),2.))*.8;}k*=.55;}
 vec3 r=(uW.x*vec3(.52,.58,.64)+uW.y*vec3(.44,.45,.52)+uW.z*vec3(.47,.40,.42)+uW.w*vec3(.075,.10,.15))*(near>.5?1.35:.92)+uZ.z*vec3(.25,.3,.4)*exp(-pow((w.x-uZ.w)/420.,2.));if(uEmit>.5)r*=0.;OUT(r,clamp(k*ms*c*uF.x,0.,.85))}`,
bolt:`float pa(float y,float s){float t=(y-uR.y)/(uR.w-uR.y);return (n2(vec2(y/44.,s))-.5)*34.*ss(0.,.25,t)+(n2(vec2(y/13.,s+3.))-.5)*13.+(n2(vec2(y/4.3,s+5.))-.5)*4.;}
void main(){float cx=.5*(uR.x+uR.z),y=w.y,t=(y-uR.y)/(uR.w-uR.y),s=uV.y,e=max(uPx*.75,.55);float x0=pa(y,s)-pa(uR.y,s)*(1.-t),d=abs(w.x-cx-x0);float c=exp(-pow(d/e,2.)),g=exp(-d/5.)*.35+exp(-d/26.)*.13;
 for(int i=0;i<3;i++){float ys=.18+.2*float(i)+.1*hs(vec2(s,float(i))),dr=(hs(vec2(s,float(i)+9.))>.5?1.:-1.)*(.22+.34*hs(vec2(float(i),s)));if(t>ys){float yy=(t-ys)*(uR.w-uR.y),xb=pa(uR.y+ys*(uR.w-uR.y),s)-pa(uR.y,s)*(1.-ys)+dr*yy+(n2(vec2(y/9.,s+20.+float(i)))-.5)*14.*ss(0.,20.,yy),db=abs(w.x-cx-xb),f=ss(.34,.05,t-ys);c=max(c,exp(-pow(db/(e*.7),2.))*f*.65);g+=exp(-db/4.)*.12*f;}}
 float f=uV.x*ss(0.,.10,t)*ss(1.,.92,t);o=vec4((vec3(.93,.96,1.)*c+vec3(.42,.55,1.)*g)*f*uZ.y,0.);}`,
city:`void main(){vec3 D=texelFetch(uD,ivec2(clamp(v,0.,.9999)*vec2(textureSize(uD,0))),0).rgb;float y=uV.x,on=uHas.w>.5?ss(D.r-.004,D.r+.022,y*1.03)*(D.g>.99?1.:1.-ss(D.g-.01,D.g+.02,y)):y;vec4 c=lay(v);if(uEmit>.5){OUT(vec3(0.),c.a*on)return;}OUT(env(c.rgb),c.a*on)}`,
lights:`void main(){vec3 D=texelFetch(uD,ivec2(clamp(v,0.,.9999)*vec2(textureSize(uD,0))),0).rgb;float on=uHas.w>.5?ss(D.r-.004,D.r+.022,uV.x*1.03):uV.x;vec3 c=texture(uA,v).rgb;float id=hs(floor(w/2.2));float n=ss(id*.75,id*.75+.2,uW.w+.55*uW.z+.35*uW.y);o=vec4(c*on*n*(.86+.14*sin(T*.7+id*60.))*(uEmit>.5?.9:1.15)*uZ.y,0.);}`,
cave:`void main(){vec3 D=texture(uD,v).rgb;vec2 sz=uR.zw-uR.xy;float op=ss(D.r*.92,D.r*.92+.09,uV.x*1.02);if(op<.003)discard;vec4 c=lay(v);vec3 r=c.rgb;
 float yl=mix(uV.z,uV.w,uV.y),dp=D.b*42.,st=min(7.,dp*.14)*ss(0.,.05,uV.y);float rp=(n2(vec2(w.x/9.+T*.35,w.y*1.3-T*.5))-.5)+(n2(vec2(w.x/3.6-T*.5,w.y*2.1+T*.4))-.5)*.6;
 float li=.55+.45*uV.x;vec2 cp=vec2(w.x/15.+n2(vec2(w.y/14.,T*.3))*1.2,w.y/9.-T*.12);float cs=pow(max(0.,1.-abs(n2(cp)-n2(cp*1.3+vec2(T*.16,9.)))*1.8),6.);r+=r*vec3(.35,.85,.95)*max(cs,0.)*.40*exp(-max(0.,yl-w.y)/38.)*step(w.y,yl);
 if(w.y>yl-st&&D.g>.4&&uV.y>.001){float wm=ss(.4,.7,D.g);vec3 q;
  if(w.y<yl){float t=(yl-w.y)/max(st,.1);vec2 rf=v;rf.y=(2.*(yl-st)-w.y-(1.-t)*26.-uR.y)/sz.y;rf.x+=rp*2.4*(1.4-t)/sz.x;vec4 m=texture(uA,rf);q=mix(vec3(.030,.17,.21),m.rgb/max(m.a,.02)*step(.05,m.a)*vec3(.72,.95,1.),.62)+vec3(.10,.30,.33)*max(0.,rp)*.35;}
  else{float d=w.y-yl;vec2 rf=v+vec2(rp*1.6/sz.x,0.);vec3 b=texture(uA,rf).rgb/max(texture(uA,rf).a,.05);q=b*exp(-(d+4.)*vec3(.085,.030,.024))*vec3(.60,1.,1.02)+mix(vec3(.020,.30,.36),vec3(.006,.085,.13),1.-exp(-d/22.))*(.72+.28*n2(vec2((w.x-.4*d)/15.+T*.12,T*.1)));}
  float e=max(uPx*.9,.55);q+=vec3(.42,.86,.92)*exp(-pow((w.y-yl)/e,2.))*(.60+.5*rp)+vec3(.10,.34,.38)*exp(-abs(w.y-yl)/2.6)*.5;r=mix(r,q,wm);}
 if(uEmit>.5){o=vec4(0.,0.,0.,c.a*op*uZ.y);return;}OUT(r,c.a*op)}`,
/* dissolve for the plates pictures: the ground opens from the coast */
wipe:`void main(){vec4 c=lay(v);float k=v.x*.55+fb(w/80.)*.45,m=ss(k-.02,k+.10,uV.x*1.2);if(uEmit>.5)c.rgb*=0.;OUT(env(c.rgb),c.a*m)}`,
slab:`void main(){vec4 c=lay(vec2(v.x-uV.y,v.y));float en=ss(0.,.03,uV.z)*1.;vec3 r=env(c.rgb);float dp=ss(760.,1500.,w.y);r=mix(r,r*vec3(1.05,.62,.48),dp*.6);if(uEmit>.5)r*=0.;float k=w.x/1920.*.55+.22;OUT(r,c.a*ss(k-.02,k+.10,uV.x*1.2))}`,
melt:`void main(){vec2 h=heat(uD,v,uR.zw-uR.xy);vec3 c=fire(h.x);float f=h.y*uV.x;if(uEmit>.5){o=vec4(c*vec3(1.,.74,.45)*ss(.2,.7,h.x)*.8*f*uZ.y,f*uZ.y);return;}OUT(c,f)}`,
plain:`void main(){vec4 c=texture(uA,v);if(uV.y>.5){o=vec4(c.rgb*uV.x*uZ.y,0.);return;}if(uEmit>.5)c.rgb*=0.;o=c*uV.x*uZ.y;}`,
globe:`uniform vec4 uPl[8];uniform int uNP;uniform sampler2D uL,uI,uK;
mat3 ro(vec3 a,float g){float c=cos(g),s=sin(g),k=1.-c;return mat3(c+a.x*a.x*k,a.y*a.x*k+a.z*s,a.z*a.x*k-a.y*s,a.x*a.y*k-a.z*s,c+a.y*a.y*k,a.z*a.y*k+a.x*s,a.x*a.z*k+a.y*s,a.y*a.z*k-a.x*s,c+a.z*a.z*k);}
vec2 eq(vec3 d){return vec2(atan(d.x,d.z)*.1591549+.5,.5-asin(clamp(d.y,-1.,1.))*.3183099);}
void main(){vec2 q=(w-vec2(${PC}))/${PR}.;q.y=-q.y;float r=length(q),e=uPx/${PR}.;vec3 S=normalize(vec3(-.74,.42,.56));
 float at=exp(-max(0.,r-1.)*26.)*ss(-.85,.75,dot(q/max(r,.01),S.xy)+.15);vec3 A=vec3(.30,.50,.80)*at*.46;float A0=ss(1.+e,1.-e,r);if(uEmit>.5){o=vec4(0.,0.,0.,A0*uZ.y);return;}
 if(r>1.+e){o=vec4(A*ss(1.12,1.,r)*uZ.y,0.);return;}
 float z=sqrt(max(0.,1.-r*r));vec3 n=vec3(q,z),d=ro(vec3(0,1,0),uV.y)*ro(vec3(1,0,0),-.42)*n;float W=float(textureSize(uA,0).x),ld=log2(max(1.,W*.159*e/max(z,.10)));
 vec3 c=textureLod(uA,eq(d),ld).rgb;float oc=1.;
 if(uNP>0)for(int i=0;i<uNP;i++){vec3 p=ro(uPl[i].xyz,-uPl[i].w*uV.x)*d;vec2 u=eq(p);vec4 t=textureLod(uL,u,ld);if(t.a<.02)continue;float id=texelFetch(uI,ivec2(u*vec2(textureSize(uI,0))),0).r*255.;if(abs(id-float(i)*32.-16.)>10.)continue;c=c*(1.-t.a)+t.rgb;oc*=1.-t.a;}
 float nl=dot(n,S),df=ss(-.30,.90,nl);vec3 H=normalize(S+vec3(0,0,1));c*=mix(vec3(.10,.125,.18),vec3(1.28,1.17,1.04),df);c+=vec3(1.,.82,.6)*pow(max(0.,dot(n,H)),46.)*.34*oc*df;
 if(uF.x>.5){vec3 dc=ro(vec3(0,1,0),T*.006+uV.x*.6)*d;float k=textureLod(uK,eq(dc),ld).r;vec3 ds=ro(vec3(0,1,0),T*.006+uV.x*.6)*normalize(d+ro(vec3(0,1,0),uV.y)*ro(vec3(1,0,0),-.42)*S*.012);c*=1.-.45*textureLod(uK,eq(ds),ld).r*df;c=mix(c,mix(vec3(.11,.13,.18),vec3(1.05,1.01,.96),df),k*.92);}
 c=mix(c,vec3(.30,.54,.88)*(df*.95+.02),pow(1.-z,3.2)*.72);o=vec4((c*A0+A*(1.-A0))*uZ.y,A0*min(1.,uZ.y*4.));}`,
post:`uniform vec4 uQ;uniform vec2 uS;
vec4 tb(sampler2D t,vec2 u,float l){vec2 s=vec2(textureSize(t,int(l)));vec2 p=u*s-.5,f=fract(p);p-=f;vec2 f2=f*f,f3=f2*f,w0=(1.-f)*(1.-f)*(1.-f)/6.,w1=(4.-6.*f2+3.*f3)/6.,w3=f3/6.,w2=1.-w0-w1-w3,g0=w0+w1,g1=w2+w3;vec2 a=(p+w1/g0-.5)/s,b=(p+w3/g1+1.5)/s;
 return g0.y*(g0.x*textureLod(t,a,l)+g1.x*textureLod(t,vec2(b.x,a.y),l))+g1.y*(g0.x*textureLod(t,vec2(a.x,b.y),l)+g1.x*textureLod(t,b,l));}
vec3 tl(vec2 u,float rad){float l=clamp(log2(rad/(uPx*4.)),0.,7.),k=floor(l);return mix(tb(uD,u,k).rgb,tb(uD,u,k+1.).rgb,l-k);}/* glow of a fixed radius in W units */
void main(){vec2 u=vec2(v.x,1.-v.y),p=uQ.xy+(v-.5)*uQ.zw;vec4 c=texture(uA,u);vec3 r=c.rgb;
 if(uV.x>.004){float C=60.;vec2 g=p/C,id=floor(g),f=(g-id)*C;vec2 i0=floor((uQ.xy-.5*uQ.zw)/C);float nx=uQ.z/C+1.;float tc=((id.x-i0.x)+hs(id*1.7+3.)*3.4+hs(vec2(id.y,2.))*1.6)/(nx+5.);
  float pr=uV.y,ag=(pr-tc)*uV.z,lo=max(0.,log2(6.5/uPx));vec4 L=tb(uA,u,min(floor(lo+.5),6.));L.rgb/=max(1.,1.);
  float sh=ss(.16,.30,ag)*(1.-uV.w),act=ss(0.,.05,ag)*ss(.62,.26,ag)*step(.0,ag),aft=ss(1.7,.3,ag)*step(0.,ag)*(1.-act);float ld=max(c.a,0.)*uV.x;r=mix(r,mix(L.rgb*.985+.006,r,sh),ld*mix(1.,ss(.4,.9,L.a),1.));
  vec2 e=min(f,C-f);float th=max(uPx*.2,uPx*(uS.y*.62-.5)),d=min(e.x,e.y),ln=1.-ss(th,th+uPx,d);vec3 bl=vec3(.298,.553,1.);float k=ld*(1.-uV.w);r=mix(r,bl,k*(act*(ln*.90+.10)+aft*ln*.16));}
 vec3 b1=tl(u,4.5),b3=tl(u,17.),b5=tl(u,62.);float dk=1.+1.5*uW.w;
 float se=1.-ss(.25,.75,textureLod(uD,u,0.).a);/* the alpha of the glow picture marks the lava itself */vec3 gw=pow(b3,vec3(.70))*.65*vec3(1.,.80,.72)+pow(b5,vec3(.52))*1.15*vec3(1.,.70,.58);r+=(pow(r,vec3(.80))*mix(.80,4.2,uW.w)+.012)*gw*uF.y*se*mix(mix(.35,1.,uW.w),1.,c.a);r+=(b1*.07+b3*.10+b5*.16)*uF.y*(1.-r*.55)*mix(.5,1.,se);
 vec2 q=v*2.-1.;r*=1.-.20*clamp(q.x*q.x*.55+q.y*q.y*.6-.25,0.,1.);
 float gs=uF.z;vec2 gp=floor(gl_FragCoord.xy/uS.y)+vec2(gs*37.,gs*91.);float gr=texture(uN,(gp+.5)/256.).g+texture(uN,(gp.yx*.73+61.5)/256.).b-1.;r+=gr*.021*(1.-.45*lum(r));o=vec4(r,1.);}`};
/* ---------- GL objects ---------- */
let pg={},grid,strip,noiseT,fb=null,bl=null,lost=false,px1;
const UN=['uA','uB1','uB2','uB3','uD','uX','uN','uL','uI','uK'],UT={uA:0,uB1:1,uB2:2,uB3:3,uD:4,uX:5,uN:6,uL:7,uI:8,uK:9};
function sh(t,s){const o=gl.createShader(t);gl.shaderSource(o,s);gl.compileShader(o);return o}
function prog(n){if(pg[n])return pg[n];const p=gl.createProgram(),a=sh(gl.VERTEX_SHADER,VS),b=sh(gl.FRAGMENT_SHADER,FH+FS[n]);gl.attachShader(p,a);gl.attachShader(p,b);gl.linkProgram(p);
  if(!gl.getProgramParameter(p,gl.LINK_STATUS)&&!gl.isContextLost()){const l=gl.getShaderInfoLog(b)||gl.getShaderInfoLog(a)||gl.getProgramInfoLog(p);console.error('scene shader '+n+': '+l);return pg[n]={bad:1}}
  const u={},c=gl.getProgramParameter(p,gl.ACTIVE_UNIFORMS);for(let i=0;i<c;i++){const k=gl.getActiveUniform(p,i).name;u[k.replace('[0]','')]=gl.getUniformLocation(p,k)}
  gl.useProgram(p);for(const k of UN)if(u[k])gl.uniform1i(u[k],UT[k]);return pg[n]={p,u}}
function tex(w,h,mip,data,wrap){const t=gl.createTexture();gl.bindTexture(gl.TEXTURE_2D,t);gl.texImage2D(gl.TEXTURE_2D,0,gl.RGBA8,w,h,0,gl.RGBA,gl.UNSIGNED_BYTE,data||null);gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_MIN_FILTER,mip?gl.LINEAR_MIPMAP_LINEAR:gl.LINEAR);const q=wrap?gl.REPEAT:gl.CLAMP_TO_EDGE;gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_WRAP_S,q);gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_WRAP_T,q);return t}
function init(){pg={};pm=null;fb=bl=null;gl.pixelStorei(gl.UNPACK_COLORSPACE_CONVERSION_WEBGL,gl.NONE);
  const NX=72,NY=24,a=[],ix=[];for(let j=0;j<=NY;j++)for(let i=0;i<=NX;i++)a.push(i/NX,j/NY);for(let j=0;j<NY;j++)for(let i=0;i<NX;i++){const k=j*(NX+1)+i;ix.push(k,k+1,k+NX+1,k+1,k+NX+2,k+NX+1)}
  grid={v:gl.createVertexArray(),n:ix.length};gl.bindVertexArray(grid.v);gl.bindBuffer(gl.ARRAY_BUFFER,gl.createBuffer());gl.bufferData(gl.ARRAY_BUFFER,new Float32Array(a),gl.STATIC_DRAW);gl.enableVertexAttribArray(0);gl.vertexAttribPointer(0,2,gl.FLOAT,false,0,0);gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER,gl.createBuffer());gl.bufferData(gl.ELEMENT_ARRAY_BUFFER,new Uint16Array(ix),gl.STATIC_DRAW);gl.bindVertexArray(null);strip=null;
  const d=new Uint8Array(256*256*4);let s=1234567;for(let i=0;i<d.length;i++){s=Math.imul(s^s>>>15,2246822519)+0x9E3779B9|0;d[i]=(s^s>>>13)>>>24}noiseT=tex(256,256,false,d,true);px1=tex(1,1,false,new Uint8Array([0,0,0,0]));
  aniso=gl.getExtension('EXT_texture_filter_anisotropic')}
let aniso;
function target(w,h,mip){const t=tex(w,h,mip),f=gl.createFramebuffer();gl.bindFramebuffer(gl.FRAMEBUFFER,f);gl.framebufferTexture2D(gl.FRAMEBUFFER,gl.COLOR_ATTACHMENT0,gl.TEXTURE_2D,t,0);return{t,f,w,h}}
/* ---------- parts ---------- */
const DEF=[[/^sea_cut$/,0,8.8,'water','section'],[/^sky_/,0,1,'sky','sky'],[/^cirrus/,0,2,'plain','sky'],[/^storm_far/,4,3,'storm','sky'],[/^far_/,0,4,'layer','far'],[/^sea_data/,0,5],[/^sea_/,0,5,'sea','far'],[/^near_/,0,6,'layer','near'],[/^land_/,0,4,'layer','near'],[/^fields_/,2,4.4,'grow','near'],[/^lava$/,0,7.6,'stream','near'],[/^plume$/,0,8,'plume','near'],[/^section$/,0,9,'layer','section'],[/^magma$/,0,12,'magma','section'],[/^magma_data$/,0,99],[/^cave$/,5,11,'cave2','section'],[/^glow_(lava|magma)/,0,12.5,'plain','section'],[/^(puffs|depth|height|slope)$/,9,99],[/^city_lights/,2,7.2,'lights','far'],[/^city.*_data/,2,7],[/^city/,2,7,'city','far'],[/^smoke/,0,8,'smoke','near'],
 [/^section_/,0,9,'layer','section'],[/^water_data/,0,10],[/^water_/,0,10,'water','section'],[/^cave_data/,5,11],[/^cave_/,5,11,'cave','section'],[/^lava_data/,0,12,'lava','section'],[/^plates_deep/,3,13,'wipe','section'],[/^plates_slab/,3,13.2,'slab','section'],[/^plates_front/,3,13.4,'wipe','section'],[/^plates_data/,3,13.6,'melt','section'],
 [/^storm_near/,4,14,'storm','near'],[/^bolt_/,4,99],[/^planet_cut_data/,6,15.4,'melt','planet'],[/^planet_cut/,6,15.2,'plain','planet'],[/^planet_f\d/,6,15.1,'frame','planet'],[/^planet_/,6,99]];
const HOUR=/_(dawn|dusk|night)$/;let tints=null,num=0,own={};
/* a delivered picture replaces the older ones it covers */
const SUP=[[/^land_day$/,/^(far|near|sea)_(day|dawn|dusk|night)$/],[/^section$/,/^section_/],[/^section_day$/,/^section$/],[/^sea_cut$/,/^water_/],[/^plume$/,/^smoke$/],[/^smoke$/,/^plume$/],[/^cave$/,/^cave_(day|dawn|dusk|night)$/],[/^cave_day$/,/^cave$/]];let tab={},order=[],want=0,busy=0,err=0,done;const ready=new Promise(r=>done=r);
const small=()=>Math.max(cv.clientWidth,cv.clientHeight)*Math.min(2,devicePixelRatio||1)<1300||(navigator.deviceMemory||8)<4;
function add(list,base){for(let q of list){if(/_sunset$/.test(q.name))q={...q,name:q.name.replace('_sunset','_dusk')};const d=DEF.find(d=>d[0].test(q.name)),p={z:20,step:0,fx:'plain',depth:'section',blend:'normal',...q,url:base+q.file};if(d){p.step=q.step??d[1];p.z=q.z??d[2];p.fx=q.fx||d[3];p.depth=q.depth||d[4]||'section'}else if(q.blend==='data'){p.fx=null;p.step=99}
  const h=HOUR.exec(q.name);if(h){p.hour=h[1];p.step=Math.max(p.step,q.step??4)}p.st=0;p.num=++num;tab[p.name]=p;for(const[a,b]of SUP)if(a.test(p.name))for(const k in tab)if(b.test(k)&&tab[k]!==p)delete tab[k]}}
const TINT={section:'section',cave:'cave',sea_cut:'water',plume:'smoke'};
async function table(){let base,list;if(basePath&&typeof basePath==='object'){base=basePath.base||'';list=basePath.parts;add(list,base);if(basePath.tints){tints=basePath.tints;if(tints.sunset)tints.dusk=tints.sunset}}else{base=(basePath||'');if(base&&!/\/$|\.json$/.test(base))base+='/';
    const get=async u=>{const j=await(await fetch(u)).json(),b=u.slice(0,u.lastIndexOf('/')+1);for(const i of j.include||[])try{await get(b+i)}catch(e){console.warn('scene: no '+i)}add(j.parts||[],b);if(j.tints){tints=j.tints;if(tints.sunset)tints.dusk=tints.sunset}};await get(/\.json$/.test(basePath||'')?basePath:base+'parts.json')}
  if(tab.lava&&tab.lava_data){tab.lava_data.fx=null;tab.lava_data.z=99}if(tab.cave&&tab.cave_data)tab.cave_data.z=99;
  if(tab.land_day&&tab.sea_data){const p=Object.create(tab.land_day);p.z=4.2;p.fx='sea';p.data='sea_data';p.over=true;own.sea=p}
  if(O.planet)for(const k in tab)if(/^planet_/.test(k))delete tab[k];
  order=Object.values(tab).concat(Object.values(own)).filter(p=>p.fx&&!p.hour&&p.z<99).sort((a,b)=>a.z-b.z);load()}
function load(){const lim=O.eager?2:busyMax;while(busy<lim){const p=Object.values(tab).filter(p=>!p.st&&p.step<=want).sort((a,b)=>a.step-b.step||a.z-b.z)[0];if(!p)break;p.st=1;busy++;fetchPart(p).then(()=>{p.st=2},e=>{p.st=3;console.warn('scene: part '+p.name+' failed')}).then(()=>{busy--;if(done&&!Object.values(tab).some(q=>q.step===0&&!q.hour&&q.st<2)){done(true);done=null;born=performance.now()}load();kick()})}}
const busyMax=3;let born=0;
async function fetchPart(p){const im=new Image();if(/^https?:/.test(p.url))im.crossOrigin='anonymous';im.decoding='async';im.src=p.url;await im.decode();if(lost)return;const data=p.blend==='data';let w=im.naturalWidth,h=im.naturalHeight,src=im;const mx=Math.min(gl.getParameter(gl.MAX_TEXTURE_SIZE),small()?2048:4096),k=Math.min(1,mx/Math.max(w,h));
  if(k<1&&!data){w=Math.round(w*k);h=Math.round(h*k)}
  try{src=await createImageBitmap(im,{premultiplyAlpha:data||p.blend==='light'?'none':'premultiply',colorSpaceConversion:'none',...(w!==im.naturalWidth?{resizeWidth:w,resizeHeight:h,resizeQuality:'high'}:{})})}catch(e){src=im;w=im.naturalWidth;h=im.naturalHeight}
  if(lost)return;const t=gl.createTexture();gl.bindTexture(gl.TEXTURE_2D,t);gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL,src===im&&!data);gl.texImage2D(gl.TEXTURE_2D,0,gl.RGBA8,gl.RGBA,gl.UNSIGNED_BYTE,src);gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL,false);if(src.close)src.close();
  const mip=!/^(planet_ids|city.*_data)/.test(p.name);if(mip)gl.generateMipmap(gl.TEXTURE_2D);gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_MIN_FILTER,mip?gl.LINEAR_MIPMAP_LINEAR:gl.LINEAR);const wx=/^planet_(ocean|land|clouds)|slab/.test(p.name)?gl.REPEAT:gl.CLAMP_TO_EDGE;gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_WRAP_S,wx);gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_WRAP_T,gl.CLAMP_TO_EDGE);
  if(mip&&aniso&&p.depth!=='sky')gl.texParameterf(gl.TEXTURE_2D,aniso.TEXTURE_MAX_ANISOTROPY_EXT,2);p.t=t;p.tw=w;p.th=h;p.fade=(P_fade&&p.step>0)?0:1}
let P_fade=true;
const T_=n=>{const p=tab[n];return p&&p.st===2?p:null};
/* ---------- time, light, camera ---------- */
let T=calm?21.4:0,last=0,paused=false,seen=false,run=false,pan=0,pv=0,drag=null,keyT=0,res=0,slow=0,cnt=0,S=1,cam=[960,540,1920,1080],W=0,H=0,dpr=1,frame=0,need=true;
const cap=()=>Math.min(2,O.ratio||devicePixelRatio||1);
function light(h){h=((h%24)+24)%24;const K=[[0,3],[4.4,3],[6,1],[8,0],[16,0],[18.1,2],[20.2,3],[24,3]],w=[0,0,0,0];for(let i=1;i<K.length;i++)if(h<=K[i][0]){const a=K[i-1],b=K[i],t=ss(a[0],b[0],h);w[a[1]]+=1-t;w[b[1]]+=t;break}return w}
const SUN=[[.80,.655,.50],[.80,.50,.37],[1.00,.44,.20],[.030,.042,.070]],SKY=[[.150,.185,.235],[.105,.120,.175],[.095,.085,.130],[.0075,.0105,.020]],mx=(A,w)=>[0,1,2].map(i=>A.reduce((s,c,k)=>s+c[i]*w[k],0));
const h1=n=>{let t=Math.imul(n^0x5bd1e995,0x27d4eb2d);t=Math.imul(t^t>>>15,0x85ebca6b);return((t^t>>>13)>>>0)/4294967296};
/* lightning comes from the clock alone, so at(seconds) always shows the same picture */
function strike(){if(calm&&!O.flash||P.cloud<.45||P.bend>.3)return null;const L=5.2,i=Math.floor(T/L),a=T-i*L-.4-h1(i*7+1)*3.4;if(a<0||a>1.1||h1(i*7+2)>.55+P.cloud*.4)return null;const e=Math.exp(-a*7)+.75*Math.exp(-Math.pow((a-.19)/.05,2))*(a>.1?1:0)+.28*Math.exp(-Math.pow((a-.42)/.10,2));return{f:Math.min(1,e)*ss(.4,.8,P.cloud),x:1190+h1(i*7+3)*640,s:Math.floor(h1(i*7+4)*200),b:h1(i*7+5)<.75?Math.min(1,Math.exp(-a*9)*1.3+(a>.14&&a<.24?.8:0)):0,y:h1(i*7+6)}}
function view(){const pl=ss(0,.35,P.bend),fit=Math.min(W/P.w,H/P.h),cov=Math.max(fit,W/(WX1-WX0),H/(WY1-WY0));S=Math.exp(mix(Math.log(cov),Math.log(fit),pl));const vw=W/S,vh=H/S;
  let x=P.x+pan,y=P.y;const cx=vw>=WX1-WX0?960:cl(x,WX0+vw/2,WX1-vw/2),cy=vh>=WY1-WY0?(WY0+WY1)/2:cl(y,WY0+vh/2,WY1-vh/2);x=mix(cx,x,pl);y=mix(cy,y,pl);if(drag==null&&pl<.1){const over=P.x+pan-x;if(Math.abs(over)>1&&Math.abs(pan)>1)pan-=over*.0}cam=[x,y,vw,vh]}
function size(){const w=cv.clientWidth,h=cv.clientHeight;if(!w||!h)return false;W=w;H=h;if(!res)res=cap();dpr=Math.min(res,cap());const a=Math.max(2,Math.round(w*dpr)),b=Math.max(2,Math.round(h*dpr));
  if(cv.width!==a||cv.height!==b||!fb){cv.width=a;cv.height=b;for(const q of[fb,bl])if(q){gl.deleteTexture(q.t);gl.deleteFramebuffer(q.f)}fb=target(a,b,true);bl=target(Math.max(64,a>>2),Math.max(64,b>>2),true)}return true}
/* ---------- drawing ---------- */
const PAR={sky:6,far:3.2,near:0,section:0,planet:0};let L={};
function set(q,p){const u=q.u;gl.useProgram(q.p);const R=p.rect||[0,0,1,1],E=p.ext||[0,0,0,0],sc=2/cam[2],sy=-2/cam[3];
  gl.uniform4f(u.uR,R[0],R[1],R[2],R[3]);if(u.uE)gl.uniform4f(u.uE,E[0],E[1],E[2],E[3]);gl.uniform4f(u.uC,cam[0],cam[1],sc,sy);gl.uniform3f(u.uBend,p.depth==='planet'?0:L.bk,0,0);gl.uniform2f(u.uPar,(PAR[p.depth]||0)*L.par,0);gl.uniform2f(u.uRise,640,(p.depth==='far'||p.name==='land_day')&&p.fx!=='sea'&&p.fx!=='city'&&p.fx!=='lights'?L.rise:0);gl.uniform1f(u.uStrip,0);
  if(u.T)gl.uniform1f(u.T,T);if(u.uPx)gl.uniform1f(u.uPx,1/(S*dpr)*(L.emit?4:1));if(u.uW)gl.uniform4fv(u.uW,L.w);if(u.uSun)gl.uniform3fv(u.uSun,L.sun);if(u.uSky)gl.uniform3fv(u.uSky,L.sky);if(u.uDark)gl.uniform1f(u.uDark,L.dark);if(u.uEmit)gl.uniform1f(u.uEmit,L.emit);if(u.uNite)gl.uniform1f(u.uNite,p.fx==='cave'?.25:p.depth==='section'&&p.fx!=='water'?.80:1);
  if(u.uFe)gl.uniform1f(u.uFe,p.depth==='planet'||p.depth==='any'?0:ss(.02,.30,P.bend));if(u.uZ)gl.uniform4f(u.uZ,p.lod||0,(p.fade??1)*(p.depth==='planet'?L.pf:p.depth==='any'?1:L.lf),L.st?L.st.f:0,L.st?L.st.x:0);return u}
const bind=(i,t)=>{gl.activeTexture(gl.TEXTURE0+i);gl.bindTexture(gl.TEXTURE_2D,t||px1)};
function quad(){gl.bindVertexArray(grid.v);gl.drawElements(gl.TRIANGLES,grid.n,gl.UNSIGNED_SHORT,0)}
function lights(u,p){const b=p.name.replace(/_day$/,''),v=[T_(b+'_dawn'),T_(b+'_dusk'),T_(b+'_night')],d=/_data$/.test(p.name)?p:T_(p.data||(p.fx==='lights'?'city_data':b+'_data'));bind(0,p.t);v.forEach((q,i)=>bind(i+1,q&&q.t));bind(4,d&&d.t);if(u.uHas)gl.uniform4f(u.uHas,+!!v[0],+!!v[1],+!!v[2],+!!d);if(u.uDR){const R=(d||p).rect;gl.uniform4f(u.uDR,R[0],R[1],R[2],R[3])}const ti=tints&&TINT[p.name];if(u.uHT)gl.uniform1f(u.uHT,ti?1:0);if(ti&&u.uTi)gl.uniform3fv(u.uTi,['dawn','dusk','night'].flatMap(k=>tints[k][ti]));return d}
const lodOf=p=>{const b=p.name.replace(/_day$/,''),q=T_(b+'_night')||T_(b+'_dusk')||T_(b+'_dawn');return q?Math.max(0,Math.log2(p.tw/q.tw)):0};
const over=hot=>gl.blendFuncSeparate(gl.ONE,gl.ONE_MINUS_SRC_ALPHA,L.emit&&!hot?gl.ZERO:gl.ONE,gl.ONE_MINUS_SRC_ALPHA),solid=v=>gl.colorMask(true,true,true,v||!!L.emit);
function free(fx,rect,depth,vals,f,uf){const q=prog(fx);if(q.bad)return;const u=set(q,{rect,depth,fx});bind(6,noiseT);if(u.uV)gl.uniform4fv(u.uV,vals);if(u.uF)gl.uniform4fv(u.uF,uf||[1,0,0,0]);quad()}
function draw1(p){if(p.st!==2||p.fx==='sky')return;const E=L.emit;let v=[1,0,0,0],land=true,fx=p.fx;
  if(E&&/^(sky|cirrus|storm_far)/.test(p.name))return;if(p.depth==='planet'&&L.pf<.003||p.depth!=='planet'&&L.lf<.003)return;
  switch(fx){
    case'storm':if(P.cloud<.01)return;v=[P.cloud,p.z>10?.0+ss(.35,.9,P.cloud)*.96:1,0,0];land=false;break;
    case'smoke':v=[P.lava,0,0,0];land=false;break;
    case'lava':case'stream':case'magma':case'plume':v=[P.lava,0,0,0];if(fx==='plume')land=false;break;case'sea':case'water':v=[P.wave,+!!p.over,0,0];break;case'grow':if(P.years<.004)return;v=[P.years,0,0,0];break;case'cave2':if(P.look<.004)return;v=[P.look,P.water,0,0];break;
    case'city':case'lights':if(P.years<.004)return;if(fx==='lights'&&L.w[0]>.99)return;v=[P.years,0,0,0];break;
    case'cave':{if(P.look<.004)return;const d=T_('cave_data'),l=(p.levels||d&&d.levels||[884,806]);v=[P.look,P.water,l[0],l[1]];break}
    case'wipe':case'melt':if(p.depth!=='planet'&&P.plates<.004)return;v=[p.depth==='planet'?1:P.plates,0,0,0];break;
    case'slab':if(P.plates<.004||!p.path)return;return slab(p);
    case'frame':{const F=order.filter(q=>q.fx==='frame'),n=F.length-1,i=F.indexOf(p),t=P.ma*n,k=Math.floor(Math.min(t,n-.0001));if(i!==k&&i!==k+1)return;v=[i===k?1:ss(0,1,t-k),0,0,0];fx='plain';break}
    case'plain':if(p.show)v[0]=ss(p.show[1],p.show[2],P[p.show[0]]);if(p.name==='cirrus'){v[0]=(1-.6*P.cloud)*(L.w[0]+.8*L.w[1]+.8*L.w[2]+.12*L.w[3]);land=false}v[1]=+(p.blend==='add');if(/^glow_/.test(p.name)){if(E)return;v[0]=ss(0,.85,P.lava)*(p.name==='glow_lava'?mix(.45,.60,L.w[3]):mix(.30,.38,L.w[3]))}if(v[0]<.004)return}
  const q=prog(fx);if(q.bad)return;const s=Object.assign(Object.create(p),{fx,lod:lodOf(p)});
  if(p.depth==='section'&&fx==='layer'&&p.rect[3]<WY1&&p.rect[3]>=1070)s.ext=[0,0,0,WY1-p.rect[3]+20];
  if(fx==='storm'){const near=p.z>10,d=(near?70:46)*Math.sin(T*(near?.021:.016)+1)+(1-P.cloud)*(near?420:260)-L.cs*(near?1.7:1);s.rect=[p.rect[0]+d,p.rect[1],p.rect[2]+d,p.rect[3]]}
  if(p.name==='cirrus'){const d=22*Math.sin(T*.012);s.rect=[p.rect[0]+d,p.rect[1],p.rect[2]+d,p.rect[3]]}
  const u=set(q,s);lights(u,p);bind(6,noiseT);if(u.uV)gl.uniform4fv(u.uV,v);if(u.uF)gl.uniform4fv(u.uF,[1,0,0,0]);solid(land);over(/^(lava|melt|stream|magma)$/.test(fx));quad();over()}
function slab(p){const q=prog('slab');if(q.bad)return;if(!strip){const P0=p.path,pts=[],n=P0.length,cr=(a,b,c,d,t)=>.5*(2*b+(c-a)*t+(2*a-5*b+4*c-d)*t*t+(3*b-a-3*c+d)*t*t*t);for(let i=0;i<n-1;i++)for(let k=0;k<14;k++){const t=k/14,g=j=>P0[cl(j,0,n-1)];pts.push([0,1].map(m=>cr(g(i-1)[m],g(i)[m],g(i+1)[m],g(i+2)[m],t)))}pts.push(P0[n-1]);
    const th=p.thick||60,Lx=th*p.tw/p.th,a=[];let s=0;pts.forEach((c,i)=>{const A=pts[Math.max(0,i-1)],B=pts[Math.min(pts.length-1,i+1)],dx=B[0]-A[0],dy=B[1]-A[1],l=Math.hypot(dx,dy)||1;if(i)s+=Math.hypot(c[0]-pts[i-1][0],c[1]-pts[i-1][1]);const nx=-dy/l*th/2,ny=dx/l*th/2;a.push(c[0]-nx,c[1]-ny,s/Lx,0,c[0]+nx,c[1]+ny,s/Lx,1)});
    strip={v:gl.createVertexArray(),n:a.length/4,Lx};gl.bindVertexArray(strip.v);gl.bindBuffer(gl.ARRAY_BUFFER,gl.createBuffer());gl.bufferData(gl.ARRAY_BUFFER,new Float32Array(a),gl.STATIC_DRAW);gl.enableVertexAttribArray(0);gl.vertexAttribPointer(0,2,gl.FLOAT,false,16,0);gl.enableVertexAttribArray(1);gl.vertexAttribPointer(1,2,gl.FLOAT,false,16,8)}
  const u=set(q,{...p,rect:p.rect||[0,0,1,1]});lights(u,p);gl.uniform1f(u.uStrip,1);bind(6,noiseT);gl.uniform4f(u.uV,P.plates,(P.drift*(p.travel||240)+(calm?0:T*.0))/strip.Lx,P.drift,0);solid(true);gl.bindVertexArray(strip.v);gl.drawArrays(gl.TRIANGLE_STRIP,0,strip.n)}
/* planet module: options.planet={api:window.Planet,glsl:'text of planet.glsl',base:'folder of its pictures/'}; its circle (960,540) r 400 is laid on ours */
let pm=null;
function module(){const M=O.planet;if(!M||!M.api||!M.glsl)return false;if(!pm){pm={st:1};const f='#version 300 es\nprecision highp float;precision highp int;in vec2 v,w;out vec4 o;\n'+M.glsl+`\nuniform float uFd,uEm;void main(){vec2 W=(w-vec2(${PC}))*(400./${PR}.)+vec2(960.,540.);vec4 b=planetBall(W);if(uEm>.5){o=vec4(0.,0.,0.,b.a*uFd);return;}vec3 g=pow(aces(b.rgb),vec3(1./2.2));float l=dot(g,vec3(.3,.59,.11));o=vec4((l+(g-l)*.94)*uFd,b.a*min(1.,uFd*4.));}`;
    const p=gl.createProgram();gl.attachShader(p,sh(gl.VERTEX_SHADER,VS));const fs=sh(gl.FRAGMENT_SHADER,f);gl.attachShader(p,fs);gl.linkProgram(p);if(!gl.getProgramParameter(p,gl.LINK_STATUS)){console.warn('scene: planet module: '+gl.getShaderInfoLog(fs));pm.st=3;return false}
    const u={},c=gl.getProgramParameter(p,gl.ACTIVE_UNIFORMS);for(let i=0;i<c;i++){const k=gl.getActiveUniform(p,i).name;u[k]=gl.getUniformLocation(p,k)}const mine=pm;M.api.textures(gl,M.base||'',0).then(t=>{mine.tx=t;mine.p=p;mine.u=u;mine.st=2;kick()},()=>{mine.st=3})}
  if(pm.st===3)return false;if(pm.st!==2)return true;if(L.emit)return true;gl.useProgram(pm.p);const R=PR*1.3;set({p:pm.p,u:pm.u},{rect:[PC[0]-R,PC[1]-R,PC[0]+R,PC[1]+R],depth:'planet',fx:'module'});M.api.apply(gl,pm.p,pm.tx,M.api.uniforms(P.ma,T,{}),400/PR/(S*dpr));gl.uniform1f(pm.u.uFd,L.pf);gl.uniform1f(pm.u.uEm,0);solid(true);quad();return true}
function globe(){if(L.pf<.003)return;if(module())return;const o=T_('planet_ocean');if(!o||L.pf<.003)return;const q=prog('globe');if(q.bad)return;const l=T_('planet_land'),i=T_('planet_ids'),k=T_('planet_clouds'),u=set(q,{rect:[PC[0]-PR*1.14,PC[1]-PR*1.14,PC[0]+PR*1.14,PC[1]+PR*1.14],depth:'planet'});bind(0,o.t);bind(6,noiseT);bind(7,l&&l.t);bind(8,i&&i.t);bind(9,k&&k.t);
  const pl=l&&i&&l.plates||[],a=new Float32Array(32);pl.slice(0,8).forEach((b,j)=>{const n=Math.hypot(...b.axis)||1;a.set([b.axis[0]/n,b.axis[1]/n,b.axis[2]/n,b.deg*Math.PI/180],j*4)});if(u.uPl)gl.uniform4fv(u.uPl,a);gl.uniform1i(u.uNP,Math.min(8,pl.length));gl.uniform4f(u.uV,P.ma,(o.spin||0)+(calm?0:T*.004)-pan/PR,0,0);gl.uniform4f(u.uF,k?1:0,0,0,0);solid(true);quad()}
function scene(E){L.emit=E;gl.enable(gl.BLEND);over();
  if(!E){const s=T_('sky_day');if(s){const q=prog('sky'),u=set(q,{...s,lod:lodOf(s)});lights(u,s);gl.uniform3f(u.uBend,0,0,0);gl.uniform2f(u.uPar,0,0);gl.uniform2f(u.uRise,0,0);bind(6,noiseT);skyRect(u,s);gl.uniform4f(u.uV,ss(.04,.40,P.bend),0,0,0);gl.disable(gl.BLEND);solid(true);quad();gl.enable(gl.BLEND)}}
  if(P.bend>0){globe();for(const p of order)if(p.z>=15&&p.z<20)draw1(p)}
  const RY=168,rf=P.cloud>.02&&P.bend<.6;
  for(const p of order){if(p.z>=15)continue;if(p.z===4&&!E&&!L.rn&&rf){L.rn=1;solid(false);free('rain',[-60,RY,2000,640],'sky',[P.cloud,0,L.cd,0],0,[.92,0,0,0]);const s=L.st;if(s&&s.b>.01)free('bolt',[s.x-190,RY-20,s.x+190,mix(330,430,s.y)],'sky',[s.b,s.s,0,0])}
    if(p.z>=14&&!E&&L.rn===1&&rf){L.rn=2;solid(false);free('rain',[-60,130,2000,760],'near',[P.cloud,1,L.cd*1.6,0],0,[.62,0,0,0])}
    draw1(p)}
  if(E&&L.st&&L.st.b>.01){free('bolt',[L.st.x-190,RY-20,L.st.x+190,380],'sky',[L.st.b*.8,L.st.s,0,0])}
  for(const p of order)if(p.z>=20)draw1(p);gl.colorMask(true,true,true,true)}
function skyRect(u,s){const k=PAR.sky*L.par,R=s.rect;gl.uniform4f(u.uR,R[0],R[1],R[2],R[3]);const w=R[2]-R[0],h=R[3]-R[1];gl.uniform4f(u.uC,R[0]+w/2,R[1]+h/2,2/w,-2/h);gl.uniform4f(u.uQ,cam[0]-k,cam[1],cam[2],cam[3])}
function draw(now){const dt=Math.min(.05,Math.max(0,(now-last)/1000||.016)),raw=now-last;last=now;const act=!calm&&!paused;if(act&&!O.freeze)T+=dt;let mv;if(calm&&!O.smooth){mv=false;for(const k in P){P[k]=G[k];V[k]=0}}else mv=move(dt);
  if(!size())return mv;if(drag==null&&pan){const hold=now-keyT<3500;if(!hold){const w=5,c=pv+w*pan,e=Math.exp(-w*dt);if(calm){pan=0;pv=0}else{pan=(pan+c*dt)*e;pv=(pv-w*c*dt)*e;if(Math.abs(pan)<.3){pan=0;pv=0}}}mv=true}
  view();const w=light(P.hour);L={w,sun:mx(SUN,w),sky:mx(SKY,w),dark:ss(0,1,P.cloud)*(1-ss(.1,.5,P.bend)),par:cl((960-cam[0])/520,-1,1)*(1-ss(0,.2,P.bend)),rise:mix(1,mix(.70,1,ss(0,1,P.drift)),P.plates),bk:ss(0,.42,P.bend),pf:ss(.10,.40,P.bend),lf:1-ss(.52,.92,P.bend),st:strike(),cd:46*Math.sin(T*.016+1)+T*.0,cs:0,rn:0};
  for(const p of order)if(p.st===2&&p.fade<1){p.fade=calm?1:Math.min(1,p.fade+dt*2.2);mv=true}
  gl.bindFramebuffer(gl.FRAMEBUFFER,fb.f);gl.viewport(0,0,fb.w,fb.h);gl.clearColor(.03,.04,.06,0);gl.clear(gl.COLOR_BUFFER_BIT);scene(0);
  gl.bindFramebuffer(gl.FRAMEBUFFER,bl.f);gl.viewport(0,0,bl.w,bl.h);gl.clearColor(0,0,0,0);gl.clear(gl.COLOR_BUFFER_BIT);scene(1);gl.disable(gl.BLEND);
  bind(4,bl.t);gl.generateMipmap(gl.TEXTURE_2D);bind(0,fb.t);if(P.swift>.004)gl.generateMipmap(gl.TEXTURE_2D);gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_MIN_FILTER,P.swift>.004?gl.LINEAR_MIPMAP_NEAREST:gl.LINEAR);
  gl.bindFramebuffer(gl.FRAMEBUFFER,null);gl.viewport(0,0,cv.width,cv.height);L.emit=0;const q=prog('post');if(!q.bad){const u=set(q,{rect:[0,0,1,1],depth:'any'});gl.uniform3f(u.uBend,0,0,0);gl.uniform2f(u.uPar,0,0);gl.uniform2f(u.uRise,0,0);gl.uniform4f(u.uC,.5,.5,2,-2);gl.uniform4f(u.uQ,cam[0],cam[1],cam[2],cam[3]);gl.uniform2f(u.uS,S,dpr);bind(6,noiseT);
    /* one round of the recalculation: 6.4 s squares, 2.2 s sharp, 0.9 s back to the coarse state */
    const C=9.5,c=calm?.40*C:T%C;gl.uniform4f(u.uV,P.swift,Math.min(1.2,c/6.4),6.4,ss(C-.9,C,c));gl.uniform4f(u.uF,0,tab.glow_magma?.8-.5*L.w[3]:1,calm?0:Math.floor(T*14)%97,0);quad()}
  gl.bindVertexArray(null);frame++;const e=gl.isContextLost();if(!e&&onFrame)onFrame(P,{x:cam[0],s:S,night:w[3]});
  if(!O.fixed&&raw>4&&raw<1500&&act){slow=mix(slow||16,raw,.08);if(++cnt>24&&slow>27&&res>.75){res=Math.max(.75,dpr*.82);cnt=0;slow=16;mv=true}}
  return mv||act}
function loop(n){run=false;if(!seen||lost)return;let k=false;try{k=draw(n)}catch(e){console.error(e);return}if(k)kick()}
function kick(){if(!run&&seen&&!lost){run=true;requestAnimationFrame(loop)}}
/* ---------- which parts are needed ---------- */
function plan(){const s=G.bend>0?6:G.look>0?5:G.cloud>0||light(G.hour)[0]<.999?4:G.plates>0?3:G.years>0?2:G.swift>0?1:0;want=Math.max(want,O.eager?6:s);load();if(s<6)ready.then(()=>setTimeout(()=>{want=Math.max(want,s+1);load()},300))}
/* ---------- input ---------- */
if(!cv.hasAttribute('tabindex'))cv.tabIndex=0;cv.style.touchAction='pan-y';
const lim=()=>[Math.min(0,WX0+cam[2]/2-P.x),Math.max(0,WX1-cam[2]/2-P.x)],soft=v=>{if(P.bend>.5)return cl(v,-900,900);const[a,b]=lim();return v<a?a:v>b?b:v};
cv.addEventListener('pointerdown',e=>{if(e.button)return;drag=e.clientX;pv=0;keyT=0;try{cv.setPointerCapture(e.pointerId)}catch(_){}cv.classList.add('hold')});
cv.addEventListener('pointermove',e=>{if(drag==null)return;pan=soft(pan+(drag-e.clientX)/S);drag=e.clientX;kick()});
const up=()=>{if(drag==null)return;drag=null;cv.classList.remove('hold');last=performance.now();kick()};cv.addEventListener('pointerup',up);cv.addEventListener('pointercancel',up);cv.addEventListener('lostpointercapture',up);
cv.addEventListener('keydown',e=>{const d={ArrowLeft:-70,ArrowRight:70}[e.key];if(!d)return;e.preventDefault();pan=soft(pan+d);pv=0;keyT=performance.now();kick();if(calm||paused)setTimeout(kick,3600)});
/* ---------- life ---------- */
const vis=()=>{seen=on&&!document.hidden;last=performance.now();slow=0;cnt=0;kick()};let on=false;
const io=new IntersectionObserver(e=>{on=e[e.length-1].isIntersecting;vis()},{rootMargin:'80px'});io.observe(cv);document.addEventListener('visibilitychange',vis);new ResizeObserver(()=>{kick()}).observe(cv);
cv.addEventListener('webglcontextlost',e=>{e.preventDefault();lost=true});cv.addEventListener('webglcontextrestored',()=>{lost=false;run=false;init();for(const n in tab){tab[n].t=null;tab[n].st=0}load();kick()});
init();if(prog('layer').bad||prog('post').bad)return null;
table().catch(e=>{console.error('scene: no part table',e);if(done){done(false);done=null}});
return{P,G,set(o,now){Object.assign(G,o);if(now)for(const k in o)if(k in P){P[k]=o[k];V[k]=0}plan();kick()},home(){pan=0;pv=0;keyT=0;kick()},pause(v){paused=!!v;last=performance.now();kick()},at(t){T=t;kick()},kick,ready,
  /* for tests */ info:()=>({T,S,dpr,cam,frame,waiting:Object.values(tab).filter(p=>p.step<=want&&p.st<2).length,parts:Object.fromEntries(Object.entries(tab).map(([k,p])=>[k,p.st]))}),shot(t){if(t!=null)T=t;for(const p of order)p.fade=1;const f=O.freeze,s=seen;O.freeze=1;last=performance.now();draw(last);O.freeze=f}}};


(function(G){
const FR=/*FRAMES*/{"F":[[[0.923443,0.194759,-0.33064],[-0.0,0.861632,0.507533],[0.383737,-0.468678,0.795668]],[[0.894981,-0.233499,0.380114],[0.0,0.852075,0.523419],[-0.446103,-0.46845,0.762592]],[[0.7965,-0.035085,-0.60362],[-0.0,0.998315,-0.058026],[0.604639,0.046218,0.795158]],[[0.973829,0.010385,0.227044],[0.0,0.998956,-0.045693],[-0.227281,0.044498,0.972812]],[[0.933762,-0.20236,-0.295193],[-0.0,0.824805,-0.565418],[0.357894,0.527966,0.770171]],[[0.882794,0.265411,0.387597],[0.0,0.825096,-0.564993],[-0.46976,0.498772,0.72839]]],"SC":[0.62,0.62,0.62,0.62,0.62,0.62]}/*END*/;
const v=(a,b)=>a[0]*b[0]+a[1]*b[1]+a[2]*b[2],cr=(a,b)=>[a[1]*b[2]-a[2]*b[1],a[2]*b[0]-a[0]*b[2],a[0]*b[1]-a[1]*b[0]],un=a=>{const l=Math.hypot(...a);return a.map(x=>x/l)};
const mul=(A,B)=>A.map(r=>[0,1,2].map(j=>r[0]*B[0][j]+r[1]*B[1][j]+r[2]*B[2][j])),tr=A=>[0,1,2].map(i=>A.map(r=>r[i])),app=(A,p)=>A.map(r=>v(r,p));
function rot(ax,a){const[x,y,z]=un(ax),c=Math.cos(a),s=Math.sin(a),t=1-c;return[[t*x*x+c,t*x*y-s*z,t*x*z+s*y],[t*x*y+s*z,t*y*y+c,t*y*z-s*x],[t*x*z-s*y,t*y*z+s*x,t*z*z+c]]}
const basis=(z,up)=>{z=un(z);const x=un(cr(up,z)),y=cr(z,x);return tr([x,y,z])};          // columns x,y,z
const ss=(a,b,x)=>{x=Math.min(1,Math.max(0,(x-a)/(b-a)));return x*x*(3-2*x)};
const POLE=un([-.27,.90,.34]);
const E0=basis([-.17,.03,.98],POLE);                                       // supercontinent frame -> view

const MOVE=[[-.55,.80,.34,.16],[.80,.55,.56,-.22],[-1,.05,.26,.05],[1,.0,1.0,-.10],[-.62,.75,.17,.10],[.75,-.70,.62,.20]];
const RANGE={plate:2,at:[-.44,-.36],dir:.05,half:.34};                      // collision range: place in the map, turn, half size
const col=M=>[M[0][0],M[1][0],M[2][0],M[0][1],M[1][1],M[2][1],M[0][2],M[1][2],M[2][2]]; // to column-major
function planetUniforms(ma,time,o){
  o=o||{};ma=Math.min(1,Math.max(0,ma));const f=ma*(1.18-.18*ma),P=[],S=[],V=[],Rs=[];
  for(let i=0;i<6;i++){const F=mul(E0,FR.F[i]),c=tr(F)[2],m=MOVE[i],d=un(app(E0,[m[0],m[1],0])),ax=un(cr(c,d));
    const R=mul(rot(ax,m[2]*f),rot(c,m[3]*f));Rs.push(R);P.push(...col(tr(mul(R,F))));S.push(FR.SC[i],1,i%4,i>>2);V.push(...ax.map(x=>x*m[2]*1.0))}
  {const x=RANGE.at[0]/2,y=RANGE.at[1]/2,r=x*x+y*y,z=[2*x/(1+r),2*y/(1+r),(1-r)/(1+r)],B=mul(basis(z,[0,1,0]),rot([0,0,1],RANGE.dir));
   P.push(...col(tr(mul(Rs[RANGE.plate],mul(E0,B)))));S.push(RANGE.half,Math.pow(ss(.18,1,ma),.8),2,1)}
  const C=basis(cr([1,0,0],POLE),POLE),yaw=4.5+(o.cloudTurn===undefined?time*.0035+ma*.25:o.cloudTurn);
  // C columns: x,y,z with y nearly the pole; use an exact pole frame
  const ez=un(cr([1,0,0],POLE)),ex=cr(POLE,ez),K=[ex,POLE,ez];
  return{uP:P,uPs:S,uVel:V,uClim:col(K),uCloudM:col(mul(rot([0,1,0],yaw),K)),uMa:ma,uTime:time,uMoonPos:o.moon||[1585,205,58,1]}}
const TEX={uLand:['land',0],uSlope:['slope',1],uHeight:['height',1],uCut:['cut',0],uHeat:['heat',1],uFlow:['flow',0],uClouds:['clouds',1,1],uSpace:['space',0],uMoon:['moon',0],uNoise:['noise',0,2]};

async function planetTextures(gl,base,unit0){const out={};let u=unit0||0;
  await Promise.all(Object.entries(TEX).map(async([k,t])=>{const im=new Image();im.src=base+t[0]+'.webp';await im.decode();out[k]={im,t}}));
  for(const k in TEX){const{im,t}=out[k],x=gl.createTexture();gl.activeTexture(gl.TEXTURE0+u);gl.bindTexture(gl.TEXTURE_2D,x);
    gl.pixelStorei(gl.UNPACK_ALIGNMENT,1);gl.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL,false);gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL,false);
    if(t[1])gl.texImage2D(gl.TEXTURE_2D,0,gl.R8,gl.RED,gl.UNSIGNED_BYTE,im);else gl.texImage2D(gl.TEXTURE_2D,0,gl.RGBA,gl.RGBA,gl.UNSIGNED_BYTE,im);
    const mip=k==='uClouds'||k==='uCut'||k==='uHeight'||k==='uNoise'||k==='uMoon';if(mip)gl.generateMipmap(gl.TEXTURE_2D);
    gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_MIN_FILTER,mip?gl.LINEAR_MIPMAP_LINEAR:gl.LINEAR);gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_MAG_FILTER,gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_WRAP_S,t[2]?gl.REPEAT:gl.CLAMP_TO_EDGE);gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_WRAP_T,t[2]===2?gl.REPEAT:gl.CLAMP_TO_EDGE);
    out[k]={tex:x,unit:u++}}
  return out}
function planetApply(gl,pr,tx,U,px){const L=n=>gl.getUniformLocation(pr,n);
  for(const k in tx){gl.activeTexture(gl.TEXTURE0+tx[k].unit);gl.bindTexture(gl.TEXTURE_2D,tx[k].tex);gl.uniform1i(L(k),tx[k].unit)}
  gl.uniformMatrix3fv(L('uP'),false,U.uP);gl.uniform4fv(L('uPs'),U.uPs);gl.uniform3fv(L('uVel'),U.uVel);gl.uniformMatrix3fv(L('uClim'),false,U.uClim);gl.uniformMatrix3fv(L('uCloudM'),false,U.uCloudM);
  gl.uniform1f(L('uMa'),U.uMa);gl.uniform1f(L('uTime'),U.uTime);gl.uniform1f(L('uPx'),px);gl.uniform4fv(L('uMoonPos'),U.uMoonPos)}
G.Planet={uniforms:planetUniforms,textures:planetTextures,apply:planetApply};
})(typeof window==='undefined'?globalThis:window);

window.LAND={parts:{"base":"","parts":[{"name":"sky_day","file":"w/sky_day.webp","rect":[0,0,1920,660],"blend":"normal"},{"name":"sea_data","file":"w/sea_data.webp","rect":[0,440,700,660],"blend":"data"},{"name":"city_day","file":"w/city_day.webp","rect":[1000,540,1280,660],"blend":"normal"},{"name":"city_data","file":"w/city_data.webp","rect":[1000,540,1280,660],"blend":"data"},{"name":"city_lights","file":"w/city_lights.webp","rect":[1000,540,1280,660],"blend":"add"},{"name":"storm_far","file":"w/storm_far.webp","rect":[-240,-20,2160,230],"blend":"normal"},{"name":"storm_near","file":"w/storm_near.webp","rect":[-420,-110,2340,202],"blend":"normal"},{"name":"lava_data","file":"w/lava_data.webp","rect":[328,364,908,653],"blend":"data"},{"name":"cave_data","file":"w/cave_data.webp","rect":[1058,702,1920,931],"blend":"data"},{"name":"plates_deep_day","file":"w/plates_deep_day.webp","rect":[-160,640,2080,1500],"blend":"normal"},{"name":"plates_slab_day","file":"w/plates_slab_day.webp","rect":[0,0,1,1],"blend":"normal","path":[[-260,832],[0,842],[240,880],[480,962],[720,1080],[980,1240],[1240,1430],[1460,1620],[1600,1730]],"thick":92,"travel":300},{"name":"plates_data","file":"w/plates_data.png","rect":[560,960,1180,1300],"blend":"data"},{"name":"sky_dawn","file":"w/sky_dawn.webp","rect":[0,0,1920,660],"blend":"normal"},{"name":"sky_sunset","file":"w/sky_sunset.webp","rect":[0,0,1920,660],"blend":"normal"},{"name":"sky_night","file":"w/sky_night.webp","rect":[0,0,1920,660],"blend":"normal"},{"name":"land_day","file":"w/land_day.webp","rect":[0,180,1920,660],"blend":"normal"},{"name":"land_dawn","file":"w/land_dawn.webp","rect":[0,180,1920,660],"blend":"normal"},{"name":"land_sunset","file":"w/land_sunset.webp","rect":[0,180,1920,660],"blend":"normal"},{"name":"land_night","file":"w/land_night.webp","rect":[0,180,1920,660],"blend":"normal"},{"name":"fields_day","file":"w/fields_day.webp","rect":[950,530,1410,660],"blend":"normal"},{"name":"fields_dawn","file":"w/fields_dawn.webp","rect":[950,530,1410,660],"blend":"normal"},{"name":"fields_sunset","file":"w/fields_sunset.webp","rect":[950,530,1410,660],"blend":"normal"},{"name":"fields_night","file":"w/fields_night.webp","rect":[950,530,1410,660],"blend":"normal"},{"name":"lava","file":"w/lava.webp","rect":[328,364,908,653],"blend":"normal"},{"name":"sea_cut","file":"w/sea_cut.webp","rect":[0,640,1060,800],"blend":"normal"},{"name":"section","file":"w/section.webp","rect":[0,360,1920,1080],"blend":"normal"},{"name":"magma","file":"w/magma.webp","rect":[247,392,953,1080],"blend":"normal"},{"name":"magma_data","file":"w/magma_data.webp","rect":[247,392,953,1080],"blend":"data"},{"name":"cave","file":"w/cave.webp","rect":[1058,702,1920,931],"blend":"normal"},{"name":"plume","file":"w/plume.webp","rect":[560,0,1480,410],"blend":"normal"},{"name":"glow_lava","file":"w/glow_lava.webp","rect":[313,346,914,673],"blend":"add"},{"name":"glow_magma","file":"w/glow_magma.webp","rect":[337,377,925,1080],"blend":"add"}],"tints":{"day":{"section":[1.0,1.0,1.0],"cave":[1.0,1.0,1.0],"water":[1,1,1],"smoke":[1,1,1]},"dawn":{"section":[0.818,0.741,0.805],"cave":[0.818,0.741,0.805],"water":[0.62,0.62,0.76],"smoke":[0.86,0.72,0.78]},"sunset":{"section":[0.967,0.768,0.683],"cave":[0.967,0.768,0.683],"water":[0.8,0.62,0.6],"smoke":[1.0,0.7,0.54]},"night":{"section":[0.247,0.333,0.468],"cave":[0.29,0.375,0.51],"water":[0.2,0.28,0.4],"smoke":[0.24,0.31,0.44]}}},planet:{glsl:"// \"Drifting Worlds\": a cut-open planet. WebGL2 / GLSL ES 3.00. Paste after \"precision highp float;\".\n// Needs the uniforms below (planet.js fills them). Main calls:\n//   vec3 planetScene(vec2 W)  graded display colour of the full 1920x1080 view (space, moon, planet)\n//   vec4 planetBall(vec2 W)   linear light, premultiplied; a = 1 on the ball, 0 in open space (air glow is added light)\n// W = master units, origin top left, y down. Planet centre (960,540), radius 400.\nuniform sampler2D uLand,uSlope,uHeight,uCut,uHeat,uFlow,uClouds,uSpace,uMoon,uNoise;\nuniform mat3 uP[7];      // view -> plate frame (6 plates + collision range)\nuniform vec4 uPs[7];     // half extent of the tile, growth 0..1, atlas column, atlas row\nuniform vec3 uVel[6];    // plate angular velocity (view frame)\nuniform mat3 uClim;      // view -> climate frame (y = pole)\nuniform mat3 uCloudM;    // view -> cloud map frame\nuniform float uMa,uTime,uPx;   // 0..1, seconds, one device pixel in W units\nuniform vec4 uMoonPos;   // x,y,radius in W units, visibility\n\nconst vec2 PC=vec2(960.,540.);const float PR=400.;\nconst vec3 N1=vec3(0.624338,0.668533,0.404061),N2=vec3(0.624338,-0.737933,0.256235),N3=vec3(-0.469472,-0.092293,0.878111);   // normals of the three cut planes\nconst vec3 SUN=vec3(-0.680408,0.420252,0.600360);\nconst vec3 SUNC=vec3(1.,.83,.64)*2.35,SKYC=vec3(.42,.54,.74)*.20;\nconst float RELIEF=.046;   // height of the highest peak in planet radii\n\nfloat ss(float a,float b,float x){return smoothstep(a,b,x);}\nvec3 bb(float T){return vec3(pow(max(T*1.75,0.),2.)*2.9,pow(max(T-.13,0.),1.8)*2.3,pow(max(T-.45,0.),2.)*2.2);}\n\n// height of the surface at direction p. e>0 land (1 = highest peak), e<0 sea depth (-1 = open floor)\nfloat hgt(vec3 p,out int id,out vec2 uv){\n  float e=-1.;id=-1;uv=vec2(0);\n  for(int i=0;i<7;i++){\n    vec3 q=uP[i]*p;if(q.z<.72)continue;\n    vec2 t=2.*q.xy/((1.+q.z)*uPs[i].x);if(max(abs(t.x),abs(t.y))>.985||uPs[i].y<.01)continue;\n    vec2 a=(t*.5+.5+uPs[i].zw)*vec2(.25,.5);\n    float v=textureLod(uHeight,a,0.).r,h=v>.35?pow((v-.35)/.65,1.6667)*uPs[i].y:max(v/.35-1.,-1.);\n    if(i==6&&v<.36)h=-1.;\n    if(h>e){e=h;id=i;uv=a;}\n  }\n  return e;\n}\n// 0 = ocean plate, 1 = thick continent, from a coarse level of the height map\nfloat root(vec3 p){\n  float r=0.;\n  for(int i=0;i<6;i++){vec3 q=uP[i]*p;if(q.z<.72)continue;vec2 t=2.*q.xy/((1.+q.z)*uPs[i].x);if(max(abs(t.x),abs(t.y))>.97)continue;\n    r=max(r,textureLod(uHeight,(t*.5+.5+uPs[i].zw)*vec2(.25,.5),4.6).r);}\n  return ss(.10,.36,r);\n}\nfloat hg(vec3 p){int i;vec2 u;return max(hgt(p,i,u),0.)*RELIEF;}\n\n// sea floor: spreading ridges with transform steps where plates part, trenches where they meet\n// returns relief (x), light slope (y), glow (z)\nfloat crest;\nvec3 pc(int i){return vec3(uP[i][0].z,uP[i][1].z,uP[i][2].z);}      // plate centre in the view frame\nvec3 seafloor(vec3 p){\n  vec2 u=p.xy/(1.+max(p.z,-.5))*4.2;vec4 n=textureLod(uNoise,u*.13,.5);vec3 g=textureLod(uNoise,u*.55,.5).rgb;\n  float b=-2.,d=9.;int i1=0,i2=0;\n  for(int i=0;i<6;i++){float q=dot(pc(i),p);if(q>b){b=q;i1=i;}}\n  vec3 c1=pc(i1);for(int i=0;i<6;i++)if(i!=i1){vec3 c=pc(i);float q=(b-dot(c,p))/length(c-c1);if(q<d){d=q;i2=i;}}   // distance to the plate border\n  vec3 dr=normalize(pc(i2)-c1);float sg=i1>i2?-1.:1.;\n  float al=dot(p,cross(c1,dr))*sg*9.+n.r*1.6,fa=abs(fract(al+.5)-.5);                    // along the ridge, transform steps\n  float hs=fract(sin(floor(al)*127.1+float(i1*i2+i1+i2)*3.7)*437.5)-.5;\n  float sd=d+sg*(hs*.036+(n.r-.5)*.05+(n.g-.5)*.022+(g.g-.5)*.010),t=abs(sd);\n  float cv=dot(cross(uVel[i1]-uVel[i2],p),dr),open=ss(.02,-.10,cv)*ss(.02,.12,uMa),cl=ss(.03,.12,cv);   // cv>0 closing\n  float rd=exp(-t/.032),ax=exp(-pow(t/.0055,2.)),fz=exp(-pow(fa/.05,2.))*open*exp(-t/.05);\n  crest=open*rd*(.40+1.2*ss(.30,.72,g.g*.65+g.b*.35))*(1.-.70*ax)*(1.-.5*fz);\n  float h=crest*.55-cl*.9*exp(-pow(t/.016,2.))+(g.g-.5)*.40+(n.r-.5)*.5-fz*.2;\n  float sl=dot(dr,SUN)*clamp(sd/.006,-1.,1.)*open*rd*1.1+(g.g-g.b)*(.35+.9*open*rd)+(n.b-n.r)*.40;\n  return vec3(h,sl,open*exp(-pow(t/.0030,2.))*ss(.45,.70,g.b));\n}\n\nvec3 surface(vec3 p,float z){            // p = unit direction in the view frame\n  int id;vec2 uv;float e=hgt(p,id,uv);\n  float nl0=dot(p,SUN),day=ss(-.10,.16,nl0),hz=1.-clamp(p.z,0.,1.);\n  vec3 sun=SUNC*mix(vec3(1.05,.55,.30),vec3(1.),ss(-.02,.34,nl0));\n  vec3 nz=textureLod(uNoise,p.xy/(1.+max(p.z,-.5))*2.6,.5).rgb;\n  float lat=(uClim*p).y,alat=abs(lat);\n  vec3 n=p,col;vec3 alb=vec3(.2);\n  if(id>=0){\n    alb=pow(textureLod(uLand,uv,0.).rgb,vec3(2.2));\n    vec2 sy=vec2(uv.x,uv.y*.5),s=vec2(textureLod(uSlope,sy,0.).r,textureLod(uSlope,sy+vec2(0.,.5),0.).r)*2.-1.;\n    s=sign(s)*pow(abs(s),vec2(1.4286))*2.5*ss(-.02,.004,e)*(id==6?uPs[6].y:1.);\n    vec3 ex=vec3(uP[id][0].x,uP[id][1].x,uP[id][2].x),ey=vec3(uP[id][0].y,uP[id][1].y,uP[id][2].y);\n    ex=normalize(ex-p*dot(ex,p));ey=normalize(ey-p*dot(ey,p));\n    n=normalize(p-(ex*s.x+ey*s.y)*.95);\n  }\n  // cast shadow: a few steps along the ground to the sun\n  float sh=1.;\n  if(nl0>-.05&&nl0<.93){\n    vec3 td=normalize(SUN-p*nl0);float h0=max(e,0.)*RELIEF,tn=nl0/sqrt(1.-nl0*nl0);\n    float jt=.75+.5*fract(sin(dot(gl_FragCoord.xy,vec2(12.9,78.2)))*437.6),d=.010*jt;\n    for(int k=0;k<4;k++){float hh=hg(normalize(p+td*d))-d*d*.5;sh=min(sh,1.-ss(-.15,.55,(hh-h0-d*tn*.55)/(d*.42)));d*=1.75;}\n  }\n  // clouds and their shadow\n  vec3 cq=uCloudM*normalize(p+SUN*.012);\n  vec2 cu=vec2(atan(cq.x,cq.z)*.1591549+.5,asin(clamp(cq.y,-1.,1.))*.3183099+.5);\n  float csh=textureLod(uClouds,cu,1.).r;\n  cq=uCloudM*p;vec2 cv=vec2(atan(cq.x,cq.z)*.1591549+.5,asin(clamp(cq.y,-1.,1.))*.3183099+.5);\n  float c=textureLod(uClouds,cv,0.).r;vec3 nc=textureLod(uNoise,p.xy/(1.+max(p.z,-.5))*5.5,.5).rgb;c=clamp(c*(1.+2.1*(nc.g-.5)*(1.-.5*c)+.5*(nc.b-.5))*1.16-.17,0.,1.);\n  sh*=1.-.62*csh*(1.-.5*c);\n  float ice=ss(.945,.965,alat+(nz.r-.5)*.10+(nz.g-.5)*.035+max(e,0.)*.12);\n  if(e>0.){\n    float sn=max(ice,ss(.88,1.02,alat+(nz.r-.5)*.14+e*.55)*.8);\n    alb=mix(alb,vec3(.74,.78,.83),sn);\n    float df=max(dot(n,SUN),0.);\n    col=alb*(sun*df*sh*day+SKYC*(.5+.5*n.y)*(.25+.75*day)+vec3(1.,.8,.6)*.05*day);\n  }else{\n    float d=-e;vec3 fl=seafloor(p);d=clamp(d-fl.x*.16*ss(.6,1.,d),0.,1.3);\n    float nl=max(nl0,0.);\n    vec3 deep=mix(vec3(.0072,.026,.060),vec3(.0045,.016,.040),ss(.7,1.15,d));\n    vec3 bed=(id>=0?mix(vec3(.12),alb,ss(.98,.8,-e)):vec3(.12))*exp(-d*vec3(26.,11.,9.)*1.8);\n    deep+=vec3(.010,.058,.082)*crest*(1.+.9*clamp(fl.y,-.8,1.));\n    vec3 teal=vec3(.010,.082,.102)*exp(-d*6.);\n    float lf=1.+clamp(fl.y,-1.,1.)*.75+fl.x*.75;\n    col=(bed*1.1+teal+deep*max(lf,.15))*(sun*nl*sh*.95*day+SKYC*1.4*(.2+.8*day));\n    // sun glitter on a rough sea\n    vec3 w=normalize(p+(nz-.5)*.07),h=normalize(SUN+vec3(0,0,1));float nh=max(dot(w,h),0.);\n    float fr=.03+.97*pow(1.-max(p.z,0.),5.);\n    col+=sun*vec3(.62,.86,1.25)*day*sh*(pow(nh,70.)*.011+pow(nh,500.)*.03)+sun*day*fr*vec3(.30,.38,.46)*.10;\n    col+=bb(.33)*fl.z*.40;\n    // sea ice\n    vec3 ic=vec3(.60,.68,.75)*(.75+.5*nz.g);col=mix(col,ic*(sun*nl*sh*day+SKYC),ice*ss(.30,.52,nz.b+ice*.35)*.94);\n  }\n  // clouds lit like small relief\n  vec3 cl=vec3(.80,.81,.82)*(sun*max(nl0*.92+.08+(c-csh)*.75,.02)*day+SKYC*(.3+.9*day)*1.6);\n  col=mix(col,cl,ss(0.,.85,c)*.94);\n  // air: thicker to the limb\n  float f=pow(hz,2.6);vec3 air=mix(vec3(.16,.33,.62),vec3(.62,.55,.46),pow(max(dot(vec3(p.xy,0.),vec3(-.85,.53,0.)),0.),3.)*.45);\n  col=col*(1.-.55*f*vec3(.6,.8,1.))+air*(f*.85+.018)*ss(-.22,.45,nl0)*1.25;\n  return col;\n}\n\n// one of the three cut faces, or the inner core ball\nvec3 cutFace(vec2 q){\n  float rr=dot(q,q);\n  float z1=-dot(q,N1.xy)/N1.z,z2=-dot(q,N2.xy)/N2.z,z3=-dot(q,N3.xy)/N3.z,z=max(z1,max(z2,z3));\n  const float RI=.205;\n  if(rr<RI*RI){float zb=sqrt(RI*RI-rr);if(zb>z){\n      vec3 n=vec3(q,zb)/RI;vec2 u=(n.xy*.30+vec2(.5))*.5+.5;float t=textureLod(uHeat,u,0.).r,li=pow(n.z,.8)*mix(.45,1.,ss(0.,.30,min(dot(n,N1),min(dot(n,N2),dot(n,N3)))));\n      return bb((.28+.50*li)*(.45+.86*t)+.008*sin(uTime*.7))*1.0+vec3(.5,.42,.30)*pow(max(dot(n,normalize(SUN+vec3(0,0,1))),0.),24.)*.5;}}\n  int k=z==z1?0:(z==z2?1:2);vec3 P=vec3(q,z);\n  vec2 ab=k==0?vec2(dot(P,N2),dot(P,N3)):(k==1?vec2(dot(P,N3),dot(P,N1)):vec2(dot(P,N1),dot(P,N2)));ab=max(ab,vec2(.0006));\n  float r=length(ab);vec3 dir=P/r;int id;vec2 uv;float e=hgt(dir,id,uv);\n  float px=uPx/PR*1.2;\n  if(r>1.+max(e,0.)*RELIEF+px*.3)return surface(dir,z);\n  float land=ss(-.75,.0,e);\n  if(r>.70){ // the root of a continent is smoother than its coast\n    vec3 tg=normalize(cross(k==0?N1:(k==1?N2:N3),dir));land=.5*(root(normalize(dir+tg*.022))+root(normalize(dir-tg*.022)));\n  }\n  float top=1.+(e>0.?e*RELIEF:e*.017),moho=1.-mix(.062,.130,land)-max(e,0.)*.045;\n  float rt=r>moho?mix(.870,mix(.935,.9985,land),clamp((r-moho)/(top-moho),0.,1.)):(r>.76?mix(.76,.870,(r-.76)/(moho-.76)):r);\n  vec2 of=vec2(k==1?.5:0.,k==2?.5:0.),t=ab*(rt/r)*.5;\n  float lod=max(log2(2.56*uPx*(k==2?1.05:1.5)),0.);t=clamp(t,.002,.498);vec3 col=pow(textureLod(uCut,t+of,lod).rgb,vec3(2.2))*1.6;\n  float bas=(1.-land)*ss(moho-.002,moho+.002,r);col=mix(col,vec3(dot(col,vec3(.33)))*vec3(.50,.52,.58),bas*.8);\n  // slow convection: two phases of the same picture carried along the flow\n  float T;\n  if(r<.90){\n    vec2 fl=(textureLod(uFlow,t+of,0.).rg-.5)*2.,lo=of+.0015,hi=of+.4985;\n    float p1=fract(uTime*.045),p2=fract(p1+.5),w=abs(p1*2.-1.);\n    T=mix(textureLod(uHeat,clamp(t-fl*(p1-.5)*.030+of,lo,hi),0.).r,textureLod(uHeat,clamp(t-fl*(p2-.5)*.030+of,lo,hi),0.).r,w);\n  }else T=textureLod(uHeat,t+of,0.).r;\n  T*=ss(.890,.860,rt);\n  float cr=ss(0.,.16,min(ab.x,ab.y));                                 // inner corner between two faces\n  col*=mix(.50,1.,cr)*(k==0?1.05:(k==1?.75:1.25));\n  vec3 em=bb(T);col+=em*(k==1?.86:1.)*mix(.80,1.,cr);\n  // thin sunlit edge and soil line, like the master cut\n  float dt=(top-r)*PR;if(e>0.)col=mix(col,vec3(.05,.036,.022),ss(2.4,.6,dt)*.75);\n  if(r>top){float dw=(1.-r)*PR;vec3 wc=mix(vec3(.022,.130,.155),vec3(.004,.028,.058),1.-exp(-dw/3.))*(k==2?.42:1.);col=wc*(1.+1.2*exp(-dw/.8));}\n  return col;\n}\n\nvec4 planetBall(vec2 W){\n  vec2 q=(W-PC)/PR;q.y=-q.y;float rho=length(q),px=uPx/PR;\n  vec3 air=vec3(0);\n  { // glow of the air outside the limb\n    float a=max(rho-1.,0.);vec2 d=q/max(rho,1e-3);float li=ss(-.75,.75,dot(vec3(d,.0),SUN)+.12);\n    air=(mix(vec3(.10,.27,.62),vec3(.50,.48,.46),li*li*.35)*exp(-a/.0125)*1.05+vec3(.05,.12,.26)*exp(-a/.055)*.35)*li*step(1.,rho);\n  }\n  if(rho>1.+RELIEF)return vec4(air,0.);\n  // relief: find the displaced ground along the ray\n  float a=1.;vec3 p;\n  if(rho>.80){\n    float rm=1.+RELIEF*.8,z=sqrt(max(rm*rm-rho*rho,0.)),ze=rho<1.?sqrt(1.-rho*rho):0.,best=1e3;vec3 bp=vec3(q,ze);bool hit=false;float zp=z,dp=1.;\n    for(int i=0;i<8;i++){\n      float zz=mix(z,ze,float(i+1)/8.);vec3 v=vec3(q,zz);float l=length(v),g=l-1.-hg(v/l);\n      if(g<best){best=g;bp=v;}\n      if(g<=0.){float f=dp/(dp-g);bp=vec3(q,mix(zp,zz,f));hit=true;break;}\n      zp=zz;dp=max(g,1e-5);\n    }\n    if(!hit&&rho>=1.)a=1.-ss(0.,1.3*px,best);\n    p=normalize(bp);\n  }else{\n    p=vec3(q,sqrt(1.-rho*rho));float h=hg(p);p=vec3(q,sqrt((1.+h)*(1.+h)-rho*rho));h=hg(normalize(p));p=normalize(vec3(q,sqrt((1.+h)*(1.+h)-rho*rho)));\n  }\n  if(a<=.002)return vec4(air,0.);\n  float m=min(dot(p,N1),min(dot(p,N2),dot(p,N3))),w=ss(-.8*px,.8*px,m);\n  vec3 col=vec3(0);\n  if(w<1.)col+=(1.-w)*(surface(p,p.z)+vec3(1.,.40,.12)*.05*exp(m/.035));\n  if(w>0.)col+=w*cutFace(q);\n  // the thick air in front of the open rock stays clear: only a trace of haze at the limb\n  return vec4(col*a+air*(1.-a),a);\n}\n\nvec3 aces(vec3 x){x*=.72;return clamp(x*(2.51*x+.03)/(x*(2.43*x+.59)+.14),0.,1.);}\nvec3 planetGrade(vec3 c,vec2 W){                 // same grade as the master picture\n  c=pow(aces(c),vec3(1./2.2));float l=dot(c,vec3(.3,.59,.11));c=l+(c-l)*.94;\n  vec2 v=W/vec2(960.,540.)-1.;c*=1.-.20*clamp(v.x*v.x*.55+v.y*v.y*.6-.25,0.,1.);\n  return c+(fract(sin(dot(floor(W/uPx),vec2(12.9898,78.233)))*43758.5)-.5)*.016;\n}\nvec3 planetScene(vec2 W){\n  vec3 bg=textureLod(uSpace,W/vec2(1920.,1080.),0.).rgb;\n  vec2 m=(W-uMoonPos.xy)/uMoonPos.z;\n  if(uMoonPos.w>0.&&max(abs(m.x),abs(m.y))<1.05){vec4 t=textureLod(uMoon,m/2.1+.5,max(log2(183.*uPx/uMoonPos.z),0.));bg=mix(bg,t.rgb,t.a*uMoonPos.w);}\n  // undo the display curve of the space picture, so that the air glow is added in linear light\n  vec4 b=planetBall(W);vec3 y=pow(bg,vec3(2.2));\n  vec3 li=(-(.03-.59*y)+sqrt(max((.03-.59*y)*(.03-.59*y)+4.*(2.51-2.43*y)*.14*y,0.)))/(2.*(2.51-2.43*y))/.72;\n  return planetGrade(b.rgb+li*(1.-b.a),W);\n}\n",base:'w/p/'}};
