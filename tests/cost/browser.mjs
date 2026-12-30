// Plays the web page in this folder with timed keys, on a clock that shows exactly 60 frames a second.
import { spawn } from 'node:child_process';
import { createServer } from 'node:http';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { extname, join, normalize } from 'node:path';

const args = process.argv.slice(2);
const option = (name) => { const i = args.indexOf(name); return i < 0 ? null : args.splice(i, 2)[1]; };
const film = option('--film'), at = option('--at'), only = option('--ticks');
const KEYS = { left: ['a', 'KeyA', 65], right: ['d', 'KeyD', 68], up: ['w', 'KeyW', 87], down: ['s', 'KeyS', 83], space: [' ', 'Space', 32] };
const ticks = (t) => Math.round(t.endsWith('s') ? parseFloat(t) * 60 : Number(t));
const changes = [];
for (const step of (args[0] ?? '').split(';').map((s) => s.trim()).filter(Boolean)) {
  const [how, names, when] = step.split(/\s+/);
  let [from, to] = (when ?? '').split('-');
  if (to?.endsWith('s') && !from.endsWith('s')) from += 's';
  for (const name of (names ?? '').split(',')) {
    const start = ticks(from), end = how === 'tap' ? start + 1 : ticks(to ?? '');
    if (!KEYS[name] || !['hold', 'tap'].includes(how) || !(end > start)) { console.error(`cannot read "${step}"`); process.exit(1); }
    changes.push([start, 'keyDown', name], [end, 'keyUp', name]);
  }
}
changes.sort((a, b) => a[0] - b[0]);
const last = only ? ticks(only) : Math.max(0, ...changes.map((c) => c[0])) + 60;
const shots = film ? (at ? at.split(',').map(ticks) : [last]) : [];

const types = { '.html': 'text/html', '.js': 'text/javascript', '.mjs': 'text/javascript', '.css': 'text/css', '.json': 'application/json' };
const server = createServer((q, r) => {
  try {
    const path = normalize(decodeURIComponent(q.url.split('?')[0]));
    const body = readFileSync(join(process.cwd(), path === '/' ? 'index.html' : path));
    r.writeHead(200, { 'content-type': types[extname(path)] ?? (path === '/' ? 'text/html' : 'application/octet-stream') });
    r.end(body);
  } catch { r.writeHead(404); r.end(); }
});
await new Promise((ok) => server.listen(0, '127.0.0.1', ok));

const profile = mkdtempSync(join(tmpdir(), 'cost-'));
const chrome = spawn(process.env.COST_CHROME, ['--remote-debugging-port=0', `--user-data-dir=${profile}`, '--use-angle=metal', '--enable-gpu', '--window-size=960,540', 'about:blank'], { stdio: ['ignore', 'ignore', 'pipe'] });
let code = 0;
try {
  const port = await new Promise((ok, no) => {
    let text = '';
    chrome.stderr.on('data', (d) => { text += d; const m = text.match(/ws:\/\/[^:]+:(\d+)/); if (m) ok(m[1]); });
    chrome.on('exit', () => no(new Error('the browser did not start: ' + text.slice(0, 300))));
  });
  const page = (await (await fetch(`http://127.0.0.1:${port}/json`)).json()).find((t) => t.type === 'page');
  const ws = new WebSocket(page.webSocketDebuggerUrl);
  await new Promise((ok) => (ws.onopen = ok));
  const waiting = new Map(), errors = new Set();
  let id = 0, loaded;
  const load = new Promise((ok) => (loaded = ok));
  ws.onmessage = ({ data }) => {
    const m = JSON.parse(data);
    if (m.id) { waiting.get(m.id)(m); waiting.delete(m.id); }
    if (m.method === 'Page.loadEventFired') loaded();
    if (m.method === 'Runtime.exceptionThrown') errors.add(m.params.exceptionDetails.exception?.description ?? m.params.exceptionDetails.text);
    if (m.method === 'Runtime.consoleAPICalled') console.log(`console.${m.params.type}:`, ...m.params.args.map((a) => a.value ?? a.description));
    if (m.method === 'Log.entryAdded' && m.params.entry.level === 'error') errors.add(`${m.params.entry.text} ${m.params.entry.url ?? ''}`);
  };
  const send = (method, params = {}) => new Promise((ok) => { waiting.set(++id, ok); ws.send(JSON.stringify({ id, method, params })); });
  const run = async (expression) => (await send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true })).result?.result?.value;
  for (const domain of ['Page', 'Runtime', 'Log']) await send(domain + '.enable');
  await send('Emulation.setDeviceMetricsOverride', { width: 960, height: 540, deviceScaleFactor: 1, mobile: false });
  await send('Page.addScriptToEvaluateOnNewDocument', { source: `{
    let now = 0, next = 1, frames = new Map(), timers = new Map();
    const epoch = Date.now(), RealDate = Date;
    performance.now = () => now;
    globalThis.Date = class extends RealDate { constructor(...a) { a.length ? super(...a) : super(epoch + now); } static now() { return epoch + now; } };
    globalThis.requestAnimationFrame = (f) => (frames.set(next, f), next++);
    globalThis.cancelAnimationFrame = (i) => frames.delete(i);
    globalThis.setTimeout = (f, ms = 0, ...a) => (timers.set(next, { f, a, due: now + ms }), next++);
    globalThis.setInterval = (f, ms = 0, ...a) => (timers.set(next, { f, a, due: now + ms, every: Math.max(ms, 1) }), next++);
    globalThis.clearTimeout = globalThis.clearInterval = (i) => timers.delete(i);
    const guard = (f, ...a) => { try { f(...a); } catch (e) { reportError(e); } };
    globalThis.__step = (n) => { while (n-- > 0) {
      now += 1000 / 60;
      for (const [i, t] of [...timers]) while (timers.has(i) && t.due <= now) { t.every ? (t.due += t.every) : timers.delete(i); guard(t.f, ...t.a); }
      const due = [...frames.values()]; frames.clear();
      for (const f of due) guard(f, now);
    } };
  }` });
  await send('Page.navigate', { url: `http://127.0.0.1:${server.address().port}/` });
  await load;
  let now = 0;
  const go = async (to) => { while (now < to) { const n = Math.min(120, to - now); await run(`__step(${n})`); now += n; } };
  const pictures = [];
  const stops = [...changes.filter((c) => c[0] < last), ...shots.map((t) => [Math.min(t, last), 'film'])].sort((a, b) => a[0] - b[0]);
  for (const [t, what, name] of stops) {
    await go(t);
    if (what === 'film') {
      pictures.push(Buffer.from((await send('Page.captureScreenshot')).result.data, 'base64'));
    } else {
      const [key, codeName, windowsVirtualKeyCode] = KEYS[name];
      await send('Input.dispatchKeyEvent', { type: what, key, code: codeName, windowsVirtualKeyCode });
    }
  }
  await go(last);
  console.log(`after ${last} frames (${(last / 60).toFixed(1)} s) the page says:\n${(await run('document.body.innerText'))?.trim()}`);
  pictures.forEach((p, i) => { const f = pictures.length > 1 ? film.replace(/(\.\w+)?$/, `-${shots[i]}$1`) : film; writeFileSync(f, p); console.log(`picture: ${f}`); });
  if (errors.size) { console.log('errors:\n' + [...errors].slice(0, 5).join('\n')); code = 1; }
} catch (e) { console.error(e.message); code = 1; } finally {
  chrome.removeAllListeners('exit');
  await new Promise((ok) => { chrome.on('exit', ok); chrome.kill('SIGKILL'); });
  server.close();
  rmSync(profile, { recursive: true, force: true, maxRetries: 5 });
}
process.exit(code);
