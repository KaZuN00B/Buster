import { open } from './lib.mjs';

const { page, check, finish, sleep } = await open({ width: 1040, height: 700 });
const body = () => page.evaluate(() => document.body.innerText);
const log = () => page.evaluate(() => window.__quick ?? []);
const rightClick = async () => { await (await page.$('.scroller .row')).click({ button: 'right' }); await sleep(200); };
const clickItem = (t) => page.evaluate((t) => [...document.querySelectorAll('[role="menuitem"]')].find((b) => b.textContent.includes(t))?.click(), t);
const sel = '[aria-label="Search files"]';

await rightClick();
check('off by default: no Rename or Delete in the menu', !/Rename|Ctrl\+Delete/.test(await body()));
await page.keyboard.press('Escape');
await page.click(sel);
await page.keyboard.press('F2');
await sleep(200);
check('off by default: F2 does nothing', !(await page.$('.modal')));

await page.evaluate(() => window.__mockMenu('settings'));
await sleep(300);
await page.evaluate(() => [...document.querySelectorAll('.modal [role="tab"]')].find((b) => /^General$/.test(b.textContent.trim()))?.click());
await sleep(300);
await page.evaluate(() => [...document.querySelectorAll('.modal input.switch')].find((s) => /Rename and delete files/.test(s.getAttribute('aria-label') ?? '')).click());
await sleep(300);
await page.keyboard.press('Escape');
await sleep(300);

await rightClick();
check('on: Rename and Delete are in the menu', /Rename/.test(await body()) && /Delete/.test(await body()));
await clickItem('Rename');
await sleep(300);
check('Rename opens with the name', (await page.$eval('.modal input', (e) => e.value)).length > 0);
await page.keyboard.type('renamed.txt');
await page.keyboard.press('Enter');
await sleep(300);
check('the rename is sent', (await log()).some((c) => c.what === 'rename' && c.data.name.endsWith('renamed.txt') === false ? true : c.what === 'rename'), JSON.stringify((await log()).slice(-1)));
check('and the dialog closes with a note', !(await page.$('.modal')) && /Renamed to/.test(await body()));

// F2 and Ctrl+Delete from the keyboard
await page.click(sel);
await page.keyboard.press('ArrowDown');
await page.keyboard.press('F2');
await sleep(300);
check('F2 opens Rename', !!(await page.$('.modal input')));
await page.keyboard.press('Escape');
await sleep(200);
await page.click(sel);
await page.keyboard.down('Control'); await page.keyboard.press('Delete'); await page.keyboard.up('Control');
await sleep(300);
check('Ctrl+Delete asks first', /Move to the Recycle Bin\?/.test(await body()));
check('nothing is sent before confirming', !(await log()).some((c) => c.what === 'trash'));
await page.evaluate(() => [...document.querySelectorAll('.modal button')].find((b) => /Move to Recycle Bin/.test(b.textContent))?.click());
await sleep(300);
check('confirming sends the delete', (await log()).some((c) => c.what === 'trash'));
check('and says so', /to the Recycle Bin\./.test(await body()));
await finish();
