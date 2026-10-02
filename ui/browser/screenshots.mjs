// Takes the README screenshots that show settings screens, from the mock backend (fake drives and demo data).
// Run: npm run test:browser -- screenshots.mjs  (needs ui/out built)
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { open } from './lib.mjs';

const OUT = path.join(path.dirname(fileURLToPath(import.meta.url)), '..', '..', 'docs', 'screenshots');
const { page, check, finish, sleep } = await open({ width: 1280, height: 800 });
await page.emulateMediaFeatures([{ name: 'prefers-color-scheme', value: 'dark' }]);
await sleep(300);
const shot = async (name) => {
  await page.mouse.move(2, 2);
  await sleep(300);
  await page.screenshot({ path: path.join(OUT, name) });
  check(`wrote ${name}`, true);
};
const tab = async (name) => {
  await page.evaluate((n) => [...document.querySelectorAll('.modal [role="tab"]')].find((b) => b.textContent.trim().replace(/ •$/, '') === n)?.click(), name);
  await sleep(500);
};

await page.evaluate(() => window.__mockMenu('settings'));
await sleep(500);
await tab('Drives');
await shot('drives.png');
await tab('Indexing');
await shot('indexing.png');
await tab('Actions');
await page.evaluate(() => [...document.querySelectorAll('.modal button')].find((b) => /New action/.test(b.textContent))?.click());
await sleep(300);
const set = async (label, v) => {
  const el = await page.$(`.modal input[aria-label="${label}"]`);
  await el.click();
  await page.keyboard.down('Control'); await page.keyboard.press('KeyA'); await page.keyboard.up('Control');
  await page.keyboard.type(v);
};
await set('Action name', 'Edit in VS Code');
await set('Program', 'code');
await set('Arguments', '-g {path}:{line}');
await sleep(300);
await shot('actions.png');
await page.keyboard.press('Escape');

// the first-run wizard
await page.goto(`${process.env.BASE_URL}/?mock&setup`, { waitUntil: 'networkidle0' });
await page.evaluate(() => localStorage.clear());
await page.reload({ waitUntil: 'networkidle0' });
await sleep(1500);
await shot('setup.png');
await finish();
