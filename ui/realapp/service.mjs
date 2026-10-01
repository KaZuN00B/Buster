// Real app: the window running WITHOUT administrator rights, reading volumes through the background service.
// Installs and removes the service "BusterIndexer" (pointing at the throwaway copy) and moves the mouse nowhere.
import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';
import { RT, connect, freshCopy, inv, killAll, launch, search, sleep, winPath } from './lib.mjs';

let bad = 0;
const check = (name, cond, extra = '') => { console.log(`${cond ? 'ok  ' : 'FAIL'} ${name} ${extra}`); if (!cond) bad++; };
const sc = (...a) => { try { return { code: 0, out: execFileSync('sc.exe', a, { encoding: 'utf8' }) }; } catch (e) { return { code: e.status, out: String(e.stdout ?? '') }; } };
const exe = winPath(`${RT}/BusterRT.exe`);
const status = async (page) => (await inv(page, 'get_status')).ok?.state;
const until = async (what, f, ms = 90000) => { const t = Date.now(); while (Date.now() - t < ms) { const v = await f(); if (v) return v; await sleep(500); } return null; };

// start clean: no service left over from an earlier run
if (sc('query', 'BusterIndexer').code === 0) { sc('stop', 'BusterIndexer'); await sleep(1500); sc('delete', 'BusterIndexer'); await sleep(1000); }

freshCopy();
const K = `${RT}/data/keep`;
fs.writeFileSync(`${K}/qa_s_one.txt`, '1');

// 1. a window without administrator rights and without the service
// A program without administrator rights. On a PC where UAC is on, explorer.exe would do it; to also work where UAC is off,
// RESTRICTED_EXE (the run_restricted example) starts it with a restricted copy of this terminal's token.
if (process.env.RESTRICTED_EXE) spawn(process.env.RESTRICTED_EXE, [exe], { stdio: 'ignore' });
else spawn('explorer.exe', [exe], { detached: true, stdio: 'ignore' }).unref();
let { browser, page } = await connect();
check('without the service it asks for permission (it cannot read the volumes)', !!(await until('needs', async () => (await status(page)) === 'needsElevation', 60000)));
let si = (await inv(page, 'service_info')).ok;
check('and says the service is not installed', si?.installed === false && si?.running === false, JSON.stringify(si));

// 2. install the service (from this elevated terminal, the way the elevated helper does it)
const code = (() => { try { execFileSync(exe, ['--service-install']); return 0; } catch (e) { return e.status; } })();
check('--service-install succeeds', code === 0, `exit ${code}`);
const q = sc('query', 'BusterIndexer');
check('Windows lists the service as running', /RUNNING/.test(q.out), q.out.split('\n').find((l) => /STATE/.test(l))?.trim());
const cfg = sc('qc', 'BusterIndexer').out;
check('it starts as LocalSystem, automatically, from this program with --service', /LocalSystem/.test(cfg) && /AUTO_START/.test(cfg) && /--service/.test(cfg) && cfg.toLowerCase().includes('busterrt.exe'), cfg.split('\n').filter((l) => /BINARY|START_TYPE|OBJECT/.test(l)).map((l) => l.trim()).join(' | '));

// 3. the waiting window notices the service and indexes, with no restart
check('the window goes on by itself and becomes ready', !!(await until('ready', async () => (await status(page)) === 'ready', 120000)));
si = (await inv(page, 'service_info')).ok;
check('service_info says installed, running, this copy', si?.installed && si?.running && si?.thisCopy, JSON.stringify(si));
let r = await search(page, 'qa_s_');
check('a file in the indexed folder is found', r?.rows.some((x) => x.name === 'qa_s_one.txt'), `${r?.rows.length} rows`);
fs.writeFileSync(`${K}/qa_s_two_after.txt`, '2');
const live = await until('live', async () => (await search(page, 'qa_s_two_after'))?.rows.length === 1, 30000);
check('a file created afterwards appears through the service (live updates)', !!live);
fs.renameSync(`${K}/qa_s_two_after.txt`, `${K}/qa_s_renamed_after.txt`);
const ren = await until('rename', async () => (await search(page, 'qa_s_renamed_after'))?.rows.length === 1 && (await search(page, 'qa_s_two_after'))?.rows.length === 0, 30000);
check('and a rename shows up', !!ren);
fs.unlinkSync(`${K}/qa_s_renamed_after.txt`);
const del = await until('delete', async () => (await search(page, 'qa_s_renamed_after'))?.rows.length === 0, 30000);
check('and a delete', !!del);

// 4. the service stops and starts while the window runs
sc('stop', 'BusterIndexer');
check('when the service stops the window says so instead of hanging', !!(await until('needs again', async () => (await status(page)) === 'needsElevation', 60000)));
sc('start', 'BusterIndexer');
check('and recovers when it is back', !!(await until('ready again', async () => (await status(page)) === 'ready', 120000)));
r = await search(page, 'qa_s_');
check('with the same files', r?.rows.some((x) => x.name === 'qa_s_one.txt'));
await browser.disconnect();
killAll();

// 5. an elevated window installs and removes the service itself (no prompt: it is elevated already)
await sleep(1000);
sc('stop', 'BusterIndexer'); await sleep(1500); sc('delete', 'BusterIndexer'); await sleep(1500);
check('the service is gone', sc('query', 'BusterIndexer').code !== 0);
launch();
({ browser, page } = await connect());
await until('ready', async () => (await status(page)) === 'ready', 120000);
const on = await inv(page, 'service_setup', { install: true });
check('service_setup(install) from the window works', on.ok?.installed === true && on.ok?.running === true, JSON.stringify(on));
const off = await inv(page, 'service_setup', { install: false });
check('service_setup(remove) works', off.ok?.installed === false, JSON.stringify(off));
check('Windows no longer lists it', sc('query', 'BusterIndexer').code !== 0);
await browser.disconnect();
killAll();
if (sc('query', 'BusterIndexer').code === 0) { sc('stop', 'BusterIndexer'); await sleep(1500); sc('delete', 'BusterIndexer'); }
console.log(bad ? `${bad} FAILED` : 'ALL OK');
