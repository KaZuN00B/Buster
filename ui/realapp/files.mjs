// Real app: rename, delete (Recycle Bin) and custom actions.
import { execSync } from 'node:child_process';
import fs from 'node:fs';
import { RT, connect, freshCopy, inv, killAll, launch, search, setGeneral, sleep, waitReady, winPath } from './lib.mjs';

let bad = 0;
const check = (name, cond, extra = '') => { console.log(`${cond ? 'ok  ' : 'FAIL'} ${name} ${extra}`); if (!cond) bad++; };

freshCopy();
const K = `${RT}/data/keep`;
fs.writeFileSync(`${K}/qa_r_one.txt`, '1');
fs.writeFileSync(`${K}/qa_r_two.txt`, '2');
fs.writeFileSync(`${K}/qa_r_del.txt`, 'delete me');
fs.writeFileSync(`${K}/qa_r_act file.txt`, 'act');
fs.mkdirSync(`${K}/qa_r_folder`);
fs.writeFileSync(`${K}/qa_r_folder/inside.txt`, 'in');
for (let i = 0; i < 12; i++) fs.writeFileSync(`${K}/qa_r_many_${i}.txt`, 'm');

fs.writeFileSync(`${K}/qa_r_content.txt`, 'alpha\nbeta\ngamma NEEDLE one\nNeedle two\nend\n');
fs.writeFileSync(`${K}/qa_r_bigtext.txt`, 'x'.repeat(3 * 1024 * 1024) + ' needle at the end');
fs.writeFileSync(`${K}/qa_r_notes.zzq`, 'a needle in an odd extension');
fs.mkdirSync(`${K}/qa_r_skipme`);
fs.writeFileSync(`${K}/qa_r_skipme/qa_r_hidden_by_name.txt`, 'hidden by name');
fs.writeFileSync(`${K}/qa_r_prev.txt`, 'first line\nsecond line with needle\n');
fs.writeFileSync(`${K}/qa_r_prev.bin`, Buffer.concat([Buffer.from('MZ'), Buffer.from([0, 0, 0]), Buffer.from('text after nul')]));
fs.writeFileSync(`${K}/qa_r_prev_big.log`, 'x'.repeat(200000));

launch();
const { browser, page } = await connect();
await waitReady(page);
await inv(page, 'set_paused', { paused: true });
await sleep(500);

const pos = async (name) => {
  const r = await search(page, 'qa_r_');
  const i = r.rows.findIndex((x) => x.name === name);
  return { seq: r.seq, i, rows: r.rows };
};

// text preview
let pv = await search(page, 'qa_r_prev');
const at = (n) => pv.rows.findIndex((x) => x.name === n);
let r = await inv(page, 'preview_text', { seq: pv.seq, pos: at('qa_r_prev.txt') });
check('a text file previews', r.ok?.text === 'first line\nsecond line with needle\n' && r.ok.truncated === false, JSON.stringify(r));
r = await inv(page, 'preview_text', { seq: pv.seq, pos: at('qa_r_prev.bin') });
check('a binary file does not', r.ok === null, JSON.stringify(r));
r = await inv(page, 'preview_text', { seq: pv.seq, pos: at('qa_r_prev_big.log') });
check('a big file shows only its start', r.ok?.text.length === 65536 && r.ok.truncated === true, `${r.ok?.text.length}`);
pv = await search(page, 'qa_r_folder');
r = await inv(page, 'preview_text', { seq: pv.seq, pos: pv.rows.findIndex((x) => x.isDir) });
check('a folder does not', r.ok === null, JSON.stringify(r));
r = await inv(page, 'preview_text', { seq: 999999, pos: 0 });
check('a stale search id is refused', /stale/.test(r.err ?? ''), JSON.stringify(r));

// off by default
let p = await pos('qa_r_one.txt');
check('the test files are indexed', p.i >= 0, `${p.rows.length} rows`);
r = await inv(page, 'rename_item', { seq: p.seq, pos: p.i, name: 'qa_r_uno.txt' });
check('rename is refused while the setting is off', /Turn on/.test(r.err ?? ''), JSON.stringify(r));
r = await inv(page, 'trash_items', { seq: p.seq, positions: [p.i] });
check('delete is refused while the setting is off', /Turn on/.test(r.err ?? ''), JSON.stringify(r));
check('and nothing changed', fs.existsSync(`${K}/qa_r_one.txt`));

const act = {
  id: 'act1',
  name: 'Write name',
  program: 'powershell.exe',
  args: `-NoProfile -Command "Set-Content -LiteralPath '{dir}\\ran.txt' -Value '{name}'"`,
};
const s0 = (await inv(page, 'get_settings')).ok;
await setGeneral(page, { nativeChanges: true }, { actions: [act] });
check('settings keep the action', (await inv(page, 'get_settings')).ok.actions.length === 1);

// rename
p = await pos('qa_r_one.txt');
r = await inv(page, 'rename_item', { seq: p.seq, pos: p.i, name: 'qa_r_uno.txt' });
check('rename works', r.ok && fs.existsSync(`${K}/qa_r_uno.txt`) && !fs.existsSync(`${K}/qa_r_one.txt`), JSON.stringify(r));
check('and returns the new path', /qa_r_uno\.txt$/.test(r.ok ?? ''), r.ok);
p = await pos('qa_r_two.txt');
r = await inv(page, 'rename_item', { seq: p.seq, pos: p.i, name: 'qa_r_uno.txt' });
check('renaming onto an existing file is refused, nothing overwritten', /already exists/.test(r.err ?? '') && fs.readFileSync(`${K}/qa_r_uno.txt`, 'utf8') === '1', JSON.stringify(r));
for (const bad of ['a/b.txt', 'con', 'x?.txt', '']) {
  r = await inv(page, 'rename_item', { seq: p.seq, pos: p.i, name: bad });
  check(`bad name "${bad}" refused`, !!r.err, JSON.stringify(r));
}
r = await inv(page, 'rename_item', { seq: p.seq, pos: p.i, name: 'QA_R_TWO.TXT' });
check('a change of case is allowed', r.ok && fs.readdirSync(K).includes('QA_R_TWO.TXT'), JSON.stringify(r));
p = await pos('qa_r_folder');
r = await inv(page, 'rename_item', { seq: p.seq, pos: p.i, name: 'qa_r_folder2' });
check('a folder can be renamed', r.ok && fs.existsSync(`${K}/qa_r_folder2/inside.txt`), JSON.stringify(r));

// delete to the Recycle Bin
p = await pos('qa_r_del.txt');
r = await inv(page, 'trash_items', { seq: p.seq, positions: [p.i] });
check('delete reports one item', r.ok?.trashed === 1 && r.ok.failed.length === 0, JSON.stringify(r));
check('the file is gone from its folder', !fs.existsSync(`${K}/qa_r_del.txt`));
const bin = execSync(`powershell -NoProfile -Command "(New-Object -ComObject Shell.Application).NameSpace(10).Items() | Where-Object { $_.Name -like 'qa_r_del*' } | ForEach-Object { $_.Name }"`).toString();
check('and it is in the Recycle Bin', /qa_r_del/.test(bin), JSON.stringify(bin.trim()));
r = await inv(page, 'trash_items', { seq: p.seq, positions: [p.i] });
check('deleting it again reports a failure, not a crash', r.ok?.trashed === 0 && r.ok.failed.length === 1, JSON.stringify(r));

// custom action
p = await pos('qa_r_act file.txt');
r = await inv(page, 'run_action', { seq: p.seq, positions: [p.i], id: 'act1' });
check('the action starts', r.ok === 1, JSON.stringify(r));
let ran = '';
for (let i = 0; i < 40 && !ran; i++) {
  await sleep(250);
  try { ran = fs.readFileSync(`${K}/ran.txt`, 'utf8').trim(); } catch { /* not yet */ }
}
check('it received the file name as one argument and the folder', ran === 'qa_r_act file.txt', JSON.stringify(ran));
r = await inv(page, 'run_action', { seq: p.seq, positions: [p.i], id: 'nope' });
check('an unknown action id is refused', /no longer exists/.test(r.err ?? ''), JSON.stringify(r));
const many = (await search(page, 'qa_r_many_')).rows.map((_, i) => i);
const seqMany = (await search(page, 'qa_r_many_')).seq;
r = await inv(page, 'run_action', { seq: seqMany, positions: many, id: 'act1' });
check('more than ten files are refused', /at most 10/.test(r.err ?? ''), `${many.length} rows: ${JSON.stringify(r)}`);
r = await inv(page, 'run_action', { seq: 999999, positions: [0], id: 'act1' });
check('a stale search id is refused', /stale/.test(r.err ?? ''), JSON.stringify(r));

// search inside files: the line of the first match, the match count, and {line} in an action
const act2 = { id: 'act2', name: 'Write line', program: 'powershell.exe', args: `-NoProfile -Command "Set-Content -LiteralPath '{dir}\\line.txt' -Value '{line}'"` };
await setGeneral(page, { contentSearch: true }, { actions: [act, act2] });
const bs = String.fromCharCode(92);
const cs = await search(page, 'qa_r_content ' + bs + 'keep', { content: ['needle'] });
let hit = null;
for (let i = 0; i < 60 && !hit; i++) {
  await sleep(250);
  hit = (await inv(page, 'search_page', { seq: cs.seq, offset: 0, limit: 10 })).ok?.find((x) => x.name === 'qa_r_content.txt');
}
check('a content hit carries the line number and the match count', hit?.snippetLine === 3 && hit?.matchCount === 2 && /needle/i.test(hit?.snippet ?? ''), JSON.stringify(hit));
r = await inv(page, 'run_action', { seq: cs.seq, positions: [0], id: 'act2' });
let ln = '';
for (let i = 0; i < 40 && !ln; i++) {
  await sleep(250);
  try { ln = fs.readFileSync(`${K}/line.txt`, 'utf8').trim(); } catch { /* not yet */ }
}
check('{line} in an action is the line of the match', r.ok === 1 && ln === '3', JSON.stringify([r, ln]));
r = await inv(page, 'run_action', { seq: (await search(page, 'qa_r_content')).seq, positions: [0], id: 'act2' });
await sleep(1500);
check('and 1 for a search that is not inside files', r.ok === 1 && fs.readFileSync(`${K}/line.txt`, 'utf8').trim() === '1', JSON.stringify(r));

// settings that change what is read and what is indexed
await setGeneral(page, { contentSearch: true, contentMaxMb: 1, contentExts: ['zzq'] });
const content = async (q, words) => {
  const r = await search(page, q + ' ' + bs + 'keep', { content: words });
  let rows = [];
  for (let i = 0; i < 60; i++) {
    await sleep(250);
    rows = (await inv(page, 'search_page', { seq: r.seq, offset: 0, limit: 50 })).ok ?? [];
    const prog = await page.evaluate(() => 0);
    if (i > 8) break; // the files are small: a couple of seconds is plenty
  }
  return rows.map((x) => x.name);
};
let found = await content('qa_r_bigtext', ['needle']);
check('a file over the size limit (1 MB here) is not read', !found.includes('qa_r_bigtext.txt'), JSON.stringify(found));
await setGeneral(page, { contentMaxMb: 5 });
found = await content('qa_r_bigtext', ['needle']);
check('after raising the limit to 5 MB it is read and found', found.includes('qa_r_bigtext.txt'), JSON.stringify(found));
found = await content('qa_r_notes', ['needle']);
check('an extension the user added (zzq) counts as text', found.includes('qa_r_notes.zzq'), JSON.stringify(found));
await setGeneral(page, { contentExts: [] });
found = await content('qa_r_notes', ['needle']);
check('and without it the file is not read', !found.includes('qa_r_notes.zzq'), JSON.stringify(found));
// bad values come back cleaned (this also starts the re-index for the names to leave out)
const s1 = (await inv(page, 'set_settings', { settings: { ...(await inv(page, 'get_settings')).ok, uiScale: 5000, sizeUnits: 'pounds', dateStyle: 'x', doubleClick: 'boom', general: { ...(await inv(page, 'get_settings')).ok.general, contentMaxMb: 0, contentExts: [' .ZZQ ', 'bad ext'], contentNoise: false }, indexing: { ...(await inv(page, 'get_settings')).ok.indexing, skipNames: [' qa_r_skipme ', 'a/b'] } } })).ok;
check('settings with bad values come back cleaned', s1?.uiScale === 200 && s1.sizeUnits === 'binary' && s1.dateStyle === 'full' && s1.doubleClick === 'open' && s1.general.contentMaxMb === 1 && JSON.stringify(s1.general.contentExts) === '["zzq"]' && JSON.stringify(s1.indexing.skipNames) === '["qa_r_skipme"]', JSON.stringify([s1?.uiScale, s1?.sizeUnits, s1?.general?.contentMaxMb, s1?.general?.contentExts, s1?.indexing?.skipNames]));
// names to leave out: the index is rebuilt without them
const t0 = Date.now();
let gone = false;
for (let i = 0; i < 120 && !gone; i++) {
  await sleep(500);
  const st = (await inv(page, 'get_status')).ok?.state;
  if (st !== 'ready') continue;
  const r = await search(page, 'qa_r_skipme');
  gone = r.rows.length === 0 && (await search(page, 'qa_r_hidden_by_name')).rows.length === 0;
}
check('a folder named in "never index these names" is left out of the index', gone, `${Date.now() - t0} ms`);

await browser.disconnect();
killAll();
console.log(bad ? `${bad} FAILED` : 'ALL OK');
