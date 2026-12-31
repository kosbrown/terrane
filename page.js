{
const $=(s,e=document)=>e.querySelector(s),$$=(s,e=document)=>[...e.querySelectorAll(s)];
const calm=matchMedia('(prefers-reduced-motion:reduce)').matches;
const clamp=(x,a=0,b=1)=>Math.min(b,Math.max(a,x));

/* ---------- wires between cards ---------- */
const NS='http://www.w3.org/2000/svg';
function path(svg,d,c){const p=document.createElementNS(NS,'path');p.setAttribute('d',d);if(c)p.setAttribute('class',c);svg.append(p);return p}
const g=$('#g'),gw=$('.wires',g),nodes=$$('.node',g);let pulses=[];
function heroWires(){
  gw.replaceChildren();pulses=[];
  const at=n=>[n.offsetLeft+(n._x||0),n.offsetTop+(n._y||0)+36];
  for(let i=0;i<nodes.length-1;i++){
    const a=at(nodes[i]),b=at(nodes[i+1]),x=a[0]+nodes[i].offsetWidth,k=Math.max(22,Math.abs(b[0]-x)/2);
    const d=`M${x} ${a[1]}C${x+k} ${a[1]} ${b[0]-k} ${b[1]} ${b[0]} ${b[1]}`;
    path(gw,d,nodes[i].classList.contains('no')||nodes[i+1].classList.contains('no')?'off':'');pulses.push(path(gw,d,'p'));
  }
}
function pulse(from){
  if(calm)return;
  pulses.slice(from).forEach((p,i)=>{const l=p.getTotalLength();p.style.strokeDasharray=`${l*.5} ${l*1.6}`;
    p.animate([{strokeDashoffset:l*.5,opacity:1},{strokeDashoffset:-l,opacity:1}],{duration:380,delay:i*170,easing:'linear'})});
}
/* cards can be moved by their title */
nodes.forEach(n=>{const h=$('header',n);let s=null;h.style.cursor='move';
  h.addEventListener('pointerdown',e=>{if(e.target.closest('button')||e.pointerType==='touch')return;s=[e.clientX-(n._x||0),e.clientY-(n._y||0)];h.setPointerCapture(e.pointerId)});
  h.addEventListener('pointermove',e=>{if(!s)return;n._x=clamp(e.clientX-s[0],-60,60);n._y=clamp(e.clientY-s[1],-30,30);n.style.transform=`translate(${n._x}px,${n._y}px)`;heroWires()});
  const up=()=>s=null;h.addEventListener('pointerup',up);h.addEventListener('pointercancel',up)});

/* ---------- small terrain engine ---------- */
const N=innerWidth<800?190:252,M=N*N,S={seed:11,scale:2.8,volc:false,vh:.78,ero:true,rain:.6,sea:true,level:.15,col:0};
const rng=s=>()=>{s|=0;s=s+0x6D2B79F5|0;let t=Math.imul(s^s>>>15,1|s);t=t+Math.imul(t^t>>>7,61|t)^t;return((t^t>>>14)>>>0)/4294967296};
const hash=(x,y,s)=>{let h=Math.imul(x,374761393)+Math.imul(y,668265263)+Math.imul(s,2147483647)|0;h=Math.imul(h^h>>>13,1274126177);return((h^h>>>16)>>>0)/4294967296};
const vn=(x,y,s)=>{const i=Math.floor(x),j=Math.floor(y),u=x-i,v=y-j,a=u*u*u*(u*(u*6-15)+10),b=v*v*v*(v*(v*6-15)+10);
  return(hash(i,j,s)*(1-a)+hash(i+1,j,s)*a)*(1-b)+(hash(i,j+1,s)*(1-a)+hash(i+1,j+1,s)*a)*b};
const VX=.6,VY=.43;
function ground(){
  const h=new Float32Array(M);
  for(let y=0;y<N;y++)for(let x=0;x<N;x++){
    const u=x/(N-1),v=y/(N-1);let f=0,r=0,a=.5,p=S.scale,w=1;
    const wx=(vn(u*3,v*3,S.seed+50)-.5)*.35,wy=(vn(u*3,v*3,S.seed+51)-.5)*.35;
    for(let o=0;o<6;o++){const q=vn((u+wx)*p+o*17,(v+wy)*p+o*9,S.seed+o);f+=q*a;const t=1-Math.abs(q*2-1);r+=t*t*a*w;w=clamp(t*1.4);a*=.5;p*=2.03}
    const d=Math.hypot(u-.5,v-.5)*2+(vn(u*4,v*4,S.seed+70)-.5)*.42,isl=clamp((1.0-d)/.62);
    const m=isl*isl*(3-2*isl);let z=m*(.12+.35*f+.62*r*r*clamp(isl*1.2));
    if(S.volc){const q=Math.hypot(u-VX,v-VY),R=.34*(.55+S.vh*.6),t=clamp(1-q/R),rib=1+(vn(Math.atan2(v-VY,u-VX)*6+20,q*3,S.seed+90)-.5)*.25*clamp(q*9);
      let c=S.vh*Math.pow(t,1.55)*rib;const rim=.042;if(q<rim)c=S.vh*Math.pow(1-rim/R,1.55)-(1-(q/rim)**2)*.12*S.vh-.01;
      const k=.05,e=clamp(.5+.5*(c-z)/k);z=q<rim?c:z*(1-e)+c*e+k*e*(1-e)}
    h[y*N+x]=z}
  return h}
function erode(h,amount){
  const R=rng(S.seed*7+3),n=amount*52000|0,W=N-2;
  for(let i=0;i<n;i++){
    let x=1+R()*(W-1),y=1+R()*(W-1),dx=0,dy=0,sp=1,wt=1,sd=0;
    for(let s=0;s<44;s++){
      const ix=x|0,iy=y|0,u=x-ix,v=y-iy,k=iy*N+ix,a=h[k],b=h[k+1],c=h[k+N],d=h[k+N+1];
      const gx=(b-a)*(1-v)+(d-c)*v,gy=(c-a)*(1-u)+(d-b)*u,z=a*(1-u)*(1-v)+b*u*(1-v)+c*(1-u)*v+d*u*v;
      dx=dx*.25-gx*.75;dy=dy*.25-gy*.75;const l=Math.hypot(dx,dy);if(l<1e-7)break;dx/=l;dy/=l;
      x+=dx;y+=dy;if(x<1||y<1||x>=W||y>=W)break;
      const jx=x|0,jy=y|0,p=x-jx,q=y-jy,j=jy*N+jx,z2=h[j]*(1-p)*(1-q)+h[j+1]*p*(1-q)+h[j+N]*(1-p)*q+h[j+N+1]*p*q,dz=z2-z;
      const cap=Math.max(-dz*N*.02,.008)*sp*wt*.11;
      if(sd>cap||dz>0){const t=dz>0?Math.min(dz,sd):(sd-cap)*.3;sd-=t;h[k]+=t*(1-u)*(1-v);h[k+1]+=t*u*(1-v);h[k+N]+=t*(1-u)*v;h[k+N+1]+=t*u*v}
      else{const t=Math.min((cap-sd)*.3,-dz);sd+=t;h[k]-=t*(1-u)*(1-v)*.75;h[k+1]-=t*u*(1-v)*.75;h[k+N]-=t*(1-u)*v*.75;h[k+N+1]-=t*u*v*.75;
        const e=t*.0625;h[k-1]-=e;h[k-N]-=e;h[k+2]-=e;h[k+2*N>M-1?k:k+2*N]-=e}
      sp=Math.min(3,Math.sqrt(Math.max(0,sp*sp-dz*28)));wt*=.975}}
  /* one light blur takes away single-pixel noise */
  const o=h.slice();for(let y=1;y<N-1;y++)for(let x=1;x<N-1;x++){const k=y*N+x;h[k]=o[k]*.6+(o[k-1]+o[k+1]+o[k-N]+o[k+N])*.1}}
const HZ=.42,LX=-.62,LY=.55,LZ=-.56;
function bake(h){ /* height, normal x, normal z, shadow */
  const lev=S.sea?S.level:-1,out=new Float32Array(M*4),top=k=>Math.max(h[k],lev);
  for(let y=0;y<N;y++)for(let x=0;x<N;x++){
    const k=y*N+x,xa=x?k-1:k,xb=x<N-1?k+1:k,ya=y?k-N:k,yb=y<N-1?k+N:k,sx=(h[xa]-h[xb])*HZ*N/2,sy=(h[ya]-h[yb])*HZ*N/2;
    let sh=1,z=top(k)*HZ,px=x,py=y,st=1/Math.hypot(LX,LZ);
    for(let i=1;i<46;i++){px+=LX*st;py+=LZ*st;if(px<0||py<0||px>N-1||py>N-1)break;z+=LY*st/N;const d=top((py|0)*N+(px|0))*HZ-z;if(d>0)sh=Math.min(sh,1-clamp(d*60))}
    out.set([h[k],sx,sy,sh],k*4)}
  return out}

/* ---------- WebGL ---------- */
const cv=$('#gl'),gl=cv.getContext('webgl',{antialias:true,alpha:true,premultipliedAlpha:true});
let view=null;
if(gl&&gl.getExtension('OES_standard_derivatives')!==undefined){
  const vs=`attribute vec2 uv;attribute float sk;attribute vec4 a,b;uniform float t,sea,asp,yaw,hz,oy,ox,zo,pit;varying vec4 d;varying vec3 w;varying float s;
  void main(){d=mix(a,b,t);s=sk;float y=max(d.x,sea)*hz;if(sk>.5)y=-.10;w=vec3(uv.x-.5,y,uv.y-.5);
  float c=cos(yaw),n=sin(yaw);vec3 p=vec3(w.x*c-w.z*n,w.y,w.x*n+w.z*c);float cp=cos(pit),sp=sin(pit);
  float yy=p.y*cp-p.z*sp,zz=p.y*sp+p.z*cp;float dist=2.6-zz;gl_Position=vec4(p.x*zo*2.6/asp+ox*dist,yy*zo*2.6+oy*dist,(dist-2.)*1.2-.2*dist+ .0,dist);}`;
  const fs=`precision highp float;varying vec4 d;varying vec3 w;varying float s;uniform float sea,col,tm,vol;
  float hs(vec2 p){return fract(sin(dot(p,vec2(127.1,311.7)))*43758.5);}
  float n2(vec2 p){vec2 i=floor(p),f=fract(p);f=f*f*(3.-2.*f);return mix(mix(hs(i),hs(i+vec2(1,0)),f.x),mix(hs(i+vec2(0,1)),hs(i+vec2(1,1)),f.x),f.y);}
  void main(){float h=d.x,dp=sea-h;vec2 p=w.xz;vec3 n=normalize(vec3(d.y,1.,d.z)),L=normalize(vec3(-.62,.55,-.56));float g=n2(p*90.),st=1.-n.y;vec3 c;
  float hh=h+(g-.5)*.05-max(sea,0.)*.5;
  float g3=n2(p*260.);n=normalize(n+vec3(n2(p*70.)-.5,0.,n2(p*70.+31.)-.5)*(.16+st*.9)+vec3(g3-.5,0.,n2(p*260.+17.)-.5)*(.10+st*.55));vec3 land=mix(vec3(.69,.59,.43),vec3(.17,.31,.11),smoothstep(.015,.05,h-max(sea,0.)));land=mix(land,vec3(.29,.38,.14),smoothstep(.16,.3,hh));land=mix(land,vec3(.43,.38,.33),smoothstep(.28,.40,hh));
  land=mix(land,vec3(.47,.45,.43)*(.8+.4*n2(p*vec2(120.,160.))),smoothstep(.13,.30,st+g*.06));land=mix(land,vec3(.95,.96,.97),smoothstep(.50,.60,hh)*(1.-smoothstep(.42,.6,st)));
  vec3 wat=mix(vec3(.12,.47,.58),vec3(.03,.15,.32),smoothstep(0.,.13,dp));float glow=0.;
  if(vol>0.){vec2 q=p-vec2(.1,-.07);float r=length(q),an=atan(q.y,q.x);float lv=smoothstep(.034,.026,r);float f=smoothstep(.72,.95,n2(vec2(an*3.2+7.,r*5.)))*smoothstep(.04,.06,r)*(1.-smoothstep(.10,.13+vol*.09,r));
    lv=max(lv,f);vec3 hot=mix(vec3(.12,.07,.06),vec3(1.,.42,.08),smoothstep(.25,.7,n2(p*130.+tm*.12)+.35*(1.-r*5.)));if(dp<0.){land=mix(land,hot,lv);glow=lv*.75;}}
  if(col>.5&&col<1.5){land=mix(vec3(.90,.80,.58),vec3(.66,.46,.26),smoothstep(.12,.62,h));wat=vec3(.84,.80,.66);glow*=.0;}
  if(col>1.5){land=vec3(.17)+g*.05+smoothstep(.35,.7,h)*.16;wat=vec3(.87)-g*.05;glow=0.;}
  float sh=mix(.45,1.,d.w),li;
  if(dp>0.){li=.72+.28*sh;c=wat;if(col<.5){float r=sin(dp*330.-tm*1.6+g*3.);c+=vec3(.75)*smoothstep(.55,1.,r)*(1.-smoothstep(.0,.032,dp))*.8;c+=.035*(n2(p*vec2(60.,130.)+tm*.35)-.5)*2.;}
    if(col>.5&&col<1.5)c=mix(c,vec3(.45,.33,.2),smoothstep(.6,1.,sin(dp*260.))*(1.-smoothstep(0.,.05,dp))*.5);}
  else{li=.52*(.55+.45*n.y)+1.05*max(dot(n,L),0.)*sh;c=land;if(col<.5&&sea>0.)c=mix(vec3(.93),c,smoothstep(0.,.006,-dp));if(col>.5&&col<1.5)c=mix(vec3(.3,.2,.12),c,smoothstep(0.,.007,-dp));}
  if(s>.001){float y=w.y;c=(dp>0.&&y>h*.42)?wat*.75:mix(vec3(.23,.18,.15),vec3(.36,.29,.23),smoothstep(.4,.6,n2(vec2(p.x+p.y,y*8.)*9.)));li=.85;glow=0.;}
  c=c*li+glow*vec3(1.,.38,.08)*.6;gl_FragColor=vec4(pow(c,vec3(.92)),1.);}`;
  const mk=(t,s)=>{const o=gl.createShader(t);gl.shaderSource(o,s);gl.compileShader(o);if(!gl.getShaderParameter(o,gl.COMPILE_STATUS))console.error(gl.getShaderInfoLog(o));return o};
  const pr=gl.createProgram();gl.attachShader(pr,mk(gl.VERTEX_SHADER,vs));gl.attachShader(pr,mk(gl.FRAGMENT_SHADER,fs));gl.linkProgram(pr);gl.useProgram(pr);
  /* grid + a skirt around the edge */
  const ring=[];for(let i=0;i<N;i++)ring.push(i);for(let i=1;i<N;i++)ring.push(i*N+N-1);for(let i=N-2;i>=0;i--)ring.push((N-1)*N+i);for(let i=N-2;i>0;i--)ring.push(i*N);
  const Q=ring.length,V=M+Q*2,uv=new Float32Array(V*2),sk=new Float32Array(V),idx=[];
  const put=(v,k,s)=>{uv[v*2]=(k%N)/(N-1);uv[v*2+1]=(k/N|0)/(N-1);sk[v]=s};
  for(let k=0;k<M;k++)put(k,k,0);ring.forEach((k,i)=>{put(M+i,k,.01);put(M+Q+i,k,1)});
  for(let y=0;y<N-1;y++)for(let x=0;x<N-1;x++){const k=y*N+x;idx.push(k,k+N,k+1,k+1,k+N,k+N+1)}
  for(let i=0;i<Q;i++){const a=M+i,b=M+(i+1)%Q;idx.push(a,a+Q,b,b,a+Q,b+Q)}
  const buf=(n,z,d)=>{const b=gl.createBuffer(),l=gl.getAttribLocation(pr,n);gl.bindBuffer(gl.ARRAY_BUFFER,b);gl.bufferData(gl.ARRAY_BUFFER,d,gl.DYNAMIC_DRAW);gl.enableVertexAttribArray(l);gl.vertexAttribPointer(l,z,gl.FLOAT,false,0,0);return b};
  buf('uv',2,uv);buf('sk',1,sk);const ba=buf('a',4,new Float32Array(V*4)),bb=buf('b',4,new Float32Array(V*4));
  gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER,gl.createBuffer());gl.bufferData(gl.ELEMENT_ARRAY_BUFFER,new Uint16Array(idx),gl.STATIC_DRAW);
  gl.enable(gl.DEPTH_TEST);const U={};for(const n of['t','sea','asp','yaw','hz','oy','ox','zo','pit','col','tm','vol'])U[n]=gl.getUniformLocation(pr,n);
  const full=d=>{const o=new Float32Array(V*4);o.set(d);ring.forEach((k,i)=>{const q=d.subarray(k*4,k*4+4);o.set(q,(M+i)*4);o.set(q,(M+Q+i)*4)});return o};
  let cur=null,from=null,t0=0,lev=.02,lev0=.02,yaw=.55,turn=!calm,seen=true,run=false;
  view={show(d){d=full(d);const now=performance.now();
      if(!cur){const z=d.slice();for(let i=0;i<z.length;i+=4){z[i]*=.05;z[i+1]*=.05;z[i+2]*=.05}from=calm?d:z}
      else{const k=ease((now-t0)/900);if(k<1){const m=new Float32Array(d.length);for(let i=0;i<m.length;i++)m[i]=from[i]+(cur[i]-from[i])*k;from=m}else from=cur}
      cur=d;t0=calm?now-1e4:now;lev0=lev;gl.bindBuffer(gl.ARRAY_BUFFER,ba);gl.bufferData(gl.ARRAY_BUFFER,from,gl.DYNAMIC_DRAW);gl.bindBuffer(gl.ARRAY_BUFFER,bb);gl.bufferData(gl.ARRAY_BUFFER,cur,gl.DYNAMIC_DRAW);kick()},kick};
  const ease=x=>{x=clamp(x);return 1-(1-x)**3};
  function draw(now){
    const w=cv.clientWidth,h=cv.clientHeight,r=Math.min(devicePixelRatio||1,2),W=w*r|0,H=h*r|0;if(cv.width!==W||cv.height!==H){cv.width=W;cv.height=H}
    const k=ease((now-t0)/900);lev=lev0+((S.sea?S.level:-.02)-lev0)*k;const narrow=w<900;
    gl.viewport(0,0,W,H);gl.clearColor(0,0,0,0);gl.clear(gl.COLOR_BUFFER_BIT|gl.DEPTH_BUFFER_BIT);
    gl.uniform1f(U.t,k);gl.uniform1f(U.sea,lev);gl.uniform1f(U.asp,w/h);gl.uniform1f(U.yaw,yaw);gl.uniform1f(U.hz,HZ);gl.uniform1f(U.pit,.6);
    gl.uniform1f(U.zo,narrow?Math.min(.74,w/h*1.22):Math.min(1.12,w/h*.68));gl.uniform1f(U.oy,narrow?.04:.13);gl.uniform1f(U.ox,narrow?0:.24*Math.min(1,w/h/1.6));gl.uniform1f(U.col,S.col);gl.uniform1f(U.tm,calm?0:now/1000);gl.uniform1f(U.vol,S.volc?S.vh:0);
    gl.drawElements(gl.TRIANGLES,idx.length,gl.UNSIGNED_SHORT,0)}
  let last=0;function loop(now){run=false;if(!seen)return;if(turn)yaw+=Math.min(50,now-last)*.00006;last=now;draw(now);if(!calm||now-t0<950)kick()}
  function kick(){if(!run&&seen){run=true;requestAnimationFrame(loop)}}
  const io=new IntersectionObserver(e=>{seen=e[0].isIntersecting;kick()});io.observe(cv);const ro=new ResizeObserver(()=>{kick()});ro.observe(cv);
  let px=null;cv.addEventListener('pointerdown',e=>{px=e.clientX;turn=false;cv.setPointerCapture(e.pointerId);cv.style.cursor='grabbing'});
  cv.addEventListener('pointermove',e=>{if(px===null)return;yaw-=(e.clientX-px)*.006;px=e.clientX;kick()});
  const up=()=>{px=null;cv.style.cursor=''};cv.addEventListener('pointerup',up);cv.addEventListener('pointercancel',up);
}else{cv.style.background='url(img/m2.webp) center/cover'}
let gr=null,er=null;
function calc(from){if(!view)return;if(from<2||!gr){gr=ground()}if(from<3||!er){er=gr.slice();if(S.ero)erode(er,S.rain)}view.show(bake(er))}
let wait=0;const later=f=>{wait=Math.min(wait||9,f);clearTimeout(later.t);later.t=setTimeout(()=>{const f=wait;wait=0;calc(f)},40)};
const slide=(id,key,f)=>$(id).addEventListener('input',e=>{S[key]=+e.target.value;later(f);if(!slide[id]||Date.now()-slide[id]>500){slide[id]=Date.now();pulse(f)}});
slide('#n0','scale',0);slide('#n1','vh',1);slide('#n2','rain',2);slide('#n3','level',3);
const flip=(n,on)=>{const b=$('.sw',n);b.setAttribute('aria-checked',on);n.classList.toggle('no',!on);S[n.dataset.n]=on;heroWires()};
nodes.forEach((n,i)=>{const b=$('.sw',n);if(b)b.onclick=()=>{flip(n,b.getAttribute('aria-checked')!=='true');pulse(Math.max(0,i-1));later(i)};
  const r=$('input',n);if(r&&b)r.addEventListener('input',()=>{if(b.getAttribute('aria-checked')!=='true')flip(n,true)})});
$('#seed').onclick=()=>{S.seed=1+Math.random()*9999|0;pulse(0);later(0)};
$$('.pick button').forEach(b=>b.onclick=()=>{$$('.pick button').forEach(o=>o.setAttribute('aria-pressed',o===b));S.col=+b.dataset.c;$('#cl').textContent=b.getAttribute('aria-label');pulse(3);view?.kick()});
calc(0);

/* ---------- map styles ---------- */
$$('#st button').forEach((b,i)=>b.onclick=()=>{const im=$$('#s3 img');if(im[i].classList.contains('on'))return;
  im.forEach(o=>{o.classList.toggle('was',o.classList.contains('on'));o.classList.remove('on')});void im[i].offsetWidth;im[i].classList.remove('was');im[i].classList.add('on');$$('#st button').forEach(o=>o.setAttribute('aria-pressed',o===b))});

/* ---------- rewind ---------- */
const R=[[30,'a5','The app with a volcano, version 1.1.6','This is Terrane now. It has a big 3D view, a node list and a panel for the settings.'],
[25,'a4','Rain, wind and seasons','A climate model came in, and a live link to Blender. One day later, version 1.0.0 was ready.'],
[20,'a3','The first real mountain','The first real terrain nodes worked: erosion, rivers and snow.'],
[19,'a2','The first window','The window opened for the first time. The nodes were only test blocks, and the ground was soft and gray.'],
[17,'','It started with nothing','The first save in the project history had no app, no node and no ground. The plan followed on the next day.']];
const rs=$('#rs'),rf=R.map(r=>{let e;if(r[1]){e=new Image;e.src=`img/${r[1]}.webp`;e.alt=r[2]}else{e=document.createElement('div');e.className='empty';e.innerHTML='<span>Initial commit</span>'}rs.append(e);return e}),st=$('#start');let ri=-1;
function rewind(){const b=st.getBoundingClientRect(),q=clamp(-b.top/(b.height-innerHeight)),f=clamp(q*1.08)*(R.length-1),i=Math.round(f);
  rf.forEach((e,j)=>{const k=clamp((f-(j-1))*2-.5);e.style.clipPath=j?`inset(0 0 0 ${(1-k)*100}%)`:'none'});
  $('#rb').style.transform=`scaleX(${f/(R.length-1)})`;
  const a=Math.floor(f),u=clamp((f-a)*2-.5);$('#rd').textContent=Math.round(R[a][0]+((R[a+1]||R[a])[0]-R[a][0])*u);
  if(i!==ri){ri=i;const t=$('#rt');t.textContent=R[i][3];const h=document.createElement('b');h.textContent=R[i][2];t.prepend(h)}}

/* ---------- versions ---------- */
const V=[['1.0.0','26 December 2026','The first release',['103 nodes in 21 packs, with 13 templates','3D view, globe view and three map styles','Climate, GPU calculation and a live link to Blender','Lessons inside the app'],1],
['1.0.1','27 December 2026','The release robot',['The app did not change. From here on, GitHub builds, tests and publishes each release.']],
['1.1.1','27 December 2026','It tells you when a new version is out',['Update check at the start. You decide if you want it.','File windows of your own desktop','Tidy layout keeps wires away from the cards']],
['1.1.2','28 December 2026','Nodes connect themselves',['A new node connects its inputs when the source is clear','A failed node tells you why, and how to repair it','Side view to set the sea level']],
['1.1.3','29 December 2026','Learn every node',['Tour of all nodes, with an example of each','Suggestions for the next step under a node','One image size for the project, square or not','New node Combine Masks and four map templates']],
['1.1.4','29 December 2026','Rivers follow the land',['River Channel goes along the valley first, then cuts its bed','One square for each node shows the calculation','Debug mode, and a record after a crash']],
['1.1.5','30 December 2026','Safer memory',['Terrane no longer fills the memory of the computer','The mouse help is no longer on top of the 3D view']],
['1.1.6','31 December 2026','Ember Tide',['Volcano, Lava Flow and Lava Tint are new nodes','Color images with relief, waves and foam','Lakes have their true shape','The list of palettes shows the colors']],
['1.1.7','31 December 2026','Swift Current',['The 3D view sends much less data to the graphics card','Little memory makes Terrane slower, but does not stop it','A safe new start after a graphics card reset','Climate shows another season at once']],
['1.2.7','31 December 2026','First Settlers',['Settlements: villages begin, grow and trade over the years','You can put your own villages on the map','Rock, ore, coal and salt, and a map of what people need','Main roads and boat routes','Layers for towns, boats and roads']]];
const vs=$('#vs');vs.insertAdjacentHTML('beforeend',V.map(v=>`<section class="v up${v[4]?' big':''}"><header><h3>${v[0]}</h3><time>${v[1]}</time></header><strong>${v[2]}</strong><ul>${v[3].map(x=>`<li>${x}</li>`).join('')}</ul></section>`).join(''));
let gp=[];function verWires(){const s=$('.wires',vs),c=$$('.v',vs);s.replaceChildren();gp=[];for(let i=0;i<c.length-1;i++){const a=c[i],b=c[i+1],x=a.offsetLeft+a.offsetWidth/2,y=a.offsetTop+a.offsetHeight,X=b.offsetLeft+b.offsetWidth/2,Y=b.offsetTop,k=Math.max(24,(Y-y)*.9),d=`M${x} ${y}C${x} ${y+k} ${X} ${Y-k} ${X} ${Y}`;path(s,d);const p=path(s,d,'g');const l=p.getTotalLength();p.style.strokeDasharray=l;p.style.strokeDashoffset=calm?0:l;gp.push([p,l,y,Y])}}
function verDraw(){if(calm)return;const t=innerHeight*.72-vs.getBoundingClientRect().top;for(const[p,l,y,Y]of gp)p.style.strokeDashoffset=l*(1-clamp((t-y)/(Y-y+60)))}

/* ---------- before and after ---------- */
const C=[['Rivers','r1a','r1b',1,'A river that follows the land','The old river made large loops on flat ground. The new one looks for the valley first. Then it cuts its bed.','Version 1.1.4. Trial picture from the work on this update.','a flat plain with a river'],
['Globe','g1','g2',628/388,'A flat map becomes a planet','A map that is two times wider than high fits around a globe. Press Alt+G in the app.','Version 1.0.0','a planet map'],
['Relief','m1','m2',1,'Mountains stand out','Show relief adds light and shadow to a color image, and gives the heights more colors.','Version 1.1.6','an island from above'],
['Waves','w1','w2',1,'The sea starts to move','Show waves paints depth, waves and foam at the coast. Rivers and lakes become clear too.','Version 1.1.6','a coast from above'],
['Lakes','k1','k2',800/598,'Lakes with a true shape','Erosion put sand into lakes as thin walls. Now the sand spreads over the lake floor.','Version 1.1.6','two lakes from above'],
['Lava','l1','l2',1,'Lava keeps the crater dry','Before, water filled the crater. Now Water Bodies knows where the lava is. Blue is water, orange is lava.','Version 1.1.6. Test view of the data.','a volcano from above']];
const cm=$('#cmp'),cx=$('#cx');let sweep=0;const setX=v=>{cx.value=v;cm.style.setProperty('--x',v+'%')};
function play(){cancelAnimationFrame(sweep);if(calm){setX(50);return}const t0=performance.now();const f=n=>{const t=clamp((n-t0)/1500),e=t<.5?2*t*t:1-(2-2*t)**2/2;setX(96-46*e);if(t<1)sweep=requestAnimationFrame(f)};sweep=requestAnimationFrame(f)}
cx.addEventListener('input',()=>{cancelAnimationFrame(sweep);cm.style.setProperty('--x',cx.value+'%')});
function comp(i){const c=C[i],im=$$('img',cm);im[0].src=`img/${c[1]}.webp`;im[1].src=`img/${c[2]}.webp`;im[0].alt='Before: '+c[7];im[1].alt='After: '+c[7];cm.style.setProperty('--r',c[3]);
  const t=$('#ct');t.innerHTML='<h3></h3><p></p><small></small>';t.children[0].textContent=c[4];t.children[1].textContent=c[5];t.children[2].textContent=c[6];$$('#ctabs button').forEach((b,j)=>b.setAttribute('aria-pressed',i===j))}
$('#ctabs').innerHTML=C.map(c=>`<button>${c[0]}</button>`).join('');$$('#ctabs button').forEach((b,i)=>b.onclick=()=>{comp(i);play()});comp(0);
const co=new IntersectionObserver(e=>{if(e[0].isIntersecting){co.disconnect();play()}},{threshold:.5});co.observe(cm);

/* ---------- roadmap: one land in a Terrane window ---------- */
const hr=v=>`${String(Math.floor(v)).padStart(2,'0')}:${String(Math.round(v%1*4)*15%60).padStart(2,'0')}`,pc=v=>Math.round(v*100)+' %';
const B0={lava:1,wave:1,swift:0,years:0,drift:0,plates:0,hour:15,cloud:0,look:0,water:.6,bend:0,ma:0};
const D=[
{v:'1.1.6',n:'Ember Tide',s:'Out now',k:'#ff7a3d',t:'Volcanoes and lava. Waves on the sea, relief on color images, and better lakes. A palette list with previews.',w:'Lava Tint',p:{x:690,y:560,w:1360,h:850},c:[['lava','Crater lake',0,1,.01,pc,1],['wave','Waves',0,1,.01,pc,1]]},
{v:'1.1.7',n:'Swift Current',s:'Out now',k:'#4c8dff',t:'Less waiting and less memory. A safe new start when the graphics card has a problem.',w:'Preview',p:{swift:1,x:960,y:540,w:1880,h:1060},mb:1},
{v:'1.2.7',n:'First Settlers',s:'Out now',k:'#e2b65c',t:'Rock, ore, water, food and wood follow the rules of nature. Then villages, towns and cities grow in the good places, and trade routes join them.',w:'Settlements',p:{years:1,x:1120,y:592,w:470,h:315,tall:{x:1128,y:600,w:360,h:320}},c:[['years','Years',0,1,.005,v=>Math.round(v*400),1]]},
{v:'1.3.x',n:'Restless Ground',s:'Planned',k:'#d9593d',t:'Tectonic plates, part one. Choose what happens where two plates meet. Mountains, volcanoes and ore get a reason.',w:'Tectonic Plates',p:{years:1,drift:.75,plates:1,x:700,y:830,w:2400,h:1640,tall:{x:560,y:830,w:2050,h:1700}},c:[['drift','Plate drift',0,1,.005,v=>Math.round(v*40)+' million years',.75]]},
{v:'1.4.x',n:'Storm Glass',s:'Planned',k:'#8fa6c4',t:'Weather that moves over your own land. Press Play, or choose a day and an hour. Clouds, rain, storms and tides. Boats then follow the wind and the currents.',w:'Weather',p:{years:1,cloud:.85,hour:17,x:1320,y:434,w:1160,h:740,tall:{x:1395,y:418,w:900,h:860}},c:[['hour','Hour',0,23.75,.25,hr,17],['cloud','Clouds',0,1,.01,pc,.85]]},
{v:'1.5.x',n:'Hidden Rivers',s:'Planned',k:'#2fb4c9',t:'Water goes into the ground and makes caves. Look through the ground, print a cave map, and later walk inside.',w:'Caves',p:{years:1,look:1,x:1470,y:712,w:880,h:580,tall:{x:1415,y:716,w:660,h:600}},c:[['look','Look into the ground',0,1,.01,pc,1],['water','Water in the caves',0,1,.01,pc,.6]]},
{v:'1.6.x',n:'Drifting Worlds',s:'Planned',k:'#7cc66a',t:'Tectonic plates, part two: a whole planet with moving continents and its own weather.',w:'Planet',p:{years:1,bend:1,ma:.45,x:960,y:2852,w:5200,h:5200},c:[['ma','Time',0,1,.005,v=>Math.round(v*200)+' million years',.45]]}];
$('#ups').innerHTML=D.map(d=>`<li style="--k:${d.k}"><button><b>${d.n}</b><span>${d.v}</span></button></li>`).join('');$('#sq').innerHTML=D.map(d=>`<i style="--k:${d.k}"></i>`).join('');
/* the node graph: each update adds its own cards */
const GN=[['Import','Your ground',0,0,0,'#8e99a5'],['Volcano','Steep cone',0,1,0,'#c9834a'],['Erosion','Rain and rivers',1,0,0,'#c9834a'],['Lava Flow','10 flows',1,1,0,'#ff7a3d'],['Water Bodies','Sea and lakes',2,0,0,'#48a9d2'],['Lava Tint','Color',2,1,0,'#b46ad0'],['Resources','Food and ore',3,0,2,'#e2b65c'],['Settlements','Villages',4,0,2,'#e2b65c'],['Plates','Concept',3,1,3,'#d9593d'],['Weather','Concept',5,0,4,'#8fa6c4'],['Caves','Concept',4,1,5,'#2fb4c9'],['Planet','Concept',5,1,6,'#7cc66a']],
 GE=[[0,2,0],[1,2,0],[1,3,0],[2,4,0],[3,5,0],[4,6,2],[6,7,2],[5,8,3],[7,9,4],[8,10,5],[9,11,6],[10,11,6]],NW=[0,0,7,8,9,10,11];
function graph(){const s=$('#gg'),w=s.clientWidth,h=s.clientHeight;if(!w)return;const cw=Math.min(132,w/6-20),gx=(w-cw)/5.0-14/5,ch=50,X=n=>10+n[2]*gx,Y=n=>(h-ch*2-34)/2+n[3]*(ch+34)+(n[2]%2?9:-6);s.setAttribute('viewBox',`0 0 ${w} ${h}`);
  s.innerHTML=GE.map(([a,b,k])=>{const A=GN[a],C=GN[b],x=X(A)+cw,y=Y(A)+25,x2=X(C),y2=Y(C)+25,m=Math.max(12,Math.abs(x2-x)/2);return x2<x?`<path data-k="${k}" pathLength="1" stroke="${A[5]}" d="M${X(A)+cw/2} ${Y(A)+(A[3]?0:ch)}C${X(A)+cw/2} ${(y+y2)/2} ${X(C)+cw/2} ${(y+y2)/2} ${X(C)+cw/2} ${Y(C)+(C[3]?0:ch)}"/>`:`<path data-k="${k}" pathLength="1" stroke="${A[5]}" d="M${x} ${y}C${x+m} ${y} ${x2-m} ${y2} ${x2} ${y2}"/>`}).join('')
  +GN.map((n,i)=>`<g data-k="${n[4]}" data-i="${i}"><rect x="${X(n)}" y="${Y(n)}" width="${cw}" height="${ch}" rx="7"/><rect x="${X(n)}" y="${Y(n)}" width="${cw}" height="3" style="fill:${n[5]};stroke:none"/><circle cx="${X(n)}" cy="${Y(n)+25}" r="5" fill="#cfd6dd"/><circle cx="${X(n)+cw}" cy="${Y(n)+25}" r="5" fill="${n[5]}"/><text x="${X(n)+12}" y="${Y(n)+22}">${n[0]}</text><text class="s" x="${X(n)+12}" y="${Y(n)+39}">${n[1]}</text></g>`).join('');gmark()}
function gmark(){$$('#gg [data-k]').forEach(e=>{e.classList.toggle('no',+e.dataset.k>stage);if(e.dataset.i)e.classList.toggle('sel',stage>1&&+e.dataset.i===NW[stage]||stage===0&&e.dataset.i==='3')})}
let stage=-1,world=null,MS=1024;const MBS={512:[101.1,4.8],1024:[202.1,17.6],2048:[336.9,64.4],4096:[606.3,247.6]};
function side(i){const d=D[i],s=$('#side');s.innerHTML=`<header><h3>${d.n}</h3><span>${d.s}</span></header><p>${d.t}</p>`+(d.c?`<div class="ctl">${d.c.map((c,j)=>`<label for="c${j}">${c[1]}<output id="o${j}">${c[5](c[6])}</output><input id="c${j}" type="range" min="${c[2]}" max="${c[3]}" step="${c[4]}" value="${c[6]}"${c[7]?' style="direction:rtl"':''}></label>`).join('')}</div>`:`<div class="ctl"><span>Data for the graphics card after one change, by preview size</span><div class="seg" role="group" aria-label="Preview size">${Object.keys(MBS).map(k=>`<button aria-pressed="${+k===MS}">${k}</button>`).join('')}</div><div class="mb"><div>1.1.6<i></i><output></output></div><div>1.1.7<i></i><output></output></div></div><small>Measured on a test computer.</small></div>`);
  if(d.c)d.c.forEach((c,j)=>{const r=$('#c'+j);r.addEventListener('input',()=>{const v=+r.value;$('#o'+j).textContent=c[5](v);world&&world.set({[c[0]]:v},1)})});
  else{const u=()=>{$$('.mb div',s).forEach((e,j)=>{e.children[0].style.setProperty('--v',MBS[MS][j]/606.3);e.children[1].textContent=MBS[MS][j]+' MB'})};$$('.seg button',s).forEach(b=>b.onclick=()=>{MS=+b.textContent;$$('.seg button',s).forEach(o=>o.setAttribute('aria-pressed',o===b));u()});u()}}
function road(i,jump){if(i===stage)return;const first=stage<0,back=i<stage;stage=i;const d=D[i];
  $$('#ups button').forEach((b,j)=>b.setAttribute('aria-current',i===j));$$('#sq i').forEach((b,j)=>b.classList.toggle('on',j<=i));$('#cnt').textContent=`${i+1} of 7 updates`;$('#vw').textContent='Viewing: '+d.w;
  const g=$('#big');g.innerHTML=`<div class="${first||calm?'':'swap'}"><small>${d.v}</small><strong>${d.n}</strong></div>`;side(i);gmark();
  const ol=$('#ups'),b=$$('#ups li')[i];if(ol.scrollWidth>ol.clientWidth+4)ol.scrollTo({left:b.offsetLeft-60,behavior:calm?'auto':'smooth'});
  if(world){world.set({...B0,tall:null,...d.p},jump||calm);if(!jump&&!calm&&!back){if(i===2)world.set({years:0},1),world.set({years:1});if(i===5)world.set({look:0},1),world.set({look:1});if(i===6)world.set({ma:0},1),world.set({ma:d.p.ma})}}}
const run=$('#run');
function roadScroll(){const b=run.getBoundingClientRect(),q=clamp((49-b.top)/(b.height-innerHeight+49));road(Math.min(6,Math.floor(q*6.999)),stage<0)}
$$('#ups button').forEach((b,i)=>b.onclick=()=>{const t=run.getBoundingClientRect().top+scrollY-49,h=run.offsetHeight-innerHeight+49;scrollTo({top:t+h*(i+.5)/7,behavior:'instant'})});
let lt=0;const onF=(P,q)=>{const n=performance.now();if(n-lt<140)return;lt=n;$('#cam').textContent=P.bend>.5?'Side view: the whole planet':`Side view: ${(160/q.s*.012).toFixed(1)} km`;$('#sb').style.width=P.bend>.5?'0':'160px'};
const pz=$('#home');let off=false;pz.onclick=()=>{off=!off;pz.setAttribute('aria-pressed',off);pz.textContent=off?'Play':'Pause';world.pause(off)};if(calm)pz.hidden=true;
world=makeScene($('#land'),onF,LAND);window.terrane=world;const po=$('#po');if(world){world.set({...B0,...D[0].p},1);world.ready.then(ok=>{if(ok!==false)po.classList.add('off')})}else{$('#land').hidden=true;pz.hidden=true}
const gro=new ResizeObserver(graph);gro.observe($('.gr'));

/* ---------- scroll and size ---------- */
let sq=false;const onS=()=>{if(sq)return;sq=true;requestAnimationFrame(()=>{sq=false;rewind();verDraw();roadScroll()})};
addEventListener('scroll',onS,{passive:true});const lay=()=>{heroWires();verWires();rewind();verDraw();roadScroll()};const lo=new ResizeObserver(lay);lo.observe(document.body);document.fonts?.ready.then(lay);lay();
}
