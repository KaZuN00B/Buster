// Browser-only test backend: `next dev` then open /?mock. Not used inside the Tauri app (MOCK is false there).
import type { ServiceInfo, DriveInfo, ExportReply, FacetsReply, QuickReply, SearchFilters, VolumeInfo, DupReply, ExtStat, Explain, LogEntry, Library, ContentProgress, Row, SearchArgs, SearchReply, SettingsInfo, Status, TrashReply, VerifyReply } from './api';
import { DEFAULT_SETTINGS, type Settings } from './settings';

export const MOCK = typeof window !== 'undefined' && !('__TAURI_INTERNALS__' in window) && new URLSearchParams(window.location.search).has('mock');

// `/?mock&setup` starts like a first run: the setup wizard, then a fake scan
const SETUP = typeof window !== 'undefined' && new URLSearchParams(window.location.search).has('setup');
let setupFinished = false;
let picks = 0;
const statusListeners: ((s: Status) => void)[] = [];
const emit = (s: Status) => statusListeners.forEach((f) => f(s));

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
const snip = (i: number): Row => ({ ...rowAt(i), snippet: `...the needle is on line ${(i % 90) + 1} of this file...`, snippetLine: (i % 90) + 1, matchCount: (i % 4) + 1 });
const MOCK_VOLUMES: VolumeInfo[] = [
  { letter: 'C:', label: 'Windows', fs: 'NTFS', kind: 'fixed', method: 'mft', state: 'ready', files: 187_000, message: '' },
  { letter: 'D:', label: 'Data', fs: 'exFAT', kind: 'fixed', method: 'walk', state: 'ready', files: 10_500, message: '' },
  { letter: 'E:', label: 'USB STICK', fs: 'FAT32', kind: 'removable', method: 'walk', state: 'scanning', files: 2_300, message: '' },
  { letter: 'Z:', label: '', fs: '', kind: 'network', method: 'walk', state: 'off', files: 0, message: '' },
];
let seq = 0;
let dupSeq = 1000;
let quickPending: string | null = null;
const mockLib: Library = {
  pinned: [{ name: 'budget.xlsx', path: 'C:\\Users\\Demo\\budget.xlsx', isDir: false, exists: true }],
  recent: [
    { name: 'notes.txt', path: 'C:\\Users\\Demo\\notes.txt', isDir: false, exists: true },
    { name: 'gone.doc', path: 'C:\\Users\\Demo\\gone.doc', isDir: false, exists: false },
  ],
};
let mockPaused = false;
const mockService: ServiceInfo = { installed: false, running: false, path: '', elevated: false, thisCopy: false };
const quickLog: { what: string; data: unknown }[] = [];
function record(what: string, data: unknown) {
  quickLog.push({ what, data });
  (window as unknown as { __quick: unknown }).__quick = quickLog;
}
const listeners: { count: ((c: { seq: number; total: number }) => void)[]; content: ((p: ContentProgress) => void)[] } = { count: [], content: [] };
let mockContentOn = false;
let mockSnippets = false; // the current result is a content search
/** A probe runs searches that must not announce counts for the real search. */
let probing = false;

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
    status: async (): Promise<Status> => (SETUP && !setupFinished ? { state: 'setup' } : { state: 'ready', records: N, indexMb: 20, scanSecs: 1, volumes: ['C:'], fromCache: true }),
    listDrives: async (): Promise<DriveInfo[]> => MOCK_VOLUMES.map(({ letter, label, fs, kind }) => ({ letter, label, fs, kind })),
    knownFolders: async (): Promise<[string, string][]> => ['Documents', 'Desktop', 'Downloads', 'Pictures', 'Music', 'Videos'].map((n) => [n, `C:\\Users\\Demo\\${n}`]),
    pickFolder: async (): Promise<string | null> => ['D:\\Projects', 'D:\\Work\\Clients', 'E:\\Backup', null][picks++ % 4],
    finishSetup: async (settings: Settings): Promise<Settings> => {
      const done = { ...settings, setupDone: true };
      localStorage.setItem('buster.mock.settings', JSON.stringify(done));
      setupFinished = true;
      [0, 400, 800].forEach((d, k) => setTimeout(() => emit({ state: 'scanning', volume: 'C:', done: k * 90_000, total: 180_000, volumesDone: 0, volumesTotal: 1 }), d));
      setTimeout(() => emit({ state: 'ready', records: N, indexMb: 20, scanSecs: 1.2, volumes: ['C:'], fromCache: false }), 1300);
      return done;
    },
    applyAutostart: async () => {},
    applyHotkey: async (hotkey: string) => {
      if (hotkey === 'Win+Shift+F') throw 'Another program already uses this shortcut';
    },
    search: async ({ query, kinds, exts, sort, desc, minSize, maxSize, afterMs, beforeMs, content }: SearchArgs): Promise<SearchReply> => {
      let problem: string | undefined;
      // `!word`, `a|b`, `*` and `?` patterns, `regex:` (as the real search reads them, roughly)
      const terms = query.split(/\s+/).filter(Boolean).map((w): ((n: string) => boolean) => {
        const neg = w.startsWith('!');
        const x = w.replace(/^!/, '').toLowerCase();
        const glob = (a: string) => new RegExp('^' + a.replace(/[.+^$(){}[\]]/g, (c) => '\\' + c).replace(/\*/g, '.*').replace(/\?/g, '.') + '$');
        let hit = (n: string) => x.split('|').some((a) => (/[*?]/.test(a) ? glob(a).test(n) : n.includes(a)));
        if (x.startsWith('regex:')) {
          try {
            const re = new RegExp(x.slice(6), 'i');
            hit = (n) => re.test(n);
          } catch (e) {
            problem = `regex: ${(e as Error).message}`;
            hit = () => false;
          }
        }
        return neg ? (n) => !hit(n) : hit;
      });
      const t = performance.now();
      const ids: number[] = [];
      for (let i = 0; i < N; i++) {
        const r = rowAt(i);
        if ((kinds || exts.length) && !(kinds & (1 << r.kind)) && !(r.kind !== 1 && exts.includes(r.name.split('.').pop()!.toLowerCase()))) continue;
        if (minSize !== undefined && (r.isDir || r.size < minSize)) continue;
        if (maxSize !== undefined && (r.isDir || r.size > maxSize)) continue;
        if (afterMs !== undefined && r.modified < afterMs) continue;
        if (beforeMs !== undefined && r.modified > beforeMs) continue;
        const n = r.name.toLowerCase();
        if (terms.every((f) => f(n))) ids.push(i);
      }
      if (content?.length) {
        // pretend every fourth candidate contains the text, found a little at a time like the real search
        if (!mockContentOn) return { seq: ++seq, rows: [], known: 0, complete: true, elapsedMs: 0, problem: 'searching inside files is off. Turn it on in Settings, General' };
        const found = ids.filter((_, k) => k % 4 === 0).slice(0, 9);
        current = found;
        mockSnippets = true;
        const s = ++seq;
        const total = ids.length;
        const step = (matches: number, searched: number, finished: boolean, delay: number) =>
          setTimeout(() => {
            listeners.content.forEach((f) => f({ seq: s, searched, total, matches, finished }));
            if (finished) listeners.count.forEach((f) => f({ seq: s, total: matches }));
          }, delay);
        step(Math.min(5, found.length), Math.floor(total / 2), false, 150);
        step(found.length, total, true, 350);
        return { seq: s, rows: found.slice(0, 2).map(snip), known: Math.min(2, found.length), complete: false, elapsedMs: 1 };
      }
      if (sort === 'name') ids.sort((a, b) => rowAt(a).name.localeCompare(rowAt(b).name));
      if (sort === 'size') ids.sort((a, b) => rowAt(a).size - rowAt(b).size);
      if (sort === 'modified') ids.sort((a, b) => rowAt(a).modified - rowAt(b).modified);
      if (desc) ids.reverse();
      current = ids;
      mockSnippets = false;
      seq++;
      const s = seq;
      if (!probing) setTimeout(() => listeners.count.forEach((f) => f({ seq: s, total: ids.length })), 30);
      return { seq, rows: ids.slice(0, 100).map(rowAt), known: Math.min(ids.length, 100), complete: ids.length <= 100, elapsedMs: performance.now() - t, problem };
    },
    page: async (s: number, offset: number): Promise<Row[]> => {
      if (s !== seq) throw 'stale';
      return current.slice(offset, offset + 100).map(mockSnippets ? snip : rowAt);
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
    getVolumes: async (): Promise<VolumeInfo[]> => MOCK_VOLUMES,
    getSettings: async (): Promise<Settings> => {
      try {
        const s = { ...DEFAULT_SETTINGS, ...JSON.parse(localStorage.getItem('buster.mock.settings') ?? '{}') };
        mockContentOn = s.general.contentSearch;
        return s;
      } catch {
        return DEFAULT_SETTINGS;
      }
    },
    setSettings: async (s: Settings): Promise<Settings> => {
      localStorage.setItem('buster.mock.settings', JSON.stringify(s));
      mockContentOn = s.general.contentSearch;
      return s;
    },
    settingsInfo: async (): Promise<SettingsInfo> => ({ path: 'C:\\Users\\Demo\\AppData\\Roaming\\Buster\\settings.json', portable: false, cache: 'C:\\Users\\Demo\\AppData\\Local\\Buster\\index.bin' }),
    openSettingsFolder: async () => {},
    reindex: async () => {},
    explainPath: async (path: string): Promise<Explain> => {
      record('explain', { path });
      if (!/^[a-z]:/i.test(path.trim())) return { state: 'invalid', message: 'Type a full path, such as C:\\Users\\me\\notes.txt.' };
      if (/node_modules/i.test(path)) return { state: 'skipped', message: 'Not indexed: a folder named node_modules is skipped by your rules. Change this in Settings, Indexing.' };
      if (/report/i.test(path)) return { state: 'indexed', message: 'It is in the index. If a search does not show it, a filter or the Hide hidden setting is hiding it.' };
      return { state: 'missing', message: 'There is no such file or folder on the disk.' };
    },
    pinSelection: async (seq: number, positions: number[]) => {
      record('pin', { seq, positions });
      let added = 0;
      for (const p of positions) {
        const r = rowAt(current[p]);
        if (r && !mockLib.pinned.some((x) => x.path === r.path)) (mockLib.pinned.push({ name: r.name, path: r.path, isDir: r.isDir, exists: true }), added++);
      }
      return added;
    },
    shellMenu: async (seq: number, positions: number[], extended = false) => void record('shellmenu', { seq, positions, extended }),
    stopContent: async () => void record('stopcontent', {}),
    previewText: async (seq: number, pos: number) => {
      record('previewtext', { seq, pos });
      const r = rowAt(current[pos] ?? pos);
      if (r.kind === 1 || r.kind === 2) return null;
      const lines = Array.from({ length: 120 }, (_, i) => `line ${i + 1} of ${r.name}: the quick brown fox${i === 70 ? ' finds the NEEDLE here' : ''}`);
      return { text: lines.join('\n'), truncated: true };
    },
    renameItem: async (seq: number, pos: number, name: string) => (record('rename', { seq, pos, name }), name),
    trashItems: async (seq: number, positions: number[]) => (record('trash', { seq, positions }), { trashed: positions.length, failed: [] as string[] }),
    dragOut: async (seq: number, positions: number[]) => (record('dragout', { seq, positions }), true),
    runAction: async (seq: number, positions: number[], id: string) => (record('runaction', { seq, positions, id }), positions.length),
    libraryList: async (): Promise<Library> => structuredClone(mockLib),
    libraryOpen: async (kind: 'pinned' | 'recent', index: number, action: 'open' | 'reveal') => {
      record('libopen', { kind, index, action });
      if (!mockLib[kind][index]?.exists) throw 'That file no longer exists';
    },
    libraryUnpin: async (index: number) => {
      record('unpin', { index });
      mockLib.pinned.splice(index, 1);
    },
    libraryClearRecent: async () => {
      record('clearrecent', {});
      mockLib.recent = [];
    },
    activityLog: async (): Promise<LogEntry[]> => [
      { atMs: Date.now() - 600_000, text: 'Loaded the saved index: 1,204,331 files in 0.4 s' },
      { atMs: Date.now() - 590_000, text: 'Scanning drive E:' },
      { atMs: Date.now() - 560_000, text: 'Drive E: scanned, 88,120 files' },
      { atMs: Date.now() - 30_000, text: 'Saved the index' },
    ],
    folderWeights: async (): Promise<[string, number][]> => [
      ['C:\\Users\\Demo', 612_000],
      ['C:\\Users\\Demo\\AppData', 410_000],
      ['C:\\Users\\Demo\\projects\\web\\node_modules', 182_000],
      ['C:\\Windows\\WinSxS', 96_000],
      ['D:\\Photos', 41_000],
    ],
    getPaused: async () => mockPaused,
    setPaused: async (p: boolean) => {
      mockPaused = p;
      record('paused', { p });
    },
    openLink: async () => {},
    findDuplicates: async (bySize: boolean): Promise<DupReply> => {
      const groups = Array.from({ length: 40 }, (_, g) => {
        const n = 2 + (g % 3);
        const size = 50_000 + g * 123_457;
        const files = Array.from({ length: n }, (_, k) => ({
          path: `C:\\Users\\Demo\\${['Documents', 'Downloads', 'Backup', 'Desktop'][k]}\\${WORDS[g % WORDS.length]}_report_${g}.pdf`,
          size: bySize ? size : size + k * 1024,
          modified: 1_750_000_000_000 - k * 86_400_000 * (3 + g),
          newest: k === 0,
        }));
        return { name: `${WORDS[g % WORDS.length]}_report_${g}.pdf`, wasted: size * (n - 1), files };
      });
      dupSeq++;
      return { seq: dupSeq, groups, totalGroups: groups.length, totalFiles: groups.reduce((a, g) => a + g.files.length, 0), totalWasted: groups.reduce((a, g) => a + g.wasted, 0), elapsedMs: 42 };
    },
    verifyDuplicates: async (_s: number, group: number): Promise<VerifyReply> => ({ hashes: ['a1b2c3d4e5f6', 'a1b2c3d4e5f6', group % 2 ? 'ffeeddccbbaa' : 'a1b2c3d4e5f6'].slice(0, 2 + (group % 3)), identical: group % 2 === 0 }),
    trashDuplicates: async (_s: number, items: { group: number; file: number }[]): Promise<TrashReply> => ({ trashed: items.length, freed: items.length * 1_000_000, failed: [] }),
    dupReveal: async () => {},
    dupOpen: async () => {},
    reveal: async (seq: number, pos: number) => void record('reveal', { seq, pos }),
    open: async () => {},
    // quick search bar: the same fake index, a few rows; calls are recorded on window.__quick for the browser tests
    quickSearch: async (query: string, f: SearchFilters): Promise<QuickReply> => {
      const r = await mock.api.search({ ...f, query, sort: 'none', desc: false });
      record('search', { query, f });
      return { seq: r.seq, rows: r.rows.slice(0, 8), known: r.known, complete: r.complete };
    },
    facets: async (query: string, f: SearchFilters): Promise<FacetsReply> => {
      const r = await mock.api.search({ ...f, query, sort: 'none', desc: false });
      record('facets', { query, f });
      const n = r.known;
      return { total: n, folders: [['C:\\Users\\Demo\\report', Math.round(n * 0.4)], ['C:\\Users\\Demo\\holiday', Math.round(n * 0.3)], ['C:\\Users\\Demo\\my docs', Math.round(n * 0.2)]], kinds: [[5, Math.round(n * 0.5)], [2, Math.round(n * 0.3)], [0, Math.round(n * 0.1)]], years: [[2025, Math.round(n * 0.6)], [2024, Math.round(n * 0.4)]] };
    },
    probe: async (variants: { query: string; filters: SearchFilters }[]): Promise<number[]> => {
      const keep = [current, seq];
      const out: number[] = [];
      probing = true;
      for (const v of variants) out.push((await mock.api.search({ ...v.filters, query: v.query, sort: 'none', desc: false })).known);
      probing = false;
      [current, seq] = keep as [number[], number];
      return out;
    },
    copySelection: async (seq: number, positions: number[], kind: string) => {
      record('copy', { seq, positions, kind });
      return positions.length;
    },
    exportResults: async (seq: number, format: string, target: string): Promise<ExportReply> => {
      record('export', { seq, format, target });
      return { count: 200_000, truncated: true, file: target === 'file' ? 'C:\\Users\\Demo\\Buster results.csv' : null };
    },
    quickAct: async (seq: number, pos: number, action: string) => void record('act', { seq, pos, action }),
    quickTake: async () => {
      const q = quickPending;
      quickPending = null;
      return q;
    },
    quickHide: async () => void record('hide', {}),
    quickResize: async (height: number) => void record('resize', { height }),
    quickToMain: async (query: string) => void record('toMain', { query }),
    relaunchElevated: async () => {},
    serviceInfo: async (): Promise<ServiceInfo> => ({ ...mockService }),
    serviceSetup: async (install: boolean): Promise<ServiceInfo> => {
      record('servicesetup', { install });
      Object.assign(mockService, { installed: install, running: install, path: install ? 'C:\\Program Files\\Buster\\Buster.exe' : '', thisCopy: install });
      return { ...mockService };
    },
  },
  on: {
    status: async (f: (s: Status) => void) => {
      statusListeners.push(f);
      return () => {
        statusListeners.splice(statusListeners.indexOf(f), 1);
      };
    },
    count: async (f: (c: { seq: number; total: number }) => void) => {
      listeners.count.push(f);
      return () => {};
    },
    contentProgress: async (f: (p: ContentProgress) => void) => {
      listeners.content.push(f);
      return () => {};
    },
    indexChanged: async (f: () => void) => {
      void f;
      return () => {};
    },
    volumes: async (f: (v: VolumeInfo[]) => void) => {
      void f;
      return () => {};
    },
    quickShow: async (f: () => void) => {
      // test hook: window.__mockQuickShow('text') behaves like pressing the shortcut
      (window as unknown as { __mockQuickShow: (q?: string) => void }).__mockQuickShow = (q) => {
        quickPending = q ?? null;
        f();
      };
      return () => {};
    },
    runQuery: async (f: (q: string) => void) => {
      (window as unknown as { __mockRunQuery: (q: string) => void }).__mockRunQuery = f;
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
    paused: async (f: (p: boolean) => void) => {
      void f;
      return () => {};
    },
  },
  thumb: (s: number, pos: number, px: number) => svg(current[pos] ?? 0, px),
};
