// Serves the built UI (ui/out) and runs every *.test.mjs in this folder against it, one after the other.
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.join(here, '..', 'out');
if (!fs.existsSync(path.join(root, 'index.html'))) {
  console.error('ui/out is missing: run `npm run build` first');
  process.exit(2);
}
const types = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.svg': 'image/svg+xml', '.json': 'application/json', '.txt': 'text/plain', '.woff2': 'font/woff2', '.png': 'image/png', '.ico': 'image/x-icon' };
const server = http.createServer((req, res) => {
  const p = decodeURIComponent(new URL(req.url, 'http://x').pathname);
  let file = path.join(root, p === '/' ? 'index.html' : p);
  if (!file.startsWith(root)) return res.writeHead(403).end();
  if (!fs.existsSync(file) && fs.existsSync(file + '.html')) file += '.html';
  if (!fs.existsSync(file) || fs.statSync(file).isDirectory()) return res.writeHead(404).end();
  res.writeHead(200, { 'content-type': types[path.extname(file)] ?? 'application/octet-stream' });
  fs.createReadStream(file).pipe(res);
});
await new Promise((r) => server.listen(0, '127.0.0.1', r));
const base = `http://127.0.0.1:${server.address().port}`;
const only = process.argv[2];
// `npm run test:browser -- name` runs the test files whose name contains it; a name ending in .mjs runs that file (screenshots.mjs)
const tests = only?.endsWith('.mjs') ? [only] : fs.readdirSync(here).filter((f) => f.endsWith('.test.mjs') && (!only || f.includes(only))).sort();
let failed = 0;
for (const t of tests) {
  console.log(`\n== ${t}`);
  // not spawnSync: this process is the web server and has to keep answering
  const code = await new Promise((done) => spawn(process.execPath, [path.join(here, t)], { stdio: 'inherit', env: { ...process.env, BASE_URL: base } }).on('exit', done));
  if (code !== 0) failed++;
}
server.close();
console.log(`\n${tests.length - failed} of ${tests.length} browser test files passed`);
process.exit(failed ? 1 : 0);
