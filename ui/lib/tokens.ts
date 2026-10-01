// The search box understands `key:value` filters next to plain words, for example `kind:pdf size:>10mb modified:7d in:downloads`.
// Pure functions without imports, so the same code serves the main window and the quick search bar.

export type Chip = { index: number; raw: string; title: string };
export type Parsed = {
  /** What is left for the name and path search (quotes kept: the backend reads them). */
  text: string;
  /** Type filter ids: folders photos videos audio pdf word excel ppt code archives apps. */
  kinds: string[];
  exts: string[];
  minSize?: number;
  maxSize?: number;
  afterMs?: number;
  beforeMs?: number;
  createdAfterMs?: number;
  createdBeforeMs?: number;
  attrAll: number;
  attrAny: number;
  attrNone: number;
  /** Texts a file must contain (`content:`); needs Settings, General, Search inside files. */
  content: string[];
  /** One per recognised filter; removing it means removing the token at `index`. */
  chips: Chip[];
  /** Filters with a key we know but a value that makes no sense. */
  bad: { index: number; raw: string; why: string }[];
};

const DAY = 86_400_000;

/** Split on whitespace outside double quotes; the quotes stay in the pieces. */
export function splitTokens(input: string): string[] {
  const out: string[] = [];
  let cur = '';
  let quoted = false;
  for (const c of input) {
    if (c === '"') {
      quoted = !quoted;
      cur += c;
    } else if (!quoted && /\s/.test(c)) {
      if (cur) out.push(cur);
      cur = '';
    } else cur += c;
  }
  if (cur) out.push(cur);
  return out;
}

/** The words of the search text that match file names, for highlighting: no path, `!not` or `regex:` terms, no quotes, and `a|b` or a pattern cut into its plain pieces. */
export function nameTerms(text: string): string[] {
  return splitTokens(text)
    .filter((t) => !/[\\/]/.test(t) && !t.startsWith('!') && !/^regex:/i.test(t))
    .flatMap((t) => t.replace(/"/g, '').split(/[|*?]/))
    .filter(Boolean);
}

/** The input without token number `index`. */
export function removeToken(input: string, index: number): string {
  return splitTokens(input)
    .filter((_, i) => i !== index)
    .join(' ');
}

const KINDS: Record<string, string> = {
  folder: 'folders', folders: 'folders', dir: 'folders', directory: 'folders',
  photo: 'photos', photos: 'photos', image: 'photos', images: 'photos', picture: 'photos', pictures: 'photos',
  video: 'videos', videos: 'videos', movie: 'videos', movies: 'videos',
  audio: 'audio', music: 'audio', sound: 'audio', sounds: 'audio',
  pdf: 'pdf',
  word: 'word', doc: 'word', docs: 'word', document: 'word', documents: 'word',
  excel: 'excel', sheet: 'excel', sheets: 'excel', spreadsheet: 'excel', spreadsheets: 'excel',
  ppt: 'ppt', powerpoint: 'ppt', slides: 'ppt', presentation: 'ppt', presentations: 'ppt',
  code: 'code', text: 'code',
  archive: 'archives', archives: 'archives', zip: 'archives',
  app: 'apps', apps: 'apps', exe: 'apps', program: 'apps', programs: 'apps',
};

const UNIT: Record<string, number> = { b: 1, kb: 1024, mb: 1024 ** 2, gb: 1024 ** 3, tb: 1024 ** 4 };

function bytes(s: string): number | undefined {
  const m = /^(\d+(?:\.\d+)?)\s*(b|kb|mb|gb|tb)?$/i.exec(s.trim());
  return m ? Math.round(parseFloat(m[1]) * UNIT[(m[2] ?? 'b').toLowerCase()]) : undefined;
}

/** `>10mb` `>=1gb` `<100kb` `1mb..5mb` `empty` */
function parseSize(v: string): { min?: number; max?: number } | undefined {
  if (v.toLowerCase() === 'empty') return { max: 0 };
  let m = /^(.+?)\.\.(.+)$/.exec(v);
  if (m) {
    const [a, b] = [bytes(m[1]), bytes(m[2])];
    return a === undefined || b === undefined || a > b ? undefined : { min: a, max: b };
  }
  m = /^(>=|<=|>|<)(.+)$/.exec(v);
  const n = m ? bytes(m[2]) : undefined;
  if (!m || n === undefined) return undefined;
  switch (m[1]) {
    case '>': return { min: n + 1 };
    case '>=': return { min: n };
    case '<': return n > 0 ? { max: n - 1 } : undefined;
    default: return { max: n };
  }
}

/** Start of a calendar period named by `2025`, `2025-03` or `2025-03-14`: [start, end) in local time. */
function period(s: string): [number, number] | undefined {
  const m = /^(\d{4})(?:-(\d{1,2}))?(?:-(\d{1,2}))?$/.exec(s.trim());
  if (!m) return undefined;
  const [y, mo, d] = [Number(m[1]), m[2] ? Number(m[2]) : 0, m[3] ? Number(m[3]) : 0];
  if ((m[2] && (mo < 1 || mo > 12)) || (m[3] && (d < 1 || d > 31))) return undefined;
  const start = new Date(y, mo ? mo - 1 : 0, d || 1);
  if (m[2] && start.getMonth() !== mo - 1) return undefined;
  if (m[3] && start.getDate() !== d) return undefined;
  const end = new Date(start);
  if (m[3]) end.setDate(end.getDate() + 1);
  else if (m[2]) end.setMonth(end.getMonth() + 1);
  else end.setFullYear(end.getFullYear() + 1);
  return [start.getTime(), end.getTime()];
}

function ago(now: number, n: number, unit: string): number {
  const d = new Date(now);
  if (unit === 'h') return now - n * 3_600_000;
  if (unit === 'd') return now - n * DAY;
  if (unit === 'w') return now - n * 7 * DAY;
  if (unit === 'm') d.setMonth(d.getMonth() - n);
  else d.setFullYear(d.getFullYear() - n);
  return d.getTime();
}

/** `today` `yesterday` `thisweek` `lastmonth` ... `7d` `<30d` `>1y` (ages) `2025` `2025-03` `2025-01..2025-03` `>2025-06-01` */
function parseDate(v: string, now: number): { after?: number; before?: number } | undefined {
  const lower = v.toLowerCase();
  const midnight = new Date(now);
  midnight.setHours(0, 0, 0, 0);
  const today = midnight.getTime();
  const monday = today - ((midnight.getDay() + 6) % 7) * DAY;
  const month = (shift: number) => new Date(midnight.getFullYear(), midnight.getMonth() + shift, 1).getTime();
  const year = (shift: number) => new Date(midnight.getFullYear() + shift, 0, 1).getTime();
  const named: Record<string, { after: number; before?: number }> = {
    today: { after: today },
    yesterday: { after: today - DAY, before: today - 1 },
    thisweek: { after: monday },
    lastweek: { after: monday - 7 * DAY, before: monday - 1 },
    thismonth: { after: month(0) },
    lastmonth: { after: month(-1), before: month(0) - 1 },
    thisyear: { after: year(0) },
    lastyear: { after: year(-1), before: year(0) - 1 },
  };
  if (named[lower]) return named[lower];

  let m = /^([<>]?)(\d+)(h|d|w|m|y)$/.exec(lower);
  if (m) {
    const t = ago(now, Number(m[2]), m[3]);
    return m[1] === '>' ? { before: t } : { after: t }; // an age: `>1y` = older than a year, `7d` = within 7 days
  }
  m = /^(.+?)\.\.(.+)$/.exec(v);
  if (m) {
    const [a, b] = [period(m[1]), period(m[2])];
    return a && b && a[0] < b[1] ? { after: a[0], before: b[1] - 1 } : undefined;
  }
  m = /^(>=|<=|>|<)(.+)$/.exec(v);
  if (m) {
    const p = period(m[2]);
    if (!p) return undefined;
    switch (m[1]) {
      case '>': return { after: p[1] };
      case '>=': return { after: p[0] };
      case '<': return { before: p[0] - 1 };
      default: return { before: p[1] - 1 };
    }
  }
  const p = period(v);
  return p ? { after: p[0], before: p[1] - 1 } : undefined;
}

const ATTR: Record<string, number> = { readonly: 0x1, hidden: 0x2, system: 0x4, link: 0x400, compressed: 0x800, encrypted: 0x4000 };
/** Offline, recall on open, recall on data access: the content is in the cloud, not on this PC. */
const CLOUD = 0x1000 | 0x4_0000 | 0x40_0000;
const DIRECTORY = 0x10;

const KEYS: Record<string, string> = {
  kind: 'kind', type: 'kind', ext: 'ext', size: 'size',
  modified: 'modified', dm: 'modified', created: 'created', dc: 'created',
  in: 'in', path: 'in', is: 'is', content: 'content', contains: 'content',
};

const unquote = (s: string) => s.replace(/"/g, '');

/**
 * Pull the filters out of the search text. `ignoreLast` leaves a half-typed last token alone (no complaint while typing).
 * `now` is a parameter so tests can fix the clock.
 */
export function parseTokens(input: string, ignoreLast = false, now = Date.now()): Parsed {
  const out: Parsed = { text: '', kinds: [], exts: [], attrAll: 0, attrAny: 0, attrNone: 0, content: [], chips: [], bad: [] };
  const words: string[] = [];
  const raws = splitTokens(input);
  const intersect = (cur: number | undefined, v: number | undefined, pick: (a: number, b: number) => number) =>
    v === undefined ? cur : cur === undefined ? v : pick(cur, v);

  raws.forEach((raw, index) => {
    const m = /^(!?)([a-z]+):(.*)$/i.exec(raw);
    const key = m && KEYS[m[2].toLowerCase()];
    if (!m || !key || /^[\\/]/.test(m[3])) return void words.push(raw); // plain word, or a path such as c:\users
    const [neg, val] = [m[1] === '!', unquote(m[3]).trim()];
    const last = index === raws.length - 1;
    const bad = (why: string) => {
      if (!(ignoreLast && last)) out.bad.push({ index, raw, why });
    };
    if (!val) return; // `size:` while typing
    if (neg && key !== 'is') return bad('! works with is: only');
    const chip = (title: string) => out.chips.push({ index, raw, title });

    switch (key) {
      case 'kind': {
        const ids = val.split(',').map((v) => KINDS[v.toLowerCase()]);
        if (ids.some((i) => !i)) return bad('unknown type');
        out.kinds.push(...ids);
        return chip(`Type: ${val}`);
      }
      case 'ext': {
        const exts = val.split(',').map((e) => e.trim().replace(/^\./, '').toLowerCase());
        if (exts.some((e) => !/^[a-z0-9_+-]{1,16}$/.test(e))) return bad('extensions are letters and digits');
        out.exts.push(...exts);
        return chip(`Extension: ${exts.join(', ')}`);
      }
      case 'size': {
        const r = parseSize(val);
        if (!r) return bad('try size:>10mb, size:<100kb, size:1mb..5mb or size:empty');
        out.minSize = intersect(out.minSize, r.min, Math.max);
        out.maxSize = intersect(out.maxSize, r.max, Math.min);
        return chip(`Size ${val}`);
      }
      case 'modified':
      case 'created': {
        const r = parseDate(val, now);
        if (!r) return bad('try today, 7d, >1y, thismonth, 2025 or 2025-01..2025-03');
        if (key === 'modified') {
          out.afterMs = intersect(out.afterMs, r.after, Math.max);
          out.beforeMs = intersect(out.beforeMs, r.before, Math.min);
        } else {
          out.createdAfterMs = intersect(out.createdAfterMs, r.after, Math.max);
          out.createdBeforeMs = intersect(out.createdBeforeMs, r.before, Math.min);
        }
        return chip(`${key === 'modified' ? 'Modified' : 'Created'}: ${val}`);
      }
      case 'content': {
        out.content.push(val);
        return chip(`Inside the file: ${val}`);
      }
      case 'in': {
        const p = unquote(m[3]).replace(/\//g, '\\').replace(/^\\+|\\+$/g, '').trim();
        if (!p) return bad('name a folder');
        const term = `${/^[a-z]:/i.test(p) ? '' : '\\'}${p}\\`;
        words.push(/\s/.test(term) ? `"${term}"` : term);
        return chip(`Inside a folder named ${p}`);
      }
      default: {
        // is:
        const v = val.toLowerCase();
        if (v === 'cloud' || v === 'local') {
          const cloud = (v === 'cloud') !== neg;
          if (cloud) out.attrAny |= CLOUD;
          else out.attrNone |= CLOUD;
          return chip(cloud ? 'Only in the cloud, not on this PC' : 'Stored on this PC');
        }
        if (v === 'folder' || v === 'dir') {
          if (neg) out.attrNone |= DIRECTORY;
          else out.kinds.push('folders');
          return chip(neg ? 'Files only' : 'Folders only');
        }
        if (v === 'file') {
          if (neg) out.kinds.push('folders');
          else out.attrNone |= DIRECTORY;
          return chip(neg ? 'Folders only' : 'Files only');
        }
        const bit = ATTR[v];
        if (!bit) return bad('hidden, system, readonly, compressed, encrypted, link, cloud, local, folder or file');
        if (neg) out.attrNone |= bit;
        else out.attrAll |= bit;
        return chip(`${neg ? 'Not ' : ''}${v}`);
      }
    }
  });
  out.text = words.join(' ');
  out.kinds = [...new Set(out.kinds)];
  out.exts = [...new Set(out.exts)];
  return out;
}

export type Suggestion = { insert: string; label: string; hint: string };

export const EXAMPLES: [string, string][] = [
  ['kind:pdf', 'only PDFs'],
  ['modified:7d', 'changed in the last 7 days'],
  ['size:>100mb', 'larger than 100 MB'],
  ['in:downloads', 'inside a folder named downloads'],
  ['created:2025', 'created in 2025'],
  ['is:hidden', 'hidden files'],
  ['*.pdf|*.docx', 'either pattern, whole name'],
  ['report !draft', 'leave out a word'],
];

const KEY_HINTS: [string, string][] = [
  ['kind:', 'type of file: pdf, photos, videos ...'],
  ['ext:', 'file extension: ext:epub,mobi'],
  ['size:', 'size: >10mb, <100kb, 1mb..5mb, empty'],
  ['modified:', 'last changed: today, 7d, >1y, 2025'],
  ['created:', 'created: today, 7d, >1y, 2025'],
  ['in:', 'inside a folder with this name'],
  ['is:', 'hidden, readonly, cloud, folder ...'],
  ['regex:', 'regular expression on the name'],
  ['content:', 'text inside the file (turn it on in Settings)'],
];

const VALUES: Record<string, [string, string][]> = {
  kind: [['folders', 'folders'], ['photos', 'pictures'], ['videos', 'movies'], ['audio', 'music'], ['pdf', 'PDF documents'], ['word', 'Word documents'], ['excel', 'spreadsheets'], ['ppt', 'presentations'], ['code', 'text and code'], ['archives', 'zip and similar'], ['apps', 'programs']],
  size: [['>1mb', 'over 1 MB'], ['>10mb', 'over 10 MB'], ['>100mb', 'over 100 MB'], ['>1gb', 'over 1 GB'], ['<100kb', 'under 100 KB'], ['empty', 'zero bytes']],
  modified: [['today', 'since midnight'], ['yesterday', 'yesterday'], ['7d', 'last 7 days'], ['30d', 'last 30 days'], ['1y', 'last year'], ['>1y', 'older than a year'], ['thisweek', 'this week'], ['lastmonth', 'last month']],
  created: [['today', 'since midnight'], ['yesterday', 'yesterday'], ['7d', 'last 7 days'], ['30d', 'last 30 days'], ['1y', 'last year'], ['>1y', 'older than a year'], ['thisweek', 'this week'], ['lastmonth', 'last month']],
  is: [['hidden', 'hidden'], ['system', 'system'], ['readonly', 'read-only'], ['compressed', 'compressed'], ['encrypted', 'encrypted'], ['link', 'links and junctions'], ['cloud', 'only in the cloud'], ['local', 'on this PC'], ['folder', 'folders'], ['file', 'files']],
};

/** Completions for the token being typed at the end of the input. `folders` are names for `in:`. */
export function suggest(input: string, folders: string[] = []): Suggestion[] {
  if (!input || /\s$/.test(input)) return [];
  const last = splitTokens(input).pop() ?? '';
  const neg = last.startsWith('!') ? '!' : '';
  const body = last.slice(neg.length);
  const colon = body.indexOf(':');
  if (colon < 0) {
    if (!body || neg) return [];
    return KEY_HINTS.filter(([k]) => k.startsWith(body.toLowerCase()) && k !== body.toLowerCase()).map(([k, hint]) => ({ insert: k, label: k, hint }));
  }
  const key = KEYS[body.slice(0, colon).toLowerCase()];
  const partial = body.slice(colon + 1).toLowerCase();
  const list: [string, string][] = key === 'in' ? folders.map((f) => [f, 'folder']) : (VALUES[key ?? ''] ?? []);
  return list
    .filter(([v]) => v.toLowerCase().startsWith(partial) && v.toLowerCase() !== partial)
    .map(([v, hint]) => ({ insert: `${neg}${body.slice(0, colon + 1)}${/\s/.test(v) ? `"${v}"` : v} `, label: `${body.slice(0, colon + 1)}${v}`, hint }));
}

/** Replace the last token of `input` with a suggestion's text. */
export function applySuggestion(input: string, s: Suggestion): string {
  const toks = splitTokens(input);
  toks.pop();
  return [...toks, ''].join(' ') + s.insert;
}

const SIZE_TOKEN: Record<string, string> = { gt1m: 'size:>1mb', gt10m: 'size:>10mb', gt100m: 'size:>100mb', gt1g: 'size:>1gb', lt100k: 'size:<100kb' };
const DATE_TOKEN: Record<string, string> = { today: 'modified:today', '7d': 'modified:7d', '30d': 'modified:30d', year: 'modified:1y', old: 'modified:>1y' };

/**
 * The search text with what the Type, size and date menus say written out as filters, so a search can be saved, run
 * again, or typed into the quick bar as one piece of text. `types` are Type menu ids: `photos`, `c:<id>` (a custom
 * type, from `customTypes`) and `x:<ext>`.
 */
export function fullQuery(query: string, types: string[], customTypes: { id: string; extensions: string[] }[], sizeId: string, dateId: string): string {
  const kinds = types.filter((t) => !t.startsWith('c:') && !t.startsWith('x:'));
  const exts = types.flatMap((t) => (t.startsWith('x:') ? [t.slice(2)] : t.startsWith('c:') ? (customTypes.find((c) => c.id === t.slice(2))?.extensions ?? []) : []));
  return [
    query.trim(),
    kinds.length ? `kind:${kinds.join(',')}` : '',
    exts.length ? `ext:${[...new Set(exts)].join(',')}` : '',
    SIZE_TOKEN[sizeId] ?? '',
    DATE_TOKEN[dateId] ?? '',
  ]
    .filter(Boolean)
    .join(' ');
}
