import { open } from './lib.mjs';

const { page, check, finish, sleep } = await open({ width: 1040, height: 700 });
await page.evaluate(() => window.__mockMenu('settings'));
await sleep(300);
await page.evaluate(() => [...document.querySelectorAll('.modal [role="tab"]')].find((b) => /^General$/.test(b.textContent.trim()))?.click());
await sleep(300);
await page.evaluate(() => [...document.querySelectorAll('.modal input.switch')].find((s) => /Search inside files/.test(s.getAttribute('aria-label') ?? '')).click());
await sleep(300);
await page.keyboard.press('Escape');
await sleep(300);
const sel = '[aria-label="Search files"]';
await page.click(sel);
await page.type(sel, 'report content:NEEDLE ');
await sleep(900);
const marks = await page.$$eval('.row .snip mark', (m) => m.map((x) => x.textContent));
check('the searched text is marked in each hit, as written in the line', marks.length > 0 && marks.every((m) => m.toLowerCase() === 'needle'), JSON.stringify(marks.slice(0, 3)));
await finish();
