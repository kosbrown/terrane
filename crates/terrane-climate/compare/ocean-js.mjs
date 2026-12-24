// Runs the Tempestarium JavaScript model headless (Playwright, Chromium) with the ocean on and
// writes the ocean results of the comparison cases of package N21c as JSON.
//
// The Tempestarium file is the user's own model (repository kosbrown/Tempestarium). This script
// never writes into its folder: it reads the HTML, adds test hooks to a copy in a temporary
// folder and loads that copy. The hooks expose model state and make the start state repeatable:
// - padDeep starts from a zero flow field (the source keeps the flow of the last ocean step at
//   the outer ring of the padded grid when a second world is loaded);
// - before the year, the ocean state (currents, solver potentials, surge, lake swings) is set to
//   zero, as in a fresh Rust model; the tide solution stays.
// - each sample of the year adds the sea-surface temperature and the surface drift to season sums.
//
// Usage: node ocean-js.mjs <tempestarium.html> <out.json> [case ...]
// Cases: default-ocean, island45-ocean, high66-ocean, tropic-south-ocean (default: all).
import { readFileSync, writeFileSync, mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { createRequire } from 'node:module';
const require = createRequire(import.meta.url);
const { chromium } = require('playwright');

const [src, out, ...wanted] = process.argv.slice(2);
if (!src || !out) {
  console.error('usage: node ocean-js.mjs <tempestarium.html> <out.json> [case ...]');
  process.exit(2);
}

// Each patch must match exactly once, so a changed Tempestarium file fails loudly.
const PATCHES = [
  ['function padDeep(){', 'function padDeep(){pU0.fill(0);pV0.fill(0);'],
  ['if(done%6===0){const s=seasonOf(doy()),a=A[s],S=mapStats();',
    'if(done%6===0){const s=seasonOf(doy()),a=A[s],S=mapStats();if(window.__OACC)window.__OACC(s);'],
  ['async function applyWorld(grid,mask,mapSrc){', 'async function applyWorld(grid,mask,mapSrc){window.__LASTGRID=Array.from(grid);'],
  ['window.SIM={', `window.SIMX={
 geometry:()=>({cell:CELL,latN:LATN,latS:LATS,lat:GEO.lat,widthKm:GEO.widthKm,peak:PEAK,rect:Array.from(RECT)}),
 defaultGrid:()=>{const c2=document.createElement('canvas');c2.width=c2.height=N;const x=c2.getContext('2d');x.drawImage(gridImg,0,0);return Array.from(x.getImageData(0,0,N,N).data)},
 tideReady:()=>TIDE.ready,
 resetOcean:()=>{PA.fill(0);pP.fill(0);oceanIt=0;for(const A of [UOS,VOS,LSU,LSV,UO,VO,DXO,DYO,UT,VT,ETA,SG,SGR])A.fill(0);surgeIt=0;
  for(const k of LAKES){k.ax=k.ay=k.vx=k.vy=0}},
 seasonSums:()=>{const z=()=>[0,1,2,3].map(()=>new Float64Array(NN));const o={n:[0,0,0,0],sst:z(),u:z(),v:z()};
  window.__OACC=s=>{o.n[s]++;for(let i=0;i<NN;i++){o.sst[s][i]+=SST[i];o.u[s][i]+=UOS[i];o.v[s][i]+=VOS[i]}};
  window.__OSUMS=o},
 sums:()=>{const o=window.__OSUMS;return {n:o.n,sst:o.sst.map(a=>Array.from(a)),u:o.u.map(a=>Array.from(a)),v:o.v.map(a=>Array.from(a))}},
 statics:()=>({TRNG:Array.from(TRNG),TFORM:Array.from(TFORM),TUMX:Array.from(TUMX),MIXF:Array.from(MIXF),DU:Array.from(DU),DV:Array.from(DV),
  OPENM:Array.from(OPENM),A:TIDE.A.map(a=>Array.from(a)),info:TIDE.info,LDEP:Array.from(LDEP),
  lakes:LAKES.map(k=>({n:k.n,cx:k.cx,cy:k.cy,L:k.L,h:k.h,T:k.T,tide:k.tide}))}),
 state:()=>{const sg=new Float32Array(NN);for(let i=0;i<NN;i++)sg[i]=OCN[i]?surgeAt(i):0;
  return {t,SST:Array.from(SST),UO:Array.from(UO),VO:Array.from(VO),UOS:Array.from(UOS),VOS:Array.from(VOS),LSU:Array.from(LSU),LSV:Array.from(LSV),
   UT:Array.from(UT),VT:Array.from(VT),ETA:Array.from(ETA),SG:Array.from(SG),surge:Array.from(sg),DK,lakes:LAKES.map(k=>({ax:k.ax,ay:k.ay,lvl:k.lvl}))}},
 testWorld:(k,km,la)=>testWorld(k,km,la),
 reshape:async(km,la)=>{$('#wKm').value=String(km);$('#wLatN').value=String(la);await reshapeBlightmarch(true)},
 runSeasons:async()=>{await runSeasons();return SEAS.res},
};
window.SIM={`],
];

let html = readFileSync(src, 'utf8');
for (const [from, to] of PATCHES) {
  const n = html.split(from).length - 1;
  if (n !== 1) throw new Error(`patch "${from}" matches ${n} times`);
  html = html.replace(from, to);
}
const dir = mkdtempSync(join(tmpdir(), 'tempestarium-ocean-'));
const page_file = join(dir, 'tempestarium.html');
writeFileSync(page_file, html);

const SEED = 20261224;
const CASES = {
  'default-ocean': { kind: 'default' },
  'island45-ocean': { kind: 'test', test: 'isle', km: 200, lat: 45 },
  'high66-ocean': { kind: 'reshape', km: 1560, lat: 66 },
  'tropic-south-ocean': { kind: 'test', test: 'cont', km: 3000, lat: -12 },
};
const names = wanted.length ? wanted : Object.keys(CASES);

const browser = await chromium.launch();
const results = {};
for (const name of names) {
  const world = CASES[name];
  if (!world) throw new Error(`unknown case ${name}`);
  const page = await browser.newPage({ reducedMotion: 'reduce', viewport: { width: 1200, height: 800 } });
  page.on('pageerror', e => console.error(`[${name}] page error: ${e.message}`));
  await page.goto('file://' + page_file);
  await page.waitForFunction(() => window.SIMX && window.SIM, null, { timeout: 120000 });
  await page.waitForTimeout(500);
  await page.evaluate(async world => {
    SIM.setRun(false);
    if (world.kind === 'test') await SIMX.testWorld(world.test, world.km, world.lat);
    else if (world.kind === 'reshape') await SIMX.reshape(world.km, world.lat);
    SIM.setRun(false);
  }, world);
  await page.waitForFunction(() => SIMX.tideReady(), null, { timeout: 600000, polling: 200 });
  const r = await page.evaluate(async ({ world, seed }) => {
    const grid = world.kind === 'default' ? SIMX.defaultGrid() : window.__LASTGRID;
    const geo = SIMX.geometry();
    SIMX.resetOcean();
    SIMX.seasonSums();
    SIM.seed(seed);
    const t0 = performance.now();
    const res = await SIMX.runSeasons();
    const ms = performance.now() - t0;
    return { grid, geo, ms, res: res.res, statics: SIMX.statics(), state: SIMX.state(), sums: SIMX.sums() };
  }, { world, seed: SEED });
  console.error(`${name}: one year in ${(r.ms / 1000).toFixed(1)} s`);
  results[name] = { ...r, seed: SEED };
  await page.close();
}
await browser.close();
writeFileSync(out, JSON.stringify(results));
