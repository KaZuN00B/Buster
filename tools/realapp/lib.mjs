// Helpers for tests that drive the real app: a portable copy with a WebView2 debug port (see tools/realapp/README.md).
import { execSync, spawn } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import puppeteer from 'puppeteer-core';

/** Where the debug build (`BusterDbg.exe`) is and where the throwaway copy lives. Set BUSTER_RT_DIR to change it. */
const slashes = (p) => p.split(path.sep).join('/');
export const SCRATCH = slashes(process.env.BUSTER_RT_DIR ?? path.join(os.tmpdir(), 'buster-rt'));
export const TOOLS = slashes(path.dirname(fileURLToPath(import.meta.url)));
export const RT = `${SCRATCH}/rt`;
export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
export const winPath = (p) => p.replace(/\//g, '\\');

export function killAll() {
  for (const n of ['BusterRT.exe', 'droptarget.exe']) {
    try { execSync(`taskkill /F /IM ${n}`, { stdio: 'ignore' }); } catch { /* not running */ }
  }
}

/** A fresh portable copy: only the folder `data` is indexed, so the scan is quick. */
export function freshCopy(settings = {}) {
  killAll();
  fs.rmSync(RT, { recursive: true, force: true });
  fs.mkdirSync(`${RT}/data/keep`, { recursive: true });
  fs.copyFileSync(`${SCRATCH}/BusterDbg.exe`, `${RT}/BusterRT.exe`);
  fs.writeFileSync(`${RT}/portable.flag`, '');
  fs.writeFileSync(
    `${RT}/settings.json`,
    JSON.stringify({
      setupDone: true,
      indexing: { mode: 'folders', include: [winPath(`${RT}/data`)] },
      general: { hotkeyTarget: 'quick', closeToTray: true },
      ...settings,
    }),
  );
}

export function launch(args = []) {
  spawn(`${RT}/BusterRT.exe`, args, { detached: true, stdio: 'ignore', cwd: RT }).unref();
}

export async function connect() {
  for (let i = 0; i < 120; i++) {
    try {
      const browser = await puppeteer.connect({ browserURL: 'http://127.0.0.1:9333', defaultViewport: null });
      const page = (await browser.pages()).find((p) => p.url().startsWith('http') && !/quick/.test(p.url()));
      if (page) return { browser, page };
      browser.disconnect();
    } catch { /* not up yet */ }
    await sleep(500);
  }
  throw new Error('the debug port never answered');
}

/** Call a backend command from the page: { ok } or { err }. */
export const inv = (page, cmd, args = {}) =>
  page.evaluate(async (c, a) => {
    try {
      return { ok: await window.__TAURI_INTERNALS__.invoke(c, a) };
    } catch (e) {
      return { err: String(e) };
    }
  }, cmd, args);

export async function waitReady(page, ms = 180000) {
  const t = Date.now();
  while (Date.now() - t < ms) {
    const s = (await inv(page, 'get_status')).ok;
    if (s?.state === 'ready') return s;
    await sleep(500);
  }
  throw new Error('never became ready');
}

/** Run a search and return the reply (rows, seq). */
export const search = async (page, query, filters = {}) =>
  (await inv(page, 'search', { query, filters: { kinds: 0, exts: [], ...filters }, sort: 'none', desc: false, limit: 100 })).ok;

export const setGeneral = async (page, patch, extra = {}) => {
  const s = (await inv(page, 'get_settings')).ok;
  const r = await inv(page, 'set_settings', { settings: { ...s, ...extra, general: { ...s.general, ...patch } } });
  await sleep(400);
  return r;
};
