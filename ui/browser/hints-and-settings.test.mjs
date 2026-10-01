import { open } from './lib.mjs';

const { page, check, finish, sleep } = await open({ width: 1040, height: 700 });
await sleep(500);
const sel = '[aria-label="Search files"]';
check('the box has focus from the start', await page.evaluate((s) => document.activeElement === document.querySelector(s), sel));
check('but the hints are closed', !(await page.$('.hintpop')));
await page.click(sel);
await sleep(200);
check('a click opens them', !!(await page.$('.hintpop')));
await page.evaluate(() => document.activeElement.blur());
await sleep(200);
check('leaving the box closes them', !(await page.$('.hintpop')));
await page.focus(sel);
await page.keyboard.press('Control');
await sleep(100);
check('focusing it from code (or Tab) keeps them closed', !(await page.$('.hintpop')));
await page.keyboard.type('a');
await sleep(200);
check('typing opens them', !!(await page.$('.hintpop')));

await page.evaluate(() => window.__mockMenu('settings'));
await sleep(400);
const tabs = await page.$$eval('.modal [role="tab"]', (t) => t.map((x) => x.textContent.trim().replace(/ •$/, '')));
const heights = {};
for (const t of tabs) {
  await page.evaluate((t) => [...document.querySelectorAll('.modal [role="tab"]')].find((b) => b.textContent.trim().replace(/ •$/, '') === t)?.click(), t);
  await sleep(250);
  heights[t] = await page.$eval('.modal', (m) => Math.round(m.getBoundingClientRect().height));
}
console.log(JSON.stringify(heights));
check('every Settings tab has the same height', new Set(Object.values(heights)).size === 1 && tabs.length >= 7);
await page.evaluate(() => [...document.querySelectorAll('.modal [role="tab"]')].find((b) => /^General$/.test(b.textContent.trim()))?.click());
await sleep(250);
await page.evaluate(() => (document.querySelector('.modal .mbody').scrollTop = 200));
await sleep(100);
const top = await page.evaluate(() => { const t = document.querySelector('.modal .tabs').getBoundingClientRect().top; const m = document.querySelector('.modal .mhead').getBoundingClientRect().bottom; return Math.abs(t - m) < 12; });
check('the tab row stays in view while a tab scrolls', top);
await page.setViewport({ width: 700, height: 420 });
await sleep(300);
check('a small window still fits it', await page.$eval('.modal', (m) => m.getBoundingClientRect().height <= 420));
await finish();
