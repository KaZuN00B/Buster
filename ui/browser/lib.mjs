// Shared setup for the browser tests: the built UI (ui/out) in headless Chrome against the mock backend (?mock).
// Chrome is found through CHROME_PATH, or in its usual places on Windows.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import puppeteer from 'puppeteer-core';

export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const CHROME = [process.env.CHROME_PATH, 'C:/Program Files/Google/Chrome/Application/chrome.exe', 'C:/Program Files (x86)/Google/Chrome/Application/chrome.exe'].find((p) => p && fs.existsSync(p));

/** Start a test page. `check(name, ok, extra)` prints ok/FAIL; `finish()` ends the test (exit code 1 if anything failed). */
export async function open({ width = 1040, height = 700 } = {}) {
  if (!CHROME) throw new Error('Chrome not found: set CHROME_PATH');
  const base = process.env.BASE_URL;
  if (!base) throw new Error('BASE_URL is not set: run the tests with `npm run test:browser`');
  const profile = fs.mkdtempSync(path.join(os.tmpdir(), 'buster-browser-'));
  const browser = await puppeteer.launch({ executablePath: CHROME, headless: 'new', args: ['--disable-gpu', '--no-sandbox', `--user-data-dir=${profile}`], defaultViewport: { width, height } });
  const page = await browser.newPage();
  const errors = [];
  let bad = 0;
  page.on('pageerror', (e) => errors.push(String(e)));
  await page.goto(`${base}/?mock`, { waitUntil: 'networkidle0' });
  await page.evaluate(() => localStorage.clear());
  await page.reload({ waitUntil: 'networkidle0' });
  await page.waitForSelector('.row');
  const check = (name, cond, extra = '') => {
    console.log(`${cond ? 'ok  ' : 'FAIL'} ${name} ${extra}`);
    if (!cond) bad++;
  };
  const finish = async () => {
    console.log('page errors:', JSON.stringify(errors));
    if (errors.length) bad++;
    console.log(bad ? `${bad} FAILED` : 'ALL OK');
    await browser.close();
    fs.rmSync(profile, { recursive: true, force: true });
    process.exit(bad ? 1 : 0);
  };
  return { page, check, finish, sleep };
}
