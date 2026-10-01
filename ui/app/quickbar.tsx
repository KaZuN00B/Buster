'use client';
import { Clock, Pin, Search, X } from 'lucide-react';
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { api, on, type Library, type QuickReply, type Status } from '../lib/api';
import { elidePath, formatAgo, formatSize, highlight } from '../lib/format';
import { tokenFilters } from '../lib/kinds';
import { useSettings } from '../lib/settings';
import { applySuggestion, nameTerms, parseTokens, removeToken, suggest } from '../lib/tokens';
import { QueryHints, useFolderNames, type SearchMemory } from './hints';
import { KindIcon } from './view';

/** Transparent space around the card for its shadow. Keep in step with `.qwrap` in globals.css. */
const MARGIN = 14;
/** Pinned and recent files offered while the box is empty. */
const LIB_ROWS = 5;

/** The small search box that the global shortcut opens. Best matches first, a few rows, keyboard only. */
export function QuickScreen() {
  const { settings, update } = useSettings();
  const [query, setQuery] = useState('');
  const [reply, setReply] = useState<QuickReply | null>(null);
  const [sel, setSel] = useState(0);
  const [status, setStatus] = useState<Status | null>(null);
  const [note, setNote] = useState('');
  const [lib, setLib] = useState<Library | null>(null);
  /** Counts appearances: each one focuses the box and selects its text once the new text is on screen. */
  const [shown, setShown] = useState(0);
  const input = useRef<HTMLInputElement>(null);
  const card = useRef<HTMLDivElement>(null);
  const req = useRef(0);
  const queryRef = useRef('');
  queryRef.current = query;
  const folders = useFolderNames();

  const typing = !/\s$/.test(query);
  const parsed = useMemo(() => parseTokens(query, typing), [query, typing]);
  const terms = useMemo(() => nameTerms(parsed.text), [parsed.text]);
  const rows = reply?.rows ?? [];
  // while the box is empty: pinned files, then recently opened ones (only those still on disk)
  const libItems = useMemo(() => {
    if (reply || !lib) return [];
    const pick = (kind: 'pinned' | 'recent') =>
      lib[kind].flatMap((it, index) => (it.exists ? [{ ...it, kind, index }] : [])).slice(0, LIB_ROWS);
    return [...pick('pinned'), ...pick('recent')];
  }, [reply, lib]);
  const shownCount = rows.length || libItems.length;
  const ready = status?.state === 'ready' || status?.state === 'rebaselining';

  const run = useCallback(async (q: string) => {
    const p = parseTokens(q, !/\s$/.test(q));
    const id = ++req.current;
    if (!p.text.trim() && p.chips.length === 0) {
      setReply(null);
      setNote('');
      return;
    }
    if (p.content.length) {
      // reading files takes seconds: the main window shows it as it goes
      setReply(null);
      setNote('Searching inside files runs in the main window. Press Alt+Enter.');
      return;
    }
    try {
      const r = await api.quickSearch(p.text, tokenFilters(p));
      if (id !== req.current) return; // a newer keystroke superseded this one
      setReply(r);
      setSel(0);
      setNote('');
    } catch {
      /* the index is not ready yet: the status line says so */
    }
  }, []);

  const change = (q: string) => {
    setQuery(q);
    void run(q);
  };

  useEffect(() => {
    const sub = on.status(setStatus);
    void sub.then(() => api.status().then((s) => setStatus((c) => c ?? s)));
    return () => void sub.then((u) => u());
  }, []);
  useEffect(() => {
    if (ready) void run(queryRef.current);
  }, [ready, run]);

  // Every time the bar appears: take the text it was asked to start with (if any), search again, and focus the box.
  const appeared = useCallback(() => {
    void api.libraryList().then(setLib).catch(() => {});
    setSel(0);
    void api.quickTake().then((pending) => {
      if (pending !== null) {
        setQuery(pending);
        void run(pending);
      } else void run(queryRef.current);
      setNote('');
      setShown((n) => n + 1);
    });
  }, [run]);
  useEffect(() => {
    input.current?.focus();
    input.current?.select();
  }, [shown]);
  useEffect(() => {
    appeared();
    const sub = on.quickShow(appeared);
    const focus = () => input.current?.focus();
    window.addEventListener('focus', focus);
    return () => {
      void sub.then((u) => u());
      window.removeEventListener('focus', focus);
    };
  }, [appeared]);

  // The window is transparent and exactly as tall as the card, so empty space never swallows clicks.
  useLayoutEffect(() => {
    const el = card.current;
    if (!el) return;
    const send = () => void api.quickResize(Math.ceil(el.getBoundingClientRect().height) + MARGIN * 2).catch(() => {});
    const ro = new ResizeObserver(send);
    ro.observe(el);
    send();
    return () => ro.disconnect();
  }, []);

  const histIdx = useRef(-1); // Alt+Up/Down walk through the history; -1 = the text being typed
  const draft = useRef('');
  const remember = () => {
    const t = query.trim();
    if (!settings.general.rememberSearches || t.length < 2 || settings.history[0] === t) return;
    update((s) => ({ history: [t, ...s.history.filter((h) => h !== t)].slice(0, 30) }));
  };
  const memory: SearchMemory = {
    recent: settings.history,
    saved: settings.saved,
    onPick: (q) => change(q),
    onForget: (q) => update((s) => ({ history: s.history.filter((h) => h !== q) })),
    onUnsave: (q) => update((s) => ({ saved: s.saved.filter((x) => x.query !== q) })),
    onClear: () => update({ history: [] }),
  };
  const cycleHistory = (dir: 1 | -1) => {
    const next = Math.max(-1, Math.min(settings.history.length - 1, histIdx.current + dir));
    if (next === histIdx.current) return;
    if (histIdx.current === -1) draft.current = query;
    histIdx.current = next;
    change(next === -1 ? draft.current : settings.history[next]);
  };

  const act = (action: 'open' | 'reveal', i = sel) => {
    if (!reply || !rows[i]) return;
    remember();
    api.quickAct(reply.seq, i, action).catch((e) => setNote(String(e).includes('no longer') ? 'That file no longer exists.' : 'Could not open it. Search again.'));
  };
  const openLib = (i: number, action: 'open' | 'reveal') => {
    const it = libItems[i];
    if (!it) return;
    api
      .libraryOpen(it.kind, it.index, action)
      .then(() => api.quickHide())
      .catch((e) => (setNote(String(e).includes('no longer') ? 'That file no longer exists.' : 'Could not open it.'), void api.libraryList().then(setLib)));
  };
  const copyPath = async () => {
    const r = rows[sel];
    if (!r) return;
    remember();
    try {
      await navigator.clipboard.writeText(r.path);
    } catch {
      /* clipboard refused: nothing to do */
    }
    void api.quickHide();
  };

  const onKey = (e: React.KeyboardEvent) => {
    if (e.nativeEvent.isComposing) return; // an input method (for example Sinhala or Chinese) is still composing
    if (e.key === 'Escape') {
      e.preventDefault();
      void api.quickHide();
    } else if (e.altKey && (e.key === 'ArrowDown' || e.key === 'ArrowUp')) {
      e.preventDefault();
      cycleHistory(e.key === 'ArrowUp' ? 1 : -1);
    } else if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      if (shownCount) setSel((s) => (s + (e.key === 'ArrowDown' ? 1 : shownCount - 1)) % shownCount);
    } else if (e.key === 'Tab') {
      e.preventDefault(); // focus stays in the box; Tab completes the filter being typed
      const s = suggest(query, folders)[0];
      if (s) change(applySuggestion(query, s));
    } else if (e.key === 'Enter') {
      e.preventDefault();
      if (e.altKey) (remember(), void api.quickToMain(query));
      else if (!rows.length && libItems.length) openLib(sel, e.ctrlKey ? 'reveal' : 'open');
      else if (e.shiftKey) void copyPath();
      else act(e.ctrlKey ? 'reveal' : 'open');
    }
  };

  return (
    <div className="qwrap">
      <div className="qcard" ref={card}>
        <div className="qinput">
          <Search size={18} />
          <input
            ref={input}
            value={query}
            autoFocus
            spellCheck={false}
            autoComplete="off"
            placeholder="Search files and folders"
            aria-label="Quick search"
            role="combobox"
            aria-expanded={shownCount > 0}
            aria-controls="qlist"
            onChange={(e) => ((histIdx.current = -1), change(e.target.value))}
            onKeyDown={onKey}
          />
          {reply && rows.length > 0 && <span className="qcount">{reply.known.toLocaleString()}{reply.complete ? '' : '+'}</span>}
        </div>

        {(parsed.chips.length > 0 || parsed.bad.length > 0) && (
          <div className="qchips">
            {parsed.chips.map((c) => (
              <button key={c.index} className="tag" title={`${c.title}. Click to remove.`} onClick={() => change(removeToken(query, c.index))}>
                {c.raw}
                <X size={12} />
              </button>
            ))}
            {parsed.bad.map((c) => (
              <button key={c.index} className="tag bad" title={c.why} onClick={() => change(removeToken(query, c.index))}>
                {c.raw}
                <X size={12} />
              </button>
            ))}
          </div>
        )}

        <QueryHints query={query} folders={folders} onChange={change} examples memory={memory} />

        {rows.length > 0 && (
          <ul className="qlist" role="listbox" id="qlist">
            {rows.map((r, i) => (
              <li key={`${reply?.seq}-${i}`} role="option" aria-selected={i === sel} className={'qrow' + (i === sel ? ' on' : '')} onMouseMove={() => i !== sel && setSel(i)} onClick={() => act('open', i)}>
                <KindIcon kind={r.kind} size={20} />
                <div className="qtext">
                  <div className="qname">
                    {highlight(r.name, terms).map((p, k) => (p.hit ? <mark key={k}>{p.t}</mark> : <span key={k}>{p.t}</span>))}
                  </div>
                  <div className="qpath" title={r.path}>
                    {elidePath(r.path.slice(0, Math.max(0, r.path.length - r.name.length - 1)) || r.path, 64)}
                  </div>
                </div>
                <div className="qmeta">
                  {!r.isDir && <span>{formatSize(r.size)}</span>}
                  <span>{formatAgo(r.modified)}</span>
                </div>
              </li>
            ))}
          </ul>
        )}

        {libItems.length > 0 && (
          <ul className="qlist" role="listbox" id="qlist" aria-label="Pinned and recent files">
            {libItems.map((it, i) => (
              <li key={`${it.kind}-${it.path}`} role="option" aria-selected={i === sel} className={'qrow' + (i === sel ? ' on' : '')} onMouseMove={() => i !== sel && setSel(i)} onClick={() => openLib(i, 'open')}>
                {it.kind === 'pinned' ? <Pin size={18} /> : <Clock size={18} />}
                <div className="qtext">
                  <div className="qname">{it.name}</div>
                  <div className="qpath" title={it.path}>
                    {elidePath(it.path.slice(0, Math.max(0, it.path.length - it.name.length - 1)) || it.path, 64)}
                  </div>
                </div>
                <div className="qmeta">
                  <span>{it.kind === 'pinned' ? 'Pinned' : 'Recent'}</span>
                </div>
              </li>
            ))}
          </ul>
        )}

        {!ready && <p className="qnote">Buster is still indexing your files. The quick bar works as soon as that is done.</p>}
        {ready && reply && rows.length === 0 && <p className="qnote">No matches. Try fewer words, or press Alt+Enter to look in the main window.</p>}
        {note && <p className="qnote err">{note}</p>}

        <div className="qfoot" aria-hidden>
          <span><kbd>↵</kbd> open</span>
          <span><kbd>Ctrl</kbd>+<kbd>↵</kbd> show in folder</span>
          <span><kbd>Shift</kbd>+<kbd>↵</kbd> copy path</span>
          <span><kbd>Alt</kbd>+<kbd>↵</kbd> main window</span>
          <span><kbd>Esc</kbd> close</span>
        </div>
      </div>
    </div>
  );
}
