// Takes the README screenshots of the real app on generated demo files (nothing from a real folder is shown).
// Needs the demo folder C:\BusterDemo (made by a script that writes gradient photos, small PDFs and text files), the
// debug-port build like the other scripts here, and writes to docs/screenshots. Shows windows on your screen.
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { RT, connect, freshCopy, inv, killAll, launch, sleep, waitReady, winPath } from './lib.mjs';

const OUT = path.join(path.dirname(fileURLToPath(import.meta.url)), '..', '..', 'docs', 'screenshots');
const DEMO = 'C:\\BusterDemo';
if (!fs.existsSync(DEMO)) throw new Error(`${DEMO} is missing`);
const BS = String.fromCharCode(92);

freshCopy({
  indexing: { mode: 'folders', include: [DEMO] },
  theme: 'dark',
  density: 'comfortable',
  general: { hotkeyTarget: 'quick', closeToTray: true, contentSearch: true, rememberSearches: false },
});
launch();
const { browser, page } = await connect();
await waitReady(page);
await page.bringToFront();
await page.setViewport({ width: 1280, height: 800 });
await sleep(800);

const settings = async (patch) => {
  const s = (await inv(page, 'get_settings')).ok;
  await inv(page, 'set_settings', { settings: { ...s, ...patch, general: { ...s.general, ...(patch.general ?? {}) } } });
  await sleep(500);
};
const box = '[aria-label="Search files"]';
const type = async (text) => {
  await page.click(box);
  await page.keyboard.down('Control'); await page.keyboard.press('KeyA'); await page.keyboard.up('Control');
  await page.keyboard.press('Backspace');
  await page.type(box, text);
  await sleep(1200);
};
const shot = async (name) => {
  await page.mouse.move(5, 5); // keep the pointer out of the picture
  await sleep(300);
  await page.screenshot({ path: path.join(OUT, name) });
  console.log('wrote', name);
};

// 1. photos as thumbnails, with the preview pane
await settings({ thumb: 150, showPreview: true });
await type(`busterdemo${BS} kind:photos`);
await (await page.$$('.tile'))[2]?.click();
await sleep(800);
await shot('grid.png');

// 2. PDFs
await settings({ thumb: 210, showPreview: false });
await type(`busterdemo${BS} kind:pdf`);
await shot('pdf.png');

// 3. details list with typed filters
await settings({ thumb: 20, showPreview: false });
await type(`busterdemo${BS} modified:60d size:>1kb`);
await shot('list.png');

// 4. search inside files, with the text preview
await settings({ thumb: 20, showPreview: true });
await type(`content:invoice busterdemo${BS}`);
await sleep(2500);
const rows = await page.$$('.scroller .row');
for (const r of rows) {
  const n = await r.$eval('.name span', (e) => e.textContent);
  if (n === 'main.rs') { await r.click(); break; }
}
await sleep(1200);
await shot('content.png');

// 5. the right-click menu with your own action, rename and delete turned on
await settings({
  showPreview: false,
  general: { nativeChanges: true },
  actions: [{ id: 'vscode', name: 'Edit in VS Code', program: 'code', args: '-g {path}:{line}' }],
});
await type(`busterdemo${BS} invoice`);
const first = (await page.$$('.scroller .row'))[1];
const b = await first.boundingBox();
await page.mouse.click(b.x + 300, b.y + b.height / 2, { button: 'right' });
await sleep(500);
await shot('menu.png');
await page.keyboard.press('Escape');

// 6. duplicates
await settings({ general: { nativeChanges: false }, actions: [] });
await page.evaluate(() => document.querySelector('[aria-label="Find duplicates"]')?.click());
await sleep(800);
await page.evaluate(() => [...document.querySelectorAll('button')].find((x) => /Find duplicates|Scan again/.test(x.textContent))?.click());
await sleep(2500);
await page.evaluate(() => [...document.querySelectorAll('button')].find((x) => /Select all older copies/.test(x.textContent))?.click());
await sleep(500);
await shot('duplicates.png');
await page.evaluate(() => [...document.querySelectorAll('button')].find((x) => /Back to files/.test(x.textContent))?.click());
await sleep(500);

// 7. Settings > General with the background service row
await page.evaluate(() => document.querySelector('[aria-label="Settings"]')?.click());
await sleep(600);
await page.evaluate(() => [...document.querySelectorAll('.modal [role="tab"]')].find((x) => /^General$/.test(x.textContent.trim()))?.click());
await sleep(500);
await page.evaluate(() => {
  const row = [...document.querySelectorAll('.srow')].find((r) => /Background service/.test(r.textContent));
  const body = document.querySelector('.modal .mbody');
  if (row && body) body.scrollTop = row.offsetTop - 120;
});
await sleep(500);
await shot('service.png');
await page.keyboard.press('Escape');
await sleep(300);

// 8. the quick search bar: a second start with --query shows it in the running copy
spawn(`${RT}/BusterRT.exe`, ['--query', 'invoice'], { detached: true, stdio: 'ignore', cwd: RT }).unref();
let quick = null;
for (let i = 0; i < 40 && !quick; i++) {
  await sleep(300);
  quick = (await browser.pages()).find((p) => /quick/.test(p.url()));
}
if (quick) {
  await sleep(1500);
  await quick.screenshot({ path: path.join(OUT, 'quick.png') });
  console.log('wrote quick.png');
} else console.log('the quick bar did not appear');

await browser.disconnect();
killAll();
