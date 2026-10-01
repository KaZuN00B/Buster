import { open } from './lib.mjs';

const { page, check, finish, sleep } = await open();
const sel = '[aria-label="Search files"]';
const type = async (t) => {
  await page.click(sel);
  await page.keyboard.down('Control'); await page.keyboard.press('KeyA'); await page.keyboard.up('Control');
  await page.keyboard.press('Backspace');
  await page.type(sel, t);
  await sleep(700);
};
const names = () => page.$$eval('.scroller .row .name span:first-of-type', (e) => e.map((x) => x.textContent));
const status = () => page.$eval('.statusbar', (e) => e.innerText);

await type('report');
const plain = await names();
check('a plain word finds names that contain it', plain.length > 0 && plain.every((n) => /report/i.test(n)), `${plain.length} rows`);

await type('report !_4');
const without = await names();
check('!word leaves names with that text out', plain.includes('report_48.jpg') && without.length > 0 && without.every((n) => !/_4/i.test(n)), `${without.length} rows, report_48 ${without.includes('report_48.jpg') ? 'still there' : 'gone'}`);

await type('*.jpg|*.png');
const either = await names();
check('a|b with patterns accepts either', either.length > 0 && either.every((n) => /\.(jpg|png)$/i.test(n)), either.slice(0, 3).join(', '));

await type('report_1?.jpg');
const q = await names();
check('? stands for one character in a whole-name pattern', q.length > 0 && q.every((n) => /^report_1.\.jpg$/i.test(n)), q.slice(0, 3).join(', '));

await type('regex:^report_4[0-9][.]jpg$');
const re = await names();
check('regex: matches a regular expression', re.length > 0 && re.every((n) => /^report_4\d\.jpg$/i.test(n)), re.slice(0, 3).join(', '));

await type('regex:(');
const msg = await page.$eval('.noresults', (e) => e.textContent).catch(() => '');
check('a broken regex is explained instead of silently matching nothing', /Cannot search for that/.test(msg), msg.slice(0, 100));

await type('kind:pdf size:>1mb report');
const chips = await page.$$eval('.tag', (t) => t.map((x) => x.textContent));
check('typed filters become chips', chips.some((c) => /kind:pdf/.test(c)) && chips.some((c) => /size:/.test(c)), JSON.stringify(chips));
await finish();
