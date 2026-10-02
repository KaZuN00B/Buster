import { open } from './lib.mjs';

const { page, check, finish, sleep } = await open();
const log = (what) => page.evaluate((w) => (window.__quick ?? []).filter((c) => c.what === w), what);
const body = () => page.evaluate(() => document.body.innerText);
const tab = async (name) => {
  await page.evaluate((n) => [...document.querySelectorAll('.modal [role="tab"]')].find((b) => b.textContent.trim().replace(/ •$/, '') === n)?.click(), name);
  await sleep(300);
};
const click = (re) => page.evaluate((src) => [...document.querySelectorAll('button')].find((b) => new RegExp(src).test(b.textContent.trim()))?.click(), re.source);

await page.evaluate(() => window.__mockMenu('settings'));
await sleep(400);

// ---- Indexing: a careless click must not hide the whole user folder
await tab('Indexing');
await click(/Show the biggest folders/);
await sleep(300);
const leaveOut = (path) => page.evaluate((p) => [...document.querySelectorAll('.weights li')].find((li) => li.querySelector('code').textContent === p)?.querySelector('button.link')?.click(), path);
const bs = String.fromCharCode(92);
await leaveOut(`C:${bs}Users${bs}Demo`);
await sleep(300);
let text = await body();
check('leaving out a whole user folder asks first', /Leave this folder out\?/.test(text) && /a whole user folder/.test(text));
await click(/Keep it indexed/);
await sleep(200);
check('Keep it indexed changes nothing', !(await page.$('[role="alertdialog"]')) && !(await page.$$eval('.flist:not(.weights) code', (c) => c.map((x) => x.textContent))).some((p) => /Demo$/.test(p)));
await leaveOut(`C:${bs}Users${bs}Demo${bs}AppData`);
await sleep(300);
check('an ordinary folder is left out at once, without a question', !(await page.$('[role="alertdialog"]')) && (await page.$$eval('.flist:not(.weights) code', (c) => c.map((x) => x.textContent))).some((p) => /AppData$/.test(p)));
await leaveOut(`C:${bs}Users${bs}Demo`);
await sleep(300);
await click(/Leave it out anyway/);
await sleep(300);
check('Leave it out anyway does it', (await page.$$eval('.flist:not(.weights) code', (c) => c.map((x) => x.textContent))).some((p) => /Users.Demo$/.test(p)));

// names to leave out
await page.type('input[aria-label="Names to leave out"]', 'target, .venv, Thumbs.db');
await page.evaluate(() => document.activeElement.blur());
await sleep(300);
check('names to leave out make the rules changed (re-index pending)', /Indexing •/.test(await page.$eval('.tabs', (t) => t.innerText)) || /Buster re-indexes after you apply/.test(await body()));

// ---- View: sizes, dates, scale and double click
await tab('View');
text = await page.$eval('.modal', (m) => m.innerText);
check('View has scale, sizes, dates and double click', /Size of the text and buttons/.test(text) && /File sizes/.test(text) && /Dates/.test(text) && /Double click on a result/.test(text));
const seg = (label, name) => page.evaluate((l, n) => [...document.querySelectorAll(`[role="radiogroup"][aria-label="${l}"] button`)].find((b) => b.textContent.trim() === n)?.click(), label, name);
await seg('File sizes', 'Decimal (kB)');
await seg('Dates', 'Date');
await seg('Double click', 'Show in Explorer');
await sleep(400);
await page.keyboard.press('Escape');
await sleep(400);
const sizes = await page.$$eval('.scroller .row .num', (e) => e.map((x) => x.textContent).filter(Boolean));
check('decimal units show kB, not KB', sizes.length > 0 && sizes.some((s) => /kB/.test(s)) && !sizes.some((s) => /\bKB\b/.test(s)), sizes.slice(0, 4).join(' | '));
const dates = await page.$$eval('.scroller .row .path', (e) => e.map((x) => x.textContent).filter((t) => /20\d\d/.test(t)));
check('the short date style leaves out the time', dates.length > 0 && dates.every((d) => !/\d:\d\d/.test(d)), dates.slice(0, 3).join(' | '));
await page.evaluate(() => document.querySelector('.scroller .row').dispatchEvent(new MouseEvent('dblclick', { bubbles: true })));
await sleep(300);
check('a double click now shows the file in Explorer instead of opening it', (await log('reveal')).length === 1);

// ---- General: search inside files options
await page.evaluate(() => window.__mockMenu('settings'));
await sleep(400);
await tab('General');
check('the content options wait for the switch', !(await page.$('select[aria-label="Largest file to read"]')));
await page.evaluate(() => [...document.querySelectorAll('.modal input.switch')].find((s) => /Search inside files/.test(s.getAttribute('aria-label') ?? '')).click());
await sleep(400);
text = await page.$eval('.modal', (m) => m.innerText);
check('then largest file, more text types and caches appear', /Largest file to read/.test(text) && /More text file types/.test(text) && /Also search caches and packages/.test(text));
await page.select('select[aria-label="Largest file to read"]', '25');
await sleep(300);
check('the size limit can be changed', (await page.$eval('select[aria-label="Largest file to read"]', (s) => s.value)) === '25');
await finish();
