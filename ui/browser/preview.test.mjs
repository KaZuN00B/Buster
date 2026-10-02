import { open } from './lib.mjs';

const { page, check, finish, sleep } = await open({ width: 1280, height: 760 });
const log = () => page.evaluate(() => (window.__quick ?? []).filter((c) => c.what === 'previewtext'));
// open the preview pane, find a text row (kind text) in the list
await page.evaluate(() => [...document.querySelectorAll('button')].find((b) => /Preview pane/.test(b.title))?.click());
await sleep(300);
const sel = '[aria-label="Search files"]';
await page.click(sel);
await page.type(sel, '.txt ');
await sleep(600);
await (await page.$('.scroller .row')).click();
await sleep(500);
check('then the preview asks the backend', (await log()).length === 1, JSON.stringify(await log()));
const txt = await page.$eval('.ptext', (e) => e.textContent).catch(() => '');
check('the file text is shown', /line 1 of/.test(txt) && /line 120/.test(txt), txt.slice(0, 60));
check('with a note that it is only the start', /Only the start of the file/.test(await page.evaluate(() => document.querySelector('.preview').innerText)));
// walking quickly reads only the last
await page.click(sel);
// four key presses in one go (not timed key by key, so a slow machine cannot spread them past the 120 ms wait)
await page.evaluate(() => { const el = document.querySelector('[aria-label="Search files"]'); for (let i = 0; i < 4; i++) el.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true })); });
await sleep(600);
const n = (await log()).length;
check('walking down four rows quickly reads only where it stopped', n === 2, `${n} reads in total`);
// content hit: mark and scroll to the first match
await page.evaluate(() => window.__mockMenu('settings'));
await sleep(300);
await page.evaluate(() => [...document.querySelectorAll('.modal [role="tab"]')].find((b) => /^General$/.test(b.textContent.trim()))?.click());
await sleep(300);
await page.evaluate(() => [...document.querySelectorAll('.modal input.switch')].find((s) => /Search inside files/.test(s.getAttribute('aria-label') ?? '')).click());
await sleep(300);
await page.keyboard.press('Escape');
await sleep(300);
await page.click(sel, { clickCount: 3 });
await page.keyboard.down('Control'); await page.keyboard.press('KeyA'); await page.keyboard.up('Control');
await page.keyboard.type('.txt content:needle ');
await sleep(1000);
await (await page.$('.scroller .row')).click();
await sleep(700);
const marks = await page.$$eval('.ptext mark', (m) => m.map((x) => x.textContent));
check('the searched word is marked in the preview', marks.length === 1 && marks[0].toLowerCase() === 'needle', JSON.stringify(marks));
const scrolled = await page.$eval('.ptext', (e) => e.scrollTop);
check('and the first match is scrolled into view', scrolled > 200, `scrollTop ${scrolled}`);
// a folder falls back to the icon
await finish();
