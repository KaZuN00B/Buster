'use client';
import {
  AppWindow, ArrowDown, ArrowUp, FileArchive, FileAudio, FileCode, FileImage, FileSpreadsheet, FileText, FileVideo, Folder, FolderOpen, LayoutGrid, List,
  PanelRight, Presentation, Search, Settings2, Tag, X, Copy, Files, ChevronDown, Check, ListFilter, SlidersHorizontal, Star, Download,
} from 'lucide-react';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { api, KIND, on, PAGE, thumbUrl, type ContentProgress, type Row, type SearchArgs, type SearchReply, type SortKey, type Status, type VolumeInfo } from '../lib/api';
import { FILTER_KINDS, tokenFilters } from '../lib/kinds';
import { describeRules } from '../lib/rules';
import { applySuggestion, fullQuery, parseTokens, removeToken, splitTokens, suggest } from '../lib/tokens';
import { formatDate, formatInt, formatSize, highlight } from '../lib/format';
import { ROW_HEIGHT, useSettings } from '../lib/settings';
import { AboutDialog, FileTypesDialog, SettingsDialog, ShortcutsDialog, type Tab } from './dialogs';
import { NoResults, type Relax } from './norecovery';
import { DuplicatesView } from './duplicates';
import { FacetBar } from './facets';
import { ActivityDialog, CheckPathDialog } from './trust';
import { LibraryDialog } from './library';
import { RenameDialog, TrashDialog } from './changes';
import { PopMenu, type MenuItem } from './menus';
import { QueryHints, useFolderNames, type SearchMemory } from './hints';
import { KineticHeading } from './screens';
import { SetupWizard } from './setup';
import { GridView, KindIcon, ListView } from './view';

const FILTERS = [
  { id: 'folders', label: 'Folders', icon: Folder, kinds: FILTER_KINDS.folders },
  { id: 'photos', label: 'Photos', icon: FileImage, kinds: FILTER_KINDS.photos },
  { id: 'videos', label: 'Videos', icon: FileVideo, kinds: FILTER_KINDS.videos },
  { id: 'audio', label: 'Audio', icon: FileAudio, kinds: FILTER_KINDS.audio },
  { id: 'pdf', label: 'PDF', icon: FileText, kinds: FILTER_KINDS.pdf },
  { id: 'word', label: 'Word', icon: FileText, kinds: FILTER_KINDS.word },
  { id: 'excel', label: 'Excel', icon: FileSpreadsheet, kinds: FILTER_KINDS.excel },
  { id: 'ppt', label: 'PowerPoint', icon: Presentation, kinds: FILTER_KINDS.ppt },
  { id: 'code', label: 'Text & code', icon: FileCode, kinds: FILTER_KINDS.code },
  { id: 'archives', label: 'Archives', icon: FileArchive, kinds: FILTER_KINDS.archives },
  { id: 'apps', label: 'Apps', icon: AppWindow, kinds: FILTER_KINDS.apps },
] as const;

const MIN_THUMB = 16;
const MAX_THUMB = 320;
const LIST_MAX = 40; // at or below this size the view is the details list, above it the thumbnail grid (like Explorer)
const clamp = (n: number) => Math.max(MIN_THUMB, Math.min(MAX_THUMB, Math.round(n)));

type Dialog = null | 'settings' | 'types' | 'about' | 'shortcuts' | 'setup' | 'check' | 'activity' | 'library';

const SIZES: [string, string][] = [['any', 'Any size'], ['gt1m', 'Over 1 MB'], ['gt10m', 'Over 10 MB'], ['gt100m', 'Over 100 MB'], ['gt1g', 'Over 1 GB'], ['lt100k', 'Under 100 KB']];
const DATES: [string, string][] = [['any', 'Any date'], ['today', 'Today'], ['7d', 'Last 7 days'], ['30d', 'Last 30 days'], ['year', 'Last year'], ['old', 'Older than a year']];
const MB = 1_048_576;

function sizeRange(id: string): Pick<SearchArgs, 'minSize' | 'maxSize'> {
  switch (id) {
    case 'gt1m': return { minSize: MB };
    case 'gt10m': return { minSize: 10 * MB };
    case 'gt100m': return { minSize: 100 * MB };
    case 'gt1g': return { minSize: 1024 * MB };
    case 'lt100k': return { minSize: 1, maxSize: 102_400 };
    default: return {};
  }
}

function dateRange(id: string): Pick<SearchArgs, 'afterMs' | 'beforeMs'> {
  const now = Date.now();
  const day = 86_400_000;
  const midnight = new Date().setHours(0, 0, 0, 0);
  switch (id) {
    case 'today': return { afterMs: midnight };
    case '7d': return { afterMs: now - 7 * day };
    case '30d': return { afterMs: now - 30 * day };
    case 'year': return { afterMs: now - 365 * day };
    case 'old': return { beforeMs: now - 365 * day };
    default: return {};
  }
}

type Latest = { query: string; sort: SortKey; desc: boolean; mask: number; exts: string[]; sizeF: string; dateF: string; hideHidden: boolean };

/** Everything that decides a search: the text with its typed filters, the dropdowns and the settings. */
function argsFor(c: Latest): SearchArgs {
  const p = parseTokens(c.query, !/\s$/.test(c.query));
  const f = tokenFilters(p, { kinds: c.mask, exts: c.exts, hideHidden: c.hideHidden, ...sizeRange(c.sizeF), ...dateRange(c.dateF) });
  return { ...f, query: p.text, sort: c.sort, desc: c.desc };
}

/** A search that restricts nothing lists every file: not worth suggesting. */
const restrictsNothing = (a: SearchArgs) =>
  !a.query.trim() && !a.kinds && !a.exts.length && a.minSize === undefined && a.maxSize === undefined && a.afterMs === undefined && a.beforeMs === undefined && a.createdAfterMs === undefined && a.createdBeforeMs === undefined && !a.attrAll && !a.attrAny && !a.attrNone;

export function SearchScreen({ status }: { status: Status }) {
  const { settings, update } = useSettings();
  const [query, setQuery] = useState('');
  // filter ids: built-in "photos", custom type "c:<id>", one-off extension "x:<ext>"
  const [filters, setFilters] = useState<string[]>([]);
  const [reply, setReply] = useState<SearchReply | null>(null);
  const [total, setTotal] = useState<number | null>(null);
  /** A search inside files that is still reading, or just finished. */
  const [reading, setReading] = useState<ContentProgress | null>(null);
  const [sel, setSel] = useState(-1);
  const [, bump] = useState(0);
  const [lat, setLat] = useState<{ p50: number; p95: number } | null>(null);
  const [zoomHint, setZoomHint] = useState('');
  const [dialog, setDialog] = useState<Dialog>(null);
  /** Rename or delete in progress: what to change, named by list position (the backend knows the paths). */
  const [change, setChange] = useState<{ kind: 'rename'; pos: number; name: string } | { kind: 'trash'; pos: number[]; names: string[] } | null>(null);
  const [sizeF, setSizeF] = useState('any');
  const [dateF, setDateF] = useState('any');
  const [view, setView] = useState<'files' | 'dups'>('files');
  const [vols, setVols] = useState<VolumeInfo[]>([]);
  const [focused, setFocused] = useState(false);
  const [relax, setRelax] = useState<Relax[]>([]);
  const [facetsOpen, setFacetsOpen] = useState(false);
  const [picked, setPicked] = useState<ReadonlySet<number>>(new Set());
  const anchor = useRef(0);
  const [menu, setMenu] = useState<{ x: number; y: number; items: MenuItem[] } | null>(null);
  const [notice, setNotice] = useState('');
  const [paused, setPausedState] = useState(false);
  const noticeTimer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const histIdx = useRef(-1); // Alt+Up/Down walk through the history; -1 = the text being typed
  const draft = useRef('');
  const [settingsTab, setSettingsTab] = useState<Tab>('appearance');
  const folders = useFolderNames();
  const parsed = useMemo(() => parseTokens(query, !/\s$/.test(query)), [query]);
  // the whole search as one text: the box plus what the Type, size and date menus say
  const current = fullQuery(query, filters, settings.customTypes, sizeF, dateF);
  useEffect(() => {
    void api.getVolumes().then(setVols);
    const sub = on.volumes(setVols);
    return () => void sub.then((u) => u());
  }, []);

  const { thumb, showPreview: preview } = settings;
  const { key: sort, desc } = settings.sort;
  const grid = thumb > LIST_MAX;
  const rowH = ROW_HEIGHT[settings.density];

  const mask = useMemo(() => FILTERS.filter((f) => filters.includes(f.id)).reduce((m, f) => f.kinds.reduce((mm, k) => mm | (1 << k), m), 0), [filters]);
  const exts = useMemo(() => {
    const out = new Set<string>();
    for (const f of filters) {
      if (f.startsWith('x:')) out.add(f.slice(2));
      else if (f.startsWith('c:')) settings.customTypes.find((t) => t.id === f.slice(2))?.extensions.forEach((e) => out.add(e));
    }
    return [...out];
  }, [filters, settings.customTypes]);

  const pages = useRef(new Map<number, Row[]>());
  const inflight = useRef(new Set<number>());
  const reqId = useRef(0);
  const seqRef = useRef(0);
  const counts = useRef(new Map<number, number>());
  const samples = useRef<number[]>([]);
  const hideHidden = !settings.general.showHidden;
  const latest = useRef<Latest>({ query, sort, desc, mask, exts, sizeF, dateF, hideHidden });
  latest.current = { query, sort, desc, mask, exts, sizeF, dateF, hideHidden };
  const inputRef = useRef<HTMLInputElement>(null);
  const panelRef = useRef<HTMLDivElement>(null);
  const scrollFn = useRef<(i: number) => void>(() => {});
  const colsRef = useRef(1);

  const run = useCallback(async (a: SearchArgs, t0: number, live = false) => {
    if (live && a.content?.length) return; // the index changes all the time; do not restart a search that reads files
    const id = ++reqId.current;
    setReading(null);
    try {
      const r = await api.search(a);
      if (id !== reqId.current) return; // a newer keystroke superseded this search
      pages.current = new Map([[0, r.rows]]);
      inflight.current.clear();
      seqRef.current = r.seq;
      setReply(r);
      setTotal(r.complete ? r.known : (counts.current.get(r.seq) ?? null));
      if (live) return; // background refresh from the journal: keep selection, skip latency sampling
      setSel(-1);
      setPicked(new Set());
      requestAnimationFrame(() =>
        requestAnimationFrame(() => {
          const a = samples.current;
          a.push(performance.now() - t0); // keystroke -> painted rows
          if (a.length > 200) a.shift();
          if (a.length % 5 === 0) {
            const sorted = [...a].sort((x, y) => x - y);
            setLat({ p50: sorted[Math.floor(sorted.length * 0.5)], p95: sorted[Math.floor(sorted.length * 0.95)] });
          }
        }),
      );
    } catch {
      /* index not ready or query rejected: keep the previous list */
    }
  }, []);

  const rerun = useCallback(
    (over: Partial<{ query: string; sort: SortKey; desc: boolean; mask: number; exts: string[]; sizeF: string; dateF: string }> = {}, live = false) => {
      return run(argsFor({ ...latest.current, ...over }), performance.now(), live);
    },
    [run],
  );

  // push channels: exact totals, journal changes, native menu
  const menuHandler = useRef<(id: string) => void>(() => {});
  const queryHandler = useRef<(q: string) => void>(() => {});
  const onQueryRef = useRef<(q: string) => void>(() => {});
  const changeFiltersRef = useRef<(f: string[]) => void>(() => {});
  const changeSizeRef = useRef<(id: string) => void>(() => {});
  const changeDateRef = useRef<(id: string) => void>(() => {});
  useEffect(() => {
    const subs = [
      on.count(({ seq, total }) => {
        // a fast count can arrive before the search reply that names its seq: stash it, the reply picks it up
        counts.current.set(seq, total);
        if (counts.current.size > 8) counts.current.delete(counts.current.keys().next().value as number);
        if (seq === seqRef.current) setTotal(total);
      }),
      on.contentProgress((p) => {
        if (p.seq !== seqRef.current) return;
        setReading(p);
        setReply((r) => (r && r.seq === p.seq ? { ...r, known: Math.max(r.known, p.matches), complete: p.finished } : r));
        // pages that were cached while still filling would stay short: forget them so they load again
        const keep = new Map([...pages.current].filter(([i, rows]) => rows.length === PAGE && i * PAGE + PAGE <= p.matches));
        pages.current = keep;
        inflight.current.clear();
        bump((n) => n + 1);
      }),
      on.indexChanged(() => void rerun({}, true)),
      on.menu((id) => menuHandler.current(id)),
      on.runQuery((q) => queryHandler.current(q)),
      on.paused(setPausedState),
    ];
    void api.getPaused().then(setPausedState);
    // On start, list everything (name order) instead of an empty box. Listeners are registered first so the
    // exact total of this first search is not missed.
    void Promise.all(subs).then(() => void rerun());
    return () => subs.forEach((p) => p.then((u) => u()));
  }, [rerun]);

  const firstHidden = useRef(true);
  useEffect(() => {
    if (firstHidden.current) firstHidden.current = false;
    else void rerun({}, true);
  }, [hideHidden, rerun]);

  useEffect(() => {
    inputRef.current?.focus();
    const f = () => inputRef.current?.focus();
    window.addEventListener('focus', f);
    return () => window.removeEventListener('focus', f);
  }, []);

  // Ctrl + mouse wheel (or trackpad pinch) and Ctrl +/-/0 scale the thumbnails, like Explorer
  const thumbRef = useRef(thumb);
  useEffect(() => void (thumbRef.current = thumb), [thumb]);
  const hintTimer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const zoom = useCallback(
    (f: (t: number) => number) => {
      const t = clamp(f(thumbRef.current));
      thumbRef.current = t;
      update({ thumb: t });
      setZoomHint(t > LIST_MAX ? `${t} px thumbnails` : 'Details');
      clearTimeout(hintTimer.current);
      hintTimer.current = setTimeout(() => setZoomHint(''), 900);
    },
    [update],
  );
  const zoomIn = () => zoom((t) => (t <= LIST_MAX ? 96 : t * 1.15));
  const zoomOut = () => zoom((t) => (t <= 96 ? LIST_MAX : t / 1.15));
  useEffect(() => {
    const el = panelRef.current;
    const wheel = (e: WheelEvent) => {
      if (!e.ctrlKey) return;
      e.preventDefault();
      zoom((t) => {
        const next = t * Math.exp(-e.deltaY * 0.0018);
        return t <= LIST_MAX && next > t ? LIST_MAX + 40 : t > LIST_MAX && next <= LIST_MAX + 6 && next < t ? LIST_MAX : next; // jump between details and first grid size
      });
    };
    const key = (e: KeyboardEvent) => {
      if (!e.ctrlKey || e.altKey) return;
      if (e.key === '=' || e.key === '+') (e.preventDefault(), zoomIn());
      else if (e.key === '-') (e.preventDefault(), zoomOut());
      else if (e.key === '0') (e.preventDefault(), zoom(() => 20));
    };
    el?.addEventListener('wheel', wheel, { passive: false });
    window.addEventListener('keydown', key);
    return () => {
      el?.removeEventListener('wheel', wheel);
      window.removeEventListener('keydown', key);
    };
  }, [zoom]); // eslint-disable-line react-hooks/exhaustive-deps

  const count = reply ? Math.max(reply.known, total ?? 0) : 0;
  const skipped = useMemo(() => describeRules(settings, vols), [settings, vols]);
  useEffect(() => {
    if (!reply || count === 0 || !current) return;
    const id = setTimeout(() => remember(current), 2500); // a search that stayed on screen counts as one the user ran
    return () => clearTimeout(id);
  }, [reply?.seq, current]); // eslint-disable-line react-hooks/exhaustive-deps
  const nothing = !!reply && count === 0 && (reply.complete || total !== null);

  // When a search finds nothing, count what a few relaxed versions of it would find (no search state is touched).
  useEffect(() => {
    if (!nothing) return setRelax([]);
    const c = latest.current;
    const chipAt = new Set(parseTokens(c.query, false).chips.map((x) => x.index));
    const bad = new Set(parseTokens(c.query, false).bad.map((x) => x.index));
    const items: { label: string; c: Latest; apply: () => void }[] = [];
    splitTokens(c.query).forEach((raw, i) => {
      const q2 = removeToken(c.query, i);
      const word = !chipAt.has(i) && !bad.has(i);
      items.push({ label: word ? `without “${raw.replace(/"/g, '')}”` : `without ${raw}`, c: { ...c, query: q2 }, apply: () => onQueryRef.current(q2) });
    });
    if (c.mask || c.exts.length) items.push({ label: 'without the Type filter', c: { ...c, mask: 0, exts: [] }, apply: () => changeFiltersRef.current([]) });
    if (c.sizeF !== 'any') items.push({ label: 'with any size', c: { ...c, sizeF: 'any' }, apply: () => changeSizeRef.current('any') });
    if (c.dateF !== 'any') items.push({ label: 'with any date', c: { ...c, dateF: 'any' }, apply: () => changeDateRef.current('any') });
    if (c.hideHidden) items.push({ label: 'including hidden and system files', c: { ...c, hideHidden: false }, apply: () => update({ general: { ...settings.general, showHidden: true } }) });
    const asked = items.map((it) => ({ it, a: argsFor(it.c) })).filter(({ a }) => !restrictsNothing(a));
    if (!asked.length) return setRelax([]);
    let alive = true;
    api
      .probe(asked.map(({ a }) => ({ query: a.query, filters: a })))
      .then((n) => alive && setRelax(asked.map(({ it }, k) => ({ label: it.label, count: n[k], apply: it.apply })).filter((r) => r.count > 0).sort((x, y) => y.count - x.count).slice(0, 5)))
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, [nothing, reply?.seq]); // eslint-disable-line react-hooks/exhaustive-deps

  const ensure = useCallback((start: number, end: number) => {
    const seq = seqRef.current;
    if (!seq) return;
    for (let p = Math.floor(Math.max(0, start) / PAGE); p <= Math.floor(Math.max(0, end) / PAGE); p++) {
      if (pages.current.has(p) || inflight.current.has(p)) continue;
      inflight.current.add(p);
      api
        .page(seq, p * PAGE)
        .then((rows) => {
          if (seqRef.current === seq) {
            pages.current.set(p, rows);
            bump((n) => n + 1);
          }
        })
        .catch(() => inflight.current.delete(p));
    }
  }, []);

  const rowAt = (i: number): Row | undefined => pages.current.get(Math.floor(i / PAGE))?.[i % PAGE];
  const remember = (text = current) => {
    if (!settings.general.rememberSearches || text.length < 2 || settings.history[0] === text) return;
    update((s) => ({ history: [text, ...s.history.filter((h) => h !== text)].slice(0, 30) }));
  };
  const act = (fn: 'open' | 'reveal', i: number) => (remember(), api[fn](seqRef.current, i).catch(() => {}));
  const copy = (i: number) => {
    const r = rowAt(i);
    if (r) (remember(), navigator.clipboard?.writeText(r.path).catch(() => {}));
  };

  const onQuery = (q: string) => {
    setView('files');
    setQuery(q);
    void rerun({ query: q });
  };
  queryHandler.current = (q) => {
    onQuery(q);
    inputRef.current?.focus();
  };
  onQueryRef.current = onQuery;
  const changeFilters = (f: string[]) => {
    setFilters(f);
    const m = FILTERS.filter((x) => f.includes(x.id)).reduce((mm, x) => x.kinds.reduce((a, k) => a | (1 << k), mm), 0);
    const e = new Set<string>();
    for (const id of f) {
      if (id.startsWith('x:')) e.add(id.slice(2));
      else if (id.startsWith('c:')) settings.customTypes.find((t) => t.id === id.slice(2))?.extensions.forEach((x) => e.add(x));
    }
    void rerun({ mask: m, exts: [...e] });
  };
  changeFiltersRef.current = changeFilters;
  /** Run a whole saved or remembered search: the box shows all of it, the menus start over. */
  const applyFull = (q: string) => {
    setFilters([]);
    setSizeF('any');
    setDateF('any');
    setView('files');
    setQuery(q);
    void rerun({ query: q, mask: 0, exts: [], sizeF: 'any', dateF: 'any' });
    inputRef.current?.focus();
  };
  const isSaved = settings.saved.some((s) => s.query === current);
  const toggleSaved = () => update((s) => ({ saved: isSaved ? s.saved.filter((x) => x.query !== current) : [{ name: current.slice(0, 60), query: current }, ...s.saved].slice(0, 50) }));
  const memory: SearchMemory = {
    recent: settings.history,
    saved: settings.saved,
    onPick: applyFull,
    onForget: (q) => update((s) => ({ history: s.history.filter((h) => h !== q) })),
    onUnsave: (q) => update((s) => ({ saved: s.saved.filter((x) => x.query !== q) })),
    onClear: () => update({ history: [] }),
  };
  const cycleHistory = (dir: 1 | -1) => {
    const h = settings.history;
    const next = Math.max(-1, Math.min(h.length - 1, histIdx.current + dir));
    if (next === histIdx.current) return;
    if (histIdx.current === -1) draft.current = query;
    histIdx.current = next;
    const q = next === -1 ? draft.current : h[next];
    setQuery(q);
    void rerun({ query: q, ...(next === -1 ? {} : { mask: 0, exts: [], sizeF: 'any', dateF: 'any' }) });
  };
  /** Add a filter chosen in the narrowing bar to the search. */
  const addToken = (t: string) => {
    const q = query.trim();
    if (!splitTokens(q).includes(t)) onQuery(q ? `${q} ${t}` : t);
  };
  const toggleFilter = (id: string) => changeFilters(filters.includes(id) ? filters.filter((x) => x !== id) : [...filters, id]);
  const changeSize = (id: string) => {
    setSizeF(id);
    void rerun({ sizeF: id });
  };
  const changeDate = (id: string) => {
    setDateF(id);
    void rerun({ dateF: id });
  };
  changeSizeRef.current = changeSize;
  changeDateRef.current = changeDate;
  const setSort = (s: SortKey, d: boolean) => {
    update({ sort: { key: s, desc: d } });
    void rerun({ sort: s, desc: d });
  };
  const cycleSort = (k: Exclude<SortKey, 'none'>) => (sort !== k ? setSort(k, false) : !desc ? setSort(k, true) : setSort('none', false));

  const onKey = (e: React.KeyboardEvent) => {
    if (e.nativeEvent.isComposing) return; // an input method is still composing: Enter confirms its text
    if (e.altKey && (e.key === 'ArrowUp' || e.key === 'ArrowDown')) {
      e.preventDefault();
      return cycleHistory(e.key === 'ArrowUp' ? 1 : -1);
    }
    const step = grid ? colsRef.current : 1;
    const move = (d: number) => {
      e.preventDefault();
      const n = Math.max(0, Math.min(count - 1, sel < 0 ? 0 : sel + d));
      setSel(n);
      if (e.shiftKey) {
        const s = new Set<number>();
        for (let k = Math.min(anchor.current, n); k <= Math.max(anchor.current, n); k++) s.add(k);
        setPicked(s);
      } else {
        setPicked(new Set([n]));
        anchor.current = n;
      }
      scrollFn.current(n);
    };
    if (e.key === 'ArrowDown') move(step);
    else if (e.key === 'ArrowUp') move(-step);
    else if (grid && e.key === 'ArrowRight' && (e.altKey || (sel >= 0 && query === ''))) move(1);
    else if (grid && e.key === 'ArrowLeft' && (e.altKey || (sel >= 0 && query === ''))) move(-1);
    else if ((e.key === 'F10' && e.shiftKey) || e.key === 'ContextMenu') {
      e.preventDefault();
      if (count > 0) doShell(picked.size ? [...picked] : [sel < 0 ? 0 : sel]);
    } else if (e.key === 'F2' && settings.general.nativeChanges && sel >= 0) {
      e.preventDefault();
      askRename(sel);
    } else if (e.key === 'Delete' && e.ctrlKey && settings.general.nativeChanges && count > 0) {
      e.preventDefault();
      askTrash(targets());
    } else if (e.key === 'Enter' && count > 0) act(e.ctrlKey ? 'reveal' : 'open', sel < 0 ? 0 : sel);
    else if (e.key === 'Tab') {
      const s = suggest(query, folders)[0];
      if (s) (e.preventDefault(), onQuery(applySuggestion(query, s)));
    } else if (e.key === 'Escape') onQuery('');
  };

  // native menu bar items that the UI owns
  menuHandler.current = (id) => {
    const cur = sel < 0 ? 0 : sel;
    switch (id) {
      case 'open': return void (count > 0 && act('open', cur));
      case 'reveal': return void (count > 0 && act('reveal', cur));
      case 'copy_path': return picked.size > 1 ? doCopy('paths') : copy(cur);
      case 'focus_search': return inputRef.current?.select();
      case 'clear_search': return onQuery('');
      case 'view_details': return zoom(() => 20);
      case 'view_thumbs': return zoom((t) => (t > LIST_MAX ? t : 128));
      case 'toggle_preview': return update({ showPreview: !preview });
      case 'zoom_in': return zoomIn();
      case 'zoom_out': return zoomOut();
      case 'zoom_reset': return zoom(() => 20);
      case 'theme_system': return update({ theme: 'system' });
      case 'theme_light': return update({ theme: 'light' });
      case 'theme_dark': return update({ theme: 'dark' });
      case 'duplicates': return setView('dups');
      case 'largest':
        setView('files');
        update({ sort: { key: 'size', desc: true } });
        return void rerun({ sort: 'size', desc: true });
      case 'file_types': return setDialog('types');
      case 'settings': return setDialog('settings');
      case 'setup': return setDialog('setup');
      case 'shortcuts': return setDialog('shortcuts');
      case 'about': return setDialog('about');
      case 'check_path': return setDialog('check');
      case 'activity': return setDialog('activity');
      case 'library': return setDialog('library');
      case 'pause': return void api.setPaused(!paused);
    }
  };

  const busy = status.state === 'rebaselining';
  const summary = useMemo(() => {
    if (status.state !== 'ready') return null;
    const on_ = vols.filter((v) => v.state !== 'off');
    const total = on_.length ? on_.reduce((t, v) => t + v.files, 0) : status.records;
    const names = (on_.length ? on_ : []).map((v) => v.letter + (v.state === 'scanning' ? '…' : v.state === 'error' ? '!' : '')).join(' ');
    return `${formatInt(total)} files · ${names || status.volumes.join(' ')} · index ${status.indexMb.toFixed(0)} MB`;
  }, [status, vols]);
  const selRow = sel >= 0 ? rowAt(sel) : undefined;

  const notify = (text: string) => {
    setNotice(text);
    clearTimeout(noticeTimer.current);
    noticeTimer.current = setTimeout(() => setNotice(''), 3500);
  };
  /** Rows an action applies to: the chosen ones, else the one under the cursor. */
  const targets = () => (picked.size ? [...picked] : sel >= 0 ? [sel] : []);
  const doCopy = (kind: 'files' | 'paths' | 'names') => {
    const pos = targets();
    if (!pos.length) return;
    remember();
    const what = { files: 'file', paths: 'path', names: 'name' }[kind];
    api
      .copySelection(seqRef.current, pos, kind)
      .then((n) => notify(`Copied ${formatInt(n)} ${what}${n === 1 ? '' : 's'}${kind === 'files' ? '. Paste them in Explorer, a mail or a chat.' : ''}`))
      .catch((e) => notify(String(e) === 'stale' ? 'Search again, then copy.' : String(e)));
  };
  /** The Windows (Explorer) menu for these rows, at the mouse position. */
  const doShell = (pos: number[]) => {
    if (!pos.length) return;
    remember();
    api.shellMenu(seqRef.current, pos).catch((e) => notify(String(e) === 'stale' ? 'Search again, then try the Windows menu.' : String(e)));
  };
  const doAction = (id: string, name: string, pos: number[]) => {
    if (!pos.length) return;
    remember();
    api
      .runAction(seqRef.current, pos, id)
      .then((n) => notify(`Started ${name}${n > 1 ? ` for ${formatInt(n)} files` : ''}.`))
      .catch((e) => notify(String(e) === 'stale' ? 'Search again, then run the action.' : String(e)));
  };
  /** Dragging a row: the chosen rows if it is one of them, else just that row. The shell runs the drag. */
  const doDrag = (i: number) => {
    const pos = picked.has(i) ? [...picked] : [i];
    if (!picked.has(i)) (setPicked(new Set([i])), setSel(i), (anchor.current = i));
    api.dragOut(seqRef.current, pos).catch((e) => notify(String(e) === 'stale' ? 'Search again, then drag.' : String(e)));
  };
  const askRename = (pos: number) => {
    const r = rowAt(pos);
    if (r) setChange({ kind: 'rename', pos, name: r.name });
  };
  const askTrash = (pos: number[]) => {
    if (pos.length) setChange({ kind: 'trash', pos, names: pos.slice(0, 6).map((p) => rowAt(p)?.name ?? 'item') });
  };
  const doPin = (pos = targets()) => {
    if (!pos.length) return;
    api
      .pinSelection(seqRef.current, pos)
      .then((n) => notify(n === 0 ? 'Already pinned.' : `Pinned ${formatInt(n)} ${n === 1 ? 'item' : 'items'}. Find ${n === 1 ? 'it' : 'them'} under Tools, Pinned and recent files.`))
      .catch((e) => notify(String(e) === 'stale' ? 'Search again, then pin.' : String(e)));
  };
  const doExport = (format: 'paths' | 'csv', target: 'clipboard' | 'file') => {
    api
      .exportResults(seqRef.current, format, target)
      .then((r) => {
        if (target === 'file' && !r.file) return; // the save dialog was cancelled
        const what = format === 'csv' ? 'results' : 'paths';
        notify(`${target === 'file' ? 'Saved' : 'Copied'} ${formatInt(r.count)} ${what}${r.truncated ? ' (the limit is 200,000)' : ''}${r.file ? ` to ${r.file}` : ''}`);
      })
      .catch((e) => notify(String(e)));
  };
  /** Click, Ctrl+click (add or remove) and Shift+click (range) on a row. */
  function choose(i: number, m: { ctrl: boolean; shift: boolean }) {
    if (m.shift && sel >= 0) {
      const s = new Set<number>(m.ctrl ? picked : []);
      for (let k = Math.min(anchor.current, i); k <= Math.max(anchor.current, i); k++) s.add(k);
      setPicked(s);
    } else if (m.ctrl) {
      const s = new Set(picked.size ? picked : sel >= 0 ? [sel] : []);
      if (s.has(i)) s.delete(i);
      else s.add(i);
      setPicked(s);
      anchor.current = i;
    } else {
      setPicked(new Set([i]));
      anchor.current = i;
    }
    setSel(i);
  }
  function openMenu(i: number, x: number, y: number) {
    const inSet = picked.has(i);
    const chosen = inSet ? picked : new Set([i]);
    if (!inSet) {
      setPicked(chosen);
      setSel(i);
      anchor.current = i;
    }
    const n = chosen.size;
    const one = n === 1;
    const copyKind = (kind: 'files' | 'paths' | 'names') => () => {
      if (!inSet) setPicked(new Set([i]));
      remember();
      api
        .copySelection(seqRef.current, [...chosen], kind)
        .then((c) => notify(`Copied ${formatInt(c)} ${{ files: 'file', paths: 'path', names: 'name' }[kind]}${c === 1 ? '' : 's'}`))
        .catch((e) => notify(String(e)));
    };
    setMenu({
      x,
      y,
      items: [
        { label: 'Open', hint: 'Enter', disabled: !one, onClick: () => act('open', i) },
        { label: 'Show in Explorer', hint: 'Ctrl+Enter', disabled: !one, onClick: () => act('reveal', i) },
        'sep',
        { label: one ? 'Copy file' : `Copy ${n} files`, onClick: copyKind('files') },
        { label: one ? 'Copy path' : `Copy ${n} paths`, hint: 'Ctrl+Shift+C', onClick: copyKind('paths') },
        { label: one ? 'Copy name' : `Copy ${n} names`, onClick: copyKind('names') },
        'sep',
        { label: one ? 'Pin' : `Pin ${n} items`, onClick: () => doPin([...chosen]) },
        'sep',
        { label: 'Windows menu…', hint: 'Shift+F10', onClick: () => doShell([...chosen]) },
        ...(settings.actions.length ? (['sep', ...settings.actions.map((a) => ({ label: a.name, onClick: () => doAction(a.id, a.name, [...chosen]) }))] as MenuItem[]) : []),
        ...(settings.general.nativeChanges
          ? ([
              'sep',
              { label: 'Rename', hint: 'F2', disabled: !one, onClick: () => askRename(i) },
              { label: one ? 'Delete' : `Delete ${n} items`, hint: 'Ctrl+Delete', onClick: () => askTrash([...chosen]) },
            ] as MenuItem[])
          : []),
        ...(n > 1 ? (['sep', { label: 'Clear selection', onClick: () => setPicked(new Set([i])) }] as MenuItem[]) : []),
      ],
    });
  }

  const viewProps = {
    count,
    seq: reply?.seq ?? 0,
    rowAt,
    ensure,
    sel,
    picked: picked.size ? picked : sel >= 0 ? new Set([sel]) : picked,
    onSelect: choose,
    onMenu: openMenu,
    onOpen: (i: number) => act(settings.doubleClick === 'reveal' ? 'reveal' : 'open', i),
    onReveal: (i: number) => act('reveal', i),
    onCopy: copy,
    onDrag: doDrag,
    bindScroll: (fn: (i: number) => void, cols: number) => {
      scrollFn.current = fn;
      colsRef.current = cols;
    },
  };

  const cols = settings.columns;
  const colTemplate = ['minmax(160px, 2fr)', cols.path && 'minmax(180px, 3fr)', cols.size && '92px', cols.modified && '150px'].filter(Boolean).join(' ');
  const visibleFilters = FILTERS.filter((f) => !settings.hiddenFilters.includes(f.id));

  return (
    <div className="app">
      <div className="header glass">
        <div className="brand">
          {/* eslint-disable-next-line @next/next/no-img-element */}
          <img src="/buster-mark.svg" alt="" />
          Buster
        </div>
        <div className="searchwrap">
          <div className="searchbox">
            <Search size={18} />
            <input
              ref={inputRef}
              value={query}
              placeholder="Search files and folders"
              spellCheck={false}
              autoComplete="off"
              onChange={(e) => ((histIdx.current = -1), onQuery(e.target.value))}
              onKeyDown={(e) => {
                if ((e.key.length === 1 && !e.ctrlKey && !e.metaKey) || e.key === 'Backspace' || e.key === 'Delete') setFocused(true);
                onKey(e);
              }}
              // the app focuses this box on its own (start, window focus): the hints wait for a click or typing
              onMouseDown={() => setFocused(true)}
              onBlur={() => setFocused(false)}
              aria-label="Search files"
            />
            {current && (
              <button
                className={'iconbtn star' + (isSaved ? ' on' : '')}
                title={isSaved ? 'Remove this saved search' : 'Save this search'}
                aria-label={isSaved ? 'Remove saved search' : 'Save search'}
                onMouseDown={(e) => e.preventDefault()}
                onClick={toggleSaved}
              >
                <Star size={16} />
              </button>
            )}
          </div>
          {focused && (
            <div className="hintpop">
              <QueryHints query={query} folders={folders} onChange={onQuery} examples memory={memory} />
            </div>
          )}
        </div>
        <button className={'iconbtn' + (view === 'dups' ? ' on' : '')} title="Find duplicates (Ctrl+D)" aria-label="Find duplicates" onClick={() => setView('dups')}>
          <Files size={18} />
        </button>
        <button className="iconbtn" title="Settings (Ctrl+,)" aria-label="Settings" onClick={() => setDialog('settings')}>
          <Settings2 size={18} />
        </button>
      </div>

      {view === 'dups' ? (
        <div style={{ gridRow: '2 / 4', minHeight: 0 }}>
          <DuplicatesView onClose={() => setView('files')} />
        </div>
      ) : (
        <>
      <div className="toolbar glass">
        <TypeMenu
          filters={filters}
          builtin={visibleFilters}
          custom={settings.customTypes}
          onToggle={toggleFilter}
          onClear={() => changeFilters([])}
          onMore={() => setDialog('types')}
        />
        <div className="tags" aria-label="Active type filters">
          {filters.map((f) => (
            <button key={f} className="tag" onClick={() => toggleFilter(f)} title="Remove this filter">
              {labelOf(f, settings.customTypes)}
              <X size={12} />
            </button>
          ))}
          {parsed.chips.map((c) => (
            <button key={`t${c.index}`} className="tag" onClick={() => onQuery(removeToken(query, c.index))} title={`${c.title}. Click to remove.`}>
              {c.raw}
              <X size={12} />
            </button>
          ))}
          {parsed.bad.map((c) => (
            <button key={`b${c.index}`} className="tag bad" onClick={() => onQuery(removeToken(query, c.index))} title={`${c.why}. Click to remove.`}>
              {c.raw}
              <X size={12} />
            </button>
          ))}
        </div>
        <div className="controls">
          <select className="select" value={sizeF} onChange={(e) => changeSize(e.target.value)} aria-label="Filter by size">
            {SIZES.map(([id, text]) => (
              <option key={id} value={id}>
                {text}
              </option>
            ))}
          </select>
          <select className="select" value={dateF} onChange={(e) => changeDate(e.target.value)} aria-label="Filter by modified date">
            {DATES.map(([id, text]) => (
              <option key={id} value={id}>
                {text}
              </option>
            ))}
          </select>
          <select className="select" value={sort} onChange={(e) => setSort(e.target.value as SortKey, desc)} aria-label="Sort by">
            <option value="none">Sort: Default</option>
            <option value="name">Sort: Name</option>
            <option value="path">Sort: Path</option>
            <option value="size">Sort: Size</option>
            <option value="modified">Sort: Modified</option>
            <option value="relevance">Sort: Best match</option>
          </select>
          <button className="iconbtn" title={desc ? 'Descending' : 'Ascending'} onClick={() => setSort(sort, !desc)} disabled={sort === 'none' || sort === 'relevance'}>
            {desc ? <ArrowDown size={16} /> : <ArrowUp size={16} />}
          </button>
          <button
            className="iconbtn"
            title="Export these results"
            aria-label="Export"
            disabled={count === 0}
            onClick={(e) => {
              const r = e.currentTarget.getBoundingClientRect();
              setMenu({
                x: r.left - 160,
                y: r.bottom + 4,
                items: [
                  { label: 'Copy all paths', onClick: () => doExport('paths', 'clipboard') },
                  { label: 'Copy as CSV', onClick: () => doExport('csv', 'clipboard') },
                  'sep',
                  { label: 'Save paths as text…', onClick: () => doExport('paths', 'file') },
                  { label: 'Save as CSV…', onClick: () => doExport('csv', 'file') },
                ],
              });
            }}
          >
            <Download size={16} />
          </button>
          <button className={'iconbtn' + (facetsOpen ? ' on' : '')} title="Narrow by folder, type and year" aria-label="Narrow" onClick={() => setFacetsOpen((o) => !o)}>
            <SlidersHorizontal size={16} />
          </button>
          <span className="sep" />
          <button className={'iconbtn' + (!grid ? ' on' : '')} title="Details" onClick={() => zoom(() => 20)}>
            <List size={16} />
          </button>
          <button className={'iconbtn' + (grid ? ' on' : '')} title="Thumbnails (Ctrl + scroll to resize)" onClick={() => zoom((t) => (t > LIST_MAX ? t : 128))}>
            <LayoutGrid size={16} />
          </button>
          <input
            className="zoom"
            type="range"
            min={MIN_THUMB}
            max={MAX_THUMB}
            value={thumb}
            onChange={(e) => zoom(() => Number(e.target.value))}
            aria-label="Thumbnail size"
            title="Thumbnail size (Ctrl + scroll)"
          />
          <button className={'iconbtn' + (preview ? ' on' : '')} title="Preview pane (Ctrl+P)" onClick={() => update({ showPreview: !preview })}>
            <PanelRight size={16} />
          </button>
        </div>
      </div>

      <div className="main">
        {busy && <div className="banner">Re-indexing your drives. Results may be briefly out of date.</div>}
        {picked.size > 1 && (
          <div className="selbar" role="toolbar" aria-label="Selected results">
            <b>{formatInt(picked.size)} selected</b>
            <button className="btn small ghost" onClick={() => doCopy('files')}>
              Copy files
            </button>
            <button className="btn small ghost" onClick={() => doCopy('paths')}>
              Copy paths
            </button>
            <button className="btn small ghost" onClick={() => doCopy('names')}>
              Copy names
            </button>
            <button className="btn small ghost" onClick={() => doPin()}>
              Pin
            </button>
            <button className="link" onClick={() => setPicked(new Set(sel >= 0 ? [sel] : []))}>
              Clear
            </button>
          </div>
        )}
        {facetsOpen && <FacetBar args={argsFor(latest.current)} seq={reply?.seq ?? 0} onAdd={addToken} />}
        <div className="body">
          <div className="panel" ref={panelRef} style={{ ['--cols' as string]: colTemplate }}>
            {!reply ? (
              <div className="empty">
                <div>
                  <KineticHeading as="h2" text="Loading your files" />
                  <p>Type to search by name, or pick a type above. Separate words to require all of them; use \ to match the path.</p>
                </div>
              </div>
            ) : count === 0 && reading && !reading.finished ? (
              <div className="empty">
                <div className="noresults">
                  <h2>Searching inside files…</h2>
                  <p>
                    {formatInt(reading.searched)} of {formatInt(reading.total)} files read so far.
                  </p>
                </div>
              </div>
            ) : count === 0 ? (
              <NoResults
                query={query}
                filtered={filters.length > 0 || sizeF !== 'any' || dateF !== 'any' || parsed.chips.length > 0}
                relax={relax}
                skipped={skipped}
                problem={reply.problem}
                onRules={() => (setSettingsTab('indexing'), setDialog('settings'))}
              />
            ) : grid ? (
              <GridView key="grid" {...viewProps} thumb={thumb} />
            ) : (
              <ListView key="list" {...viewProps} sort={sort} desc={desc} onSort={cycleSort} smallIcons={Math.max(16, Math.min(thumb, 22))} rowH={rowH} columns={cols} hits={parsed.content} />
            )}
            {zoomHint && <div className="zoomhint">{zoomHint}</div>}
          </div>

          {preview && (
            <aside className="preview glass" aria-label="Preview">
              {selRow ? (
                <>
                  {reply && !selRow.isDir && (selRow.kind === KIND.text || selRow.kind === KIND.other) ? (
                    <PreviewText key={`${reply.seq}-${sel}`} seq={reply.seq} index={sel} kind={selRow.kind} terms={parsed.content} />
                  ) : (
                    <div className="pthumb">{reply && <PreviewImage key={`${reply.seq}-${sel}`} seq={reply.seq} index={sel} kind={selRow.kind} />}</div>
                  )}
                  <div className="pname">{selRow.name}</div>
                  <div className="pmeta">{selRow.path}</div>
                  <div className="pmeta">
                    {selRow.isDir ? 'Folder' : formatSize(selRow.size)} {selRow.modified ? `· ${formatDate(selRow.modified)}` : ''}
                  </div>
                  <div className="pbtns">
                    <button className="btn small" onClick={() => act('open', sel)}>
                      Open
                    </button>
                    <button className="btn small ghost" onClick={() => act('reveal', sel)}>
                      <FolderOpen size={14} /> Show in folder
                    </button>
                    <button className="btn small ghost" onClick={() => copy(sel)}>
                      <Copy size={14} /> Copy path
                    </button>
                  </div>
                </>
              ) : (
                <div className="pempty">Select a file to preview it.</div>
              )}
            </aside>
          )}
        </div>
      </div>

        </>
      )}

      <div className="statusbar glass">
        <span>
          <span className={'dot' + (busy ? ' busy' : '')} />
          {busy ? 'Re-indexing…' : summary}
          {paused && (
            <>
              {' · '}
              <button className="link pausechip" onClick={() => void api.setPaused(false)} title="New and renamed files are not picked up while paused. Click to resume.">
                Updates paused. Resume
              </button>
            </>
          )}
          {!busy && skipped.length > 0 && (
            <>
              {' · '}
              <button className="link" onClick={() => (setSettingsTab('indexing'), setDialog('settings'))} title={`Left out of the index: ${skipped.join(', ')}. Click to change.`}>
                leaving out {skipped.length === 1 ? skipped[0] : `${skipped.length} things`}
              </button>
            </>
          )}
        </span>
        {notice && (
          <span className="notice" role="status">
            {notice}
          </span>
        )}
        {reading && !reading.finished && (
          <span role="status">
            Reading files: {formatInt(reading.searched)} of {formatInt(reading.total)}{' '}
            <button className="link" onClick={() => void api.stopContent()}>
              Stop
            </button>
          </span>
        )}
        {reply && (
          <span>
            {total === null && !reply.complete ? `${formatInt(reply.known)}+ results` : `${formatInt(total ?? reply.known)} results`} · {reply.elapsedMs.toFixed(1)} ms
          </span>
        )}
        <span className="spacer" />
        {lat && (
          <span title="Keystroke to painted results, last samples">
            keystroke→paint p50 {lat.p50.toFixed(0)} ms · p95 {lat.p95.toFixed(0)} ms
          </span>
        )}
      </div>

      {menu && <PopMenu x={menu.x} y={menu.y} items={menu.items} onClose={() => setMenu(null)} />}
      {dialog === 'settings' && <SettingsDialog initial={settingsTab} onClose={() => (setDialog(null), setSettingsTab('appearance'))} onTypes={() => setDialog('types')} onSetup={() => setDialog('setup')} />}
      {dialog === 'setup' && (
        <div className="scrim">
          <SetupWizard
            first={false}
            initial={settings}
            onCancel={() => setDialog(null)}
            onFinish={async (s) => {
              update({ ...s, setupDone: true });
              setDialog(null);
            }}
          />
        </div>
      )}
      {dialog === 'types' && (
        <FileTypesDialog
          onClose={() => setDialog(null)}
          onShow={(ext) => changeFilters([...filters.filter((f) => !f.startsWith('x:')), `x:${ext}`])}
        />
      )}
      {dialog === 'check' && <CheckPathDialog onClose={() => setDialog(null)} onRules={() => (setSettingsTab('indexing'), setDialog('settings'))} />}
      {change?.kind === 'rename' && (
        <RenameDialog
          name={change.name}
          onClose={() => setChange(null)}
          onRename={(name) =>
            api.renameItem(seqRef.current, change.pos, name).then(() => {
              setChange(null);
              notify(`Renamed to ${name}.`);
              void rerun({}, true);
            })
          }
        />
      )}
      {change?.kind === 'trash' && (
        <TrashDialog
          names={change.names}
          count={change.pos.length}
          onClose={() => setChange(null)}
          onTrash={() =>
            api.trashItems(seqRef.current, change.pos).then((r) => {
              setChange(null);
              setPicked(new Set());
              notify(r.failed.length ? `Moved ${formatInt(r.trashed)} to the Recycle Bin. Not moved: ${r.failed.join('; ')}` : `Moved ${formatInt(r.trashed)} ${r.trashed === 1 ? 'item' : 'items'} to the Recycle Bin.`);
              void rerun({}, true);
            })
          }
        />
      )}
      {dialog === 'library' && <LibraryDialog onClose={() => setDialog(null)} remember={settings.general.rememberSearches} />}
      {dialog === 'activity' && <ActivityDialog onClose={() => setDialog(null)} paused={paused} onPause={(p) => void api.setPaused(p)} />}
      {dialog === 'about' && <AboutDialog onClose={() => setDialog(null)} />}
      {dialog === 'shortcuts' && <ShortcutsDialog onClose={() => setDialog(null)} />}
    </div>
  );
}

const labelOf = (id: string, custom: { id: string; name: string }[]) =>
  id.startsWith('x:') ? `.${id.slice(2)}` : id.startsWith('c:') ? (custom.find((t) => `c:${t.id}` === id)?.name ?? 'Custom') : (FILTERS.find((f) => f.id === id)?.label ?? id);

/** One "Type" button with a tick-list popover instead of a row of buttons that overflows the toolbar. */
function TypeMenu({
  filters, builtin, custom, onToggle, onClear, onMore,
}: {
  filters: string[];
  builtin: readonly (typeof FILTERS)[number][];
  custom: { id: string; name: string; extensions: string[] }[];
  onToggle: (id: string) => void;
  onClear: () => void;
  onMore: () => void;
}) {
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const down = (e: MouseEvent) => !root.current?.contains(e.target as Node) && setOpen(false);
    const key = (e: KeyboardEvent) => e.key === 'Escape' && (e.stopPropagation(), setOpen(false));
    document.addEventListener('mousedown', down);
    window.addEventListener('keydown', key, true);
    return () => {
      document.removeEventListener('mousedown', down);
      window.removeEventListener('keydown', key, true);
    };
  }, [open]);

  const label = filters.length === 0 ? 'All' : filters.length === 1 ? labelOf(filters[0], custom) : `${filters.length} selected`;
  const item = (id: string, text: string, icon: React.ReactNode, hint?: string) => (
    <label key={id} className="pitem" title={hint}>
      <input type="checkbox" checked={filters.includes(id)} onChange={() => onToggle(id)} />
      {icon}
      <span>{text}</span>
      {filters.includes(id) && <Check size={14} className="pcheck" />}
    </label>
  );
  return (
    <div className="typemenu" ref={root}>
      <button className={'tbtn' + (filters.length ? ' active' : '')} aria-haspopup="listbox" aria-expanded={open} onClick={() => setOpen((o) => !o)}>
        <ListFilter size={15} />
        Type: <b>{label}</b>
        <ChevronDown size={14} />
      </button>
      {open && (
        <div className="pop glass" role="group" aria-label="File types">
          <button className="pitem all" onClick={() => (onClear(), setOpen(false))}>
            <span>All files</span>
            {filters.length === 0 && <Check size={14} className="pcheck" />}
          </button>
          <div className="phead">Built-in</div>
          {builtin.map((f) => item(f.id, f.label, <f.icon size={15} />))}
          {custom.length > 0 && <div className="phead">Your types</div>}
          {custom.map((t) => item(`c:${t.id}`, t.name, <Tag size={15} />, t.extensions.map((e) => `.${e}`).join(' ')))}
          <div className="pfoot">
            <button className="link" onClick={() => (onMore(), setOpen(false))}>
              Browse all file types…
            </button>
            {filters.length > 0 && (
              <button className="link" onClick={() => (onClear(), setOpen(false))}>
                Clear
              </button>
            )}
          </div>
        </div>
      )}
    </div>
  );
}

/** The start of a text file, with the `content:` words marked. Shows the file's icon instead when it is not text. */
function PreviewText({ seq, index, kind, terms }: { seq: number; index: number; kind: number; terms: string[] }) {
  const [state, setState] = useState<'loading' | 'none' | { text: string; truncated: boolean }>('loading');
  const box = useRef<HTMLPreElement>(null);
  useEffect(() => {
    let alive = true;
    // wait a moment, so that moving through a list with the arrow keys does not read every file passed
    const t = setTimeout(() => api.previewText(seq, index).then((p) => alive && setState(p ?? 'none')).catch(() => alive && setState('none')), 120);
    return () => {
      alive = false;
      clearTimeout(t);
    };
  }, [seq, index]);
  const parts = useMemo(() => (typeof state === 'object' ? highlight(state.text, terms) : []), [state, terms]);
  useEffect(() => {
    // bring the first match into view
    const m = box.current?.querySelector('mark') as HTMLElement | null;
    if (box.current && m) box.current.scrollTop = Math.max(0, m.offsetTop - box.current.clientHeight / 3);
  }, [parts]);
  if (typeof state !== 'object') {
    return <div className="pthumb">{state === 'none' ? <KindIcon kind={kind} size={72} /> : null}</div>;
  }
  return (
    <>
      <pre className="ptext" ref={box} aria-label="File text">
        {parts.map((p, k) => (p.hit ? <mark key={k}>{p.t}</mark> : p.t))}
      </pre>
      {state.truncated && <div className="pmeta">Only the start of the file is shown.</div>}
    </>
  );
}

function PreviewImage({ seq, index, kind }: { seq: number; index: number; kind: number }) {
  const [failed, setFailed] = useState(false);
  if (failed) return <KindIcon kind={kind} size={72} />;
  // eslint-disable-next-line @next/next/no-img-element
  return <img src={thumbUrl(seq, index, 288)} alt="" onError={() => setFailed(true)} />;
}
