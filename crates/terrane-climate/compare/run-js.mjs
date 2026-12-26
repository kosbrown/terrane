// Runs the Tempestarium JavaScript model headless (Playwright, Chromium) and writes the
// four-season results of the comparison cases of package N21a as JSON.
//
// The Tempestarium file is the user's own model (repository kosbrown/Tempestarium). This script
// never writes into its folder: it reads the HTML, adds test hooks to a copy in a temporary
// folder and loads that copy. The hooks only expose model state; the model code is unchanged,
// with one switch: with "ocean": false the ocean currents, the sea-surface advection and the
// tide solver are off (they belong to package N21c, not to the N21a port).
//
// Usage: node run-js.mjs <tempestarium.html> <out.json> [case ...]
// Cases: default, default-ocean, island45, high66, tropic-south (default: all).
import { readFileSync, writeFileSync, mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { createRequire } from 'node:module';
const require = createRequire(import.meta.url);
const { chromium } = require('playwright');

const [src, out, ...wanted] = process.argv.slice(2);
if (!src || !out) {
  console.error('usage: node run-js.mjs <tempestarium.html> <out.json> [case ...]');
  process.exit(2);
}

// The test hooks. Each patch must match exactly once, so a changed Tempestarium file fails loudly.
const PATCHES = [
  ['if(t%3===0&&!DG.on)job(', 'if(t%3===0&&!DG.on&&!window.__NOOCEAN)job('],
  ['function startTide(){', 'function startTide(){if(window.__NOOCEAN){MIXF.fill(0);TIDE.ready=false;return}'],
  ['if(!TIDE.ready&&COASTC.length){', 'if(!window.__NOOCEAN&&!TIDE.ready&&COASTC.length){'],
  ['async function applyWorld(grid,mask,mapSrc){', 'async function applyWorld(grid,mask,mapSrc){window.__LASTGRID=Array.from(grid);'],
  ['window.SIM={', `window.SIMX={
 geometry:()=>({cell:CELL,latN:LATN,latS:LATS,lat:GEO.lat,widthKm:GEO.widthKm,peak:PEAK,rect:Array.from(RECT)}),
 defaultGrid:()=>{const c2=document.createElement('canvas');c2.width=c2.height=N;const x=c2.getContext('2d');x.drawImage(gridImg,0,0);return Array.from(x.getImageData(0,0,N,N).data)},
 reset:()=>{PA.fill(0)},
 runSeasons:async()=>{await runSeasons();return SEAS.res},
 acc:()=>ACC.map(a=>Array.from(a)),
 fields:()=>({S:Array.from(S),M:Array.from(M),Ta:Array.from(Ta),SST:Array.from(SST),KT:Array.from(KT)}),
 testWorld:(k,km,la)=>testWorld(k,km,la),
 reshape:async(km,la)=>{$('#wKm').value=String(km);$('#wLatN').value=String(la);await reshapeBlightmarch(true)},
};
window.SIM={`],
];

let html = readFileSync(src, 'utf8');
for (const [from, to] of PATCHES) {
  const n = html.split(from).length - 1;
  if (n !== 1) throw new Error(`patch "${from}" matches ${n} times`);
  html = html.replace(from, to);
}
const dir = mkdtempSync(join(tmpdir(), 'tempestarium-'));
const page_file = join(dir, 'tempestarium.html');
writeFileSync(page_file, html);

const SEED = 20261224;
// world: how to build it; ocean: ocean currents and tides on or off.
const CASES = {
  'default': { world: { kind: 'default' }, ocean: false },
  'default-ocean': { world: { kind: 'default' }, ocean: true },
  'island45': { world: { kind: 'test', test: 'isle', km: 200, lat: 45 }, ocean: false },
  'high66': { world: { kind: 'reshape', km: 1560, lat: 66 }, ocean: false },
  'tropic-south': { world: { kind: 'test', test: 'cont', km: 3000, lat: -12 }, ocean: false },
};
const names = wanted.length ? wanted : Object.keys(CASES);

const browser = await chromium.launch();
const results = {};
for (const name of names) {
  const c = CASES[name];
  if (!c) throw new Error(`unknown case ${name}`);
  const page = await browser.newPage({ reducedMotion: 'reduce', viewport: { width: 1200, height: 800 } });
  page.on('pageerror', e => console.error(`[${name}] page error: ${e.message}`));
  await page.addInitScript(o => { window.__NOOCEAN = !o; }, c.ocean);
  await page.goto('file://' + page_file);
  await page.waitForFunction(() => window.SIMX && window.SIM, null, { timeout: 120000 });
  await page.waitForTimeout(500);
  const t0 = Date.now();
  const r = await page.evaluate(async ({ world, seed }) => {
    SIM.setRun(false);
    if (world.kind === 'test') await SIMX.testWorld(world.test, world.km, world.lat);
    else if (world.kind === 'reshape') await SIMX.reshape(world.km, world.lat);
    SIM.setRun(false);
    const grid = world.kind === 'default' ? SIMX.defaultGrid() : window.__LASTGRID;
    const geo = SIMX.geometry();
    SIMX.reset();
    SIM.seed(seed);
    const t0 = performance.now();
    const res = await SIMX.runSeasons();
    const ms = performance.now() - t0;
    return { grid, geo, ms, res: res.res, acc: SIMX.acc(), fields: SIMX.fields() };
  }, { world: c.world, seed: SEED });
  console.error(`${name}: one year in ${(r.ms / 1000).toFixed(1)} s (page ${(Date.now() - t0) / 1000} s)`);
  results[name] = { ...r, seed: SEED, ocean: c.ocean };
  await page.close();
}
await browser.close();
writeFileSync(out, JSON.stringify(results));
