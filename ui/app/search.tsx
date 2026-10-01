'use client';
import {
  AppWindow, ArrowDown, ArrowUp, FileArchive, FileAudio, FileCode, FileImage, FileSpreadsheet, FileText, FileVideo, Folder, FolderOpen, LayoutGrid, List,
  PanelRight, Presentation, Search, Settings2, Tag, X, Copy, Files, ChevronDown, Check, ListFilter,
} from 'lucide-react';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { api, KIND, on, PAGE, thumbUrl, type Row, type SearchArgs, type SearchReply, type SortKey, type Status, type VolumeInfo } from '../lib/api';
import { formatDate, formatInt, formatSize } from '../lib/format';
import { ROW_HEIGHT, useSettings } from '../lib/settings';
import { AboutDialog, FileTypesDialog, SettingsDialog, ShortcutsDialog } from './dialogs';
import { DuplicatesView } from './duplicates';
import { KineticHeading } from './screens';
import { GridView, KindIcon, ListView } from './view';

const FILTERS = [
  { id: 'folders', label: 'Folders', icon: Folder, kinds: [KIND.folder] },
  { id: 'photos', label: 'Photos', icon: FileImage, kinds: [KIND.image] },
  { id: 'videos', label: 'Videos', icon: FileVideo, kinds: [KIND.video] },
  { id: 'audio', label: 'Audio', icon: FileAudio, kinds: [KIND.audio] },
  { id: 'pdf', label: 'PDF', icon: FileText, kinds: [KIND.pdf] },
  { id: 'word', label: 'Word', icon: FileText, kinds: [KIND.word] },
  { id: 'excel', label: 'Excel', icon: FileSpreadsheet, kinds: [KIND.excel] },
  { id: 'ppt', label: 'PowerPoint', icon: Presentation, kinds: [KIND.powerpoint] },
  { id: 'code', label: 'Text & code', icon: FileCode, kinds: [KIND.text] },
  { id: 'archives', label: 'Archives', icon: FileArchive, kinds: [KIND.archive] },
  { id: 'apps', label: 'Apps', icon: AppWindow, kinds: [KIND.app] },
] as const;

const MIN_THUMB = 16;
const MAX_THUMB = 320;
const LIST_MAX = 40; // at or below this size the view is the details list, above it the thumbnail grid (like Explorer)
const clamp = (n: number) => Math.max(MIN_THUMB, Math.min(MAX_THUMB, Math.round(n)));

type Dialog = null | 'settings' | 'types' | 'about' | 'shortcuts';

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

export function SearchScreen({ status }: { status: Status }) {
  const { settings, update } = useSettings();
  const [query, setQuery] = useState('');
  // filter ids: built-in "photos", custom type "c:<id>", one-off extension "x:<ext>"
  const [filters, setFilters] = useState<string[]>([]);
  const [reply, setReply] = useState<SearchReply | null>(null);
  const [total, setTotal] = useState<number | null>(null);
  const [sel, setSel] = useState(-1);
  const [, bump] = useState(0);
  const [lat, setLat] = useState<{ p50: number; p95: number } | null>(null);
  const [zoomHint, setZoomHint] = useState('');
  const [dialog, setDialog] = useState<Dialog>(null);
  const [sizeF, setSizeF] = useState('any');
  const [dateF, setDateF] = useState('any');
  const [view, setView] = useState<'files' | 'dups'>('files');
  const [vols, setVols] = useState<VolumeInfo[]>([]);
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
  const latest = useRef({ query, sort, desc, mask, exts, sizeF, dateF });
  latest.current = { query, sort, desc, mask, exts, sizeF, dateF };
  const inputRef = useRef<HTMLInputElement>(null);
  const panelRef = useRef<HTMLDivElement>(null);
  const scrollFn = useRef<(i: number) => void>(() => {});
  const colsRef = useRef(1);

  const run = useCallback(async (a: SearchArgs, t0: number, live = false) => {
    const id = ++reqId.current;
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
      const c = { ...latest.current, ...over };
      const args: SearchArgs = { query: c.query, kinds: c.mask, exts: c.exts, sort: c.sort, desc: c.desc, ...sizeRange(c.sizeF), ...dateRange(c.dateF) };
      return run(args, performance.now(), live);
    },
    [run],
  );

  // push channels: exact totals, journal changes, native menu
  const menuHandler = useRef<(id: string) => void>(() => {});
  useEffect(() => {
    const subs = [
      on.count(({ seq, total }) => {
        // a fast count can arrive before the search reply that names its seq: stash it, the reply picks it up
        counts.current.set(seq, total);
        if (counts.current.size > 8) counts.current.delete(counts.current.keys().next().value as number);
        if (seq === seqRef.current) setTotal(total);
      }),
      on.indexChanged(() => void rerun({}, true)),
      on.menu((id) => menuHandler.current(id)),
    ];
    // On start, list everything (name order) instead of an empty box. Listeners are registered first so the
    // exact total of this first search is not missed.
    void Promise.all(subs).then(() => void rerun());
    return () => subs.forEach((p) => p.then((u) => u()));
  }, [rerun]);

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
  const act = (fn: 'open' | 'reveal', i: number) => api[fn](seqRef.current, i).catch(() => {});
  const copy = (i: number) => {
    const r = rowAt(i);
    if (r) navigator.clipboard?.writeText(r.path).catch(() => {});
  };

  const onQuery = (q: string) => {
    setView('files');
    setQuery(q);
    void rerun({ query: q });
  };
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
  const toggleFilter = (id: string) => changeFilters(filters.includes(id) ? filters.filter((x) => x !== id) : [...filters, id]);
  const changeSize = (id: string) => {
    setSizeF(id);
    void rerun({ sizeF: id });
  };
  const changeDate = (id: string) => {
    setDateF(id);
    void rerun({ dateF: id });
  };
  const setSort = (s: SortKey, d: boolean) => {
    update({ sort: { key: s, desc: d } });
    void rerun({ sort: s, desc: d });
  };
  const cycleSort = (k: Exclude<SortKey, 'none'>) => (sort !== k ? setSort(k, false) : !desc ? setSort(k, true) : setSort('none', false));

  const onKey = (e: React.KeyboardEvent) => {
    const step = grid ? colsRef.current : 1;
    const move = (d: number) => {
      e.preventDefault();
      const n = Math.max(0, Math.min(count - 1, sel < 0 ? 0 : sel + d));
      setSel(n);
      scrollFn.current(n);
    };
    if (e.key === 'ArrowDown') move(step);
    else if (e.key === 'ArrowUp') move(-step);
    else if (grid && e.key === 'ArrowRight' && (e.altKey || (sel >= 0 && query === ''))) move(1);
    else if (grid && e.key === 'ArrowLeft' && (e.altKey || (sel >= 0 && query === ''))) move(-1);
    else if (e.key === 'Enter' && count > 0) act(e.ctrlKey ? 'reveal' : 'open', sel < 0 ? 0 : sel);
    else if (e.key === 'Escape') onQuery('');
  };

  // native menu bar items that the UI owns
  menuHandler.current = (id) => {
    const cur = sel < 0 ? 0 : sel;
    switch (id) {
      case 'open': return void (count > 0 && act('open', cur));
      case 'reveal': return void (count > 0 && act('reveal', cur));
      case 'copy_path': return copy(cur);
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
      case 'shortcuts': return setDialog('shortcuts');
      case 'about': return setDialog('about');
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

  const viewProps = {
    count,
    seq: reply?.seq ?? 0,
    rowAt,
    ensure,
    sel,
    onSelect: setSel,
    onOpen: (i: number) => act('open', i),
    onReveal: (i: number) => act('reveal', i),
    onCopy: copy,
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
        <div className="searchbox">
          <Search size={18} />
          <input
            ref={inputRef}
            value={query}
            placeholder="Search files and folders"
            spellCheck={false}
            autoComplete="off"
            onChange={(e) => onQuery(e.target.value)}
            onKeyDown={onKey}
            aria-label="Search files"
          />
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
          </select>
          <button className="iconbtn" title={desc ? 'Descending' : 'Ascending'} onClick={() => setSort(sort, !desc)} disabled={sort === 'none'}>
            {desc ? <ArrowDown size={16} /> : <ArrowUp size={16} />}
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
        <div className="body">
          <div className="panel" ref={panelRef} style={{ ['--cols' as string]: colTemplate }}>
            {!reply ? (
              <div className="empty">
                <div>
                  <KineticHeading as="h2" text="Loading your files" />
                  <p>Type to search by name, or pick a type above. Separate words to require all of them; use \ to match the path.</p>
                </div>
              </div>
            ) : count === 0 ? (
              <div className="empty">
                <div>
                  <h2>No results</h2>
                  <p>{query ? `Nothing matches “${query}”${filters.length ? ' with these filters' : ''}.` : 'No files of this type.'}</p>
                </div>
              </div>
            ) : grid ? (
              <GridView key="grid" {...viewProps} thumb={thumb} />
            ) : (
              <ListView key="list" {...viewProps} sort={sort} desc={desc} onSort={cycleSort} smallIcons={Math.max(16, Math.min(thumb, 22))} rowH={rowH} columns={cols} />
            )}
            {zoomHint && <div className="zoomhint">{zoomHint}</div>}
          </div>

          {preview && (
            <aside className="preview glass" aria-label="Preview">
              {selRow ? (
                <>
                  <div className="pthumb">{reply && <PreviewImage key={`${reply.seq}-${sel}`} seq={reply.seq} index={sel} kind={selRow.kind} />}</div>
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
        </span>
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

      {dialog === 'settings' && <SettingsDialog onClose={() => setDialog(null)} onTypes={() => setDialog('types')} />}
      {dialog === 'types' && (
        <FileTypesDialog
          onClose={() => setDialog(null)}
          onShow={(ext) => changeFilters([...filters.filter((f) => !f.startsWith('x:')), `x:${ext}`])}
        />
      )}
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

function PreviewImage({ seq, index, kind }: { seq: number; index: number; kind: number }) {
  const [failed, setFailed] = useState(false);
  if (failed) return <KindIcon kind={kind} size={72} />;
  // eslint-disable-next-line @next/next/no-img-element
  return <img src={thumbUrl(seq, index, 288)} alt="" onError={() => setFailed(true)} />;
}
