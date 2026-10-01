// Real app: drag results out of the window onto a real drop target. Moves the mouse pointer for a few seconds.
import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';
import { RT, TOOLS, connect, freshCopy, inv, killAll, launch, sleep, waitReady } from './lib.mjs';

let bad = 0;
const check = (name, cond, extra = '') => { console.log(`${cond ? 'ok  ' : 'FAIL'} ${name} ${extra}`); if (!cond) bad++; };

freshCopy();
const K = `${RT}/data/keep`;
fs.writeFileSync(`${K}/qa_d_a.txt`, 'a');
fs.writeFileSync(`${K}/qa_d_b.txt`, 'b');
fs.copyFileSync(process.env.DROP_TARGET_EXE, `${RT}/droptarget.exe`);

launch();
const { browser, page } = await connect();
await waitReady(page);
await inv(page, 'set_paused', { paused: true });
await page.bringToFront();
await sleep(1000);
const sel = '[aria-label="Search files"]';
await page.click(sel);
await page.type(sel, 'qa_d_');
await page.waitForFunction(() => document.querySelectorAll('.scroller .row .name span').length >= 2, { timeout: 15000 });
await sleep(500);

// where the page's top-left corner is on the screen (physical pixels): move the real pointer and compare the two coordinate systems
await page.evaluate(() => { window.__mm = null; window.addEventListener('mousemove', (e) => (window.__mm = { sx: e.screenX, sy: e.screenY, cx: e.clientX, cy: e.clientY, d: window.devicePixelRatio })); });
for (const [x, y] of [[700, 500], [706, 506], [712, 512]]) {
  execFileSync('powershell', ['-NoProfile', '-Command', `Add-Type 'using System.Runtime.InteropServices; public class P { [DllImport("user32.dll")] public static extern bool SetProcessDPIAware(); [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y); }'; [P]::SetProcessDPIAware() | Out-Null; [P]::SetCursorPos(${x}, ${y}) | Out-Null`]);
  await sleep(150);
}
const mm = await page.evaluate(() => window.__mm);
console.log('   calibration', JSON.stringify(mm));
const ox = Math.round(mm.sx * mm.d - mm.cx * mm.d), oy = Math.round(mm.sy * mm.d - mm.cy * mm.d);
const rowCenter = (i) => page.evaluate(([i, ox, oy]) => {
  const r = document.querySelectorAll('.scroller .row')[i].getBoundingClientRect();
  const d = window.devicePixelRatio;
  return { x: Math.round(ox + (r.x + 200) * d), y: Math.round(oy + (r.y + r.height / 2) * d), d, sx: ox, sy: oy };
}, [i, ox, oy]);

const drag = async (from, label) => {
  const out = [];
  const t = spawn(`${RT}/droptarget.exe`, ['20', '200', '260', '260', '14'], { stdio: ['ignore', 'pipe', 'inherit'] });
  t.stdout.on('data', (d) => out.push(...String(d).split(/\r?\n/).filter(Boolean)));
  for (let i = 0; i < 50 && !out.includes('READY'); i++) await sleep(100);
  check(`${label}: the drop target is up`, out.includes('READY'));
  const c = await rowCenter(from);
  console.log(`   row ${from} at ${c.x},${c.y} (dpr ${c.d}, window ${c.sx},${c.sy})`);
  execFileSync('powershell', ['-NoProfile', '-File', `${TOOLS}/mouse.ps1`, String(c.x), String(c.y), '150', '330'], { stdio: 'inherit' });
  await sleep(800);
  t.kill();
  return out.filter((l) => l.startsWith('RECEIVED ')).map((l) => l.slice(9));
};

let got = await drag(0, 'one row');
check('dragging one unchosen row drops that file', got.length === 1 && /qa_d_[ab]\.txt$/.test(got[0]), JSON.stringify(got));
check('the dropped path is a real file', got.length === 1 && fs.existsSync(got[0]));
check('the app still answers', (await inv(page, 'get_status')).ok?.state === 'ready');

// choose both rows, then drag one of them
await (await page.$$('.scroller .row'))[0].click();
await page.keyboard.down('Shift');
await (await page.$$('.scroller .row'))[1].click();
await page.keyboard.up('Shift');
await sleep(300);
got = await drag(1, 'two rows');
check('dragging a chosen row drops all chosen files', got.length === 2 && new Set(got.map((g) => g.split('\\').pop())).size === 2, JSON.stringify(got));
check('the files are still where they were (a copy was offered, nothing moved)', fs.existsSync(`${K}/qa_d_a.txt`) && fs.existsSync(`${K}/qa_d_b.txt`));

await browser.disconnect();
killAll();
console.log(bad ? `${bad} FAILED` : 'ALL OK');
