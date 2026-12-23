// D2: offline check of the explainer page with Playwright (Chromium).
//
//   NODE_PATH=$(npm root -g) node docs/explainer/check.cjs [page.html] [screenshot-prefix]
//
// Opens the page from file:// in light and dark colour schemes with every network request
// blocked, and fails when the page asks for anything outside itself (http, https, other files
// than the linked video), when an image does not decode, when there are not three SVG diagrams,
// when the theme switch does not change the background, or when the video has no playable
// source. Writes full-page screenshots <prefix>-light.png and <prefix>-dark.png when a prefix
// is given.
const { chromium } = require('playwright');
const path = require('node:path');

(async () => {

const page_file = path.resolve(process.argv[2] ?? 'docs/explainer/terrane-explainer.html');
const shot = process.argv[3];
const url = 'file://' + page_file;
const failures = [];

const browser = await chromium.launch();
for (const scheme of ['light', 'dark']) {
  const ctx = await browser.newContext({ colorScheme: scheme, viewport: { width: 1280, height: 900 } });
  const outside = [];
  await ctx.route('**/*', (route) => {
    const u = route.request().url();
    if (u === url || u.startsWith('data:')) return route.continue();
    // the linked video files next to the page (only used when the video is not embedded)
    if (u.startsWith('file://') && /\/docs\/media\/terrane-demo\.(webm|mp4)$/.test(u)) return route.continue();
    outside.push(u);
    return route.abort();
  });
  const page = await ctx.newPage();
  const errors = [];
  page.on('pageerror', (e) => errors.push(String(e)));
  page.on('console', (m) => { if (m.type() === 'error') errors.push(m.text()); });
  await page.goto(url, { waitUntil: 'load' });
  const r = await page.evaluate(async () => {
    const imgs = [...document.images];
    for (const i of imgs) { i.loading = 'eager'; try { await i.decode(); } catch (_) {} }
    const v = document.querySelector('video');
    let playable = null;
    if (v) {
      v.load();
      playable = await new Promise((res) => {
        const t = setTimeout(() => res(false), 15000);
        v.addEventListener('loadedmetadata', () => { clearTimeout(t); res(v.duration); }, { once: true });
        v.addEventListener('error', () => { clearTimeout(t); res(false); }, { once: true });
      });
    }
    return {
      images: imgs.length,
      broken: imgs.filter((i) => !(i.complete && i.naturalWidth > 0)).map((i) => i.alt),
      svgs: document.querySelectorAll('figure.diagram svg').length,
      bg: getComputedStyle(document.body).backgroundColor,
      playable,
    };
  });
  const toggled = await page.evaluate((s) => {
    document.querySelector(`.theme button[data-set="${s === 'light' ? 'dark' : 'light'}"]`).click();
    return getComputedStyle(document.body).backgroundColor;
  }, scheme);
  await page.evaluate(() => document.querySelector('.theme button[data-set="auto"]').click());
  if (shot) await page.screenshot({ path: `${shot}-${scheme}.png`, fullPage: true });
  console.log(`${scheme}: ${r.images} images, ${r.broken.length} broken, ${r.svgs} diagrams, video ${r.playable} s, background ${r.bg} -> ${toggled}, outside requests ${outside.length}, errors ${errors.length}`);
  if (r.broken.length) failures.push(`${scheme}: broken images ${r.broken.join(', ')}`);
  if (r.svgs !== 3) failures.push(`${scheme}: ${r.svgs} diagrams`);
  if (outside.length) failures.push(`${scheme}: outside requests ${outside.join(', ')}`);
  if (errors.length) failures.push(`${scheme}: page errors ${errors.join('; ')}`);
  if (r.playable === false) failures.push(`${scheme}: the video does not load`);
  if (toggled === r.bg) failures.push(`${scheme}: the theme switch did not change the background`);
  await ctx.close();
}
await browser.close();
if (failures.length) { console.error('explainer check FAILED:\n' + failures.join('\n')); process.exit(1); }
console.log('explainer check: ok');
})().catch((e) => { console.error(e); process.exit(1); });
