// Runs plays in the browser's engine and prints the hash of the world at the end of each.
// node tests/web.mjs <folder> <play> ...   It needs web/build.sh first.
import { readFileSync } from 'node:fs';
import { gunzipSync } from 'node:zlib';

const e = new WebAssembly.Instance(new WebAssembly.Module(gunzipSync(readFileSync('target/web/player/engine.bin')))).exports;
// The room first: it may move the memory.
const give = (bytes) => { const at = e.room(bytes.length); new Uint8Array(e.memory.buffer, at, bytes.length).set(bytes); };
const part = (b) => { const n = Buffer.alloc(4); n.writeUInt32LE(b.length); return Buffer.concat([n, b]); };

for (let args = process.argv.slice(2); args.length; args = args.slice(2)) {
  const [folder, play] = args;
  const names = ['game.json', 'game.rhai', ...new Set(readFileSync(`${folder}/game.json`, 'utf8').match(/[\w/-]+\.(glb|wav|png|jpe?g|json)/g))];
  give(Buffer.concat(names.flatMap((n) => [part(Buffer.from(n)), part(readFileSync(`${folder}/${n}`))])));
  if (!e.start(1)) throw new Error(`${folder} does not open`);
  give(readFileSync(`${folder}/plays/${play}.json`));
  process.stdout.write(BigInt.asUintN(64, e.replay()).toString(16).padStart(16, '0') + ' ');
}
