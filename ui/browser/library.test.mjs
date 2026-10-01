import { open } from './lib.mjs';

const { page, check, finish, sleep } = await open();
const body = () => page.evaluate(() => document.body.innerText);

await (await page.$('.scroller .row')).click({ button: 'right' });
await sleep(200);
const items = await page.$$eval('[role="menuitem"]', (b) => b.map((x) => x.textContent));
check('the right-click menu has Pin', items.some((t) => /^Pin/.test(t)), JSON.stringify(items.slice(0, 8)));
await page.evaluate(() => [...document.querySelectorAll('[role="menuitem"]')].find((b) => /^Pin/.test(b.textContent))?.click());
await sleep(300);
check('pinning says where to find it', /Pinned 1 item/.test(await body()));

await page.evaluate(() => window.__mockMenu('library'));
await sleep(400);
const dialog = await page.$eval('.modal', (m) => m.innerText).catch(() => '');
check('the pinned and recent dialog lists the pinned file', /Pinned/.test(dialog) && /budget\.xlsx/.test(dialog), dialog.slice(0, 120));
check('and the recent files, one of them marked as gone', /notes\.txt/.test(dialog) && /No longer there/.test(dialog));
await page.evaluate(() => [...document.querySelectorAll('.modal button')].find((b) => /^Unpin$/.test(b.textContent.trim()))?.click());
await sleep(300);
const after = await page.$eval('.modal', (m) => m.innerText);
check('Unpin removes it from the list', !/budget\.xlsx/.test(after) || (after.match(/budget\.xlsx/g) ?? []).length < (dialog.match(/budget\.xlsx/g) ?? []).length, after.slice(0, 120));
await finish();
