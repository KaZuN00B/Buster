'use client';
// Result views: details list and thumbnail grid. Both are virtualized and fetch pages on demand. No animation in here.
import { useVirtualizer } from '@tanstack/react-virtual';
import {
  AppWindow, ArrowDown, ArrowUp, Copy, File as FileIcon, FileArchive, FileAudio, FileCode, FileImage, FileSpreadsheet, FileText, FileVideo,
  Folder, FolderOpen, Presentation,
} from 'lucide-react';
import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { KIND, PAGE, thumbUrl, type Row, type SortKey } from '../lib/api';
import { formatDate, formatSize, highlight } from '../lib/format';

const ICONS: Record<number, typeof FileIcon> = {
  [KIND.folder]: Folder,
  [KIND.image]: FileImage,
  [KIND.video]: FileVideo,
  [KIND.audio]: FileAudio,
  [KIND.pdf]: FileText,
  [KIND.word]: FileText,
  [KIND.excel]: FileSpreadsheet,
  [KIND.powerpoint]: Presentation,
  [KIND.text]: FileCode,
  [KIND.archive]: FileArchive,
  [KIND.app]: AppWindow,
};

export function KindIcon({ kind, size }: { kind: number; size: number }) {
  const I = ICONS[kind] ?? FileIcon;
  return <I size={size} className={kind === KIND.folder ? 'dir' : undefined} strokeWidth={1.6} />;
}

export type ViewProps = {
  count: number;
  seq: number;
  rowAt: (i: number) => Row | undefined;
  ensure: (start: number, end: number) => void;
  sel: number;
  /** Rows chosen with Ctrl or Shift click (always includes `sel`). */
  picked: ReadonlySet<number>;
  onSelect: (i: number, mods: { ctrl: boolean; shift: boolean }) => void;
  onMenu: (i: number, x: number, y: number) => void;
  onOpen: (i: number) => void;
  onReveal: (i: number) => void;
  onCopy: (i: number) => void;
  /** The mouse was dragged from this row: start dragging the chosen files out of the window. */
  onDrag: (i: number) => void;
  /** Lets the parent scroll the selection into view for keyboard navigation. */
  bindScroll: (fn: (i: number) => void, cols: number) => void;
};

function Thumb({ seq, index, px, kind }: { seq: number; index: number; px: number; kind: number }) {
  const [failed, setFailed] = useState(false);
  useEffect(() => setFailed(false), [seq, index]);
  if (failed) return <KindIcon kind={kind} size={Math.max(16, Math.round(px * 0.45))} />;
  return <img src={thumbUrl(seq, index, px)} alt="" width={px} height={px} draggable={false} decoding="async" onError={() => setFailed(true)} />;
}

function Actions({ i, onReveal, onCopy }: { i: number; onReveal: (i: number) => void; onCopy: (i: number) => void }) {
  return (
    <div className="actions">
      <button className="iconbtn" title="Show in Explorer (Ctrl+Enter)" onClick={(e) => (e.stopPropagation(), onReveal(i))}>
        <FolderOpen size={15} />
      </button>
      <button className="iconbtn" title="Copy path" onClick={(e) => (e.stopPropagation(), onCopy(i))}>
        <Copy size={15} />
      </button>
    </div>
  );
}

export function ListView(
  p: ViewProps & { sort: SortKey; desc: boolean; onSort: (k: Exclude<SortKey, 'none'>) => void; smallIcons: number; rowH: number; columns: { path: boolean; size: boolean; modified: boolean }; /** the `content:` texts, marked in each hit's line */ hits?: string[] },
) {
  const ref = useRef<HTMLDivElement>(null);
  const v = useVirtualizer({ count: p.count, getScrollElement: () => ref.current, estimateSize: () => p.rowH, overscan: 10 });
  useEffect(() => v.measure(), [p.rowH]); // eslint-disable-line react-hooks/exhaustive-deps
  const items = v.getVirtualItems();
  const first = items[0]?.index ?? 0;
  const last = items[items.length - 1]?.index ?? 0;
  useEffect(() => p.ensure(first, last), [first, last, p.count]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => p.bindScroll((i) => v.scrollToIndex(i), 1), [v]); // eslint-disable-line react-hooks/exhaustive-deps
  const Arrow = p.desc ? ArrowDown : ArrowUp;
  const head = (k: Exclude<SortKey, 'none'>, label: string, cls = '') => (
    <button className={cls} onClick={() => p.onSort(k)} aria-label={`Sort by ${label}`}>
      {label}
      {p.sort === k && <Arrow size={12} />}
    </button>
  );
  return (
    <>
      <div className="cols">
        {head('name', 'Name')}
        {p.columns.path && head('path', 'Path')}
        {p.columns.size && head('size', 'Size', 'num')}
        {p.columns.modified && head('modified', 'Modified')}
      </div>
      <div className="scroller" ref={ref} role="listbox" aria-label="Results">
        <div style={{ height: v.getTotalSize(), position: 'relative' }}>
          {items.map((it) => {
            const r = p.rowAt(it.index);
            return (
              <div
                key={it.key}
                className={'row' + (p.picked.has(it.index) ? ' selected' : '')}
                style={{ transform: `translateY(${it.start}px)` }}
                role="option"
                aria-selected={p.picked.has(it.index)}
                onClick={(e) => p.onSelect(it.index, { ctrl: e.ctrlKey || e.metaKey, shift: e.shiftKey })}
                onContextMenu={(e) => (e.preventDefault(), p.onMenu(it.index, e.clientX, e.clientY))}
                onDoubleClick={() => p.onOpen(it.index)}
                draggable={!!r}
                onDragStart={(e) => (e.preventDefault(), p.onDrag(it.index))}
              >
                {r ? (
                  <>
                    <div className="name">
                      <KindIcon kind={r.kind} size={p.smallIcons} />
                      <span title={r.name}>{r.name}</span>
                      {r.snippet && (
                        <span className="snip" title={`${r.snippetLine ? `Line ${r.snippetLine}` : ''}${r.matchCount && r.matchCount > 1 ? ` · ${r.matchCount} matches in the file` : ''}${r.snippetLine ? '\n' : ''}${r.snippet}`}>
                          {highlight(r.snippet, p.hits ?? []).map((h, k) => (h.hit ? <mark key={k}>{h.t}</mark> : h.t))}
                        </span>
                      )}
                    </div>
                    {p.columns.path && (
                      <div className="path" title={r.path}>
                        {r.path}
                      </div>
                    )}
                    {p.columns.size && <div className="num">{r.isDir ? '' : formatSize(r.size)}</div>}
                    {p.columns.modified && <div className="path">{formatDate(r.modified)}</div>}
                    <Actions i={it.index} onReveal={p.onReveal} onCopy={p.onCopy} />
                  </>
                ) : (
                  <div className="name">
                    <div className="skeleton" />
                  </div>
                )}
              </div>
            );
          })}
        </div>
      </div>
    </>
  );
}

const GAP = 6;
const TILE_PAD = 8;
const LABEL_H = 40;

export function GridView(p: ViewProps & { thumb: number }) {
  const ref = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(800);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setWidth(el.clientWidth));
    ro.observe(el);
    setWidth(el.clientWidth);
    return () => ro.disconnect();
  }, []);

  const tile = p.thumb + TILE_PAD * 2;
  const cols = Math.max(1, Math.floor((width - 16 + GAP) / (tile + GAP)));
  const rowH = tile + LABEL_H + GAP;
  const rows = Math.ceil(p.count / cols);
  const v = useVirtualizer({ count: rows, getScrollElement: () => ref.current, estimateSize: () => rowH, overscan: 3 });
  const items = v.getVirtualItems();

  // keep the same items on screen when Ctrl+scroll changes tile size or the window changes column count
  const anchor = useRef(0);
  const prevCols = useRef(cols);
  useEffect(() => {
    if (items.length) anchor.current = items[0].index * prevCols.current;
  }, [items]);
  useEffect(() => {
    v.measure();
    v.scrollToIndex(Math.floor(anchor.current / cols), { align: 'start' });
    prevCols.current = cols;
  }, [rowH, cols]); // eslint-disable-line react-hooks/exhaustive-deps

  const firstIdx = (items[0]?.index ?? 0) * cols;
  const lastIdx = ((items[items.length - 1]?.index ?? 0) + 1) * cols - 1;
  useEffect(() => p.ensure(firstIdx, Math.min(lastIdx, p.count - 1)), [firstIdx, lastIdx, p.count]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => p.bindScroll((i) => v.scrollToIndex(Math.floor(i / cols)), cols), [v, cols]); // eslint-disable-line react-hooks/exhaustive-deps

  return (
    <div className="scroller" ref={ref} role="listbox" aria-label="Results" style={{ paddingInline: 8 }}>
      <div style={{ height: v.getTotalSize(), position: 'relative' }}>
        {items.map((row) => (
          <div key={row.key} className="gridrow" style={{ transform: `translateY(${row.start}px)`, height: rowH, gridTemplateColumns: `repeat(${cols}, ${tile}px)`, gap: GAP }}>
            {Array.from({ length: cols }, (_, c) => {
              const i = row.index * cols + c;
              if (i >= p.count) return null;
              const r = p.rowAt(i);
              return (
                <div
                  key={i}
                  className={'tile' + (p.picked.has(i) ? ' selected' : '')}
                  style={{ width: tile, height: rowH - GAP }}
                  role="option"
                  aria-selected={p.picked.has(i)}
                  title={r?.path}
                  onClick={(e) => p.onSelect(i, { ctrl: e.ctrlKey || e.metaKey, shift: e.shiftKey })}
                  onContextMenu={(e) => (e.preventDefault(), p.onMenu(i, e.clientX, e.clientY))}
                  onDoubleClick={() => p.onOpen(i)}
                  draggable={!!r}
                  onDragStart={(e) => (e.preventDefault(), p.onDrag(i))}
                >
                  <div className="thumb" style={{ width: p.thumb, height: p.thumb }}>
                    {r ? <Thumb seq={p.seq} index={i} px={p.thumb} kind={r.kind} /> : null}
                  </div>
                  <div className="label">{r?.name ?? ''}</div>
                  {r && <Actions i={i} onReveal={p.onReveal} onCopy={p.onCopy} />}
                </div>
              );
            })}
          </div>
        ))}
      </div>
    </div>
  );
}

export const pageOf = (i: number) => Math.floor(i / PAGE);
