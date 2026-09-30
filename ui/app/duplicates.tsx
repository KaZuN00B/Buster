'use client';
import { useVirtualizer } from '@tanstack/react-virtual';
import { ArrowLeft, BadgeCheck, CircleAlert, FolderOpen, Loader2, Trash2 } from 'lucide-react';
import { useCallback, useMemo, useRef, useState } from 'react';
import { api, type DupReply, type TrashReply, type VerifyReply } from '../lib/api';
import { formatDate, formatInt, formatSize } from '../lib/format';
import { Modal } from './dialogs';

const MIN_SIZES: [string, string, number][] = [
  ['any', 'Any size', 1],
  ['1k', '1 KB or more', 1_024],
  ['100k', '100 KB or more', 102_400],
  ['1m', '1 MB or more', 1_048_576],
  ['10m', '10 MB or more', 10_485_760],
];

type Line = { t: 'g'; g: number } | { t: 'f'; g: number; f: number };

export function DuplicatesView({ onClose }: { onClose: () => void }) {
  const [bySize, setBySize] = useState(true);
  const [minId, setMinId] = useState('any');
  const [includeAll, setIncludeAll] = useState(false);
  const [data, setData] = useState<DupReply | null>(null);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState('');
  const [checked, setChecked] = useState<Set<string>>(new Set());
  const [removed, setRemoved] = useState<Set<string>>(new Set());
  const [verify, setVerify] = useState<Map<number, VerifyReply | 'busy'>>(new Map());
  const [confirm, setConfirm] = useState<{ items: { group: number; file: number }[]; bytes: number } | null>(null);
  const [outcome, setOutcome] = useState<TrashReply | null>(null);
  const scroller = useRef<HTMLDivElement>(null);

  const scan = async () => {
    setBusy(true);
    setErr('');
    setOutcome(null);
    try {
      const r = await api.findDuplicates(bySize, MIN_SIZES.find((m) => m[0] === minId)![2], includeAll);
      setData(r);
      setChecked(new Set());
      setRemoved(new Set());
      setVerify(new Map());
    } catch (e) {
      setErr(String(e));
    } finally {
      setBusy(false);
    }
  };

  const lines: Line[] = useMemo(() => {
    const out: Line[] = [];
    data?.groups.forEach((g, gi) => {
      out.push({ t: 'g', g: gi });
      g.files.forEach((_, fi) => out.push({ t: 'f', g: gi, f: fi }));
    });
    return out;
  }, [data]);

  const v = useVirtualizer({ count: lines.length, getScrollElement: () => scroller.current, estimateSize: () => 36, overscan: 12 });
  const key = (g: number, f: number) => `${g}:${f}`;

  /** A group must always keep at least one live copy. */
  const liveOthers = useCallback(
    (g: number, f: number) => (data?.groups[g].files ?? []).filter((_, i) => i !== f && !removed.has(key(g, i)) && !checked.has(key(g, i))).length,
    [data, removed, checked],
  );

  const toggle = (g: number, f: number) =>
    setChecked((c) => {
      const n = new Set(c);
      if (n.has(key(g, f))) n.delete(key(g, f));
      else if (liveOthers(g, f) > 0) n.add(key(g, f));
      return n;
    });

  const selectOlder = (only?: number) =>
    setChecked((c) => {
      const n = new Set(only === undefined ? [] : c);
      data?.groups.forEach((g, gi) => {
        if (only !== undefined && gi !== only) return;
        g.files.forEach((_, fi) => fi > 0 && !removed.has(key(gi, fi)) && n.add(key(gi, fi)));
      });
      return n;
    });

  const selection = useMemo(() => {
    const items: { group: number; file: number }[] = [];
    let bytes = 0;
    for (const k of checked) {
      const [g, f] = k.split(':').map(Number);
      if (removed.has(k) || !data?.groups[g]?.files[f]) continue;
      items.push({ group: g, file: f });
      bytes += data.groups[g].files[f].size;
    }
    return { items, bytes };
  }, [checked, removed, data]);

  const runVerify = async (g: number) => {
    if (!data) return;
    setVerify((m) => new Map(m).set(g, 'busy'));
    try {
      const r = await api.verifyDuplicates(data.seq, g);
      setVerify((m) => new Map(m).set(g, r));
    } catch (e) {
      setVerify((m) => (m.delete(g), new Map(m)));
      setErr(String(e));
    }
  };

  const doTrash = async () => {
    if (!data || !confirm) return;
    const items = confirm.items;
    setConfirm(null);
    setBusy(true);
    try {
      const r = await api.trashDuplicates(data.seq, items);
      const failed = new Set(r.failed.map((f) => key(f.group, f.file)));
      setRemoved((cur) => new Set([...cur, ...items.map((i) => key(i.group, i.file)).filter((k) => !failed.has(k))]));
      setChecked((cur) => new Set([...cur].filter((k) => failed.has(k))));
      setOutcome(r);
    } catch (e) {
      setErr(String(e));
    } finally {
      setBusy(false);
    }
  };

  const reclaimable = data ? data.groups.reduce((t, g, gi) => t + g.files.reduce((a, f, fi) => a + (fi > 0 && !removed.has(key(gi, fi)) ? f.size : 0), 0), 0) : 0;

  return (
    <div className="dups">
      <div className="dtop glass">
        <button className="btn small ghost" onClick={onClose}>
          <ArrowLeft size={14} /> Back to files
        </button>
        <h2>Duplicate files</h2>
        <div className="dctl">
          <select className="select" value={bySize ? 'size' : 'name'} onChange={(e) => setBySize(e.target.value === 'size')} aria-label="Match by">
            <option value="size">Same name and size (copies)</option>
            <option value="name">Same name only (versions)</option>
          </select>
          <select className="select" value={minId} onChange={(e) => setMinId(e.target.value)} aria-label="Minimum size">
            {MIN_SIZES.map(([id, text]) => (
              <option key={id} value={id}>
                {text}
              </option>
            ))}
          </select>
          <label className="inline" title="Also look inside Windows, Program Files, AppData, node_modules, .git and similar folders">
            <input type="checkbox" checked={includeAll} onChange={(e) => setIncludeAll(e.target.checked)} />
            Include system and developer folders
          </label>
          <button className="btn small" onClick={scan} disabled={busy}>
            {busy && !confirm ? <Loader2 size={14} className="spin" /> : null} {data ? 'Scan again' : 'Find duplicates'}
          </button>
        </div>
      </div>

      {err && <div className="banner err">{err}</div>}
      {outcome && (
        <div className="banner">
          Moved {outcome.trashed} file{outcome.trashed === 1 ? '' : 's'} to the Recycle Bin ({formatSize(outcome.freed)}). You can restore them from there.
          {outcome.failed.length > 0 && <span className="err"> {outcome.failed.length} could not be removed: {outcome.failed[0].error}</span>}
        </div>
      )}

      <div className="dbody">
        {!data ? (
          <div className="empty">
            <div>
              <h2>{busy ? 'Looking for duplicates…' : 'Find copies of the same file'}</h2>
              <p>
                Buster compares file names and sizes from its index, so nothing is read from disk and it takes a moment. The newest copy of every file is
                marked, and you choose which older copies to move to the Recycle Bin. Nothing is deleted without your confirmation, and one copy always stays.
              </p>
            </div>
          </div>
        ) : data.groups.length === 0 ? (
          <div className="empty">
            <div>
              <h2>No duplicates found</h2>
              <p>Try “Same name only”, a smaller minimum size, or include system and developer folders.</p>
            </div>
          </div>
        ) : (
          <>
            <div className="dsum">
              <span>
                <b>{formatInt(data.totalGroups)}</b> groups · <b>{formatInt(data.totalFiles)}</b> files · <b>{formatSize(reclaimable)}</b> reclaimable
                {data.totalGroups > data.groups.length && ` (showing the ${data.groups.length} largest groups)`} · {data.elapsedMs.toFixed(0)} ms
              </span>
              <span className="spacer" />
              <button className="btn small ghost" onClick={() => selectOlder()}>
                Select all older copies
              </button>
              <button className="btn small ghost" onClick={() => setChecked(new Set())} disabled={checked.size === 0}>
                Clear selection
              </button>
              <button className="btn small danger" disabled={selection.items.length === 0 || busy} onClick={() => setConfirm({ items: selection.items, bytes: selection.bytes })}>
                <Trash2 size={14} /> Move {selection.items.length} to Recycle Bin ({formatSize(selection.bytes)})
              </button>
            </div>
            <div className="dlist" ref={scroller}>
              <div style={{ height: v.getTotalSize(), position: 'relative' }}>
                {v.getVirtualItems().map((it) => {
                  const ln = lines[it.index];
                  const g = data.groups[ln.g];
                  const style = { transform: `translateY(${it.start}px)` };
                  if (ln.t === 'g') {
                    const vr = verify.get(ln.g);
                    return (
                      <div key={it.key} className="dgroup" style={style}>
                        <span className="dname" title={g.name}>
                          {g.name}
                        </span>
                        <span className="dmeta">
                          {g.files.length} copies · {formatSize(g.wasted)} reclaimable
                        </span>
                        <span className="spacer" />
                        {vr === 'busy' ? (
                          <span className="dmeta">
                            <Loader2 size={13} className="spin" /> reading files…
                          </span>
                        ) : vr ? (
                          vr.identical ? (
                            <span className="badge ok" title={vr.hashes.find(Boolean) ?? ''}>
                              <BadgeCheck size={13} /> Identical contents
                            </span>
                          ) : (
                            <span className="badge warn">
                              <CircleAlert size={13} /> Contents differ
                            </span>
                          )
                        ) : (
                          <button className="link" onClick={() => runVerify(ln.g)} title="Read every copy and compare SHA-256 hashes">
                            Verify contents
                          </button>
                        )}
                        <button className="link" onClick={() => selectOlder(ln.g)}>
                          Keep newest only
                        </button>
                      </div>
                    );
                  }
                  const f = g.files[ln.f];
                  const k = key(ln.g, ln.f);
                  const gone = removed.has(k);
                  const lastOne = !checked.has(k) && liveOthers(ln.g, ln.f) === 0;
                  return (
                    <div key={it.key} className={'dfile' + (gone ? ' gone' : '') + (checked.has(k) ? ' picked' : '')} style={style}>
                      <input
                        type="checkbox"
                        checked={checked.has(k)}
                        disabled={gone || lastOne}
                        title={lastOne ? 'Keep at least one copy' : undefined}
                        onChange={() => toggle(ln.g, ln.f)}
                        aria-label={`Select ${f.path}`}
                      />
                      <span className="dpath" title={f.path}>
                        {f.path}
                      </span>
                      <span className="num">{formatSize(f.size)}</span>
                      <span className="dmod">{formatDate(f.modified)}</span>
                      {gone ? <span className="badge">In Recycle Bin</span> : f.newest ? <span className="badge ok">Newest</span> : <span className="badge">Older</span>}
                      {!gone && (
                        <span className="dact">
                          <button className="iconbtn" title="Show in Explorer" onClick={() => api.dupReveal(data.seq, ln.g, ln.f).catch((e) => setErr(String(e)))}>
                            <FolderOpen size={15} />
                          </button>
                        </span>
                      )}
                    </div>
                  );
                })}
              </div>
            </div>
          </>
        )}
      </div>

      {confirm && (
        <Modal title="Move files to the Recycle Bin?" onClose={() => setConfirm(null)}>
          <p>
            <b>{confirm.items.length}</b> file{confirm.items.length === 1 ? '' : 's'} ({formatSize(confirm.bytes)}) will be moved to the Recycle Bin. One copy of every file stays where it is, and you can restore anything from the Recycle Bin.
          </p>
          {!bySize && <p className="err">These files only share a name; their sizes differ, so they may not be identical. Check the newest copy is the one you want to keep.</p>}
          <ul className="dconf">
            {confirm.items.slice(0, 6).map((i) => (
              <li key={key(i.group, i.file)}>{data?.groups[i.group].files[i.file].path}</li>
            ))}
            {confirm.items.length > 6 && <li>…and {confirm.items.length - 6} more</li>}
          </ul>
          <div className="sbtns end">
            <button className="btn small ghost" onClick={() => setConfirm(null)}>
              Cancel
            </button>
            <button className="btn small danger" onClick={doTrash}>
              <Trash2 size={14} /> Move to Recycle Bin
            </button>
          </div>
        </Modal>
      )}
    </div>
  );
}
