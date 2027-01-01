// The numbers under "Measured" in README.md. First: sh tests/limits.sh
// node tests/bench.mjs            how fast worlds run, without pictures
// node tests/bench.mjs <folder>   the same page that `export --web` made, in a browser (needs: npm install playwright)
import { spawnSync } from 'node:child_process';
import { mkdtempSync, readFileSync, readdirSync, writeFileSync, cpSync, rmSync } from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { gzipSync } from 'node:zlib';

const median = (all) => all.sort((a, b) => a - b)[all.length >> 1];
const engine = process.env.ENGINE ?? 'target/release/smolengine';
const run = (...args) => {
  const start = performance.now(), r = spawnSync(engine, args, { encoding: 'utf8' });
  if (r.status) throw new Error(r.stdout + r.stderr);
  return [performance.now() - start, r.stdout];
};

if (!process.argv[2]) {
  for (const game of readdirSync('games')) {
    const all = [1, 2, 3, 4, 5].map(() => run('play', `games/${game}`, 'win'));
    const seconds = +all[0][1].match(/at tick (\d+)/)[1] / 60;
    const took = median(all.map((a) => a[0])), check = median([1, 2, 3, 4, 5].map(() => run('check', `games/${game}`)[0]));
    console.log(`${game}: a win of ${seconds.toFixed(0)} s plays in ${took.toFixed(0)} ms, ${(seconds * 1000 / took).toFixed(0)} times as fast; check takes ${check.toFixed(0)} ms`);
  }
  const folder = mkdtempSync(`${tmpdir()}/busy`);
  cpSync('tests/busy', folder, { recursive: true });
  const rules = readFileSync('tests/busy/game.rhai', 'utf8');
  const web = readFileSync('tests/web.mjs', 'utf8');
  const long = { ...JSON.parse(readFileSync('tests/busy/plays/long.json', 'utf8')), expect: ['hits >= 0'] };
  writeFileSync(`${folder}/plays/long.json`, JSON.stringify(long));
  writeFileSync(`${folder}/plays/start.json`, JSON.stringify({ ...long, ticks: 1, input: '' }));
  const node = (play) => {
    const start = performance.now(), r = spawnSync('node', ['--input-type=module', '-', folder, play], { input: web, encoding: 'utf8' });
    if (r.status) throw new Error(r.stderr);
    return performance.now() - start;
  };
  writeFileSync(`${folder}/game.json`, readFileSync('tests/busy/game.json', 'utf8').replace('200000', '500000').replace('300000', '2000000'));
  // Without the time that starting takes.
  const tick = (time) => (median([1, 2, 3].map(() => time('long'))) - median([1, 2, 3].map(() => time('start')))) / 599;
  for (const times of [0.2, 1, 2, 4]) {
    writeFileSync(`${folder}/game.rhai`, rules.replace(/0\.\.(430|40|27) /g, (_, n) => `0..${Math.round(n * times)} `));
    console.log(`${500 * times} busy things: ${tick((play) => run('play', folder, play)[0]).toFixed(2)} ms a tick, as WebAssembly ${tick(node).toFixed(2)} ms`);
  }
  rmSync(folder, { recursive: true });
} else {
  const { chromium } = await import('playwright');
  const root = process.argv[2], kinds = { html: 'text/html', js: 'text/javascript' };
  let sent = 0;
  // Like a usual web host: texts travel compressed.
  const server = createServer((q, r) => {
    try {
      const path = q.url === '/' ? '/index.html' : q.url, kind = kinds[path.split('.').pop()];
      const file = readFileSync(root + path), body = kind ? gzipSync(file) : file;
      sent += body.length;
      r.writeHead(200, { 'content-type': kind ?? 'application/octet-stream', ...(kind && { 'content-encoding': 'gzip' }) });
      r.end(body);
    } catch { r.writeHead(404); r.end(); }
  }).listen(0);
  await new Promise((r) => server.once('listening', r));
  const browser = await chromium.launch({ args: process.platform === 'darwin' ? ['--use-angle=metal'] : [] });
  const start = async (bits) => {
    const context = await browser.newContext({ viewport: { width: 1920, height: 1080 } }), page = await context.newPage();
    const net = await context.newCDPSession(page);
    await net.send('Network.enable');
    if (bits) await net.send('Network.emulateNetworkConditions', { offline: false, latency: 40, downloadThroughput: bits / 8, uploadThroughput: bits / 8 });
    const begin = performance.now();
    await page.goto(`http://127.0.0.1:${server.address().port}/`);
    await page.waitForFunction(() => globalThis.smol, null, { polling: 20, timeout: 60000 });
    // The first picture counts too: light that bounces is worked out for it.
    await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
    return [performance.now() - begin, page, context];
  };
  const first = async (bits) => {
    const all = [];
    for (let i = 0; i < 3; i++) { sent = 0; const [ms, , context] = await start(bits); all.push(ms); await context.close(); }
    return Math.round(median(all));
  };
  const [near, far] = [await first(0), await first(10e6)], kb = Math.round(sent / 1000);
  const [, page] = await start(0);
  const [draw, memory] = await page.evaluate(() => {
    globalThis.requestAnimationFrame = () => 0;
    const gl = document.getElementById('game').getContext('webgl2'), dot = new Uint8Array(4), all = [];
    for (let i = 0; i < 120; i++) {
      const begin = performance.now();
      smol.engine.advance(1 / 60);
      smol.draw();
      // Waits until the graphics card is done.
      gl.readPixels(0, 0, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, dot);
      all.push(performance.now() - begin);
    }
    return [all.slice(20).sort((a, b) => a - b)[50], smol.engine.memory.buffer.byteLength / 1e6];
  });
  console.log(`${root}: ${kb} KB travel; ready after ${near} ms from the same computer and ${far} ms at 10 Mbit/s; a tick and its picture at 1920x1080 ${draw.toFixed(1)} ms; engine memory ${memory.toFixed(0)} MB`);
  await browser.close();
  server.close();
}
