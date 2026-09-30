'use client';
import {
  AppWindow, ArrowDown, ArrowUp, Copy, FileArchive, FileAudio, FileCode, FileImage, FileSpreadsheet, FileText, FileVideo, Folder, FolderOpen, LayoutGrid,
  List, PanelRight, Presentation, Search,
} from 'lucide-react';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { api, KIND, on, PAGE, thumbUrl, type Row, type SearchReply, type SortKey, type Status } from '../lib/api';
import { formatDate, formatInt, formatSize } from '../lib/format';
import { MOCK } from '../lib/mock';
import { KindIcon, GridView, ListView } from './view';
import { KineticHeading } from './screens';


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

type Prefs = { thumb: number; preview: boolean; sort: SortKey; desc: boolean; filters: string[] };
const DEFAULTS: Prefs = { thumb: 20, preview: false, sort: 'none', desc: false, filters: [] };

function loadPrefs(): Prefs {
  try {
    return { ...DEFAULTS, ...JSON.parse(localStorage.getItem('buster.prefs') ?? '{}') };
  } catch {
    return DEFAULTS;
  }
}

const maskOf = (ids: string[]) => FILTERS.filter((f) => ids.includes(f.id)).reduce((m, f) => f.kinds.reduce((mm, k) => mm | (1 << k), m), 0);

export function SearchScreen({ status }: { status: Status }) {
  const [prefs, setPrefs] = useState<Prefs>(DEFAULTS);
  const [query, setQuery] = useState('');
  const [reply, setReply] = useState<SearchReply | null>(null);
  const [total, setTotal] = useState<number | null>(null);
  const [sel, setSel] = useState(-1);
  const [, bump] = useState(0);
  const [lat, setLat] = useState<{ p50: number; p95: number } | null>(null);
  const [zoomHint, setZoomHint] = useState('');

  const { thumb, preview, sort, desc, filters } = prefs;
  const grid = thumb > LIST_MAX;
  const mask = useMemo(() => maskOf(filters), [filters]);
  const patch = (p: Partial<Prefs>) => setPrefs((cur) => ({ ...cur, ...p }));

  useEffect(() => setPrefs(loadPrefs()), []);
  useEffect(() => {
    try {
      localStorage.setItem('buster.prefs', JSON.stringify(prefs));
    } catch {
      /* private mode: prefs just don't persist */
    }
  }, [prefs]);

  // browser-only demo hook (next dev, /?mock&f=photos&t=128&q=report&s=3): presets state so layouts can be screenshotted
  useEffect(() => {
    if (!MOCK) return;
    const u = new URLSearchParams(location.search);
    const f = (u.get('f') ?? '').split(',').filter(Boolean);
    const p = { ...loadPrefs(), ...(u.get('t') ? { thumb: Number(u.get('t')) } : {}), filters: f, preview: u.has('preview') };
    const q = u.get('q') ?? '';
    setPrefs(p);
    setQuery(q);
    run(q, p.sort, p.desc, maskOf(f), performance.now()).then(() => u.has('s') && setSel(Number(u.get('s'))));
  }, []); // eslint-disable-line react-hooks/exhaustive-deps

  const pages = useRef(new Map<number, Row[]>());
  const inflight = useRef(new Set<number>());
  const reqId = useRef(0);
  const counts = useRef(new Map<number, number>());
  const seqRef = useRef(0);
  const samples = useRef<number[]>([]);
  const latest = useRef({ query, sort, desc, mask });
  latest.current = { query, sort, desc, mask };
  const inputRef = useRef<HTMLInputElement>(null);
  const panelRef = useRef<HTMLDivElement>(null);
  const scrollFn = useRef<(i: number) => void>(() => {});
  const colsRef = useRef(1);

  const run = useCallback(async (q: string, s: SortKey, d: boolean, m: number, t0: number, live = false) => {
    const id = ++reqId.current;
    try {
      const r = await api.search(q, m, s, d);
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

  useEffect(() => {
    const subs = [
      on.count(({ seq, total }) => {
        // a fast count can arrive before the search reply that names its seq: stash it, the reply picks it up
        counts.current.set(seq, total);
        if (counts.current.size > 8) counts.current.delete(counts.current.keys().next().value as number);
        if (seq === seqRef.current) setTotal(total);
      }),
      on.indexChanged(() => {
        const c = latest.current;
        void run(c.query, c.sort, c.desc, c.mask, performance.now(), true);
      }),
    ];
    // On start, list everything (name order, like a file manager) instead of an empty box. Listeners are
    // registered first so the exact total of this first search is not missed.
    void Promise.all(subs).then(() => {
      const p = loadPrefs();
      void run('', p.sort, p.desc, maskOf(p.filters), performance.now());
    });
    return () => subs.forEach((p) => p.then((u) => u()));
  }, [run]);

  useEffect(() => {
    inputRef.current?.focus();
    const f = () => inputRef.current?.focus();
    window.addEventListener('focus', f);
    return () => window.removeEventListener('focus', f);
  }, []);

  // Ctrl + mouse wheel (or trackpad pinch) and Ctrl +/-/0 scale the thumbnails, like Explorer
  const hintTimer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const zoom = useCallback((f: (t: number) => number) => {
    setPrefs((cur) => {
      const t = clamp(f(cur.thumb));
      setZoomHint(t > LIST_MAX ? `${t} px thumbnails` : 'Details');
      clearTimeout(hintTimer.current);
      hintTimer.current = setTimeout(() => setZoomHint(''), 900);
      return { ...cur, thumb: t };
    });
  }, []);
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
      if (!e.ctrlKey) return;
      if (e.key === '=' || e.key === '+') (e.preventDefault(), zoom((t) => (t <= LIST_MAX ? 96 : t * 1.15)));
      else if (e.key === '-') (e.preventDefault(), zoom((t) => (t <= 96 ? LIST_MAX : t / 1.15)));
      else if (e.key === '0') (e.preventDefault(), zoom(() => DEFAULTS.thumb));
    };
    el?.addEventListener('wheel', wheel, { passive: false });
    window.addEventListener('keydown', key);
    return () => {
      el?.removeEventListener('wheel', wheel);
      window.removeEventListener('keydown', key);
    };
  }, [zoom]);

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
    const t0 = performance.now();
    setQuery(q);
    run(q, sort, desc, mask, t0);
  };
  const setFilters = (f: string[]) => {
    patch({ filters: f });
    run(query, sort, desc, maskOf(f), performance.now());
  };
  const toggleFilter = (id: string) => setFilters(filters.includes(id) ? filters.filter((x) => x !== id) : [...filters, id]);
  const setSort = (s: SortKey, d: boolean) => {
    patch({ sort: s, desc: d });
    run(query, s, d, mask, performance.now());
  };
  const cycleSort = (k: Exclude<SortKey, 'none'>) => (sort !== k ? setSort(k, false) : !desc ? setSort(k, true) : setSort('none', false));

  const onKey = (e: React.KeyboardEvent) => {
    const step = grid ? colsRef.current : 1;
    const move = (d: number) => {
      e.preventDefault();
      const n = Math.max(0, Math.min(count - 1, (sel < 0 ? 0 : sel + d)));
      setSel(n);
      scrollFn.current(n);
    };
    if (e.key === 'ArrowDown') move(step);
    else if (e.key === 'ArrowUp') move(-step);
    else if (grid && e.key === 'ArrowRight' && (e.altKey || sel >= 0 && query === '')) move(1);
    else if (grid && e.key === 'ArrowLeft' && (e.altKey || sel >= 0 && query === '')) move(-1);
    else if (e.key === 'Enter' && count > 0) act(e.ctrlKey ? 'reveal' : 'open', sel < 0 ? 0 : sel);
    else if (e.key === 'Escape') onQuery('');
  };

  const busy = status.state === 'rebaselining';
  const summary = useMemo(() => (status.state === 'ready' ? `${formatInt(status.records)} files · ${status.volumes.join(' ')} · index ${status.indexMb.toFixed(0)} MB` : null), [status]);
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
      </div>

      <div className="toolbar glass">
        <div className="chips" role="group" aria-label="Filter by type">
          <button className={'fchip' + (filters.length === 0 ? ' on' : '')} onClick={() => setFilters([])}>
            All
          </button>
          {FILTERS.map((f) => (
            <button key={f.id} className={'fchip' + (filters.includes(f.id) ? ' on' : '')} aria-pressed={filters.includes(f.id)} onClick={() => toggleFilter(f.id)}>
              <f.icon size={14} />
              {f.label}
            </button>
          ))}
        </div>
        <div className="controls">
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
          <button className={'iconbtn' + (!grid ? ' on' : '')} title="Details" onClick={() => patch({ thumb: 20 })}>
            <List size={16} />
          </button>
          <button className={'iconbtn' + (grid ? ' on' : '')} title="Thumbnails (Ctrl + scroll to resize)" onClick={() => patch({ thumb: grid ? thumb : 128 })}>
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
          <button className={'iconbtn' + (preview ? ' on' : '')} title="Preview pane" onClick={() => patch({ preview: !preview })}>
            <PanelRight size={16} />
          </button>
        </div>
      </div>

      <div className="main">
        {busy && <div className="banner">The file change journal was reset. Re-indexing; results may be briefly out of date.</div>}
        <div className="body">
          <div className="panel" ref={panelRef}>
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
              <ListView key="list" {...viewProps} sort={sort} desc={desc} onSort={cycleSort} smallIcons={Math.max(16, thumb - 4)} />
            )}
            {zoomHint && <div className="zoomhint">{zoomHint}</div>}
          </div>

          {preview && (
            <aside className="preview glass" aria-label="Preview">
              {selRow ? (
                <>
                  <div className="pthumb">
                    {reply && <PreviewImage key={`${reply.seq}-${sel}`} seq={reply.seq} index={sel} kind={selRow.kind} />}
                  </div>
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
    </div>
  );
}

function PreviewImage({ seq, index, kind }: { seq: number; index: number; kind: number }) {
  const [failed, setFailed] = useState(false);
  if (failed) return <KindIcon kind={kind} size={72} />;
  // eslint-disable-next-line @next/next/no-img-element
  return <img src={thumbUrl(seq, index, 288)} alt="" onError={() => setFailed(true)} />;
}
