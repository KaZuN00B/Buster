import { open } from './lib.mjs';

const { page, check, finish, sleep } = await open({ width: 1040, height: 700 });
const text = (s) => page.$eval(s, (e) => e.textContent);

const rightClick = async () => {
  const r = await page.$('.scroller .row');
  await r.click({ button: 'right' });
  await sleep(200);
};
await rightClick();
check('no actions: no extra menu items', !/Edit in tool/.test(await page.evaluate(() => document.body.innerText)));
await page.keyboard.press('Escape');

await page.evaluate(() => window.__mockMenu('settings'));
await sleep(300);
await page.evaluate(() => [...document.querySelectorAll('.modal [role="tab"]')].find((b) => /^Actions$/.test(b.textContent.trim()))?.click());
await sleep(300);
check('the Actions tab explains placeholders', /\{path\}/.test(await text('.modal')));
await page.evaluate(() => [...document.querySelectorAll('.modal button')].find((b) => /New action/.test(b.textContent))?.click());
await sleep(200);
const setVal = async (label, v) => {
  const el = await page.$(`.modal input[aria-label="${label}"]`);
  await el.click(); await page.keyboard.down('Control'); await page.keyboard.press('KeyA'); await page.keyboard.up('Control');
  await page.keyboard.type(v);
};
await setVal('Action name', 'Edit in tool');
await setVal('Program', 'code');
await sleep(600);
await page.keyboard.press('Escape');
await sleep(300);

await rightClick();
const items = await page.evaluate(() => document.body.innerText);
check('the action is in the right-click menu', /Edit in tool/.test(items));
console.log(JSON.stringify(await page.evaluate(() => [...document.querySelectorAll('[role="menuitem"]')].map((b) => b.textContent))));
await page.evaluate(() => [...document.querySelectorAll('[role="menuitem"]')].find((b) => b.textContent.includes('Edit in tool'))?.click());
await sleep(300);
const log = await page.evaluate(() => window.__quick ?? []);
check('choosing it runs the action for the row', log.some((c) => c.what === 'runaction'), JSON.stringify(log.slice(-2)));
check('and says so', /Started Edit in tool/.test(await page.evaluate(() => document.body.innerText)));
await finish();
