import { open } from './lib.mjs';

const { page, check, finish, sleep } = await open({ width: 1040, height: 700 });
const log = () => page.evaluate(() => (window.__quick ?? []).filter((c) => c.what === 'dragout'));
const drag = (i) => page.evaluate((i) => {
  const e = new DragEvent('dragstart', { bubbles: true, cancelable: true });
  document.querySelectorAll('.scroller .row')[i].dispatchEvent(e);
  return e.defaultPrevented;
}, i);

check('rows can be dragged', await page.$eval('.scroller .row', (r) => r.draggable));
check('the browser drag is cancelled (the shell does the drag)', await drag(2));
let l = await log();
check('dragging an unchosen row drags just that row', l.length === 1 && JSON.stringify(l[0].data.positions) === '[2]', JSON.stringify(l.at(-1)));
// choose rows 0..2 with the keyboard-free way: click, shift+click
await (await page.$$('.scroller .row'))[0].click();
await page.keyboard.down('Shift');
await (await page.$$('.scroller .row'))[3].click();
await page.keyboard.up('Shift');
await sleep(150);
await drag(1);
l = await log();
check('dragging a chosen row drags all chosen rows', JSON.stringify(l.at(-1).data.positions.sort()) === '[0,1,2,3]', JSON.stringify(l.at(-1)));
// grid view
await page.evaluate(() => window.__mockMenu?.('view-grid'));
await finish();
