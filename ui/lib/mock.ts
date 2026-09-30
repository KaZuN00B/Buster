// Browser-only test backend: `next dev` then open /?mock. Not used inside the Tauri app (MOCK is false there).
import type { ExtStat, Row, SearchReply, SettingsInfo, SortKey, Status } from './api';
import { DEFAULT_SETTINGS, type Settings } from './settings';

export const MOCK = typeof window !== 'undefined' && !('__TAURI_INTERNALS__' in window) && new URLSearchParams(window.location.search).has('mock');

const WORDS = ['report', 'invoice', 'holiday', 'budget', 'meeting', 'notes', 'design', 'scan', 'family', 'project', 'travel', 'receipt'];
const EXTS: [string, number][] = [['jpg', 2], ['png', 2], ['mp4', 3], ['mp3', 4], ['pdf', 5], ['docx', 6], ['xlsx', 7], ['pptx', 8], ['txt', 9], ['zip', 10], ['exe', 11], ['bin', 0]];
const N = 200_000;

const rowAt = (i: number): Row => {
  const dir = i % 23 === 0;
  const [ext, kind] = EXTS[i % EXTS.length];
  const name = dir ? `${WORDS[i % WORDS.length]} folder ${i}` : `${WORDS[(i * 7) % WORDS.length]}_${i}.${ext}`;
  return { name, path: `C:\\Users\\Demo\\${WORDS[i % 5]}\\${name}`, size: dir ? 0 : ((i * 7919) % 9_000_000) + 1000, modified: 1_700_000_000_000 + i * 3_600_000, isDir: dir, kind: dir ? 1 : kind };
};

let current: number[] = [];
let seq = 0;
const listeners: { count: ((c: { seq: number; total: number }) => void)[] } = { count: [] };

const COLORS = ['#888', '#e6a23c', '#4f8ef7', '#b85cf0', '#3fb68b', '#e5534b', '#2b6fe0', '#22a06b', '#e07b2b', '#7a8599', '#8d6e63', '#555'];
function svg(i: number, px: number) {
  const r = rowAt(i);
  const c = COLORS[r.kind % COLORS.length];
  const s = `<svg xmlns="http://www.w3.org/2000/svg" width="${px}" height="${px}" viewBox="0 0 100 100"><rect width="100" height="100" fill="${c}" opacity=".25"/><rect x="18" y="12" width="64" height="76" rx="6" fill="${c}"/><text x="50" y="58" font-size="16" font-family="sans-serif" text-anchor="middle" fill="#fff">${r.name.split('.').pop()}</text></svg>`;
  return `data:image/svg+xml;utf8,${encodeURIComponent(s)}`;
}

export const mock = {
  api: {
    appInfo: async () => ({ name: 'Buster', version: 'mock', elevated: true }),
    status: async (): Promise<Status> => ({ state: 'ready', records: N, indexMb: 20, scanSecs: 1, volumes: ['C:'] }),
    search: async (query: string, kinds: number, exts: string[], sort: SortKey, desc: boolean): Promise<SearchReply> => {
      const terms = query.toLowerCase().split(/\s+/).filter(Boolean);
      const t = performance.now();
      const ids: number[] = [];
      for (let i = 0; i < N; i++) {
        const r = rowAt(i);
        if ((kinds || exts.length) && !(kinds & (1 << r.kind)) && !(r.kind !== 1 && exts.includes(r.name.split('.').pop()!.toLowerCase()))) continue;
        const n = r.name.toLowerCase();
        if (terms.every((x) => n.includes(x))) ids.push(i);
      }
      if (sort === 'name') ids.sort((a, b) => rowAt(a).name.localeCompare(rowAt(b).name));
      if (sort === 'size') ids.sort((a, b) => rowAt(a).size - rowAt(b).size);
      if (sort === 'modified') ids.sort((a, b) => rowAt(a).modified - rowAt(b).modified);
      if (desc) ids.reverse();
      current = ids;
      seq++;
      const s = seq;
      setTimeout(() => listeners.count.forEach((f) => f({ seq: s, total: ids.length })), 30);
      return { seq, rows: ids.slice(0, 100).map(rowAt), known: Math.min(ids.length, 100), complete: ids.length <= 100, elapsedMs: performance.now() - t };
    },
    page: async (s: number, offset: number): Promise<Row[]> => {
      if (s !== seq) throw 'stale';
      return current.slice(offset, offset + 100).map(rowAt);
    },
    extensionStats: async (): Promise<ExtStat[]> => {
      const m = new Map<string, ExtStat>();
      for (let i = 0; i < N; i++) {
        const r = rowAt(i);
        if (r.isDir) continue;
        const ext = r.name.split('.').pop()!.toLowerCase();
        const e = m.get(ext) ?? { ext, count: 0, bytes: 0 };
        e.count++;
        e.bytes += r.size;
        m.set(ext, e);
      }
      return [...m.values()].sort((a, b) => b.count - a.count);
    },
    getSettings: async (): Promise<Settings> => {
      try {
        return { ...DEFAULT_SETTINGS, ...JSON.parse(localStorage.getItem('buster.mock.settings') ?? '{}') };
      } catch {
        return DEFAULT_SETTINGS;
      }
    },
    setSettings: async (s: Settings): Promise<Settings> => {
      localStorage.setItem('buster.mock.settings', JSON.stringify(s));
      return s;
    },
    settingsInfo: async (): Promise<SettingsInfo> => ({ path: 'C:\\Users\\Demo\\AppData\\Roaming\\Buster\\settings.json', portable: false }),
    openSettingsFolder: async () => {},
    reindex: async () => {},
    openLink: async () => {},
    reveal: async () => {},
    open: async () => {},
    relaunchElevated: async () => {},
  },
  on: {
    status: async (f: (s: Status) => void) => {
      void f;
      return () => {};
    },
    count: async (f: (c: { seq: number; total: number }) => void) => {
      listeners.count.push(f);
      return () => {};
    },
    indexChanged: async (f: () => void) => {
      void f;
      return () => {};
    },
    menu: async (f: (id: string) => void) => {
      // test hook: window.__mockMenu('settings') behaves like choosing that menu item
      (window as unknown as { __mockMenu: (id: string) => void }).__mockMenu = f;
      return () => {};
    },
    settings: async (f: (s: Settings) => void) => {
      void f;
      return () => {};
    },
  },
  thumb: (s: number, pos: number, px: number) => svg(current[pos] ?? 0, px),
};
