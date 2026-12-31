/* Terrane roadmap land: a WebGL2 compositor for one photographic side view that grows. See NOTES.md.
   makeScene(canvas, onFrame, basePath) -> {P,G,set,home,pause,at,kick,ready} or null without WebGL2.
   basePath: folder with parts.json, or {base:'folder/',parts:[...],tints,quakes} when the table is already in the page. */
window.makeScene=function(cv,onFrame,basePath){
'use strict';
const O=window.makeScene.options||{},gl=cv.getContext('webgl2',{alpha:false,antialias:false,depth:false,powerPreference:'high-performance',preserveDrawingBuffer:!!O.keep});
if(!gl)return null;
const calm=matchMedia('(prefers-reduced-motion:reduce)').matches,cl=(x,a=0,b=1)=>Math.min(b,Math.max(a,x)),ss=(a,b,x)=>{x=cl((x-a)/(b-a));return x*x*(3-2*x)},mix=(a,b,t)=>a+(b-a)*t;
/* ---------- world ---------- */
const HOME=[8,-250,1912,1078],WIDE=[-690,-330,2610,1740],PC=[960,2852],PR=2200;
/* ---------- values: critically damped, so every move starts and ends softly ---------- */
const P={lava:1,wave:1,swift:0,years:0,plates:0,drift:0,hour:15,cloud:0,look:0,water:.6,bend:0,ma:0,x:960,y:540,w:1920,h:1080},G={...P},V={};
const SP={x:3.4,y:3.4,w:3.2,h:3.2,years:1.5,hour:3.2,drift:2.4,ma:1.5,look:2.2,water:3,bend:2.3,swift:4,plates:2.6,cloud:2,lava:2.6,wave:3},LG={w:1,h:1};
for(const k in P)V[k]=0;
function move(dt){let busy=false;for(const k in P){const lg=LG[k],g=lg?Math.log(G[k]):G[k];let p=lg?Math.log(P[k]):P[k];const w=SP[k],d=p-g;
  if(Math.abs(d)<1e-4*(k==='x'||k==='y'?100:1)&&Math.abs(V[k])<1e-3){P[k]=G[k];V[k]=0;continue}
  busy=true;const e=Math.exp(-w*dt),c=V[k]+w*d;p=g+(d+c*dt)*e;V[k]=(V[k]-w*c*dt)*e;P[k]=lg?Math.exp(p):p}return busy}
/* ---------- shaders ---------- */
const VS=`#version 300 es
precision highp float;layout(location=0)in vec2 a;layout(location=1)in vec2 b;
uniform vec4 uR,uE,uC;uniform vec2 uPar;uniform float uStrip,uUl;uniform sampler2D uUp;out vec2 v,w;
void main(){vec2 p;if(uStrip>.5){p=a;v=b;w=a;}else{p=mix(uR.xy-uE.xy,uR.zw+uE.zw,a);v=(p-uR.xy)/(uR.zw-uR.xy);w=p;}
 if(uUl!=0.&&p.x>1180.){vec2 u=textureLod(uUp,(p-vec2(1180.,140.))/vec2(1440.,1608.),0.).rg;p.y-=uUl*(u.r-u.g)*48.;}/* the mountains grow */
 p+=uPar;gl_Position=vec4((p-uC.xy)*uC.zw,0,1);}`;
const FH=`#version 300 es
precision highp float;precision highp int;in vec2 v,w;out vec4 o;
uniform sampler2D uA,uB1,uB2,uB3,uD,uX,uN;uniform vec4 uHas,uW,uR,uZ,uV,uU,uF;uniform vec3 uSun,uSky,uHz;uniform vec4 uDR;uniform vec3 uTi[3];uniform float uHT,T,uPx,uDark,uWet,uEmit,uNite;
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
/* storm: shade below the clouds, wet ground, lightning */
vec3 env(vec3 c){if(uNite>.9&&w.y<656.)c*=1.-(.15*uW.x+.08*(uW.y+uW.z))*(1.-uDark)*ss(.48,.72,n2(w/vec2(230.,46.)+vec2(-T*.045,3.))*.7+n2(w/vec2(83.,19.)+vec2(-T*.06,9.))*.3)*ss(656.,640.,w.y);float g=lum(c);if(uDark>0.){vec3 G=vec3(0.,0.,.42);if(w.y<656.){vec2 q=vec2(w.x/1920.,(w.y-180.)/480.);G=texture(uX,q).rgb;G.b=mix(.42,G.b,ss(660.,640.,w.y));}float s=G.b*uDark;c=mix(c,vec3(g)*vec3(.95,1.,1.05),.32*s)*(1.-(.54-.3*uW.w)*s);c*=1.-.32*uWet*G.r*(1.-s*.4);c+=uWet*G.g*grade(.5*uHz+.8*uSky)*.20;g=lum(c);}
 return c+(c*.45+g*.7)*uZ.z*vec3(.75,.85,1.1)*mix(.50,1.7,uW.w)*mix(1.,.10,ss(600.,800.,w.y))*(.10+.95*exp(-pow((w.x-uZ.w)/480.,2.)));}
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
#define OUT(c,al) {float A_=(al)*uZ.y;o=vec4((c)*A_,A_);}
`;
const FS={
layer:`void main(){vec2 q=v;if(v.y>1.){float h=uR.w-uR.y,k=abs(mod(w.y-uR.w,190.)-95.);q.y=1.-(95.-k+1.)/h;}/* below the picture only its lowest 95 units go on, folded */vec4 c;if(uU.y>.5){vec2 tx=.55/vec2(textureSize(uA,0));c=(lay(q+tx*vec2(1.,.4))+lay(q+tx*vec2(-.4,1.))+lay(q+tx*vec2(-1.,-.4))+lay(q+tx*vec2(.4,-1.)))*.25;float z=ss(.62,.30,uPx);vec2 g=vec2(w.x,w.y+7.*n2(w/60.));float gr=(n2(g*vec2(1.1,2.6))-.5)*.26+(n2(g*vec2(2.7,4.1)+9.)-.5)*.26+(ss(.74,.92,n2(g*vec2(.9,1.3)+31.))-.06)*.22;c.rgb*=1.+gr*z;}else c=lay(q);if(uU.x>0.)c*=ss(0.,uU.x,w.x-uR.x);vec3 r=env(c.rgb);if(v.y>1.)r*=exp(-(w.y-uR.w)/130.);if(uEmit>.5)r*=0.;OUT(r,c.a)}`,
sky:`uniform vec4 uQ;
/* above the picture the sky goes on in the mean color of its upper border */
vec3 one(sampler2D t,vec2 q,float b){vec3 c=texture(t,q).rgb;if(b>0.){vec3 m=vec3(0.);for(int i=0;i<4;i++)m+=textureLod(t,vec2(.2+.2*float(i),.01),6.).rgb*.25;c=mix(c,m,b);}return c;}
void main(){vec2 p=uQ.xy+(v-.5)*uQ.zw,q=(p-uR.xy)/(uR.zw-uR.xy);float up=max(0.,uR.y-p.y),b=ss(60.,-40.,p.y-uR.y);q=clamp(q,vec2(.001,.002),vec2(.999,.998));vec3 r=vec3(0.);
 if(uW.x>0.)r+=uW.x*one(uA,q,b);if(uW.y>0.)r+=uW.y*(uHas.x>.5?one(uB1,q,b):one(uA,q,b)*.7);if(uW.z>0.)r+=uW.z*(uHas.y>.5?one(uB2,q,b):one(uA,q,b)*.7);if(uW.w>0.)r+=uW.w*(uHas.z>.5?one(uB3,q,b):one(uA,q,b)*.1);
 /* between sunset and night: no green */r=mix(r,vec3(lum(r)),.22*uW.z);float tw=4.*uW.z*uW.w;r*=mix(vec3(1.),vec3(1.04,.82,.98),tw*.8);
 r*=exp(-up/900.);float k=.72*uDark;k*=1.-.75*exp(-pow((p.y-440.)/110.,2.)-pow(p.x/900.,2.));r=mix(r,vec3(lum(r))*vec3(.96,1.,1.05),.8*k)*(1.-.5*k*(1.-.4*uW.w));
 r+=uZ.z*vec3(.06,.075,.11)*exp(-pow((p.x-uZ.w)/600.,2.));o=vec4(r,0.);}`,
sea:`void main(){vec2 dv=dq(w);vec3 D=texture(uD,dv).rgb;D.r*=inq(dv);float g=uHas.w>.5?D.b:clamp((652.-w.y)/194.,0.,1.),ps=mix(1.,.34,sqrt(g)),am=uV.x,far=ss(1.,.35,g);
 vec2 a=vec2(w.x-960.,(w.y-452.)*3.2)/ps;a.x+=a.y*.10;/* wave rows get smaller to the horizon */
 float s1=n2(vec2(a.x/19.+T*.42,a.y/17.-T*.50)),s2=n2(vec2(a.x/12.-T*.38,a.y/8.-T*.72)+40.),s3=n2(vec2(w.x/90.+T*.07,w.y/16.-T*.09)+90.),sl=(s1-.5)*.6+(s2-.5)*.4;
 vec2 q=v+vec2(sl*4.2,(s1-s2)*1.7)*ps*am/(uR.zw-uR.xy);vec4 c=lay(q);float A=texture(uA,v).a*(uV.y>.5?D.r:1.);if(A<.004)discard;vec3 r=c.rgb*(1.+am*(sl*.62*far+(s3-.5)*.20*far));
 float px=max(1.,uPx*1.3),col=exp(-pow((w.x-62.)/mix(92.,165.,g),2.)),gl=n2(vec2(w.x/max(3.6*ps,px)+T*.9,w.y/max(1.5*ps,px)-T*.8))*n2(vec2(w.x/max(5.3*ps,px)-T*.7,w.y/max(2.1*ps,px)+T*.6)+11.);
 gl+=.20*(s3-.5)+.24*sl+.10*(col-.75);float tiny=ss(1.1,2.6,px/ps);gl=mix(pow(ss(.43,.92,gl),1.5)*2.3,ss(.36,.80,gl)*.62,tiny);gl*=.55+.9*n2(w/vec2(7.,3.)*mix(1.,.4,tiny)+T*.6);vec3 lc=uW.x*vec3(1.,.93,.80)*.8+uW.y*vec3(1.,.74,.60)*.9+uW.z*vec3(1.,.60,.30)*1.15+uW.w*vec3(.42,.52,.70)*.35;
 r+=lc*gl*col*.70*mix(.35,1.,am)*mix(.45,1.,far)*(1.-.8*uDark)+lc*col*.07*(uW.y+uW.z);
 if(uHas.w>.5){float b=exp(-D.g*160./7.)*ss(0.,.10,w.x/1920.),fn=n2(w/vec2(5.,2.4)+vec2(T*.12,0.)),wv=sin(b*7.+T*.75+n2(w/vec2(30.,12.))*4.);r=mix(r,mix(vec3(.86,.90,.90),vec3(.16,.21,.30),uW.w)*(1.-.4*uDark),am*b*ss(.25,.95,wv*.5+fn)*.55*ss(.12,.7,b));}
 if(uEmit>.5)r*=0.;OUT(env(r),A)}`,
water:`float cau(vec2 p,float t){vec2 i=p;float c=1.;for(int n=0;n<4;n++){float s=t*(1.-3.5/float(n+1));i=p+vec2(cos(s-i.x)+sin(s+i.y),sin(s-i.y)+cos(s+i.x));c+=1./length(vec2(p.x/(sin(i.x+s)/.005),p.y/(cos(i.y+s)/.005)));}c/=4.;c=1.17-pow(c,1.4);return pow(abs(c),8.);}
void main(){vec3 D;float dw=max(0.,w.y-652.);D=uHas.w>.5?texture(uD,dq(w)).rgb:vec3(1.,.16,exp(-dw/45.)*.75);float ex=uHas.w>.5?1.:texture(uA,v).a,am=.35+.65*uV.x,zd=D.g*255.;vec4 c=lay(v+vec2(sin(w.y*.13+T*.8),0.)*.5*am*ss(4.,30.,dw)/(uR.zw-uR.xy));vec3 r=c.rgb;
 float sx=w.x-.62*dw,ry=n2(vec2(sx/21.+T*.10,T*.13))*.6+n2(vec2(sx/8.5-T*.13,T*.21+7.))*.4;float li=uW.x+uW.y*.7+uW.z*.75+uW.w*.12;
 r*=1.+(ry-.48)*1.5*exp(-dw/75.)*am;r+=vec3(.16,.42,.44)*ss(.52,.80,ry)*exp(-dw/60.)*.30*li*am;
 if(w.x>420.){OUT(env(c.rgb)*(uEmit>.5?0.:1.),D.r*ex)return;}float k=cau(mod(vec2(w.x+zd*.35,(w.y+zd*.5)*1.6)/7.5,6.2832)-250.,T*.55);r+=vec3(.55,.80,.72)*min(k,1.)*D.b*.40*li*am;
 float ln=652.6+uV.x*(n2(vec2(w.x/16.+T*.8,T*.4))-.5)*2.6;float e=max(uPx,.55);r=mix(r,mix(vec3(.70,.88,.88),vec3(.16,.24,.33),uW.w),exp(-pow((w.y-ln)/e,2.))*.85);r+=vec3(.18,.38,.38)*li*exp(-max(0.,w.y-ln)/3.2)*.5;
 if(uEmit>.5)r*=0.;OUT(env(r),D.r*ex)}`,
lava:`void main(){vec2 h=heat(uD,v,uR.zw-uR.xy);float L=ss(0.,.85,uV.x),H=h.x*mix(.10,1.,L);vec3 c=fire(H);c=mix(vec3(.075,.062,.060)*(1.+.5*n2(w/3.))*(1.-.7*uW.w),c,ss(.0,.35,L));
 if(uEmit>.5){o=vec4(c*vec3(1.,.74,.45)*ss(.16,.60,H)*h.y*L*uZ.y,h.y*h.y*uZ.y);return;}OUT(c,h.y*mix(.72,1.,L))}`,
/* lava streams: color picture + data (R way from the crater 0..1, G 1 in the middle, B crust) */
stream:`void main(){vec4 c=texture(uA,v);if(c.a<.004)discard;vec3 b=c.rgb/c.a,D=texture(uD,dq(w)).rgb;float h=dot(b,vec3(.32,.85,0.)),s=D.r*406.,L=ss(0.,.85,uV.x);
 float t=T*mix(9.,3.2,D.r),n=fb(vec2((s-t)/7.,D.g*2.2+n2(w/9.)*1.4)),m=n2(vec2((s-t*1.25)/19.,3.));h*=1.+(1.1*(n-.5)+.55*(m-.5))*ss(.0,.35,D.g);h-=.12*ss(.56,.70,n)*ss(.9,.3,h);h=clamp(h,.05,1.)*(1.+.04*sin(T*1.9+s*.06));
 float fr=ss(D.r-.10,D.r+.02,uV.x*1.15)*ss(0.,.12,uV.x);float u0=fb(w/4.5+n2(w/9.)*2.),u1=fb((w+vec2(1.3,1.6))/4.5+n2((w+vec2(1.3,1.6))/9.)*2.);vec3 k=mix(vec3(.205,.165,.145)*(.55+.75*u0+1.7*(u0-u1)+.35*(n2(w*1.6)-.5))*mix(.62,1.,ss(.05,.45,D.g))*(1.-.7*uW.w),fire(h),fr);float lk=ss(27.,20.,abs(w.x-643.))*ss(407.,404.,w.y)*ss(393.,395.,w.y);k=mix(k,(mix(vec3(.20,.36,.36),vec3(.07,.21,.24),ss(394.,404.,w.y))+vec3(.12,.13,.12)*(n2(vec2(w.x/4.+T*.4,w.y*1.9-T*.3))-.35))*(1.-.75*uW.w),lk*(1.-fr));/* a cold crater holds a lake */if(uEmit>.5){o=vec4(k*vec3(1.,.74,.45)*ss(.16,.60,h)*c.a*fr*uZ.y,c.a*c.a*uZ.y);return;}OUT(k,c.a*mix(.8,1.,fr))}`,
/* magma: color picture + data (RG flow, B heat); its dark contact rock stays as it is */
magma:`void main(){vec2 sz=uR.zw-uR.xy;vec4 c=texture(uA,v);if(c.a<.004)discard;vec3 b=c.rgb/c.a,D=texture(uD,dq(w)).rgb;vec2 f=(D.rg*255.-128.)/127.;f*=30.;float t=T*.20+n2(w/70.)*2.,a=fract(t),e=fract(t+.5),m=abs(1.-2.*a);
 vec4 q0=texture(uA,v-f*(a-.5)/sz),q1=texture(uA,v-f*(e-.5)/sz);const vec3 K=vec3(.32,.85,0.);float h0=dot(b,K),h=mix(dot(q0.rgb/max(q0.a,.05),K),dot(q1.rgb/max(q1.a,.05),K),m);h=mix(h,h0,.42);
 float cr=mix(fb((w-f*(a-.5))/8.),fb((w-f*(e-.5))/8.+31.),m),bg=mix(fb((w-f*(a-.5))/30.+7.),fb((w-f*(e-.5))/30.+47.),m);h*=.97+.75*(cr-.5)+.95*(bg-.5);h=h>.74?.74+(h-.74)*.42:h;h=clamp(h,.04,1.)*(1.+.04*sin(T*1.5+bg*9.));
 float M=ss(.10,.24,h0),L=ss(0.,.85,uV.x);b=mix(vec3(lum(b))*vec3(1.,.95,.93),b,L);float cx=fb(w/34.+3.),cz=n2(w*.85),cy=n2(w*1.6+20.),jx=w.x+26.*n2(w/38.)+.22*w.y,jy=w.y+20.*n2(w/44.+8.)-.10*w.x,jo=min(abs(fract(jx/47.)-.5)*47.,abs(fract(jy/39.)-.5)*39.),sk=fb(w/11.)-fb((w+vec2(2.2,2.2))/11.);vec3 cg=mix(vec3(.245,.205,.185),vec3(.335,.305,.285),cx)+vec3(.075,.066,.06)*ss(.60,.88,cz)-vec3(.075,.07,.066)*ss(.60,.88,cy);cg*=1.+1.5*sk;cg*=1.-.42*ss(1.5,.25,jo)*ss(.35,.55,n2(w/21.+4.));cg*=mix(.48,1.,ss(.14,.42,h0));vec3 k=mix(cg*ss(1340.,820.,w.y+90.)*(1.-.7*uW.w),fire(h),L);k=mix(b*mix(vec3(1.),vec3(.95,.62,.55),uW.w),k,M);if(uEmit>.5){o=vec4(k*vec3(1.,.74,.45)*ss(.16,.60,h)*M*c.a*L*uZ.y,max(M,ss(.3,.9,c.a))*c.a*uZ.y);return;}OUT(k,c.a)}`,
/* fields and roads spread from the village */
grow:`void main(){vec4 c=lay(v);float d=length((w-vec2(1128.,612.))*vec2(1.,2.6))/330.,k=clamp(d*.75+n2(w/vec2(26.,9.))*.25,0.,1.)*.62;if(uEmit>.5)c.rgb*=0.;OUT(env(c.rgb),c.a*ss(k,k+.12,uV.x*.86))}`,
/* finished smoke picture instead of a light picture */
plume:`void main(){vec2 sz=uR.zw-uR.xy;float hy=clamp((uR.w-w.y)/sz.y,0.,1.);vec2 f=normalize(mix(vec2(.10,-1.),vec2(1.,-.62),ss(.05,.75,hy)))*30.;f+=(vec2(fb(w/55.+T*.03),fb(w/55.+50.-T*.03))-.5)*46.;f*=1.25;float t=T*.21,a=fract(t),b=fract(t+.5),m=abs(1.-2.*a);
 vec4 c=mix(texture(uA,v-f*(a-.5)/sz),texture(uA,v-f*(b-.5)/sz),m);if(c.a<.003)discard;vec3 k=c.rgb/c.a,r=k*(uW.x+(uHT>.5?uW.y*uTi[0]+uW.z*uTi[1]+uW.w*uTi[2]:uW.y*vec3(.86,.72,.78)+uW.z*vec3(1.,.70,.54)+uW.w*vec3(.24,.31,.44)));r*=1.-.42*uDark;r+=vec3(1.,.24,.05)*uV.x*exp(-hy*7.)*mix(.05,.55,uW.w)*(1.+.12*sin(T*2.3)*sin(T*1.31));if(uEmit>.5)r*=0.;OUT(r+uZ.z*.12,c.a*mix(.30,1.,uV.x))}`,
/* ray traced clouds as light pictures: R sun, G sky, B lightning inside, A density; uB1 light of dawn and sunset, uB2 order of growth. uU growth, row, haze, shade */
storm:`void main(){vec2 sz=uR.zw-uR.xy;vec2 cu=vec2(fb(w/90.+vec2(T*.045,0.))-.5,fb(w/90.+vec2(40.,T*.040))-.5);vec2 q=v+cu*vec2(9.,6.)*uF.x/sz;q.y=abs(q.y);vec4 c=texture(uA,q);if(c.a<.004)discard;c.rgb/=c.a;vec3 b=texture(uB1,q).rgb;
 float od=texture(uB2,vec2(q.x,(uU.y+clamp(q.y,.02,.98))/10.)).r,a=c.a*ss(od,od+.30,uU.x*1.3);if(a<.004)discard;float st=uDark;
 vec3 s=pow(c.r,1.35)*(uW.x*vec3(.80,.655,.50)+uW.w*vec3(.030,.042,.070)*1.9)+pow(b.r,1.35)*uW.y*vec3(.80,.50,.37)+pow(b.g,1.35)*uW.z*vec3(1.,.44,.20);
 vec3 r=s*1.45*(1.-uU.w*st)+c.g*uSky*1.05*(1.-.45*uU.w*st);r=mix(r,uHz,uU.z*(1.-.35*st));float fl=uZ.z*exp(-pow((w.x-uZ.w)/420.,2.))*pow(c.b,1.6);r+=fl*vec3(.60,.72,1.08)*mix(1.25,1.9,uW.w);r=grade(r);if(uEmit>.5)r=vec3(.5,.6,.9)*fl*.4;OUT(r,a*uV.y)}`,
/* curtains from the rain picture (uA) and falling drops close to the viewer */
rain:`void main(){vec2 q=v;q.x+=(n2(vec2(w.x/16.,w.y/60.-T*2.2))-.5)*5./(uR.z-uR.x);vec3 D=texture(uA,q).rgb;float sl=.12,k;vec2 p=vec2(w.x+sl*w.y,w.y);
 float str=texture(uA,vec2(fract(p.x/700.),fract(p.y/512.-T*(uV.y>.5?1.2:.5)))).b;
 if(uV.y<.5)k=D.r*1.10*(.85+.3*str);else{k=D.g*.62*(.80+.4*str);float dr=0.,wide=.25+.75*ss(0.,.45,D.r+D.g)*1.;for(int i=0;i<3;i++){float s=1.6+float(i)*1.1,L=30.+float(i)*18.;float id=floor(p.x/s),h=hs(vec2(id,float(i)*7.+1.));float y=p.y/L-T*(6.5+2.5*h)-h*40.;float r=hs(vec2(id,floor(y)));float f=fract(y);dr+=step(.86,r)*ss(0.,.75,f)*ss(1.,.93,f)*exp(-pow((fract(p.x/s)-.5)*s/max(uPx*.6,.30),2.));}k+=dr*.22*wide*ss(uR.x,uR.x+260.,w.x)*ss(uR.y+40.,uR.y+160.,w.y);}
 k*=ss(uR.w,uR.w-20.,w.y);vec3 r=grade(1.15*uSky+.10*uSun+.12*uHz)+uZ.z*vec3(.25,.3,.4)*exp(-pow((w.x-uZ.w)/420.,2.));if(uEmit>.5)r*=0.;OUT(r,clamp(k*uV.x,0.,.85))}`,
/* fog on the valley floor and cloud rags on the slopes */
mist:`void main(){vec2 q=v+(vec2(n2(w/40.+T*.05),n2(w/30.-T*.04))-.5)*5./(uR.zw-uR.xy);vec3 D=texture(uA,q).rgb;float n=.7+.6*fb(vec2(w.x/70.-T*.05,w.y/30.)),a=1.-(1.-D.r*uV.x*n)*(1.-D.g*uV.y*n);vec3 r=grade(D.b*uSun*.8*(1.-.8*uDark)+uSky*1.35+uHz*.18)+uZ.z*vec3(.25,.3,.4)*exp(-pow((w.x-uZ.w)/420.,2.));if(uEmit>.5)r*=0.;OUT(r,clamp(a,0.,.9))}`,
/* lightning: R core, G glow, B when the leader arrives. uV strength, leader */
bolt:`void main(){vec3 D=texture(uA,v).rgb;float k=uV.x*ss(uV.y+.02,uV.y-.02,D.b);o=vec4((D.r*vec3(.95,.97,1.)*1.6+D.g*vec3(.42,.52,1.)*.9)*k*(uEmit>.5?.7:1.),0.);}`,
/* light after the rain: uV = weights of the channels, uU = colour */
beam:`void main(){vec3 D=texture(uA,v).rgb;o=vec4((uV.w>.5?D*uV.x:(D.r*uV.x+D.g*uV.y)*uU.rgb)*(uEmit>.5?0.:1.),0.);}`,
city:`void main(){vec3 D=texelFetch(uD,ivec2(clamp(v,0.,.9999)*vec2(textureSize(uD,0))),0).rgb;float y=uV.x,on=uHas.w>.5?ss(D.r-.004,D.r+.022,y*1.03)*(D.g>.99?1.:1.-ss(D.g-.01,D.g+.02,y)):y;vec4 c=lay(v);if(uEmit>.5){OUT(vec3(0.),c.a*on)return;}OUT(env(c.rgb),c.a*on)}`,
lights:`void main(){vec3 D=texelFetch(uD,ivec2(clamp(v,0.,.9999)*vec2(textureSize(uD,0))),0).rgb;float on=uHas.w>.5?ss(D.r-.004,D.r+.022,uV.x*1.03)*(D.b>.99?1.:1.-ss(D.b-.004,D.b+.022,uV.x*1.03)):uV.x;vec3 c=texture(uA,v).rgb;float id=hs(floor(w/2.2));float n=ss(id*.75,id*.75+.2,min(1.,uW.w+.45*uW.z+.3*uW.y+.55*uDark))*mix(mix(.5,.85,uDark),1.,uW.w);o=vec4(c*on*n*(.86+.14*sin(T*.7+id*60.))*(uEmit>.5?.9:1.15)*uZ.y,0.);}`,
/* carts and cars on the trade roads. uV: town, city */
road:`void main(){ivec2 q=ivec2(clamp(v,0.,.9999)*vec2(textureSize(uA,0)));vec3 D=texelFetch(uA,q,0).rgb;if(D.r+D.g<.05)discard;float dir=D.r>D.g?1.:-1.,k=max(D.r,D.g),m,n=uW.w+.5*uW.z+.3*uW.y;vec3 c;
 if(uV.y>.5){float f=fract(D.b*12.-dir*T*.16);m=ss(.13,.03,abs(f-.5));c=mix(mix(vec3(.80,.82,.84),vec3(.24,.25,.29),step(.5,fract(floor(D.b*12.-dir*T*.16)*.37))),dir>0.?vec3(1.,.95,.82):vec3(1.,.16,.08),n);}
 else{float f=fract(D.b*5.-dir*T*.02);m=ss(.07,.0,abs(f-.5));c=mix(vec3(.20,.13,.08),vec3(1.,.66,.28),n);}
 float a=m*k*uV.x*mix(.75,1.,n);if(uEmit>.5){o=vec4(c*a*n*.5,0.);return;}OUT(c,a)}`,
/* hot mantle, carried slowly along its flow (uD: R,G direction, B heat) */
mantle:`void main(){vec3 D=texture(uD,dq(w)).rgb;vec2 f=(D.rg*255.-128.)/127.*20./(uR.zw-uR.xy);float t=T*.06,a=fract(t),b=fract(t+.5),m=abs(1.-2.*a);vec4 c=mix(lay(v-f*(a-.5)),lay(v-f*(b-.5)),m);c.rgb*=1.+D.b*.10*sin(T*.5+n2(w/160.)*9.);if(uEmit>.5){o=vec4(c.rgb*c.rgb*.10*D.b*uV.x*uZ.y,uV.x*uZ.y*.5);return;}OUT(c.rgb,c.a*uV.x)}`,
/* the ocean plate: a straight strip bent along its path, sliding down with the drift */
slab:`void main(){vec4 c=lay(vec2(v.x-uV.y,v.y));vec3 r=c.rgb*(1.-.10*ss(900.,1500.,w.y));r+=vec3(.42,.10,.03)*ss(1330.,1760.,w.y)*.17*(.4+4.8*lum(r));if(uEmit>.5)r*=0.;OUT(r,c.a*uV.x)}`,
/* water that leaves the plate, then the melt: rising blobs along five ways (uA way, sideways, number) */
veins:`void main(){vec3 D=texture(uA,v).rgb;float a=(D.g*(.35+.65*exp(-pow((fract(D.r-uV.y*6.-T*.02-floor(w.x/61.)*.37)-.5)/.22,2.)))*.62+D.b*.16)*(1.-ss(.62,1.,D.r))*uV.x;o=uEmit>.5?vec4(0.):vec4(a*vec3(.25,.36,.36)*uZ.y,a*.55*uZ.y);}`,
melt:`float smin(float a,float b,float k){float h=clamp(.5+.5*(b-a)/k,0.,1.);return mix(b,a,h)-k*h*(1.-h);}
void main(){vec2 sz=vec2(textureSize(uA,0));vec3 D=texture(uA,v).rgb,N=texelFetch(uA,ivec2(clamp(v,0.,.9999)*sz),0).rgb;float kn=floor(N.b*7.97+.5);if(abs(D.b-N.b)>.004)D=N;D.g=mix(D.g,D.g<.5?0.:1.,ss(.36,.48,abs(D.g-.5)));float p=D.r,d=(D.g-.5)*60.,t=uV.y*9.+T*.05;bool F=kn>3.5;float ln=kn<.5?190.:kn<1.5?215.:kn<2.5?265.:kn<3.5?320.:176.,gp=F?58.:62.;
 float f=p*ln/gp-t-(F?0.:kn*.37),x=(fract(f)-.5)*gp;x/=x<0.?3.4:1.5;float r=(F?5.6:(3.2+5.2*ss(0.,.45,p)*(1.-.5*ss(.7,1.,p)))*(1.+.3*sin(floor(f)*2.4+kn*1.7)));float ns=fb(w/9.)-.5;
 float s=smin(length(vec2(x,d))-r*(1.+.7*ns),abs(d+ns*3.)-(F?3.2:1.9)*ss(0.,.2,p),7.);if(kn>4.5||D.r<.004)s=40.;
 vec2 e=(w-vec2(643.,1228.))/vec2(56.,12.);s=smin(s,(length(e)-1.)*12.*.8+ns*5.,16.);if(w.y<1110.)s+=9.*(1.-ss(1080.,1104.,w.y));
 float dk=.55*exp(-max(s,0.)/6.),in_=ss(.9,-.9,s),h=ss(-1.,8.,-s)*.40+.30+.34*(fb(vec2(w.x/7.,w.y/9.+T*.35))-.5);if(F)h*=1.-.34*ss(.25,1.,p);h=clamp(h,.12,.9);vec3 c=fire(h);float ed=ss(0.,40.,min(min(w.x-uR.x,uR.z-w.x),uR.w-w.y));in_*=ed*uV.x;dk*=ed*uV.x*.9;
 if(uEmit>.5){o=vec4(c*vec3(1.,.74,.45)*ss(.16,.60,h)*in_*.9*uZ.y,in_*uZ.y);return;}float A=in_+dk*(1.-in_);o=vec4(c*in_+vec3(.02,.012,.01)*dk*(1.-in_),A)*uZ.y;}`,
plain:`void main(){vec4 c=texture(uA,v);if(uV.y>.5){o=vec4(c.rgb*uV.x*uZ.y,0.);return;}if(uEmit>.5)c.rgb*=0.;o=c*uV.x*uZ.y;}`,
/* flying up through the clouds. uV: density, height, aspect */
veil:`void main(){vec2 p=(v-.5)*vec2(uV.z,1.);float D=uV.x,up=uV.y;vec2 q=p*vec2(1.6,2.6)+vec2(3.,-up*6.);q+=(vec2(fb(q*.9),fb(q*.9+40.))-.5)*.5;float a=fb(q*1.4),e=fb(q*1.4+vec2(-.2,-.3)),h=ss(.42,.80,up);
 vec3 lo=mix(vec3(.80,.83,.86),vec3(.57,.64,.73),ss(-.5,.6,p.y)),hi=mix(vec3(.10,.17,.32),vec3(.44,.58,.76),ss(-.55,.45,p.y));vec3 c=mix(lo,hi,h);c+=(a-e)*mix(.14,.10,h)+(a-.5)*.10*(1.-h*.5);
 float A=clamp(D*1.55+(a-.5)*1.5*D*(1.-D)*4.-.12*(1.-D),0.,1.);A=ss(0.,1.,A);if(uEmit>.5)c*=0.;o=vec4(c*A,A);}`,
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
 float se=1.-ss(.25,.75,textureLod(uD,u,0.).a);/* the alpha of the glow picture marks the lava itself */vec3 gw=pow(b3,vec3(.70))*.65*vec3(1.,.84,.45)+pow(b5,vec3(.52))*1.15*vec3(1.,.72,.34);r+=(pow(r,vec3(.80))*mix(.56,3.6,uW.w)+.012)*gw*uF.y*se*mix(mix(.35,1.,uW.w),1.,c.a);r+=(b1*.07+b3*.10+b5*.16)*uF.y*(1.-r*.55)*mix(.5,1.,se);
 vec2 q=v*2.-1.;r*=1.-.20*clamp(q.x*q.x*.55+q.y*q.y*.6-.25,0.,1.);
 float gs=uF.z;vec2 gp=floor(gl_FragCoord.xy/uS.y)+vec2(gs*37.,gs*91.);float gr=texture(uN,(gp+.5)/256.).g+texture(uN,(gp.yx*.73+61.5)/256.).b-1.;r+=gr*.021*(1.-.45*lum(r));o=vec4(r,1.);}`};
const CAVE=`#version 300 es
precision highp float;precision highp int;
uniform vec4 uR,uZ;uniform vec3 uTint;uniform float uPx,uEmit,uLo;in vec2 v,w;out vec4 o;
uniform sampler2D uCave,uData,uDay,uLamp,uCry,uFall,uFallD,uFlow,uExp,uGlow,uMist;
uniform vec4 rCave,rDay,rLamp,rCry,rFall;uniform float look,water,T,kDay,kLamp,kCry;
const float TT=.1584;const vec2 LEV=vec2(889.,811.);const float POOL=757.;const vec4 RIV=vec4(1096.,0.,1920.,100.);
const vec3 BOAT=vec3(1503.,13.,0.);
float h1(vec2 p){p=fract(p*vec2(123.34,345.45));p+=dot(p,p+34.345);return fract(p.x*p.y);}
float n2(vec2 p){vec2 i=floor(p),f=fract(p);f=f*f*(3.-2.*f);return mix(mix(h1(i),h1(i+vec2(1,0)),f.x),mix(h1(i+vec2(0,1)),h1(i+vec2(1,1)),f.x),f.y);}
float fb(vec2 p){return n2(p)*.55+n2(p*2.1+7.)*.29+n2(p*4.3+3.)*.16;}
vec2 uvr(vec2 w,vec4 r){return (w-r.xy)/(r.zw-r.xy);}
vec4 pick(sampler2D s,vec4 r,vec2 w){vec2 u=uvr(w,r);if(u.x<0.||u.y<0.||u.x>1.||u.y>1.)return vec4(0.);return textureLod(s,u,uLo);}
float level(){return mix(LEV.x,LEV.y,water);}
float depthAt(vec2 w){return textureLod(uData,uvr(w,rCave),0.).b*255.;}
float bootY(){return level()-BOAT.y*TT+.12*sin(T*1.1);}
vec4 boat(vec2 w){float f=bootY();vec2 p=w-vec2(BOAT.x,f);float a=.022*sin(T*.8);p=vec2(p.x+a*p.y,p.y-a*p.x);vec4 c=pick(uExp,vec4(-15.,-22.,15.,4.),p);c.a*=1.-.96*smoothstep(-.05,.35,p.y);return c;}

vec3 rock(vec2 w){return textureLod(uCave,uvr(w,rCave),uLo).rgb*uTint+kDay*pick(uDay,rDay,w).rgb+kLamp*(.96+.04*sin(T*7.)*sin(T*4.3))*pick(uLamp,rLamp,w).rgb+kCry*(.8+.2*sin(T*.6))*pick(uCry,rCry,w).rgb;}

float ss3(float a,float b,float x){return smoothstep(a,b,x);}
vec3 fore(vec2 w,float lv,vec3 c){
 vec4 f=pick(uFall,rFall,w);if(f.a>.004){vec3 d=pick(uFallD,rFall,w).rgb;float k=step(.75,d.b),end=mix(lv-9.*TT,POOL-8.*TT,k);
  float s=fb(vec2(d.g*13.+k*9.,d.r*26.-T*mix(1.5,2.1,k)))*.65+n2(vec2(d.g*34.,d.r*60.-T*4.2))*.35;f.a*=smoothstep(.12,.62,s+.12)*1.05;f.a*=1.-smoothstep(end-1.,end+.4,w.y);f.a=clamp(f.a,0.,1.);
  c=mix(c,f.rgb*(.80+.45*s)*(.45+.55*max(kDay,.35*(1.-k))),f.a);}
 for(int i=0;i<2;i++){vec2 m=i==0?vec2(1326.,POOL-8.*TT):vec2(1411.3,lv-9.*TT);if(i==0&&water<-.5)continue;float g=i==0?.80:.95;vec2 q=(w-m)/g+vec2(20.,24.);q+=vec2(fb(vec2(q.y*.2,T*.5+float(i)))-.5,fb(vec2(q.x*.2,T*.6))-.5)*2.2;
  vec4 s=pick(uMist,vec4(0.,0.,40.,30.),q);c=mix(c,s.rgb*(i==0?.92*(.4+.6*kDay):.50+.1*kLamp),s.a*(.75+.45*fb(vec2(q.x*.4,q.y*.4+T*1.3)))*(i==0?.75:.85));}
 vec4 b=boat(w);c=mix(c,b.rgb*(.25+.75*kLamp),b.a);
 vec2 l=vec2(BOAT.x+4.5,bootY()-6.3);c+=kLamp*pick(uGlow,vec4(-22.5,-22.5,22.5,22.5),w-l).rgb*(.95+.05*sin(T*9.));
 return c;}
vec3 air(vec2 w,float lv){return fore(w,lv,rock(w));}
vec3 lin3(vec3 c){return pow(max(c,0.),vec3(2.2));}
vec3 flowAt(vec2 g,float pool){vec2 u=uvr(g,RIV);u.y=clamp(u.y,.02,.98)*.5+(pool>.5?.5:0.);vec3 f=textureLod(uFlow,u,0.).rgb;return vec3(f.xy*2.-1.,f.z);}
float ripple(vec2 g,vec2 v,float t){float s=0.;for(int i=0;i<2;i++){float p=fract(t*.22+.5*float(i));vec2 q=g-v*(p-.5)*34.;s+=(1.-abs(2.*p-1.))*(fb(vec2(q.x/8.,q.y/2.6)+float(i)*17.)*.62+n2(vec2(q.x/3.1,q.y/1.1)+float(i)*9.)*.38);}return s;}

vec4 caveCol(vec2 w,float px){
 vec2 u=uvr(w,rCave);if(u.x<0.||u.y<0.||u.x>1.||u.y>1.)return vec4(0.);
 vec4 base=textureLod(uCave,u,uLo);vec3 D=textureLod(uData,u,0.).rgb;float L=look*1.10,ob=textureLod(uData,u,4.).r,od=D.r>.03?mix(ob,D.r,ss3(.05,.14,abs(ob-D.r))):D.r;od+=D.r>.03?(fb(w/34.)-.5)*.055+(fb(w/9.)-.5)*.012:0.;float op=smoothstep(od,od+.010,L);if(op<=0.||base.a<=0.)return vec4(0.);
 float pool=1.-smoothstep(.6,.65,D.g),in_=step(.25,D.g),lv=level(),yl=pool>.5?POOL:lv,z=D.b*255.;vec3 c;
 bool wet=in_>.5&&w.y>yl-min(z,140.)*TT&&(pool>.5?w.y<790.:water>.002&&(w.y>800.));float lip=pool>.5?smoothstep(1402.,1396.5,w.x+.6*sin(w.y*2.)):1.;
 if(!wet)c=rock(w);
 else if(w.y<yl){
  float zw=(yl-w.y)/TT;vec2 g=vec2(w.x,zw);vec3 f=flowAt(g,pool);float e=.35,r0=ripple(g,f.xy,T),rx=(ripple(g+vec2(e*2.,0.),f.xy,T)-r0)/e,rz=(ripple(g+vec2(0.,e),f.xy,T)-r0)/e;float ch=(.35+1.*length(f.xy))*smoothstep(0.,3.,z-zw+.6);
  float hitz=zw;vec2 q=w;float s=1.2;for(int i=0;i<30;i++){q=vec2(w.x+rx*ch*.16*min(s,40.),w.y-2.*s*TT*(1.+rz*ch*.10));hitz=depthAt(q);if(hitz<=zw+s)break;s+=1.1+s*.09;}
  vec3 rf=rock(q);if(zw<13.){vec2 q2=vec2(w.x+rx*ch*.16*(13.-zw),w.y-2.*max(11.-zw,0.)*TT*(1.+rz*ch*.10));rf=fore(q2,lv,rf);}rf=lin3(rf);float dd=max(z-zw,0.);
  vec3 bot=lin3(textureLod(uCave,uvr(w+vec2(rx,rz*.3)*ch*.35,rCave),uLo).rgb*uTint+kDay*pick(uDay,rDay,w).rgb+kLamp*pick(uLamp,rLamp,w).rgb);
  float lum=dot(textureLod(uLamp,uvr(w,rLamp),5.).rgb*kLamp*step(rLamp.x,w.x)*step(w.x,rLamp.z)+textureLod(uDay,uvr(w,rDay),5.).rgb*kDay*step(rDay.x,w.x)*step(w.x,rDay.z),vec3(.33));
  vec3 body=bot*exp(-dd*vec3(.085,.034,.026))*.7+vec3(.004,.034,.050)*(1.-exp(-dd/9.))*(.40+3.*lum);
  float F=clamp(.60+.30*rz*ch*.5+.10*(r0-.5),.12,.85);c=mix(body,rf*vec3(.86,.97,1.),F);
  c+=(smoothstep(.60,.80,r0)*.050*(.25+4.*lum))*vec3(.80,.95,1.)*ch;
  float gx=abs(w.x-BOAT.x-4.5-rx*.5);if(pool<.5)c+=kLamp*vec3(1.,.60,.25)*smoothstep(.50,.72,r0)*exp(-gx/(1.2+.16*zw))*exp(-zw/30.)*1.7*ch;
  float fo=smoothstep(.62-.50*f.z,.95-.45*f.z,fb(vec2(g.x/5.-T*1.6*f.x,g.y/1.6-T*.5*f.y))*.7+.3*r0)*smoothstep(.05,.35,f.z);c=mix(c,vec3(.50,.60,.64)*(.22+1.8*lum),fo*.75);
  c=pow(max(c,0.),vec3(1./2.2));c=mix(rock(w),c,lip);}
 else{
  float d=w.y-yl;vec2 wb=vec2(fb(vec2(w.x/7.-T*.5,w.y/4.))-.5,0.)*1.4;vec3 b=lin3(textureLod(uCave,uvr(w+wb,rCave),uLo).rgb*uTint*1.12+kDay*pick(uDay,rDay,w+wb).rgb+kLamp*pick(uLamp,rLamp,w+wb).rgb+kCry*pick(uCry,rCry,w).rgb);
  float lum=dot(textureLod(uLamp,uvr(w,rLamp),5.).rgb*kLamp*step(rLamp.x,w.x)*step(w.x,rLamp.z)+textureLod(uDay,uvr(w,rDay),5.).rgb*kDay*step(rDay.x,w.x)*step(w.x,rDay.z),vec3(.33));
  float ca=pow(1.-abs(fb(vec2(w.x/6.-T*.35,w.y/5.+T*.12+z*.05))*2.-1.),7.);b*=1.+.8*ca*exp(-d/16.);
  float st=fb(vec2((w.x-T*7.)/20.,w.y/2.4));
  vec3 sc=mix(vec3(.009,.098,.142),vec3(.003,.020,.040),1.-exp(-d/17.))*(.44+2.6*lum)*(.80+.40*st);
  float zz=min(z,90.);c=b*exp(-(zz*1.35+d*.8)*vec3(.050,.0215,.0150))*vec3(.80,.95,1.)+sc*(1.-exp(-zz/20.));
  float ln=max(px*.8,.32);c+=vec3(.15,.33,.39)*exp(-pow((d-.1)/ln,2.))*(.45+2.6*lum)+vec3(.02,.08,.11)*exp(-d/1.6)*(.5+2.*lum);
  c=pow(max(c,0.),vec3(1./2.2));c=mix(rock(w),c,lip);}
 if(w.y<yl||pool>.5&&w.x>1390.)c=fore(w,lv,c);
 float fr=smoothstep(od,od+.055,L-.004);c*=mix(.12,1.,mix(1.,fr,in_));
 return vec4(c,base.a*op);}
void main(){vec4 c;if(uEmit>.5){float a=textureLod(uCave,uvr(w,rCave),uLo).a*step(textureLod(uData,uvr(w,rCave),0.).r,look*1.10);o=vec4(0.,0.,0.,a*uZ.y);return;}c=caveCol(w,uPx);o=vec4(c.rgb*c.a,c.a)*uZ.y;}`;
const PLANET=`#version 300 es
precision highp float;precision highp int;in vec2 v,w;out vec4 o;
uniform sampler2D uLand,uSlope,uHeight,uCut,uHeat,uFlow,uClouds,uSpace,uMoon,uNoise;
uniform mat3 uP[7];
uniform vec4 uPs[7];
uniform vec3 uVel[6];
uniform mat3 uClim;
uniform mat3 uCloudM;
uniform float uMa,uTime,uPx;
uniform vec4 uMoonPos;
const vec2 PC=vec2(960.,540.);const float PR=400.;
const vec3 N1=vec3(0.624338,0.668533,0.404061),N2=vec3(0.624338,-0.737933,0.256235),N3=vec3(-0.469472,-0.092293,0.878111);
const vec3 SUN=vec3(-0.680408,0.420252,0.600360);
const vec3 SUNC=vec3(1.,.83,.64)*2.35,SKYC=vec3(.42,.54,.74)*.20;
const float RELIEF=.046;
float ss(float a,float b,float x){return smoothstep(a,b,x);}
vec3 bb(float T){return vec3(pow(max(T*1.75,0.),2.)*2.9,pow(max(T-.13,0.),1.8)*2.3,pow(max(T-.45,0.),2.)*2.2);}
float hgt(vec3 p,out int id,out vec2 uv){
  float e=-1.;id=-1;uv=vec2(0);
  for(int i=0;i<7;i++){
    vec3 q=uP[i]*p;if(q.z<.72)continue;
    vec2 t=2.*q.xy/((1.+q.z)*uPs[i].x);if(max(abs(t.x),abs(t.y))>.985||uPs[i].y<.01)continue;
    vec2 a=(t*.5+.5+uPs[i].zw)*vec2(.25,.5);
    float v=textureLod(uHeight,a,0.).r,h=v>.35?pow((v-.35)/.65,1.6667)*uPs[i].y:max(v/.35-1.,-1.);
    if(i==6&&v<.36)h=-1.;
    if(h>e){e=h;id=i;uv=a;}
  }
  return e;
}
float root(vec3 p){
  float r=0.;
  for(int i=0;i<6;i++){vec3 q=uP[i]*p;if(q.z<.72)continue;vec2 t=2.*q.xy/((1.+q.z)*uPs[i].x);if(max(abs(t.x),abs(t.y))>.97)continue;
    r=max(r,textureLod(uHeight,(t*.5+.5+uPs[i].zw)*vec2(.25,.5),4.6).r);}
  return ss(.10,.36,r);
}
float hg(vec3 p){int i;vec2 u;return max(hgt(p,i,u),0.)*RELIEF;}
float crest;
vec3 pc(int i){return vec3(uP[i][0].z,uP[i][1].z,uP[i][2].z);}
vec3 seafloor(vec3 p){
  vec2 u=p.xy/(1.+max(p.z,-.5))*4.2;vec4 n=textureLod(uNoise,u*.13,.5);vec3 g=textureLod(uNoise,u*.55,.5).rgb;
  float b=-2.,d=9.;int i1=0,i2=0;
  for(int i=0;i<6;i++){float q=dot(pc(i),p);if(q>b){b=q;i1=i;}}
  vec3 c1=pc(i1);for(int i=0;i<6;i++)if(i!=i1){vec3 c=pc(i);float q=(b-dot(c,p))/length(c-c1);if(q<d){d=q;i2=i;}}
  vec3 dr=normalize(pc(i2)-c1);float sg=i1>i2?-1.:1.;
  float al=dot(p,cross(c1,dr))*sg*9.+n.r*1.6,fa=abs(fract(al+.5)-.5);
  float hs=fract(sin(floor(al)*127.1+float(i1*i2+i1+i2)*3.7)*437.5)-.5;
  float sd=d+sg*(hs*.036+(n.r-.5)*.05+(n.g-.5)*.022+(g.g-.5)*.010),t=abs(sd);
  float cv=dot(cross(uVel[i1]-uVel[i2],p),dr),open=ss(.02,-.10,cv)*ss(.02,.12,uMa),cl=ss(.03,.12,cv);
  float rd=exp(-t/.032),ax=exp(-pow(t/.0055,2.)),fz=exp(-pow(fa/.05,2.))*open*exp(-t/.05);
  crest=open*rd*(.40+1.2*ss(.30,.72,g.g*.65+g.b*.35))*(1.-.70*ax)*(1.-.5*fz);
  float h=crest*.55-cl*.9*exp(-pow(t/.016,2.))+(g.g-.5)*.40+(n.r-.5)*.5-fz*.2;
  float sl=dot(dr,SUN)*clamp(sd/.006,-1.,1.)*open*rd*1.1+(g.g-g.b)*(.35+.9*open*rd)+(n.b-n.r)*.40;
  return vec3(h,sl,open*exp(-pow(t/.0030,2.))*ss(.45,.70,g.b));
}
vec3 surface(vec3 p,float z){
  int id;vec2 uv;float e=hgt(p,id,uv);
  float nl0=dot(p,SUN),day=ss(-.10,.16,nl0),hz=1.-clamp(p.z,0.,1.);
  vec3 sun=SUNC*mix(vec3(1.05,.55,.30),vec3(1.),ss(-.02,.34,nl0));
  vec3 nz=textureLod(uNoise,p.xy/(1.+max(p.z,-.5))*2.6,.5).rgb;
  float lat=(uClim*p).y,alat=abs(lat);
  vec3 n=p,col;vec3 alb=vec3(.2);
  if(id>=0){
    alb=pow(textureLod(uLand,uv,0.).rgb,vec3(2.2));
    vec2 sy=vec2(uv.x,uv.y*.5),s=vec2(textureLod(uSlope,sy,0.).r,textureLod(uSlope,sy+vec2(0.,.5),0.).r)*2.-1.;
    s=sign(s)*pow(abs(s),vec2(1.4286))*2.5*ss(-.02,.004,e)*(id==6?uPs[6].y:1.);
    vec3 ex=vec3(uP[id][0].x,uP[id][1].x,uP[id][2].x),ey=vec3(uP[id][0].y,uP[id][1].y,uP[id][2].y);
    ex=normalize(ex-p*dot(ex,p));ey=normalize(ey-p*dot(ey,p));
    n=normalize(p-(ex*s.x+ey*s.y)*.95);
  }
  float sh=1.;
  if(nl0>-.05&&nl0<.93){
    vec3 td=normalize(SUN-p*nl0);float h0=max(e,0.)*RELIEF,tn=nl0/sqrt(1.-nl0*nl0);
    float jt=.75+.5*fract(sin(dot(gl_FragCoord.xy,vec2(12.9,78.2)))*437.6),d=.010*jt;
    for(int k=0;k<4;k++){float hh=hg(normalize(p+td*d))-d*d*.5;sh=min(sh,1.-ss(-.15,.55,(hh-h0-d*tn*.55)/(d*.42)));d*=1.75;}
  }
  vec3 cq=uCloudM*normalize(p+SUN*.012);
  vec2 cu=vec2(atan(cq.x,cq.z)*.1591549+.5,asin(clamp(cq.y,-1.,1.))*.3183099+.5);
  float csh=textureLod(uClouds,cu,1.).r;
  cq=uCloudM*p;vec2 cv=vec2(atan(cq.x,cq.z)*.1591549+.5,asin(clamp(cq.y,-1.,1.))*.3183099+.5);
  float c=textureLod(uClouds,cv,0.).r;vec3 nc=textureLod(uNoise,p.xy/(1.+max(p.z,-.5))*5.5,.5).rgb;c=clamp(c*(1.+2.1*(nc.g-.5)*(1.-.5*c)+.5*(nc.b-.5))*1.16-.17,0.,1.);
  sh*=1.-.62*csh*(1.-.5*c);
  float ice=ss(.945,.965,alat+(nz.r-.5)*.10+(nz.g-.5)*.035+max(e,0.)*.12);
  if(e>0.){
    float sn=max(ice,ss(.88,1.02,alat+(nz.r-.5)*.14+e*.55)*.8);
    alb=mix(alb,vec3(.74,.78,.83),sn);
    float df=max(dot(n,SUN),0.);
    col=alb*(sun*df*sh*day+SKYC*(.5+.5*n.y)*(.25+.75*day)+vec3(1.,.8,.6)*.05*day);
  }else{
    float d=-e;vec3 fl=seafloor(p);d=clamp(d-fl.x*.16*ss(.6,1.,d),0.,1.3);
    float nl=max(nl0,0.);
    vec3 deep=mix(vec3(.0072,.026,.060),vec3(.0045,.016,.040),ss(.7,1.15,d));
    vec3 bed=(id>=0?mix(vec3(.12),alb,ss(.98,.8,-e)):vec3(.12))*exp(-d*vec3(26.,11.,9.)*1.8);
    deep+=vec3(.010,.058,.082)*crest*(1.+.9*clamp(fl.y,-.8,1.));
    vec3 teal=vec3(.010,.082,.102)*exp(-d*6.);
    float lf=1.+clamp(fl.y,-1.,1.)*.75+fl.x*.75;
    col=(bed*1.1+teal+deep*max(lf,.15))*(sun*nl*sh*.95*day+SKYC*1.4*(.2+.8*day));
    vec3 w=normalize(p+(nz-.5)*.07),h=normalize(SUN+vec3(0,0,1));float nh=max(dot(w,h),0.);
    float fr=.03+.97*pow(1.-max(p.z,0.),5.);
    col+=sun*vec3(.62,.86,1.25)*day*sh*(pow(nh,70.)*.011+pow(nh,500.)*.03)+sun*day*fr*vec3(.30,.38,.46)*.10;
    col+=bb(.33)*fl.z*.05*day;
    vec3 ic=vec3(.60,.68,.75)*(.75+.5*nz.g);col=mix(col,ic*(sun*nl*sh*day+SKYC),ice*ss(.30,.52,nz.b+ice*.35)*.94);
  }
  vec3 cl=vec3(.80,.81,.82)*(sun*max(nl0*.92+.08+(c-csh)*.75,.02)*day+SKYC*(.3+.9*day)*1.6);
  col=mix(col,cl,ss(0.,.85,c)*.94);
  float f=pow(hz,2.6);vec3 air=mix(vec3(.16,.33,.62),vec3(.62,.55,.46),pow(max(dot(vec3(p.xy,0.),vec3(-.85,.53,0.)),0.),3.)*.45);
  col=col*(1.-.55*f*vec3(.6,.8,1.))+air*(f*.85+.018)*ss(-.22,.45,nl0)*1.25;
  return col;
}
vec3 cutFace(vec2 q){
  float rr=dot(q,q);
  float z1=-dot(q,N1.xy)/N1.z,z2=-dot(q,N2.xy)/N2.z,z3=-dot(q,N3.xy)/N3.z,z=max(z1,max(z2,z3));
  const float RI=.205;
  if(rr<RI*RI){float zb=sqrt(RI*RI-rr);if(zb>z){
      vec3 n=vec3(q,zb)/RI;vec2 u=(n.xy*.30+vec2(.5))*.5+.5;float t=textureLod(uHeat,u,0.).r,li=pow(n.z,.8)*mix(.45,1.,ss(0.,.30,min(dot(n,N1),min(dot(n,N2),dot(n,N3)))));
      return bb((.28+.50*li)*(.45+.86*t)+.008*sin(uTime*.7))*1.0+vec3(.5,.42,.30)*pow(max(dot(n,normalize(SUN+vec3(0,0,1))),0.),24.)*.5;}}
  int k=z==z1?0:(z==z2?1:2);vec3 P=vec3(q,z);
  vec2 ab=k==0?vec2(dot(P,N2),dot(P,N3)):(k==1?vec2(dot(P,N3),dot(P,N1)):vec2(dot(P,N1),dot(P,N2)));ab=max(ab,vec2(.0006));
  float r=length(ab);vec3 dir=P/r;int id;vec2 uv;float e=hgt(dir,id,uv);
  float px=uPx/PR*1.2;
  if(r>1.+max(e,0.)*RELIEF+px*.3)return surface(dir,z);
  float land=ss(-.75,.0,e);
  if(r>.70){
    vec3 tg=normalize(cross(k==0?N1:(k==1?N2:N3),dir));land=.5*(root(normalize(dir+tg*.022))+root(normalize(dir-tg*.022)));
  }
  float top=1.+(e>0.?e*RELIEF:e*.017),moho=1.-mix(.062,.130,land)-max(e,0.)*.045;
  float rt=r>moho?mix(.870,mix(.935,.9985,land),clamp((r-moho)/(top-moho),0.,1.)):(r>.76?mix(.76,.870,(r-.76)/(moho-.76)):r);
  vec2 of=vec2(k==1?.5:0.,k==2?.5:0.),t=ab*(rt/r)*.5;
  float lod=max(log2(2.56*uPx*(k==2?1.05:1.5)),0.);t=clamp(t,.002,.498);vec3 col=pow(textureLod(uCut,t+of,lod).rgb,vec3(2.2))*1.6;
  float bas=(1.-land)*ss(moho-.002,moho+.002,r);col=mix(col,vec3(dot(col,vec3(.33)))*vec3(.50,.52,.58),bas*.8);
  float T;
  if(r<.90){
    vec2 fl=(textureLod(uFlow,t+of,0.).rg-.5)*2.,lo=of+.0015,hi=of+.4985;
    float p1=fract(uTime*.075),p2=fract(p1+.5),w=abs(p1*2.-1.);
    T=mix(textureLod(uHeat,clamp(t-fl*(p1-.5)*.030+of,lo,hi),0.).r,textureLod(uHeat,clamp(t-fl*(p2-.5)*.030+of,lo,hi),0.).r,w);
  }else T=textureLod(uHeat,t+of,0.).r;
  T*=ss(.890,.860,rt);
  float cr=ss(0.,.16,min(ab.x,ab.y));
  col*=mix(.50,1.,cr)*(k==0?1.05:(k==1?.75:1.25));
  vec3 em=bb(T);col+=em*(k==1?.86:1.)*mix(.80,1.,cr);
  float dt=(top-r)*PR;if(e>0.)col=mix(col,vec3(.05,.036,.022),ss(2.4,.6,dt)*.75);
  if(r>top){float dw=(1.-r)*PR;vec3 wc=mix(vec3(.022,.130,.155),vec3(.004,.028,.058),1.-exp(-dw/3.))*(k==2?.42:1.);col=wc*(1.+1.2*exp(-dw/.8));}
  return col;
}
vec4 planetBall(vec2 W){
  vec2 q=(W-PC)/PR;q.y=-q.y;float rho=length(q),px=uPx/PR;
  vec3 air=vec3(0);
  {
    float a=max(rho-1.,0.);vec2 d=q/max(rho,1e-3);float li=ss(-.75,.75,dot(vec3(d,.0),SUN)+.12);
    air=(mix(vec3(.10,.27,.62),vec3(.50,.48,.46),li*li*.35)*exp(-a/.0125)*1.05+vec3(.05,.12,.26)*exp(-a/.055)*.35)*li*step(1.,rho);
  }
  if(rho>1.+RELIEF)return vec4(air,0.);
  float a=1.;vec3 p;
  if(rho>.80){
    float rm=1.+RELIEF*.8,z=sqrt(max(rm*rm-rho*rho,0.)),ze=rho<1.?sqrt(1.-rho*rho):0.,best=1e3;vec3 bp=vec3(q,ze);bool hit=false;float zp=z,dp=1.;
    for(int i=0;i<8;i++){
      float zz=mix(z,ze,float(i+1)/8.);vec3 v=vec3(q,zz);float l=length(v),g=l-1.-hg(v/l);
      if(g<best){best=g;bp=v;}
      if(g<=0.){float f=dp/(dp-g);bp=vec3(q,mix(zp,zz,f));hit=true;break;}
      zp=zz;dp=max(g,1e-5);
    }
    if(!hit&&rho>=1.)a=1.-ss(0.,1.3*px,best);
    p=normalize(bp);
  }else{
    p=vec3(q,sqrt(1.-rho*rho));float h=hg(p);p=vec3(q,sqrt((1.+h)*(1.+h)-rho*rho));h=hg(normalize(p));p=normalize(vec3(q,sqrt((1.+h)*(1.+h)-rho*rho)));
  }
  if(a<=.002)return vec4(air,0.);
  float m=min(dot(p,N1),min(dot(p,N2),dot(p,N3))),w=ss(-.8*px,.8*px,m);
  vec3 col=vec3(0);
  if(w<1.)col+=(1.-w)*(surface(p,p.z)+vec3(1.,.40,.12)*.05*exp(m/.035));
  if(w>0.)col+=w*cutFace(q);
  return vec4(col*a+air*(1.-a),a);
}
vec3 aces(vec3 x){x*=.72;return clamp(x*(2.51*x+.03)/(x*(2.43*x+.59)+.14),0.,1.);}
uniform vec4 uC2,uM2;uniform vec2 uS2;/* centre and radius of the planet, moon, size of the canvas, all in CSS pixels */
void main(){vec2 p=v*uS2,W=(p-uC2.xy)/uC2.z*PR+PC;float as=uS2.x/uS2.y;vec2 u=(v-.5)*(as>1.7778?vec2(1.,1.7778/as):vec2(as/1.7778,1.))+.5;vec3 bg=textureLod(uSpace,u,0.).rgb;
 vec2 m=(p-uM2.xy)/uM2.z;if(uM2.w>0.&&max(abs(m.x),abs(m.y))<1.05){vec4 t=textureLod(uMoon,m/2.1+.5,max(log2(183.*uPx/PR*uC2.z/uM2.z),0.));bg=mix(bg,t.rgb,t.a*uM2.w);}
 vec4 b=planetBall(W);vec3 y=pow(bg,vec3(2.2)),li=(-(.03-.59*y)+sqrt(max((.03-.59*y)*(.03-.59*y)+4.*(2.51-2.43*y)*.14*y,0.)))/(2.*(2.51-2.43*y))/.72;
 vec3 c=pow(aces(b.rgb+li*(1.-b.a)),vec3(1./2.2));float l=dot(c,vec3(.3,.59,.11));o=vec4(l+(c-l)*.94,0.);}`;
/* ---------- GL objects ---------- */
let sw0=0,pg={},grid,strip,noiseT,fb=null,bl=null,lost=false,px1,aniso;
const UT={uA:0,uB1:1,uB2:2,uB3:3,uD:4,uX:5,uN:6,uUp:11,uCave:0,uData:1,uDay:2,uLamp:3,uCry:4,uFall:6,uFallD:7,uFlow:8,uExp:9,uGlow:10,uMist:12};
function sh(t,s){const o=gl.createShader(t);gl.shaderSource(o,s);gl.compileShader(o);return o}
function prog(n){if(pg[n])return pg[n];const p=gl.createProgram(),a=sh(gl.VERTEX_SHADER,VS),b=sh(gl.FRAGMENT_SHADER,n==='cave'?CAVE:n==='planet'?PLANET:FH+FS[n]);gl.attachShader(p,a);gl.attachShader(p,b);gl.linkProgram(p);
  if(!gl.getProgramParameter(p,gl.LINK_STATUS)&&!gl.isContextLost()){const l=gl.getShaderInfoLog(b)||gl.getShaderInfoLog(a)||gl.getProgramInfoLog(p);console.error('scene shader '+n+': '+l);return pg[n]={bad:1}}
  const u={},c=gl.getProgramParameter(p,gl.ACTIVE_UNIFORMS);for(let i=0;i<c;i++){const k=gl.getActiveUniform(p,i).name;u[k.replace('[0]','')]=gl.getUniformLocation(p,k)}
  gl.useProgram(p);for(const k in UT)if(u[k])gl.uniform1i(u[k],UT[k]);return pg[n]={p,u}}
function tex(w,h,mip,data,wrap){const t=gl.createTexture();gl.activeTexture(gl.TEXTURE0);gl.bindTexture(gl.TEXTURE_2D,t);gl.texImage2D(gl.TEXTURE_2D,0,gl.RGBA8,w,h,0,gl.RGBA,gl.UNSIGNED_BYTE,data||null);gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_MIN_FILTER,mip?gl.LINEAR_MIPMAP_LINEAR:gl.LINEAR);const q=wrap?gl.REPEAT:gl.CLAMP_TO_EDGE;gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_WRAP_S,q);gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_WRAP_T,q);return t}
function init(){pg={};pm=null;fb=bl=null;gl.pixelStorei(gl.UNPACK_COLORSPACE_CONVERSION_WEBGL,gl.NONE);
  const NX=96,NY=40,a=[],ix=[];for(let j=0;j<=NY;j++)for(let i=0;i<=NX;i++)a.push(i/NX,j/NY);for(let j=0;j<NY;j++)for(let i=0;i<NX;i++){const k=j*(NX+1)+i;ix.push(k,k+1,k+NX+1,k+1,k+NX+2,k+NX+1)}
  grid={v:gl.createVertexArray(),n:ix.length};gl.bindVertexArray(grid.v);gl.bindBuffer(gl.ARRAY_BUFFER,gl.createBuffer());gl.bufferData(gl.ARRAY_BUFFER,new Float32Array(a),gl.STATIC_DRAW);gl.enableVertexAttribArray(0);gl.vertexAttribPointer(0,2,gl.FLOAT,false,0,0);gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER,gl.createBuffer());gl.bufferData(gl.ELEMENT_ARRAY_BUFFER,new Uint16Array(ix),gl.STATIC_DRAW);gl.bindVertexArray(null);strip=null;
  const d=new Uint8Array(256*256*4);let s=1234567;for(let i=0;i<d.length;i++){s=Math.imul(s^s>>>15,2246822519)+0x9E3779B9|0;d[i]=(s^s>>>13)>>>24}noiseT=tex(256,256,false,d,true);px1=tex(1,1,false,new Uint8Array([0,0,0,0]));
  aniso=gl.getExtension('EXT_texture_filter_anisotropic')}
function target(w,h,mip){const t=tex(w,h,mip),f=gl.createFramebuffer();gl.bindFramebuffer(gl.FRAMEBUFFER,f);gl.framebufferTexture2D(gl.FRAMEBUFFER,gl.COLOR_ATTACHMENT0,gl.TEXTURE_2D,t,0);return{t,f,w,h}}
/* ---------- parts: name, order, program, group (only the sky moves against the rest) ---------- */
const DEF=[[/^wide_sky_/,1,'sky','sky'],[/^storm_far/,3,'storm','sky'],[/^rainbow$/,3.31,'beam','sky'],[/^land_day/,4,'layer','near'],[/^zoom_land$/,4.02,'layer','near'],[/^wide_sea_/,4.25,'sea','near'],[/^wide_land_/,4.06,'layer','near'],[/^land_close_/,4.1,'layer','near'],[/^fields_/,4.4,'grow','near'],
 [/^city_lights/,7.2,'lights','near'],[/^city.*_day/,7,'city','near'],[/^roads_/,7.1,'road','near'],[/^lava$/,7.6,'stream','near'],[/^mist$/,7.9,'mist','near'],[/^plume$/,8,'plume','near'],[/^rays$/,8.2,'beam','near'],[/^sea_cut$/,8.8,'water','section'],[/^section$/,9,'layer','section'],[/^zoom_rock/,9.02,'layer','section'],
 [/^plates_deep/,9.1,'mantle','section'],[/^plates_sea$/,9.15,'layer','section'],[/^plates_slab$/,9.2,'slab','section'],[/^plates_front/,9.3,'layer','section'],[/^plates_feeder$/,9.4,'plain','section'],[/^plates_water_map$/,9.5,'veins','section'],[/^plates_melt_map$/,12.2,'melt','section'],[/^plates_glow$/,12.55,'plain','section'],
 [/^cave_day$/,11,'cave','section'],[/^magma$/,12,'magma','section'],[/^glow_/,12.5,'plain','section'],[/^storm_near/,14,'storm','near']];
const HOUR=/_(dawn|dusk|night)$/;let tints=null,quakes=[],own={},tab={},order=[],want=0,cur=0,busy=0,done;const ready=new Promise(r=>done=r),busyMax=4;
const phone=O.phone??(Math.max(cv.clientWidth,cv.clientHeight)*Math.min(2,devicePixelRatio||1)<1300||(navigator.deviceMemory||8)<4||matchMedia('(pointer:coarse)').matches&&Math.min(screen.width,screen.height)<900);
/* pictures are uploaded only as sharp as the closest camera of their kind can show them: pixels per W unit */
const near_=(w,h,a,b)=>{const W=cv.clientWidth||800,H=cv.clientHeight||600,t=W/H<1.18;return Math.min(W/(t?a:w),H/(t?b:h))*cap()*1.2};
const sharp=p=>{const n=p.name;return/^cave/.test(n)?near_(850,540,660,600):/^(zoom|land_close|fields|city|roads)/.test(n)?near_(440,300,340,320):p.rect&&/^(land|section|wide_|plates_|magma$|lava$|sea_cut)/.test(n)?near_(1000,760,860,820):99};
const TINT=n=>n==='sea_cut'||n==='plates_sea'?'water':n==='plume'?'smoke':/^plates_deep/.test(n)?'deep':/^(section|zoom_rock|plates_(slab|front))/.test(n)?'section':null;
function add(list,base){for(const q of list){const p={z:99,fx:null,depth:'section',blend:'normal',step:0,...q,name:q.name.replace('_sunset','_dusk'),url:base+q.file},d=DEF.find(d=>d[0].test(p.name)),h=HOUR.exec(p.name);
  if(h)p.hour=h[1];else if(d){p.z=d[1];p.fx=d[2];p.depth=d[3];if(p.fx==='storm')p.z+=p.grow_row===9?.02:({1:.05,6:.1,5:.2,2:.3,4:.32,3:.35,7:.5}[+/_(\d)_/.exec(p.name)[1]]||0)*(p.depth==='sky'?1:p.name.includes('_2_')?1.3:.4);if(p.fx==='city')p.z+=/_[a-d]_/.test(p.name)?'abcd'.indexOf(p.name[5])*.01:.05}
  p.tn=TINT(p.name);p.st=0;tab[p.name]=p}}
async function table(){let j=basePath,base;if(j&&typeof j==='object')base=j.base||'';else{let u=basePath||'';if(!/\.json$/.test(u))u+=(u&&!/\/$/.test(u)?'/':'')+'parts.json';j=await(await fetch(u)).json();base=u.slice(0,u.lastIndexOf('/')+1)}
  root=base+(j.sub||'');add(j.parts,base);tints=j.tints;if(tints&&tints.sunset)tints.dusk=tints.sunset;quakes=j.quakes||[];
  if(tab.land_day&&tab.sea_data){const p=Object.create(tab.land_day);p.z=4.2;p.fx='sea';p.data='sea_data';p.over=true;own.sea=p}
  order=Object.values(tab).concat(Object.values(own)).filter(p=>p.fx).sort((a,b)=>a.z-b.z);load()}
let root='';
let hours=false;const prio=p=>p.step===0&&!p.hour?0:p.step===cur?1:2+p.step,all=p=>p.step<=want&&(!p.hour||want>=4||hours);
/* only what the present step and its neighbours can show is held (a phone: this step and the next); the rest is dropped and comes back from the browser cache */
const lit=()=>light(G.hour)[0]<.999||light(P.hour)[0]<.999,on_=k=>G[k]>.002||P[k]>.002;
const due=p=>{if(O.eager||!all(p))return all(p);const n=p.name;if(!phone&&p.step&&!p.hour&&Math.abs(p.step-cur)<2)return true;
  if(p.hour)return lit()||cur===3&&!on_('plates');
  switch(p.step){case 0:return true;case 2:if(!(cur===1||cur===2||on_('years')))return false;if(on_('bend')&&cur===6&&P.bend>.5)return false;return/^(city_[abc]_|city_lights_[abc]|roads_town)/.test(n)?cur<=2||P.years<.995||G.years<1:!/^(roads|zoom_land|land_close)/.test(n)||cur<=2||cur===5;
    case 3:return on_('plates')||cur===2;case 4:return on_('cloud')||cur===3||cur>=5||lit();case 5:return on_('look')||cur===4;}return true};
const bytes=p=>p.t?p.tw*p.th*(p.mip?5.33:4):0,mb=()=>(Object.values(tab).reduce((a,p)=>a+bytes(p),0)+(pm&&pm.b||0))/1048576;
const planetDue=()=>O.eager?want>=6:!phone?cur>=5:cur>=6||cur===5&&P.plates<.002&&mb()<195;
function tidy(){if(O.eager)return;let c=0;for(const n in tab){const p=tab[n];if(p.st===2&&!due(p)){gl.deleteTexture(p.t);p.t=null;p.st=0;c=1}}if(pm&&pm.st===2&&cur<(phone?5:4)&&P.bend<.4){for(const k in pm.tx)gl.deleteTexture(pm.tx[k].tex);pm=null}if(c)load()}
function load(){while(busy<busyMax){const p=Object.values(tab).filter(p=>!p.st&&due(p)).sort((a,b)=>prio(a)-prio(b)||a.z-b.z)[0];if(!p)break;p.st=1;busy++;fetchPart(p).then(()=>{p.st=p.t?2:0;p.tries=0},()=>{p.st=3;p.tries=(p.tries||0)+1;if(p.tries<4)setTimeout(()=>{if(p.st===3){p.st=0;load()}},2500*p.tries);else console.warn('scene: part '+p.name+' failed')}).then(()=>{busy--;if(done&&!Object.values(tab).some(q=>q.step===0&&!q.hour&&q.st<2)){done(true);done=null}load();kick()})}
  if(planetDue()&&!busy)planetLoad()}
const RAW=/^(cave_(day|falls|explorer|mist))$/;
async function fetchPart(p,again){const im=new Image();if(/^https?:/.test(p.url))im.crossOrigin='anonymous';im.decoding='async';im.src=p.url;await im.decode();if(lost)return;const data=p.blend==='data',raw=data||RAW.test(p.name);let w=im.naturalWidth,h=im.naturalHeight,src=im;const mx=Math.min(gl.getParameter(gl.MAX_TEXTURE_SIZE),phone?2048:4096),den=p.rect?w/(p.rect[2]-p.rect[0]):1,nn=/^(city.*_data|roads_)/.test(p.name);let k=Math.min(1,sharp(p)/den);if(k>.85||w<300)k=1;k=Math.min(k,mx/Math.max(w,h));
  if(k<1&&(!data||nn)){w=Math.round(w*k);h=Math.round(h*k)}
  if(nn&&w!==im.naturalWidth){src=document.createElement('canvas');src.width=w;src.height=h;const c=src.getContext('2d');c.imageSmoothingEnabled=false;c.drawImage(im,0,0,w,h)}else try{src=await createImageBitmap(im,{premultiplyAlpha:raw?'none':'premultiply',colorSpaceConversion:'none',...(w!==im.naturalWidth?{resizeWidth:w,resizeHeight:h,resizeQuality:'high'}:{})})}catch(e){src=im;w=im.naturalWidth;h=im.naturalHeight}
  if(lost)return;const t=gl.createTexture();gl.activeTexture(gl.TEXTURE0);gl.bindTexture(gl.TEXTURE_2D,t);gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL,src===im&&!raw);gl.texImage2D(gl.TEXTURE_2D,0,gl.RGBA8,gl.RGBA,gl.UNSIGNED_BYTE,src);gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL,false);if(src.close)src.close();
  const mip=!/^(city.*_data|roads_|plates_melt_map|storm_grow)/.test(p.name);if(mip)gl.generateMipmap(gl.TEXTURE_2D);gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_MIN_FILTER,mip?gl.LINEAR_MIPMAP_LINEAR:gl.LINEAR);gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_WRAP_S,p.name==='plates_slab'?gl.REPEAT:gl.CLAMP_TO_EDGE);gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_WRAP_T,gl.CLAMP_TO_EDGE);
  if(mip&&aniso&&p.depth!=='sky')gl.texParameterf(gl.TEXTURE_2D,aniso.TEXTURE_MAX_ANISOTROPY_EXT,2);p.t=t;p.mip=mip;p.tw=w;p.th=h;p.sh=k;p.den=den*k;if(!again)p.fade=p.step>0?0:1}
const T_=n=>{const p=tab[n];return p&&p.st===2?p:null};
/* ---------- time, light, camera ---------- */
let T=calm?21.4:0,last=0,paused=false,seen=false,on=false,run=false,pan=0,pv=0,drag=null,keyT=0,res=0,slow=0,cnt=0,S=1,cam=[960,540,1920,1080],pl={x:0,y:0,r:1},W=0,H=0,dpr=1,frame=0;
const cap=()=>Math.min(2,O.ratio||devicePixelRatio||1);
function light(h){h=((h%24)+24)%24;const K=[[0,3],[4.4,3],[6,1],[8,0],[16,0],[18.1,2],[20.2,3],[24,3]],w=[0,0,0,0];for(let i=1;i<K.length;i++)if(h<=K[i][0]){const a=K[i-1],b=K[i],t=ss(a[0],b[0],h);w[a[1]]+=1-t;w[b[1]]+=t;break}return w}
const SUN=[[.80,.655,.50],[.80,.50,.37],[1.00,.44,.20],[.030,.042,.070]],SKY=[[.150,.185,.235],[.105,.120,.175],[.095,.085,.130],[.0075,.0105,.020]],HAZE=[[.36,.40,.42],[.40,.27,.27],[.50,.28,.15],[.010,.017,.032]],mx=(A,w)=>[0,1,2].map(i=>A.reduce((s,c,k)=>s+c[i]*w[k],0));
const grey=c=>{const k=.62*ss(.35,1,P.cloud),l=c[0]*.3+c[1]*.59+c[2]*.11;return c.map((x,i)=>mix(x,l*[.96,1,1.07][i],k))};
const h1=n=>{let t=Math.imul(n^0x5bd1e995,0x27d4eb2d);t=Math.imul(t^t>>>15,0x85ebca6b);return((t^t>>>13)>>>0)/4294967296};
/* lightning comes from the clock alone, so at(seconds) always shows the same picture; it strikes where the camera looks */
function strike(){if(calm&&!O.flash||P.cloud<.55||P.bend>.3)return null;const Lg=4.6,i=Math.floor(T/Lg),a=T-i*Lg-.4-h1(i*7+1)*2.9;if(a<0||a>1.1||h1(i*7+2)>.55+P.cloud*.4)return null;
  const B=[1,2,3,4,5,6].map(k=>tab['bolt_'+k]).filter(b=>b&&b.st===2&&Math.abs((b.start[0]+b.hit[0])/2-cam[0])<cam[2]*.44),b=B.length&&h1(i*7+5)<.8?B[Math.floor(h1(i*7+3)*B.length)]:null;
  const e=a<.05?a/.05*.35:Math.exp(-(a-.05)*8)+.45*Math.exp(-Math.pow((a-.20)/.05,2))+.16*Math.exp(-Math.pow((a-.42)/.10,2));return{f:Math.min(1,e)*ss(.5,.85,P.cloud),x:b?b.start[0]:1190+h1(i*7+3)*640,b:b?Math.min(1,e*(a<.05?2:1.15)):0,p:cl(a/.05,0,1.1),k:b}}
/* bend 0 .. .5: the land goes away below the clouds; .5 .. 1: the planet comes out of them */
function view(){const b=P.bend,wd=L.wide,X0=mix(HOME[0],WIDE[0],wd),X1=mix(HOME[2],WIDE[2],wd),Y0=mix(HOME[1],WIDE[1],wd),Y1=mix(HOME[3],WIDE[3],wd);
  S=Math.max(Math.min(W/P.w,H/P.h),W/(X1-X0),H/(Y1-Y0));const vw=W/S,vh=H/S,x=P.x+pan,y=b>0?Math.min(P.y,mix(900,560,b)):P.y;
  cam=[cl(x,X0+vw/2,X1-vw/2),cl(y,Y0+vh/2,Y1-vh/2),vw,vh];
  if(b>0){const pw=Math.max(P.w,4600),ph=Math.max(P.h,4600),r=PR*Math.min(W/pw,H/ph),t=ss(.44,1,b),z=Math.exp(mix(Math.log(3.1),0,t)),free=Math.max(0,W/2-r*1.12),cx=W/2+free*.5,cy=H*.5-r*.03,top=mix(H*.34,cy-r,ss(0,1,t));
    const R=r*z;pl={r:R,x:mix(W*.56,cx,t)-(b>.5?pan*r/PR*3:0),y:top+R,b:r};if(b>=.5)S=R/PR}}
function size(){const w=cv.clientWidth,h=cv.clientHeight;if(!w||!h)return false;W=w;H=h;if(!res)res=cap();dpr=Math.min(res,cap());const a=Math.max(2,Math.round(w*dpr)),b=Math.max(2,Math.round(h*dpr));
  if(cv.width!==a||cv.height!==b||!fb){cv.width=a;cv.height=b;for(const q of[fb,bl])if(q){gl.deleteTexture(q.t);gl.deleteFramebuffer(q.f)}fb=target(a,b,true);bl=target(Math.max(64,a>>2),Math.max(64,b>>2),true)}return true}
/* ---------- drawing ---------- */
const PAR={sky:6};let L={wide:0},wa=0;const WP=['wide_land_day','wide_sea_day','plates_front_right_day','plates_front_left_day','plates_deep_left_day','plates_deep_right_day','plates_sea','plates_slab','plates_flow'];
function set(q,p){const u=q.u;gl.useProgram(q.p);const R=p.rect||[0,0,1,1],E=p.ext||[0,0,0,0];
  if(u.uR)gl.uniform4f(u.uR,R[0],R[1],R[2],R[3]);if(u.uE)gl.uniform4f(u.uE,E[0],E[1],E[2],E[3]);gl.uniform4f(u.uC,cam[0],cam[1],2/cam[2],-2/cam[3]);gl.uniform2f(u.uPar,(PAR[p.depth]||0)*L.par,0);if(u.uUl)gl.uniform1f(u.uUl,p.depth==='near'&&!/^(storm|rain|plume)$/.test(p.fx)||p.depth==='section'?L.up:0);gl.uniform1f(u.uStrip,0);
  if(u.T)gl.uniform1f(u.T,T);if(u.uPx)gl.uniform1f(u.uPx,1/(S*dpr)*(L.emit?4:1));if(u.uW)gl.uniform4fv(u.uW,L.w);if(u.uSun)gl.uniform3fv(u.uSun,L.sun);if(u.uSky)gl.uniform3fv(u.uSky,L.sky);if(u.uHz)gl.uniform3fv(u.uHz,L.hz);if(u.uDark)gl.uniform1f(u.uDark,L.dark);if(u.uWet)gl.uniform1f(u.uWet,p.fx==='city'?0:L.rain);if(u.uEmit)gl.uniform1f(u.uEmit,L.emit);if(u.uNite)gl.uniform1f(u.uNite,p.depth==='section'&&p.fx!=='water'?.80:1);
  if(u.uZ)gl.uniform4f(u.uZ,p.lod||0,p.fade??1,L.st?L.st.f:0,L.st?L.st.x:0);return u}
const bind=(i,t)=>{gl.activeTexture(gl.TEXTURE0+i);gl.bindTexture(gl.TEXTURE_2D,t||px1)};
const full=u=>{gl.uniform2f(u.uPar,0,0);gl.uniform4f(u.uC,.5,.5,2,-2);if(u.uR)gl.uniform4f(u.uR,0,0,1,1);if(u.uE)gl.uniform4f(u.uE,0,0,0,0)};
function common(){const g=T_('ground_data'),m=T_('plates_uplift');bind(5,g&&g.t);bind(11,m&&m.t);bind(6,noiseT)}
function quad(){gl.bindVertexArray(grid.v);gl.drawElements(gl.TRIANGLES,grid.n,gl.UNSIGNED_SHORT,0)}
function lights(u,p){const b=p.name.replace(/_day$/,''),v=[T_(b+'_dawn'),T_(b+'_dusk'),T_(b+'_night')],d=T_(p.data||b+'_data');bind(0,p.t);v.forEach((q,i)=>bind(i+1,q&&q.t));bind(4,d&&d.t);if(u.uHas)gl.uniform4f(u.uHas,+!!v[0],+!!v[1],+!!v[2],+!!d);if(u.uDR){const R=(d||p).rect;gl.uniform4f(u.uDR,R[0],R[1],R[2],R[3])}const ti=tints&&p.tn;if(u.uHT)gl.uniform1f(u.uHT,ti?1:0);if(ti&&u.uTi)gl.uniform3fv(u.uTi,['dawn','dusk','night'].flatMap(k=>tints[k][ti]));return d}
const lodOf=p=>{const b=p.name.replace(/_day$/,''),q=T_(b+'_night')||T_(b+'_dusk')||T_(b+'_dawn');return q?Math.max(0,Math.log2(p.tw/q.tw)):0};
const over=hot=>gl.blendFuncSeparate(gl.ONE,gl.ONE_MINUS_SRC_ALPHA,L.emit&&!hot?gl.ZERO:gl.ONE,gl.ONE_MINUS_SRC_ALPHA),solid=v=>gl.colorMask(true,true,true,v||!!L.emit);
const off=(R,m=70)=>R[2]+m<cam[0]-cam[2]/2||R[0]-m>cam[0]+cam[2]/2||R[3]+m<cam[1]-cam[3]/2||R[1]-m>cam[1]+cam[3]/2;
/* one picture with its program; vals = effect values, o = {uU,uF,rect,fade,land,tex:{unit:texture}} */
function put(fx,p,vals,o={}){const q=prog(fx);if(q.bad)return;const s=Object.assign(Object.create(p),{fx,lod:lodOf(p),fade:(p.fade??1)*(o.fade??1)});if(o.rect)s.rect=o.rect;if(o.ext)s.ext=o.ext;if(s.fade<.004||!o.ext&&off(s.rect))return;
  const u=set(q,s);lights(u,p);bind(6,noiseT);if(o.tex)for(const k in o.tex)bind(+k,o.tex[k]);if(u.uV)gl.uniform4fv(u.uV,vals||[1,0,0,0]);if(u.uU)gl.uniform4fv(u.uU,o.uU||[0,0,0,0]);if(u.uF)gl.uniform4fv(u.uF,o.uF||[1,0,0,0]);solid(o.land!==false);over(/^(melt|stream|magma)$/.test(fx));quad();over()}
const tx=n=>{const p=T_(n);return p&&p.t};
function draw1(p){if(p.st!==2)return;const E=L.emit,n=p.name,w=L.w,y=P.years,wd=L.wide,ws=ss(0,.12,wd);let f;
  switch(p.fx){
    case'layer':f=n==='zoom_land'?ss(1.1,1.7,S*dpr)*w[0]*(1-wd):/^zoom_rock/.test(n)?ss(1.1,1.7,S*dpr)*w[0]*(1-wd):/^(wide|plates)_/.test(n)?ws:1;
      if(n==='land_close_day'&&(S*dpr<.9||y>.985))return;put('layer',p,null,{fade:f,ext:n==='section'?[0,0,0,WIDE[3]-1080+20]:null,uU:[n==='zoom_rock'?24:0,p.depth==='section'&&S*dpr>1.6?1:0,0,0]});return;
    case'sea':if(p.over)put('sea',p,[P.wave,1,0,0]);else put('sea',p,[P.wave,0,0,0],{fade:ws});return;case'water':put('water',p,[P.wave,0,0,0]);return;
    case'grow':if(y>.004)put('grow',p,[y,0,0,0]);return;
    case'city':{if(y<.004)return;const o={};if(p.heading){const u=(T*.4/34+h1(p.name.length*7+p.rect[0]|0))%1,d=(u-.5)*30*p.heading;if(y<p.born)return;o.rect=[p.rect[0]+d,p.rect[1],p.rect[2]+d,p.rect[3]];o.fade=ss(0,.08,u)*ss(1,.92,u)}else if(p.born&&y*1.03<p.born[0]-.03)return;put('city',p,[y,0,0,0],o);return}
    case'lights':{if(y<.004||w[0]>.99&&L.dark<.05)return;const o={land:true},s=/_ship_/.test(n)&&tab[n.replace('city_lights_','city_')+'_day'];if(s){const u=(T*.4/34+h1(s.name.length*7+s.rect[0]|0))%1,d=(u-.5)*30*s.heading;o.rect=[p.rect[0]+d,p.rect[1],p.rect[2]+d,p.rect[3]];o.fade=ss(0,.08,u)*ss(1,.92,u)}put('lights',p,[y,0,0,0],o);return}
    case'road':{const c=n==='roads_city',k=c?ss(.72,.95,y):ss(.47,.6,y)*(1-ss(.66,.74,y));f=k*ss(1.1,2.0,S*dpr);if(f>.01)put('road',p,[f,c?1:0,0,0]);return}
    case'stream':put('stream',p,[P.lava,0,0,0]);return;case'magma':put('magma',p,[P.lava,0,0,0]);return;case'plume':put('plume',p,[P.lava,0,0,0],{land:false});return;
    case'mist':{const a=Math.max(.8*L.rain,.42*w[1]+.12*w[3]),b=Math.max(.9*L.rain,.25*w[1]);if(a>.01)put('mist',p,[a,b,0,0],{land:false});return}
    case'beam':{const c=P.cloud;if(n==='rays'){const a=w[1]*.30*(1-.5*L.dark),b=(w[2]*.26+w[0]*.10*L.dark)*(1-.4*L.dark);if(a+b>.01)put('beam',p,[a,b,0,0],{uU:[1.9*L.sun[0],1.9*L.sun[1],1.9*L.sun[2],0],land:false})}
      else{const k=ss(.12,.3,c)*(1-ss(.5,.7,c))*.25;if(k*w[1]>.01)put('beam',p,[k*w[1],0,0,1],{land:false});if(k*w[2]>.01)put('beam',p,[k*w[2],0,0,1],{rect:p.alt_rect,land:false})}return}
    case'storm':{if(P.cloud<.004)return;const near=p.depth==='near';if(E&&!near)return;const g=cl((P.cloud-p.show[1])/(p.show[2]-p.show[1]));if(g<=0)return;const d=(p.drift||1)*30*Math.sin(T*.030+p.grow_row)+(1-g)*26,R=p.rect;put('storm',p,[1,near?1:1,0,0],{uU:[g,p.grow_row,p.haze||0,p.shade||0],rect:[R[0]+d,R[1],R[2]+d,R[3]],ext:p.grow_row===9?[0,400,0,0]:null,land:false,tex:{1:tx(n.replace('storm_','cloudsun_')),2:tx('storm_grow')}});return}
    case'mantle':{const q=T_('plates_flow');if(ws>.004&&q){p.data='plates_flow';put('mantle',p,[ws,0,0,0])}return}
    case'slab':if(ws>.004&&p.path)slab(p,ws);return;
    case'veins':if(P.plates>.3)put('veins',p,[ws*ss(.3,1,P.plates),P.drift,0,0]);return;
    case'melt':if(ws>.004)put('melt',p,[ws*ss(0,.8,P.lava),P.drift,0,0]);return;
    case'cave':if(P.look>.003)cave(p);return;
    case'plain':{let v=1,a=0;if(/^glow_/.test(n)){if(E)return;a=1;v=ss(0,.85,P.lava)*(n==='glow_lava'?mix(.36,.55,w[3]):mix(.20,.30,w[3]))}else if(n==='plates_glow'){if(E)return;a=1;v=ws*.45*ss(0,.85,P.lava)}else v=ws;if(v>.004)put('plain',p,[v,a,0,0]);return}}}
function slab(p,ws){const q=prog('slab');if(q.bad)return;if(!strip){const c=p.path,n=c.length,th=p.thick,Lx=p.tile,a=[];let s=0;c.forEach((q,i)=>{const A=c[Math.max(0,i-1)],B=c[Math.min(n-1,i+1)],dx=B[0]-A[0],dy=B[1]-A[1],l=Math.hypot(dx,dy)||1;if(i)s+=Math.hypot(q[0]-c[i-1][0],q[1]-c[i-1][1]);const nx=-dy/l*th/2,ny=dx/l*th/2;a.push(q[0]-nx,q[1]-ny,s/Lx,0,q[0]+nx,q[1]+ny,s/Lx,1)});
    strip={v:gl.createVertexArray(),n:a.length/4};gl.bindVertexArray(strip.v);gl.bindBuffer(gl.ARRAY_BUFFER,gl.createBuffer());gl.bufferData(gl.ARRAY_BUFFER,new Float32Array(a),gl.STATIC_DRAW);gl.enableVertexAttribArray(0);gl.vertexAttribPointer(0,2,gl.FLOAT,false,16,0);gl.enableVertexAttribArray(1);gl.vertexAttribPointer(1,2,gl.FLOAT,false,16,8)}
  const u=set(q,p);lights(u,p);gl.uniform1f(u.uStrip,1);bind(6,noiseT);gl.uniform4f(u.uV,ws,P.drift*p.travel/p.tile,0,0);solid(true);gl.bindVertexArray(strip.v);gl.drawArrays(gl.TRIANGLE_STRIP,0,strip.n)}
const CT=['cave_day','cave_data','cave_daylight','cave_lamp','cave_crystals','','cave_falls','cave_falls_data','cave_flow','cave_explorer','cave_lampglow','','cave_mist'];
function cave(p){if(CT.some(n=>n&&!T_(n))||off(p.rect))return;const q=prog('cave');if(q.bad)return;const u=set(q,p),w=L.w,R=(k,n)=>gl.uniform4fv(u[k],tab[n].rect);CT.forEach((n,i)=>{if(n)bind(i,tab[n].t)});R('rCave','cave_day');R('rDay','cave_daylight');R('rLamp','cave_lamp');R('rCry','cave_crystals');R('rFall','cave_falls');
  const t=tints?['day','dawn','dusk','night'].map(k=>tints[k].cave):[[1,1,1],[1,1,1],[1,1,1],[.3,.4,.5]];gl.uniform3fv(u.uTint,mx(t,w));gl.uniform1f(u.look,P.look);gl.uniform1f(u.water,P.water);gl.uniform1f(u.kDay,(w[0]+.7*w[1]+.6*w[2]+.05*w[3])*(1-.45*L.dark));gl.uniform1f(u.kLamp,1);gl.uniform1f(u.kCry,1+.5*w[3]);gl.uniform1f(u.uLo,Math.max(0,Math.log2(p.tw/(p.rect[2]-p.rect[0])/(S*dpr))));
  solid(true);quad();common()}
function shake(){const q=T_('plates_quake');if(!q||P.plates<.5)return;for(const[x,y,z,t]of quakes){const a=((P.drift*3-t+(calm?0:T*.05))%1+1)%1,k=.62*Math.exp(-3.6*a)*ss(.5,1,P.plates);if(k<.05)continue;const r=(24+44*z)*(.55+.7*a);put('plain',q,[k,1,0,0],{rect:[x-r,y-r,x+r,y+r]})}}
/* ---------- planet ---------- */
let pm=null,pt=0;
function planetLoad(){const M=window.Planet;if(pm||!M)return;const mine=pm={st:1,f:0};M.textures(gl,root+'planet_',0,phone).then(t=>{if(lost||pm!==mine)return;mine.tx=t;mine.b=t.bytes;delete t.bytes;mine.st=2;kick()},e=>{mine.st=3;console.warn('scene: planet pictures failed');if(++pt<4)setTimeout(()=>{if(pm===mine){pm=null;load()}},3000*pt)})}
function planet(){if(!pm||pm.st!==2)return false;const q=prog('planet');if(q.bad)return false;gl.useProgram(q.p);const u=q.u;gl.uniform1f(u.uStrip,0);if(u.uUl)gl.uniform1f(u.uUl,0);full(u);window.Planet.apply(gl,q.p,pm.tx,window.Planet.uniforms(P.ma,T,{}),400/(pl.r*dpr));gl.uniform4f(u.uC2,pl.x,pl.y,pl.r,0);gl.uniform2f(u.uS2,W,H);
  const r=pl.r*.135,mX=Math.min(pl.x+pl.r*1.36,W-r*1.5),mY=Math.max(pl.y-pl.r*.80,r+54),ds=Math.hypot(mX-pl.x,mY-pl.y);gl.uniform4f(u.uM2,mX,mY,r,ss(1.27,1.30,ds/pl.r)*ss(.8,1,P.bend));gl.disable(gl.BLEND);solid(true);quad();gl.enable(gl.BLEND);return true}
function veil(){if(L.veil<.004)return;const q=prog('veil');if(q.bad)return;const u=set(q,{fx:'veil',depth:'any'});full(u);bind(6,noiseT);gl.uniform4f(u.uV,L.veil,P.bend,W/H,0);solid(false);over();quad()}
/* the ray traced clouds of the storm pass the camera on its way up: name, moment, place, width, all in heights of the view */
const PUFF=[['storm_far_3_valley',.20,.80,.9],['storm_far_2_sea',.26,.10,1.1],['storm_near_1_mountain',.33,.70,2.0],['storm_far_5_volcano',.38,.16,1.5],['storm_near_2_sea',.44,.42,3.6],['storm_near_2_sea',.53,.80,2.7],['storm_near_1_mountain',.60,.20,2.2],['storm_far_3_valley',.68,.86,1.5],['storm_far_5_volcano',.72,.30,1.3]];
function puffs(){const b=P.bend;if(b<.02||b>.98)return;const c0=cam,S0=S,d0=L.dark,h0=L.hz,as=W/H;cam=[as/2,.5,as,1].map(x=>x*1000);S=H/1000;L.dark=0;L.hz=[.50,.58,.68];
  for(const[n,t,x,k]of PUFF){const q=(b-t)/.20,p=T_(n);if(!p||Math.abs(q)>=1)continue;const R=p.rect,w=k*(1+.35*q)*1000,h=w*(R[3]-R[1])/(R[2]-R[0]),X=(x*as+(x-.5)*q*.5)*1000,Y=(.5+q*1.25)*1000;put('storm',p,[1,1,0,0],{uU:[1,p.grow_row,cl(.22+.5*(b-.4),.1,.45),0],uF:[2,0,0,0],rect:[X-w/2,Y-h/2,X+w/2,Y+h/2],fade:ss(1,.62,Math.abs(q)),land:false,tex:{1:tx(n.replace('storm_','cloudsun_')),2:tx('storm_grow')}})}
  cam=c0;S=S0;L.dark=d0;L.hz=h0}
function sky(){const p=T_('wide_sky_day'),q=p&&prog('sky');if(!q||q.bad)return;const u=set(q,p);lights(u,p);bind(6,noiseT);const R=p.rect,w=R[2]-R[0],h=R[3]-R[1],o=PAR.sky*L.par;gl.uniform2f(u.uPar,0,0);gl.uniform4f(u.uC,R[0]+w/2,R[1]+h/2,2/w,-2/h);gl.uniform4f(u.uQ,cam[0]-o,cam[1],cam[2],cam[3]);solid(true);gl.disable(gl.BLEND);quad();gl.enable(gl.BLEND)}
function scene(E){L.emit=E;gl.enable(gl.BLEND);over();common();
  if(P.bend>=.5){if(!E)planet();veil();puffs();gl.colorMask(true,true,true,true);return}
  if(!E)sky();
  const r=T_('rain'),rb=r&&!E&&L.rain>.01;let a=0,b=0;
  for(const p of order){if(!a&&p.z>=4){a=1;if(rb)put('rain',r,[L.rain,0,0,0],{land:false})}
    if(!b&&p.z>=8.7){b=1;const s=L.st;if(s&&s.b>.01){over();put('bolt',s.k,[s.b,s.p,0,0],{land:false})}if(rb)put('rain',r,[L.rain,1,0,0],{land:false})}
    draw1(p);if(p.fx==='melt')shake()}
  if(P.bend>0){veil();puffs()}gl.colorMask(true,true,true,true)}
function draw(now){const dt=Math.min(.05,Math.max(0,(now-last)/1000||.016)),raw=now-last;last=now;const act=!calm&&!paused;if(act&&!O.freeze)T+=dt;let mv;if(calm&&!O.smooth){mv=false;for(const k in P){P[k]=G[k];V[k]=0}}else mv=move(dt);
  if(!size())return mv;if(drag==null&&pan){const hold=now-keyT<3500;if(!hold){const w=5,c=pv+w*pan,e=Math.exp(-w*dt);if(calm){pan=0;pv=0}else{pan=(pan+c*dt)*e;pv=(pv-w*c*dt)*e;if(Math.abs(pan)<.3){pan=0;pv=0}}}mv=true}
  const w=light(P.hour),b=P.bend;const wr=+(P.plates>0||b>0)&&WP.every(n=>T_(n));wa=calm||O.fixed?+!!wr:wr?Math.min(1,wa+dt*.8):Math.max(0,wa-dt*3);if(P.plates>0&&wa<1)mv=true;const wide=Math.max(ss(0,1,P.plates),ss(0,.22,b))*ss(0,1,wa);if(frame%45===44)tidy();L={wide};view();
  if(pm&&pm.st===2&&pm.f<1){pm.f=calm?1:Math.min(1,pm.f+dt*1.4);mv=true}
  Object.assign(L,{w,sun:grey(mx(SUN,w)),sky:grey(mx(SKY,w)),hz:grey(mx(HAZE,w)),dark:ss(.35,1,P.cloud),rain:ss(.5,.95,P.cloud),par:cl((960-cam[0])/520,-1,1)*(1-wide),up:mix(-.9,1.9,P.drift)*L.wide*(T_('plates_uplift')?1:0),st:strike(),
    veil:b<=0?0:Math.max(ss(.12,.46,b)*(1-ss(.53,.84,b)),b>=.5?1-(pm&&pm.st===2?ss(0,1,pm.f):0):0)});
  for(const p of order)if(p.st===2&&p.fade<1){p.fade=calm?1:Math.min(1,p.fade+dt*2.2);mv=true}
  gl.bindFramebuffer(gl.FRAMEBUFFER,fb.f);gl.viewport(0,0,fb.w,fb.h);gl.clearColor(.03,.04,.06,0);gl.clear(gl.COLOR_BUFFER_BIT);scene(0);
  gl.bindFramebuffer(gl.FRAMEBUFFER,bl.f);gl.viewport(0,0,bl.w,bl.h);gl.clearColor(0,0,0,0);gl.clear(gl.COLOR_BUFFER_BIT);scene(1);gl.disable(gl.BLEND);
  bind(4,bl.t);gl.generateMipmap(gl.TEXTURE_2D);bind(0,fb.t);if(P.swift>.004)gl.generateMipmap(gl.TEXTURE_2D);gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_MIN_FILTER,P.swift>.004?gl.LINEAR_MIPMAP_NEAREST:gl.LINEAR);
  gl.bindFramebuffer(gl.FRAMEBUFFER,null);gl.viewport(0,0,cv.width,cv.height);L.emit=0;const q=prog('post');if(!q.bad){const u=set(q,{rect:[0,0,1,1],depth:'any'});full(u);gl.uniform4f(u.uQ,cam[0],cam[1],cam[2],cam[3]);gl.uniform2f(u.uS,S,dpr);bind(6,noiseT);
    /* one round of the recalculation: 6.4 s squares, 2.2 s sharp, 0.9 s back to the coarse state */
    if(P.swift<.01)sw0=T;const C=7.6,c=calm?3.7:(T-sw0+C-1)%C;gl.uniform4f(u.uV,P.swift*(1-ss(0,.2,b)),Math.min(1.2,c/4.8),4.8,ss(C-.9,C,c));gl.uniform4f(u.uF,0,(.8-.5*w[3])*(1-L.veil),calm?0:Math.floor(T*14)%97,0);quad()}
  gl.bindVertexArray(null);frame++;const e=gl.isContextLost();if(!e&&onFrame)onFrame(P,{x:cam[0],s:S,night:w[3]});
  if(!O.fixed&&raw>4&&raw<1500&&act){slow=mix(slow||16,raw,.08);if(++cnt>24&&slow>27&&res>.75){res=Math.max(.75,dpr*.82);cnt=0;slow=16;mv=true}}
  return mv||act}
function loop(n){run=false;if(!seen||lost)return;let k=false;try{k=draw(n)}catch(e){console.error(e);return}if(k)kick()}
function kick(){if(!run&&seen&&!lost){run=true;requestAnimationFrame(loop)}}
/* ---------- which parts are needed ---------- */
function plan(){hours=hours||light(G.hour)[0]<.999;const s=G.bend>0?6:G.look>0?5:G.cloud>0||light(G.hour)[0]<.999?4:G.plates>0?3:G.years>0?2:G.swift>0?1:0;cur=s;want=Math.max(want,O.eager?6:s);load();if(calm||paused)setTimeout(tidy,1500);if(s<6&&!(phone&&s===6))ready.then(()=>setTimeout(()=>{want=Math.max(want,s+1);load()},300))}
/* ---------- input ---------- */
if(!cv.hasAttribute('tabindex'))cv.tabIndex=0;cv.style.touchAction='pan-y';
const soft=v=>{if(P.bend>.5)return cl(v,-900,900);const X0=mix(HOME[0],WIDE[0],L.wide),X1=mix(HOME[2],WIDE[2],L.wide);return cl(v,Math.min(0,X0+cam[2]/2-P.x),Math.max(0,X1-cam[2]/2-P.x))};
cv.addEventListener('pointerdown',e=>{if(e.button)return;drag=e.clientX;pv=0;keyT=0;try{cv.setPointerCapture(e.pointerId)}catch(_){}cv.classList.add('hold')});
cv.addEventListener('pointermove',e=>{if(drag==null)return;pan=soft(pan+(drag-e.clientX)/S);drag=e.clientX;kick()});
const up=()=>{if(drag==null)return;drag=null;cv.classList.remove('hold');last=performance.now();kick()};cv.addEventListener('pointerup',up);cv.addEventListener('pointercancel',up);cv.addEventListener('lostpointercapture',up);
cv.addEventListener('keydown',e=>{const d={ArrowLeft:-70,ArrowRight:70}[e.key];if(!d)return;e.preventDefault();pan=soft(pan+d);pv=0;keyT=performance.now();kick();if(calm||paused)setTimeout(kick,3600)});
/* ---------- life ---------- */
const vis=()=>{seen=on&&!document.hidden;last=performance.now();slow=0;cnt=0;kick()};
new IntersectionObserver(e=>{on=e[e.length-1].isIntersecting;vis()},{rootMargin:'80px'}).observe(cv);document.addEventListener('visibilitychange',vis);new ResizeObserver(()=>{if(tall)pick();clearTimeout(finer.t);finer.t=setTimeout(finer,900);kick()}).observe(cv);
/* a much larger canvas (turned phone, bigger window) gets sharper pictures, one after the other */
async function finer(){for(const n in tab){const p=tab[n];if(lost)return;if(p.st===2&&p.sh<1&&sharp(p)>p.den*1.5){const o=p.t;try{await fetchPart(p,1)}catch(e){}if(p.t!==o)gl.deleteTexture(o)}}kick()}
cv.addEventListener('webglcontextlost',e=>{e.preventDefault();lost=true});cv.addEventListener('webglcontextrestored',()=>{lost=false;run=false;init();for(const n in tab){tab[n].t=null;tab[n].st=0}load();kick()});
/* a step may bring a second camera for tall canvases: tall={x,y,w,h} */
let tall=null,flat=null;const pick=()=>{Object.assign(G,cv.clientWidth/(cv.clientHeight||1)<1.18?tall:flat)};
init();if(prog('layer').bad||prog('post').bad)return null;
table().catch(e=>{console.error('scene: no part table',e);if(done){done(false);done=null}});
return{P,G,set(o,now){const{tall:t,...r}=o;for(const k in r)if(k in P)G[k]=r[k];if('x'in r){tall=t||null;flat=t?{x:r.x,y:r.y,w:r.w,h:r.h}:null;if(t)pick()}if(now)for(const k in r)if(k in P){P[k]=G[k];V[k]=0}plan();kick()},home(){pan=0;pv=0;keyT=0;kick()},pause(v){paused=!!v;last=performance.now();kick()},at(t){T=t;kick()},kick,ready,
  /* for tests */ info:()=>({phone,mb:mb(),wa,T,S,dpr,cam,pl,frame,strike:strike(),planet:pm&&pm.st,waiting:busy+Object.values(tab).filter(p=>due(p)&&p.st<2).length+(planetDue()&&(!pm||pm.st<2)?1:0),parts:Object.fromEntries(Object.entries(tab).map(([k,p])=>[k,p.st]))}),shot(t,dt){if(t!=null)T=t;for(const n in tab)tab[n].fade=1;if(pm)pm.f=1;const f=O.freeze;O.freeze=1;last=performance.now()-(dt||.016)*1000;draw(performance.now());O.freeze=f}}};

/* ---------- the planet module: pictures, plate paths and uniforms ---------- */
(function(G){
const FR=/*FRAMES*/{"F":[[[0.923443,0.194759,-0.33064],[-0.0,0.861632,0.507533],[0.383737,-0.468678,0.795668]],[[0.894981,-0.233499,0.380114],[0.0,0.852075,0.523419],[-0.446103,-0.46845,0.762592]],[[0.7965,-0.035085,-0.60362],[-0.0,0.998315,-0.058026],[0.604639,0.046218,0.795158]],[[0.973829,0.010385,0.227044],[0.0,0.998956,-0.045693],[-0.227281,0.044498,0.972812]],[[0.933762,-0.20236,-0.295193],[-0.0,0.824805,-0.565418],[0.357894,0.527966,0.770171]],[[0.882794,0.265411,0.387597],[0.0,0.825096,-0.564993],[-0.46976,0.498772,0.72839]]],"SC":[0.62,0.62,0.62,0.62,0.62,0.62]}/*END*/;
const v=(a,b)=>a[0]*b[0]+a[1]*b[1]+a[2]*b[2],cr=(a,b)=>[a[1]*b[2]-a[2]*b[1],a[2]*b[0]-a[0]*b[2],a[0]*b[1]-a[1]*b[0]],un=a=>{const l=Math.hypot(...a);return a.map(x=>x/l)};
const mul=(A,B)=>A.map(r=>[0,1,2].map(j=>r[0]*B[0][j]+r[1]*B[1][j]+r[2]*B[2][j])),tr=A=>[0,1,2].map(i=>A.map(r=>r[i])),app=(A,p)=>A.map(r=>v(r,p));
function rot(ax,a){const[x,y,z]=un(ax),c=Math.cos(a),s=Math.sin(a),t=1-c;return[[t*x*x+c,t*x*y-s*z,t*x*z+s*y],[t*x*y+s*z,t*y*y+c,t*y*z-s*x],[t*x*z-s*y,t*y*z+s*x,t*z*z+c]]}
const basis=(z,up)=>{z=un(z);const x=un(cr(up,z)),y=cr(z,x);return tr([x,y,z])};
const ss=(a,b,x)=>{x=Math.min(1,Math.max(0,(x-a)/(b-a)));return x*x*(3-2*x)};
const POLE=un([-.27,.90,.34]);
const E0=basis([-.17,.03,.98],POLE);
const MOVE=[[-.55,.80,.34,.16],[.80,.55,.56,-.22],[-1,.05,.26,.05],[1,.0,1.0,-.10],[-.62,.75,.17,.10],[.75,-.70,.62,.20]];
const RANGE={plate:2,at:[-.44,-.36],dir:.05,half:.34};
const col=M=>[M[0][0],M[1][0],M[2][0],M[0][1],M[1][1],M[2][1],M[0][2],M[1][2],M[2][2]];
function planetUniforms(ma,time,o){
  o=o||{};ma=Math.min(1,Math.max(0,ma));const f=ma*(1.18-.18*ma),P=[],S=[],V=[],Rs=[];
  for(let i=0;i<6;i++){const F=mul(E0,FR.F[i]),c=tr(F)[2],m=MOVE[i],d=un(app(E0,[m[0],m[1],0])),ax=un(cr(c,d));
    const R=mul(rot(ax,m[2]*f),rot(c,m[3]*f));Rs.push(R);P.push(...col(tr(mul(R,F))));S.push(FR.SC[i],1,i%4,i>>2);V.push(...ax.map(x=>x*m[2]*1.0))}
  {const x=RANGE.at[0]/2,y=RANGE.at[1]/2,r=x*x+y*y,z=[2*x/(1+r),2*y/(1+r),(1-r)/(1+r)],B=mul(basis(z,[0,1,0]),rot([0,0,1],RANGE.dir));
   P.push(...col(tr(mul(Rs[RANGE.plate],mul(E0,B)))));S.push(RANGE.half,Math.pow(ss(.18,1,ma),.8),2,1)}
  const C=basis(cr([1,0,0],POLE),POLE),yaw=4.5+(o.cloudTurn===undefined?time*.0035+ma*.25:o.cloudTurn);
  const ez=un(cr([1,0,0],POLE)),ex=cr(POLE,ez),K=[ex,POLE,ez];
  return{uP:P,uPs:S,uVel:V,uClim:col(K),uCloudM:col(mul(rot([0,1,0],yaw),K)),uMa:ma,uTime:time,uMoonPos:o.moon||[1585,205,58,1]}}
const TEX={uLand:['land',0],uSlope:['slope',1],uHeight:['height',1],uCut:['cut',0],uHeat:['heat',1],uFlow:['flow',0],uClouds:['clouds',1,1],uSpace:['space',0],uMoon:['moon',0],uNoise:['noise',0,2]};
async function planetTextures(gl,base,unit0,half){let bytes=0;const out={};let u=unit0||0;
  await Promise.all(Object.entries(TEX).map(async([k,t])=>{const im=new Image();im.src=base+t[0]+'.webp';await im.decode();out[k]={im,t}}));
  for(const k in TEX){const t=out[k].t;let im=out[k].im;if(half&&/^u(Land|Cut|Space)$/.test(k))try{im=await createImageBitmap(im,{resizeWidth:im.naturalWidth>>1,resizeHeight:im.naturalHeight>>1,resizeQuality:'high',premultiplyAlpha:'none',colorSpaceConversion:'none'})}catch(e){}bytes+=(im.naturalWidth||im.width)*(im.naturalHeight||im.height)*(t[1]===1?1:4)*1.2;const x=gl.createTexture();gl.activeTexture(gl.TEXTURE0+u);gl.bindTexture(gl.TEXTURE_2D,x);
    gl.pixelStorei(gl.UNPACK_ALIGNMENT,1);gl.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL,false);gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL,false);
    if(t[1])gl.texImage2D(gl.TEXTURE_2D,0,gl.R8,gl.RED,gl.UNSIGNED_BYTE,im);else gl.texImage2D(gl.TEXTURE_2D,0,gl.RGBA,gl.RGBA,gl.UNSIGNED_BYTE,im);
    const mip=k==='uClouds'||k==='uCut'||k==='uHeight'||k==='uNoise'||k==='uMoon';if(mip)gl.generateMipmap(gl.TEXTURE_2D);
    gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_MIN_FILTER,mip?gl.LINEAR_MIPMAP_LINEAR:gl.LINEAR);gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_MAG_FILTER,gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_WRAP_S,t[2]?gl.REPEAT:gl.CLAMP_TO_EDGE);gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_WRAP_T,t[2]===2?gl.REPEAT:gl.CLAMP_TO_EDGE);
    out[k]={tex:x,unit:u++}}
  Object.defineProperty(out,'bytes',{value:bytes,configurable:true});return out}
function planetApply(gl,pr,tx,U,px){const L=n=>gl.getUniformLocation(pr,n);
  for(const k in tx){gl.activeTexture(gl.TEXTURE0+tx[k].unit);gl.bindTexture(gl.TEXTURE_2D,tx[k].tex);gl.uniform1i(L(k),tx[k].unit)}
  gl.uniformMatrix3fv(L('uP'),false,U.uP);gl.uniform4fv(L('uPs'),U.uPs);gl.uniform3fv(L('uVel'),U.uVel);gl.uniformMatrix3fv(L('uClim'),false,U.uClim);gl.uniformMatrix3fv(L('uCloudM'),false,U.uCloudM);
  gl.uniform1f(L('uMa'),U.uMa);gl.uniform1f(L('uTime'),U.uTime);gl.uniform1f(L('uPx'),px);gl.uniform4fv(L('uMoonPos'),U.uMoonPos)}
G.Planet={uniforms:planetUniforms,textures:planetTextures,apply:planetApply};
})(typeof window==='undefined'?globalThis:window);

window.LAND={"tints":{"day":{"section":[1.0,1.0,1.0],"cave":[1.0,1.0,1.0],"water":[1,1,1],"smoke":[1,1,1],"deep":[1.0,1.0,1.0]},"dawn":{"section":[0.818,0.741,0.805],"cave":[0.818,0.741,0.805],"water":[0.62,0.62,0.76],"smoke":[0.86,0.72,0.78],"deep":[0.9,0.858,0.893]},"sunset":{"section":[0.967,0.768,0.683],"cave":[0.967,0.768,0.683],"water":[0.8,0.62,0.6],"smoke":[1.0,0.7,0.54],"deep":[0.982,0.872,0.826]},"night":{"section":[0.247,0.333,0.468],"cave":[0.29,0.375,0.51],"water":[0.2,0.28,0.4],"smoke":[0.24,0.31,0.44],"deep":[0.586,0.633,0.707]}},"quakes":[[-126.4,1093.7,0.6,0.0],[328.7,1242.8,0.65,0.618],[348.9,1276.4,0.21,0.236],[390.8,1292.0,0.2,0.854],[255.5,1218.3,0.38,0.472],[190.9,1188.9,0.6,0.09],[106.3,1149.2,0.99,0.708],[-138.6,1088.6,0.26,0.326],[314.8,1232.2,0.9,0.944],[-161.4,1080.9,0.25,0.562],[357.4,1268.2,0.65,0.18],[324.3,1240.2,0.3,0.798],[483.1,1328.8,0.47,0.416],[-168.2,1083.1,0.39,0.034],[394.7,1293.0,0.2,0.652],[289.4,1232.9,0.21,0.27],[-164.0,1079.1,0.24,0.888],[224.6,1201.5,0.24,0.506],[-66.6,1109.8,0.63,0.124],[22.1,1129.8,0.5,0.742],[265.3,1220.7,0.67,0.36],[175.6,1181.5,0.24,0.978],[-68.7,1114.1,0.38,0.596],[-19.1,1117.5,0.58,0.214],[96.1,1157.5,0.6,0.832],[277.5,1222.5,0.28,0.45]],"parts":[{"name":"land_day","file":"land_day.webp","rect":[0,180,1920,660],"step":0},{"name":"land_dawn","file":"land_dawn.webp","rect":[0,180,1920,660],"step":0},{"name":"land_sunset","file":"land_sunset.webp","rect":[0,180,1920,660],"step":0},{"name":"land_night","file":"land_night.webp","rect":[0,180,1920,660],"step":0},{"name":"lava","file":"lava.webp","rect":[328,364,908,653],"step":0},{"name":"lava_data","file":"lava_data.webp","rect":[328,364,908,653],"step":0,"blend":"data"},{"name":"sea_cut","file":"sea_cut.webp","rect":[0,640,1060,800],"step":0},{"name":"sea_data","file":"sea_data.webp","rect":[0,440,700,660],"step":0,"blend":"data"},{"name":"section","file":"section.webp","rect":[0,360,1920,1080],"step":0},{"name":"magma","file":"magma.webp","rect":[247,392,953,1080],"step":0},{"name":"magma_data","file":"magma_data.webp","rect":[247,392,953,1080],"step":0,"blend":"data"},{"name":"plume","file":"plume.webp","rect":[560,0,1480,410],"step":0},{"name":"glow_lava","file":"glow_lava.webp","rect":[313,346,914,673],"step":0},{"name":"glow_magma","file":"glow_magma.webp","rect":[337,377,925,1080],"step":0},{"name":"fields_day","file":"fields_day.webp","rect":[950,528,1410,660],"step":2},{"name":"fields_dawn","file":"fields_dawn.webp","rect":[950,528,1410,660],"step":2},{"name":"fields_sunset","file":"fields_sunset.webp","rect":[950,528,1410,660],"step":2},{"name":"fields_night","file":"fields_night.webp","rect":[950,528,1410,660],"step":2},{"name":"land_close_day","file":"land_close_day.webp","rect":[950,528,1410,660],"step":2},{"name":"land_close_dawn","file":"land_close_dawn.webp","rect":[950,528,1410,660],"step":2},{"name":"land_close_sunset","file":"land_close_sunset.webp","rect":[950,528,1410,660],"step":2},{"name":"land_close_night","file":"land_close_night.webp","rect":[950,528,1410,660],"step":2},{"name":"city_a_day","file":"city_a_day.webp","rect":[952,536,1304,642],"step":2,"data":"city_a_data","born":[0.03,0.15]},{"name":"city_a_dawn","file":"city_a_dawn.webp","rect":[952,536,1304,642],"step":2,"data":"city_a_data"},{"name":"city_a_sunset","file":"city_a_sunset.webp","rect":[952,536,1304,642],"step":2,"data":"city_a_data"},{"name":"city_a_night","file":"city_a_night.webp","rect":[952,536,1304,642],"step":2,"data":"city_a_data"},{"name":"city_a_data","file":"city_a_data.webp","rect":[952,536,1304,642],"step":2,"blend":"data"},{"name":"city_b_day","file":"city_b_day.webp","rect":[950,540,1302,646],"step":2,"data":"city_b_data","born":[0.19,0.35]},{"name":"city_b_dawn","file":"city_b_dawn.webp","rect":[950,540,1302,646],"step":2,"data":"city_b_data"},{"name":"city_b_sunset","file":"city_b_sunset.webp","rect":[950,540,1302,646],"step":2,"data":"city_b_data"},{"name":"city_b_night","file":"city_b_night.webp","rect":[950,540,1302,646],"step":2,"data":"city_b_data"},{"name":"city_b_data","file":"city_b_data.webp","rect":[950,540,1302,646],"step":2,"blend":"data"},{"name":"city_c_day","file":"city_c_day.webp","rect":[950,538,1302,650],"step":2,"data":"city_c_data","born":[0.4,0.61]},{"name":"city_c_dawn","file":"city_c_dawn.webp","rect":[950,538,1302,650],"step":2,"data":"city_c_data"},{"name":"city_c_sunset","file":"city_c_sunset.webp","rect":[950,538,1302,650],"step":2,"data":"city_c_data"},{"name":"city_c_night","file":"city_c_night.webp","rect":[950,538,1302,650],"step":2,"data":"city_c_data"},{"name":"city_c_data","file":"city_c_data.webp","rect":[950,538,1302,650],"step":2,"blend":"data"},{"name":"city_d_day","file":"city_d_day.webp","rect":[950,528,1328,648],"step":2,"data":"city_d_data","born":[0.66,0.97]},{"name":"city_d_dawn","file":"city_d_dawn.webp","rect":[950,528,1328,648],"step":2,"data":"city_d_data"},{"name":"city_d_sunset","file":"city_d_sunset.webp","rect":[950,528,1328,648],"step":2,"data":"city_d_data"},{"name":"city_d_night","file":"city_d_night.webp","rect":[950,528,1328,648],"step":2,"data":"city_d_data"},{"name":"city_d_data","file":"city_d_data.webp","rect":[950,528,1328,648],"step":2,"blend":"data"},{"name":"city_lights_a","file":"city_lights_a.webp","rect":[952,536,1304,642],"step":2,"data":"city_a_data"},{"name":"city_lights_b","file":"city_lights_b.webp","rect":[950,540,1302,646],"step":2,"data":"city_b_data"},{"name":"city_lights_c","file":"city_lights_c.webp","rect":[950,538,1302,650],"step":2,"data":"city_c_data"},{"name":"city_lights_d","file":"city_lights_d.webp","rect":[950,528,1328,648],"step":2,"data":"city_d_data"},{"name":"roads_town","file":"roads_town.webp","rect":[950.0,528.0,1410.0,660.0],"step":2,"blend":"data","born":[0.45,0.62]},{"name":"roads_city","file":"roads_city.webp","rect":[950.0,528.0,1410.0,660.0],"step":2,"blend":"data","born":[0.7,0.95]},{"name":"city_ship_boat1_day","file":"city_ship_boat1_day.webp","rect":[214.0,611.0,229.83,625.17],"step":2,"data":"city_ship_boat1_data","born":0.2,"heading":1},{"name":"city_ship_boat1_dawn","file":"city_ship_boat1_dawn.webp","rect":[214.0,611.0,229.83,625.17],"step":2,"data":"city_ship_boat1_data"},{"name":"city_ship_boat1_sunset","file":"city_ship_boat1_sunset.webp","rect":[214.0,611.0,229.83,625.17],"step":2,"data":"city_ship_boat1_data"},{"name":"city_ship_boat1_night","file":"city_ship_boat1_night.webp","rect":[214.0,611.0,229.83,625.17],"step":2,"data":"city_ship_boat1_data"},{"name":"city_ship_boat1_data","file":"city_ship_boat1_data.webp","rect":[214.0,611.0,229.83,625.17],"step":2,"blend":"data"},{"name":"city_ship_boat2_day","file":"city_ship_boat2_day.webp","rect":[188.5,627.0,203.17,639.83],"step":2,"data":"city_ship_boat2_data","born":0.3,"heading":-1},{"name":"city_ship_boat2_dawn","file":"city_ship_boat2_dawn.webp","rect":[188.5,627.0,203.17,639.83],"step":2,"data":"city_ship_boat2_data"},{"name":"city_ship_boat2_sunset","file":"city_ship_boat2_sunset.webp","rect":[188.5,627.0,203.17,639.83],"step":2,"data":"city_ship_boat2_data"},{"name":"city_ship_boat2_night","file":"city_ship_boat2_night.webp","rect":[188.5,627.0,203.17,639.83],"step":2,"data":"city_ship_boat2_data"},{"name":"city_ship_boat2_data","file":"city_ship_boat2_data.webp","rect":[188.5,627.0,203.17,639.83],"step":2,"blend":"data"},{"name":"city_ship_tall_day","file":"city_ship_tall_day.webp","rect":[133.0,572.5,167.5,605.83],"step":2,"data":"city_ship_tall_data","born":0.44,"heading":1},{"name":"city_ship_tall_dawn","file":"city_ship_tall_dawn.webp","rect":[133.0,572.5,167.5,605.83],"step":2,"data":"city_ship_tall_data"},{"name":"city_ship_tall_sunset","file":"city_ship_tall_sunset.webp","rect":[133.0,572.5,167.5,605.83],"step":2,"data":"city_ship_tall_data"},{"name":"city_ship_tall_night","file":"city_ship_tall_night.webp","rect":[133.0,572.5,167.5,605.83],"step":2,"data":"city_ship_tall_data"},{"name":"city_ship_tall_data","file":"city_ship_tall_data.webp","rect":[133.0,572.5,167.5,605.83],"step":2,"blend":"data"},{"name":"city_ship_cog_day","file":"city_ship_cog_day.webp","rect":[77.0,534.0,107.0,562.67],"step":2,"data":"city_ship_cog_data","born":0.52,"heading":-1},{"name":"city_ship_cog_dawn","file":"city_ship_cog_dawn.webp","rect":[77.0,534.0,107.0,562.67],"step":2,"data":"city_ship_cog_data"},{"name":"city_ship_cog_sunset","file":"city_ship_cog_sunset.webp","rect":[77.0,534.0,107.0,562.67],"step":2,"data":"city_ship_cog_data"},{"name":"city_ship_cog_night","file":"city_ship_cog_night.webp","rect":[77.0,534.0,107.0,562.67],"step":2,"data":"city_ship_cog_data"},{"name":"city_ship_cog_data","file":"city_ship_cog_data.webp","rect":[77.0,534.0,107.0,562.67],"step":2,"blend":"data"},{"name":"city_ship_freighter_day","file":"city_ship_freighter_day.webp","rect":[64.5,554.0,127.5,616.83],"step":2,"data":"city_ship_freighter_data","born":0.76,"heading":1},{"name":"city_ship_freighter_dawn","file":"city_ship_freighter_dawn.webp","rect":[64.5,554.0,127.5,616.83],"step":2,"data":"city_ship_freighter_data"},{"name":"city_ship_freighter_sunset","file":"city_ship_freighter_sunset.webp","rect":[64.5,554.0,127.5,616.83],"step":2,"data":"city_ship_freighter_data"},{"name":"city_ship_freighter_night","file":"city_ship_freighter_night.webp","rect":[64.5,554.0,127.5,616.83],"step":2,"data":"city_ship_freighter_data"},{"name":"city_ship_freighter_data","file":"city_ship_freighter_data.webp","rect":[64.5,554.0,127.5,616.83],"step":2,"blend":"data"},{"name":"city_lights_ship_freighter","file":"city_lights_ship_freighter.webp","rect":[64.5,554.0,127.5,616.83],"step":2,"data":"city_ship_freighter_data"},{"name":"city_ship_ferry_day","file":"city_ship_ferry_day.webp","rect":[156.5,543.0,195.5,581.0],"step":2,"data":"city_ship_ferry_data","born":0.84,"heading":-1},{"name":"city_ship_ferry_dawn","file":"city_ship_ferry_dawn.webp","rect":[156.5,543.0,195.5,581.0],"step":2,"data":"city_ship_ferry_data"},{"name":"city_ship_ferry_sunset","file":"city_ship_ferry_sunset.webp","rect":[156.5,543.0,195.5,581.0],"step":2,"data":"city_ship_ferry_data"},{"name":"city_ship_ferry_night","file":"city_ship_ferry_night.webp","rect":[156.5,543.0,195.5,581.0],"step":2,"data":"city_ship_ferry_data"},{"name":"city_ship_ferry_data","file":"city_ship_ferry_data.webp","rect":[156.5,543.0,195.5,581.0],"step":2,"blend":"data"},{"name":"city_lights_ship_ferry","file":"city_lights_ship_ferry.webp","rect":[156.5,543.0,195.5,581.0],"step":2,"data":"city_ship_ferry_data"},{"name":"zoom_land","file":"zoom_land.webp","rect":[1000,440,1920,655],"step":2},{"name":"zoom_rock","file":"zoom_rock.webp","rect":[1000,580,1920,960],"step":2},{"name":"cave_day","file":"cave_day.webp","rect":[1088,584,1920,912],"step":5},{"name":"cave_data","file":"cave_data.webp","rect":[1088,584,1920,912],"step":5,"blend":"data"},{"name":"cave_daylight","file":"cave_daylight.webp","rect":[1267,644,1485,820],"step":5},{"name":"cave_lamp","file":"cave_lamp.webp","rect":[1361,730,1657,890],"step":5},{"name":"cave_crystals","file":"cave_crystals.webp","rect":[1247,715,1801,863],"step":5},{"name":"cave_falls","file":"cave_falls.webp","rect":[1300,640,1430,900],"step":5},{"name":"cave_falls_data","file":"cave_falls_data.webp","rect":[1300,640,1430,900],"step":5,"blend":"data"},{"name":"cave_flow","file":"cave_flow.webp","rect":[1096,0,1920,100],"step":5,"blend":"data"},{"name":"cave_explorer","file":"cave_explorer.webp","rect":[1488,818.1,1518,844.1],"step":5},{"name":"cave_lampglow","file":"cave_lampglow.webp","rect":[1485,811.3,1530,856.3],"step":5},{"name":"cave_mist","file":"cave_mist.webp","rect":[1391.3,816.8,1431.3,846.8],"step":5},{"name":"wide_sky_day","file":"wide_sky_day.webp","rect":[-700,-120,2620,660],"step":0,"show":["plates",0,0.25]},{"name":"wide_sky_dawn","file":"wide_sky_dawn.webp","rect":[-700,-120,2620,660],"step":0,"show":["plates",0,0.25]},{"name":"wide_sky_sunset","file":"wide_sky_sunset.webp","rect":[-700,-120,2620,660],"step":0,"show":["plates",0,0.25]},{"name":"wide_sky_night","file":"wide_sky_night.webp","rect":[-700,-120,2620,660],"step":0,"show":["plates",0,0.25]},{"name":"wide_sea_day","file":"wide_sea_day.webp","rect":[-700,452,40,660],"step":3,"show":["plates",0,0.25]},{"name":"wide_sea_dawn","file":"wide_sea_dawn.webp","rect":[-700,452,40,660],"step":3,"show":["plates",0,0.25]},{"name":"wide_sea_sunset","file":"wide_sea_sunset.webp","rect":[-700,452,40,660],"step":3,"show":["plates",0,0.25]},{"name":"wide_sea_night","file":"wide_sea_night.webp","rect":[-700,452,40,660],"step":3,"show":["plates",0,0.25]},{"name":"wide_land_day","file":"wide_land_day.webp","rect":[1880,180,2620,660],"step":3,"show":["plates",0,0.25]},{"name":"wide_land_dawn","file":"wide_land_dawn.webp","rect":[1880,180,2620,660],"step":3,"show":["plates",0,0.25]},{"name":"wide_land_sunset","file":"wide_land_sunset.webp","rect":[1880,180,2620,660],"step":3,"show":["plates",0,0.25]},{"name":"wide_land_night","file":"wide_land_night.webp","rect":[1880,180,2620,660],"step":3,"show":["plates",0,0.25]},{"name":"plates_deep_left_day","file":"plates_deep_left_day.webp","rect":[-700,1090,962,1748],"step":3},{"name":"plates_deep_right_day","file":"plates_deep_right_day.webp","rect":[960,1240,2620,1748],"step":3},{"name":"plates_sea","file":"plates_sea.webp","rect":[-700,640,40,1032],"step":3,"show":["plates",0,0.5]},{"name":"plates_slab","file":"plates_slab.webp","rect":[-700,900,1100,1748],"step":3,"path":[[-766.5,1052.6],[-715.1,1051.6],[-665.3,1052.6],[-617.6,1056.3],[-572.6,1063.4],[-528.6,1074.4],[-484.6,1089.7],[-433.3,1110.0],[-376.5,1130.2],[-320.9,1147.5],[-266.4,1163.2],[-211.8,1178.0],[-157.3,1192.0],[-103.9,1205.3],[-52.4,1218.6],[-2.6,1232.7],[47.1,1248.4],[96.8,1265.5],[146.8,1283.8],[196.2,1302.9],[244.4,1322.7],[291.3,1343.7],[336.6,1366.1],[380.8,1390.3],[423.7,1416.4],[465.2,1444.3],[505.5,1474.1],[544.8,1505.9],[582.9,1539.5],[619.9,1574.6],[655.9,1611.3],[690.9,1649.3],[725.0,1688.6],[758.1,1729.0],[790.3,1770.4],[821.8,1812.7],[852.6,1855.8],[882.7,1899.7],[912.3,1944.2],[941.4,1989.3],[949.3,2001.7]],"thick":214.0,"travel":260,"tile":1024},{"name":"plates_front_left_day","file":"plates_front_left_day.webp","rect":[-440,768,962,1748],"step":3},{"name":"plates_front_right_day","file":"plates_front_right_day.webp","rect":[960,576,2620,1660],"step":3},{"name":"plates_flow","file":"plates_flow.webp","rect":[-700,1040,2620,1748],"step":3,"blend":"data"},{"name":"plates_melt_map","file":"plates_melt_map.webp","rect":[470,1060,850,1560],"step":3,"blend":"data"},{"name":"plates_water_map","file":"plates_water_map.webp","rect":[60,1120,800,1580],"step":3,"blend":"data"},{"name":"plates_feeder","file":"plates_feeder.webp","rect":[560,1080,724,1150],"step":3,"show":["plates",0.5,1]},{"name":"plates_glow","file":"plates_glow.webp","rect":[320,1080,980,1580],"step":3,"show":["plates",0.5,1]},{"name":"plates_uplift","file":"plates_uplift.webp","rect":[1180,140,2620,1748],"step":3,"blend":"data"},{"name":"plates_quake","file":"plates_quake.webp","rect":[0,0,128,128],"step":3},{"name":"bolt_1","file":"bolt_1.webp","rect":[112.0,62.0,462.0,592.0],"step":4,"blend":"data","start":[236,108],"hit":[166,546]},{"name":"bolt_2","file":"bolt_2.webp","rect":[938.0,284.0,1142.67,566.0],"step":4,"blend":"data","start":[1046,330],"hit":[986,512]},{"name":"bolt_3","file":"bolt_3.webp","rect":[1107.0,280.0,1337.0,530.67],"step":4,"blend":"data","start":[1184,326],"hit":[1254,474]},{"name":"bolt_4","file":"bolt_4.webp","rect":[1309.0,168.0,1515.67,482.0],"step":4,"blend":"data","start":[1452,214],"hit":[1404,436]},{"name":"bolt_5","file":"bolt_5.webp","rect":[815.0,28.0,1233.67,442.0],"step":4,"blend":"data","start":[1188,92],"hit":[884,378]},{"name":"bolt_6","file":"bolt_6.webp","rect":[1530.0,168.0,1744.67,466.67],"step":4,"blend":"data","start":[1668,214],"hit":[1630,402]},{"name":"ground_data","file":"ground_data.webp","rect":[0.0,180.0,1920.0,660.0],"step":4,"blend":"data"},{"name":"mist","file":"mist.webp","rect":[520.0,185.0,1920.0,655.0],"step":4,"blend":"data"},{"name":"rain","file":"rain.webp","rect":[560.0,140.0,2060.0,652.0],"step":4,"blend":"data"},{"name":"rainbow","file":"rainbow.webp","rect":[-710.0,40.0,450.0,610.0],"step":4,"blend":"data","alt_rect":[920,30,2080,600]},{"name":"rays","file":"rays.webp","rect":[0.0,120.0,1920.0,660.0],"step":4,"blend":"data"},{"name":"storm_far_0_veil","file":"storm_far_0_veil.webp","rect":[-60,-20,2040,500],"step":4,"show":["cloud",0.48,0.86],"haze":0.1,"shade":0.55,"drift":0.2,"grow_row":9},{"name":"cloudsun_far_0_veil","file":"cloudsun_far_0_veil.webp","rect":[-60,-20,2040,500],"step":4,"blend":"data"},{"name":"storm_far_1_horizon","file":"storm_far_1_horizon.webp","rect":[-60.0,418.95,611.11,455.07],"step":4,"show":["cloud",0.02,0.1],"haze":0.52,"shade":0.45,"drift":1.2,"grow_row":0},{"name":"cloudsun_far_1_horizon","file":"cloudsun_far_1_horizon.webp","rect":[-60.0,418.95,611.11,455.07],"step":4,"blend":"data"},{"name":"storm_far_2_sea","file":"storm_far_2_sea.webp","rect":[7.4,268.3,422.6,359.8],"step":4,"show":["cloud",0.03,0.12],"haze":0.18,"shade":0.52,"drift":2.2,"grow_row":1},{"name":"cloudsun_far_2_sea","file":"cloudsun_far_2_sea.webp","rect":[7.4,268.3,422.6,359.8],"step":4,"blend":"data"},{"name":"storm_far_3_valley","file":"storm_far_3_valley.webp","rect":[772.0,218.0,1116.0,336.0],"step":4,"show":["cloud",0.05,0.16],"haze":0.14,"shade":0.6,"drift":2.4,"grow_row":2},{"name":"cloudsun_far_3_valley","file":"cloudsun_far_3_valley.webp","rect":[772.0,218.0,1116.0,336.0],"step":4,"blend":"data"},{"name":"storm_far_4_small","file":"storm_far_4_small.webp","rect":[1088.0,275.45,1294.0,330.0],"step":4,"show":["cloud",0.14,0.3],"haze":0.12,"shade":0.45,"drift":2.2,"grow_row":3},{"name":"cloudsun_far_4_small","file":"cloudsun_far_4_small.webp","rect":[1088.0,275.45,1294.0,330.0],"step":4,"blend":"data"},{"name":"storm_far_5_volcano","file":"storm_far_5_volcano.webp","rect":[272.6,131.7,681.4,276.2],"step":4,"show":["cloud",0.2,0.37],"haze":0.1,"shade":0.6,"drift":2.0,"grow_row":4},{"name":"cloudsun_far_5_volcano","file":"cloudsun_far_5_volcano.webp","rect":[272.6,131.7,681.4,276.2],"step":4,"blend":"data"},{"name":"storm_far_6_thunder","file":"storm_far_6_thunder.webp","rect":[880.0,2.0,2060.0,362.0],"step":4,"show":["cloud",0.32,0.72],"haze":0.1,"shade":0.2,"drift":0.7,"grow_row":5},{"name":"cloudsun_far_6_thunder","file":"cloudsun_far_6_thunder.webp","rect":[880.0,2.0,2060.0,362.0],"step":4,"blend":"data"},{"name":"storm_far_7_shelf","file":"storm_far_7_shelf.webp","rect":[560.0,226.0,1780.0,368.14],"step":4,"show":["cloud",0.55,0.8],"haze":0.06,"shade":0.8,"drift":1.6,"grow_row":6},{"name":"cloudsun_far_7_shelf","file":"cloudsun_far_7_shelf.webp","rect":[560.0,226.0,1780.0,368.14],"step":4,"blend":"data"},{"name":"storm_grow","file":"storm_grow.webp","rect":[0,0,160,480],"step":4,"blend":"data"},{"name":"storm_near_1_mountain","file":"storm_near_1_mountain.webp","rect":[1300.0,10.0,2160.0,248.0],"step":4,"show":["cloud",0.62,0.88],"haze":0.0,"shade":0.74,"drift":2.6,"grow_row":7},{"name":"cloudsun_near_1_mountain","file":"cloudsun_near_1_mountain.webp","rect":[1300.0,10.0,2160.0,248.0],"step":4,"blend":"data"},{"name":"storm_near_2_sea","file":"storm_near_2_sea.webp","rect":[-260.0,-90.0,1150.0,146.0],"step":4,"show":["cloud",0.74,1.0],"haze":0.0,"shade":0.74,"drift":3.4,"grow_row":8},{"name":"cloudsun_near_2_sea","file":"cloudsun_near_2_sea.webp","rect":[-260.0,-90.0,1150.0,146.0],"step":4,"blend":"data"},{"name":"zoom_rock_w","file":"zoom_rock_w.webp","rect":[840,580,1030,960],"step":2}],"base":"w/"};
