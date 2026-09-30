'use client';
import { Plus, Search, Trash2, X } from 'lucide-react';
import { useEffect, useMemo, useRef, useState } from 'react';
import { api, on, type AppInfo, type ExtStat, type SettingsInfo, type VolumeInfo } from '../lib/api';
import { formatInt, formatSize } from '../lib/format';
import { DEFAULT_ACCENT, useSettings, type CustomType, type Settings } from '../lib/settings';

export const BUILTIN_FILTERS = [
  ['folders', 'Folders'],
  ['photos', 'Photos'],
  ['videos', 'Videos'],
  ['audio', 'Audio'],
  ['pdf', 'PDF'],
  ['word', 'Word'],
  ['excel', 'Excel'],
  ['ppt', 'PowerPoint'],
  ['code', 'Text & code'],
  ['archives', 'Archives'],
  ['apps', 'Apps'],
] as const;

export function Modal({ title, onClose, children, wide }: { title: string; onClose: () => void; children: React.ReactNode; wide?: boolean }) {
  const ref = useRef<HTMLDivElement>(null);
  const close = useRef(onClose);
  close.current = onClose; // parents pass a fresh closure every render; never re-run the effect (it would steal focus)
  useEffect(() => {
    const k = (e: KeyboardEvent) => e.key === 'Escape' && (e.stopPropagation(), close.current());
    window.addEventListener('keydown', k, true);
    if (!ref.current?.contains(document.activeElement)) ref.current?.focus();
    return () => window.removeEventListener('keydown', k, true);
  }, []);
  return (
    <div className="scrim" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className={'modal glass' + (wide ? ' wide' : '')} role="dialog" aria-modal="true" aria-label={title} ref={ref} tabIndex={-1}>
        <div className="mhead">
          <h2>{title}</h2>
          <button className="iconbtn" onClick={onClose} aria-label="Close">
            <X size={16} />
          </button>
        </div>
        <div className="mbody">{children}</div>
      </div>
    </div>
  );
}

const ACCENTS = ['#4f46e5', '#2563eb', '#0891b2', '#059669', '#d97706', '#dc2626', '#c026d3', '#64748b'];

function Seg<T extends string>({ value, options, onChange, label }: { value: T; options: [T, string][]; onChange: (v: T) => void; label: string }) {
  return (
    <div className="seg" role="radiogroup" aria-label={label}>
      {options.map(([v, text]) => (
        <button key={v} role="radio" aria-checked={value === v} className={value === v ? 'on' : ''} onClick={() => onChange(v)}>
          {text}
        </button>
      ))}
    </div>
  );
}

const Row = ({ label, hint, children }: { label: string; hint?: string; children: React.ReactNode }) => (
  <div className="srow">
    <div>
      <div className="slabel">{label}</div>
      {hint && <div className="shint">{hint}</div>}
    </div>
    <div className="sctl">{children}</div>
  </div>
);

function Switch({ on, onChange, label }: { on: boolean; onChange: (v: boolean) => void; label: string }) {
  return <input type="checkbox" className="switch" checked={on} onChange={(e) => onChange(e.target.checked)} aria-label={label} />;
}

export function SettingsDialog({ onClose, onTypes }: { onClose: () => void; onTypes: () => void }) {
  const { settings: s, update, reset } = useSettings();
  const [tab, setTab] = useState<'appearance' | 'view' | 'types' | 'drives' | 'data'>('appearance');
  const [vols, setVols] = useState<VolumeInfo[]>([]);
  useEffect(() => {
    void api.getVolumes().then(setVols);
    const sub = on.volumes(setVols);
    return () => void sub.then((u) => u());
  }, []);
  const [info, setInfo] = useState<SettingsInfo | null>(null);
  useEffect(() => void api.settingsInfo().then(setInfo), []);

  const setType = (id: string, p: Partial<CustomType>) => update((c) => ({ customTypes: c.customTypes.map((t) => (t.id === id ? { ...t, ...p } : t)) }));
  const addType = () => update((c) => ({ customTypes: [...c.customTypes, { id: `c${Date.now().toString(36)}`, name: 'My type', extensions: ['ext'] }] }));

  return (
    <Modal title="Settings" onClose={onClose} wide>
      <div className="tabs" role="tablist">
        {(
          [
            ['appearance', 'Appearance'],
            ['view', 'View'],
            ['types', 'File types'],
            ['drives', 'Drives'],
            ['data', 'Data'],
          ] as const
        ).map(([id, text]) => (
          <button key={id} role="tab" aria-selected={tab === id} className={tab === id ? 'on' : ''} onClick={() => setTab(id)}>
            {text}
          </button>
        ))}
      </div>

      {tab === 'appearance' && (
        <>
          <Row label="Theme" hint="System follows your Windows setting.">
            <Seg label="Theme" value={s.theme} onChange={(theme) => update({ theme })} options={[['system', 'System'], ['light', 'Light'], ['dark', 'Dark']]} />
          </Row>
          <Row label="Accent color">
            <div className="swatches">
              {ACCENTS.map((c) => (
                <button key={c} className={'swatch' + (s.accent === c ? ' on' : '')} style={{ background: c }} onClick={() => update({ accent: c })} aria-label={`Accent ${c}`} />
              ))}
              <input type="color" value={s.accent} onChange={(e) => update({ accent: e.target.value })} aria-label="Custom accent color" />
              {s.accent !== DEFAULT_ACCENT && (
                <button className="link" onClick={() => update({ accent: DEFAULT_ACCENT })}>
                  Default
                </button>
              )}
            </div>
          </Row>
          <Row label="Density" hint="Row height in the details list.">
            <Seg label="Density" value={s.density} onChange={(density) => update({ density })} options={[['compact', 'Compact'], ['comfortable', 'Comfortable'], ['spacious', 'Spacious']]} />
          </Row>
        </>
      )}

      {tab === 'view' && (
        <>
          <Row label="Default view">
            <Seg label="View" value={s.thumb > 40 ? 'grid' : 'list'} onChange={(v) => update({ thumb: v === 'grid' ? 128 : 20 })} options={[['list', 'Details'], ['grid', 'Thumbnails']]} />
          </Row>
          {s.thumb > 40 && (
            <Row label="Thumbnail size" hint={`${s.thumb} px. Ctrl + scroll also changes it.`}>
              <input type="range" min={48} max={320} value={s.thumb} onChange={(e) => update({ thumb: Number(e.target.value) })} aria-label="Thumbnail size" />
            </Row>
          )}
          <Row label="Preview pane" hint="Show a large preview of the selected file.">
            <Switch on={s.showPreview} onChange={(showPreview) => update({ showPreview })} label="Preview pane" />
          </Row>
          <Row label="Columns" hint="Name is always shown.">
            <div className="checks">
              {(['path', 'size', 'modified'] as const).map((c) => (
                <label key={c}>
                  <input type="checkbox" checked={s.columns[c]} onChange={(e) => update({ columns: { ...s.columns, [c]: e.target.checked } })} />
                  {c[0].toUpperCase() + c.slice(1)}
                </label>
              ))}
            </div>
          </Row>
          <Row label="Default sort">
            <select className="select" value={s.sort.key} onChange={(e) => update({ sort: { ...s.sort, key: e.target.value as Settings['sort']['key'] } })} aria-label="Default sort">
              <option value="none">Default (name)</option>
              <option value="name">Name</option>
              <option value="path">Path</option>
              <option value="size">Size</option>
              <option value="modified">Modified</option>
            </select>
            <label className="inline">
              <input type="checkbox" checked={s.sort.desc} disabled={s.sort.key === 'none'} onChange={(e) => update({ sort: { ...s.sort, desc: e.target.checked } })} />
              Descending
            </label>
          </Row>
        </>
      )}

      {tab === 'types' && (
        <>
          <Row label="Built-in filters" hint="Untick the ones you do not want as buttons. Files of every type are always listed.">
            <div className="checks wrap">
              {BUILTIN_FILTERS.map(([id, text]) => (
                <label key={id}>
                  <input
                    type="checkbox"
                    checked={!s.hiddenFilters.includes(id)}
                    onChange={(e) => update({ hiddenFilters: e.target.checked ? s.hiddenFilters.filter((x) => x !== id) : [...s.hiddenFilters, id] })}
                  />
                  {text}
                </label>
              ))}
            </div>
          </Row>
          <div className="shead">
            <div>
              <div className="slabel">Your file types</div>
              <div className="shint">A name and a list of extensions. Each becomes a filter button.</div>
            </div>
            <div className="sbtns">
              <button className="btn small ghost" onClick={onTypes}>
                Browse all file types…
              </button>
              <button className="btn small" onClick={addType}>
                <Plus size={14} /> New type
              </button>
            </div>
          </div>
          {s.customTypes.length === 0 && <p className="shint">No custom types yet. Try “Browse all file types” to pick extensions from your own files.</p>}
          {s.customTypes.map((t) => (
            <div key={t.id} className="trow">
              <input className="tin" value={t.name} maxLength={40} onChange={(e) => setType(t.id, { name: e.target.value })} aria-label="Type name" />
              <input
                className="tin grow"
                defaultValue={t.extensions.join(', ')}
                onBlur={(e) => setType(t.id, { extensions: e.target.value.split(/[\s,;]+/).filter(Boolean) })}
                placeholder="epub, mobi, azw3"
                aria-label="Extensions"
              />
              <button className="iconbtn" onClick={() => update((c) => ({ customTypes: c.customTypes.filter((x) => x.id !== t.id) }))} aria-label={`Delete ${t.name}`}>
                <Trash2 size={15} />
              </button>
            </div>
          ))}
        </>
      )}

      {tab === 'drives' && (
        <>
          <p className="shint">Buster reads fixed NTFS drives from the file table and walks every other drive folder by folder, then watches it for changes. Drives you plug in appear automatically and disappear when removed.</p>
          <div className="vols">
            {vols.length === 0 && <p className="shint">No drives found.</p>}
            {vols.map((v) => {
              const letter = v.letter.replace(':', '');
              const on_ = !s.drives.excluded.includes(letter);
              const kindOff = (v.kind === 'removable' && !s.drives.removable) || (v.kind === 'network' && !s.drives.network);
              return (
                <div key={v.letter} className={'vol' + (v.state === 'off' ? ' off' : '')}>
                  <input
                    type="checkbox"
                    checked={on_}
                    onChange={(e) => update({ drives: { ...s.drives, excluded: e.target.checked ? s.drives.excluded.filter((x) => x !== letter) : [...s.drives.excluded, letter] } })}
                    aria-label={`Index drive ${v.letter}`}
                  />
                  <div className="vname">
                    <b>{v.letter}</b> {v.label || (v.kind === 'network' ? 'Network drive' : 'Local disk')}
                    <span className="shint">
                      {' '}
                      {[v.fs, v.kind === 'fixed' ? '' : v.kind, v.method === 'mft' ? 'file table' : 'folder walk'].filter(Boolean).join(' · ')}
                    </span>
                  </div>
                  <div className={'vstate ' + v.state}>
                    {v.state === 'ready' && `${v.files.toLocaleString()} files`}
                    {v.state === 'scanning' && `Indexing… ${v.files.toLocaleString()}`}
                    {v.state === 'pending' && 'Waiting'}
                    {v.state === 'error' && (v.message || 'Error')}
                    {v.state === 'off' && (on_ && kindOff ? `${v.kind === 'network' ? 'Network' : 'Removable'} drives are off` : 'Not indexed')}
                  </div>
                </div>
              );
            })}
          </div>
          <Row label="Removable drives" hint="USB sticks, SD cards, external disks.">
            <Switch on={s.drives.removable} onChange={(removable) => update({ drives: { ...s.drives, removable } })} label="Index removable drives" />
          </Row>
          <Row label="Network drives" hint="Mapped drives such as Z:. Indexing can be slow and is limited by the connection.">
            <Switch on={s.drives.network} onChange={(network) => update({ drives: { ...s.drives, network } })} label="Index network drives" />
          </Row>
        </>
      )}

      {tab === 'data' && (
        <>
          <Row label="Settings file" hint={info?.portable ? 'Portable mode: stored next to Buster.exe.' : 'Plain JSON you can edit or back up. Create a file named portable.flag next to Buster.exe to keep settings there instead.'}>
            <code className="path">{info?.path ?? '…'}</code>
            <button className="btn small ghost" onClick={() => api.openSettingsFolder()}>
              Open folder
            </button>
          </Row>
          <Row label="Index" hint="Rebuild the file index from scratch. Normally not needed; Buster updates itself live.">
            <button className="btn small ghost" onClick={() => api.reindex().then(onClose)}>
              Re-index now
            </button>
          </Row>
          <Row label="Reset" hint="Restores appearance and view options. Your file types are kept.">
            <button className="btn small ghost" onClick={reset}>
              Reset to defaults
            </button>
          </Row>
        </>
      )}
    </Modal>
  );
}

export function FileTypesDialog({ onClose, onShow }: { onClose: () => void; onShow: (ext: string) => void }) {
  const { update } = useSettings();
  const [stats, setStats] = useState<ExtStat[] | null>(null);
  const [q, setQ] = useState('');
  const [by, setBy] = useState<'count' | 'bytes' | 'ext'>('count');
  const [picked, setPicked] = useState<string[]>([]);
  const [name, setName] = useState('');
  useEffect(() => void api.extensionStats().then(setStats), []);

  const rows = useMemo(() => {
    const f = (stats ?? []).filter((r) => r.ext.includes(q.trim().toLowerCase().replace(/^\./, '')));
    return [...f].sort((a, b) => (by === 'ext' ? a.ext.localeCompare(b.ext) : b[by] - a[by]));
  }, [stats, q, by]);
  const totals = useMemo(() => (stats ?? []).reduce((t, r) => ({ files: t.files + r.count, bytes: t.bytes + r.bytes }), { files: 0, bytes: 0 }), [stats]);

  const create = () => {
    if (!name.trim() || picked.length === 0) return;
    update((c) => ({ customTypes: [...c.customTypes, { id: `c${Date.now().toString(36)}`, name: name.trim(), extensions: picked }] }));
    onClose();
  };

  return (
    <Modal title="File types" onClose={onClose} wide>
      {!stats ? (
        <p className="shint">Reading your index…</p>
      ) : (
        <>
          <p className="shint">
            {formatInt(stats.length)} different types · {formatInt(totals.files)} files · {formatSize(totals.bytes)}. Tick several extensions to group them into your own type.
          </p>
          <div className="tsearch">
            <Search size={15} />
            <input placeholder="Filter extensions" value={q} onChange={(e) => setQ(e.target.value)} aria-label="Filter extensions" autoFocus />
          </div>
          <div className="ttable">
            <div className="thead">
              <span />
              <button onClick={() => setBy('ext')}>Type{by === 'ext' ? ' ▾' : ''}</button>
              <button className="num" onClick={() => setBy('count')}>
                Files{by === 'count' ? ' ▾' : ''}
              </button>
              <button className="num" onClick={() => setBy('bytes')}>
                Total size{by === 'bytes' ? ' ▾' : ''}
              </button>
              <span />
            </div>
            <div className="tbody">
              {rows.slice(0, 600).map((r) => (
                <div key={r.ext} className="tr">
                  <input
                    type="checkbox"
                    checked={picked.includes(r.ext)}
                    disabled={!r.ext}
                    onChange={(e) => setPicked((p) => (e.target.checked ? [...p, r.ext] : p.filter((x) => x !== r.ext)))}
                    aria-label={`Select ${r.ext || 'no extension'}`}
                  />
                  <span>{r.ext ? `.${r.ext}` : '(no extension)'}</span>
                  <span className="num">{formatInt(r.count)}</span>
                  <span className="num">{formatSize(r.bytes)}</span>
                  <button className="link" disabled={!r.ext} onClick={() => (onShow(r.ext), onClose())}>
                    Show
                  </button>
                </div>
              ))}
              {rows.length > 600 && <p className="shint">Showing the first 600 of {formatInt(rows.length)}. Use the filter to narrow down.</p>}
            </div>
          </div>
          <div className="tfoot">
            <input className="tin" placeholder="Name for a new type" value={name} maxLength={40} onChange={(e) => setName(e.target.value)} aria-label="New type name" />
            <button className="btn small" disabled={!name.trim() || picked.length === 0} onClick={create}>
              Create type from {picked.length} selected
            </button>
          </div>
        </>
      )}
    </Modal>
  );
}

export function AboutDialog({ onClose }: { onClose: () => void }) {
  const [info, setInfo] = useState<AppInfo | null>(null);
  useEffect(() => void api.appInfo().then(setInfo), []);
  return (
    <Modal title="About Buster" onClose={onClose}>
      <div className="about">
        {/* eslint-disable-next-line @next/next/no-img-element */}
        <img src="/buster-mark.svg" alt="" width={64} height={64} />
        <h3>Buster {info?.version}</h3>
        <p>Instant file search for Windows. Reads the NTFS master file table directly and stays current from the change journal.</p>
        <p className="shint">MIT License · © 2026 KaZuN00B · Runs entirely on your computer.</p>
        <div className="sbtns">
          <button className="btn small ghost" onClick={() => api.openLink('docs')}>
            Documentation
          </button>
          <button className="btn small ghost" onClick={() => api.openLink('issue')}>
            Report an issue
          </button>
          <button className="btn small ghost" onClick={() => api.openLink('releases')}>
            Check for updates
          </button>
        </div>
      </div>
    </Modal>
  );
}

const SHORTCUTS: [string, string][] = [
  ['Type in the search box', 'Search as you type'],
  ['Enter', 'Open the selected file (first result if none)'],
  ['Ctrl + Enter', 'Show in Explorer'],
  ['Ctrl + Shift + C', 'Copy the path'],
  ['Arrow keys', 'Move the selection'],
  ['Esc', 'Clear the search'],
  ['Ctrl + F', 'Focus the search box'],
  ['Ctrl + mouse wheel', 'Resize thumbnails (Explorer style)'],
  ['Ctrl + + / Ctrl + - / Ctrl + 0', 'Larger / smaller / reset thumbnails'],
  ['Ctrl + P', 'Preview pane'],
  ['Ctrl + T', 'File types'],
  ['Ctrl + ,', 'Settings'],
  ['Ctrl + Shift + R', 'Re-index now'],
];

export function ShortcutsDialog({ onClose }: { onClose: () => void }) {
  return (
    <Modal title="Keyboard shortcuts" onClose={onClose}>
      <table className="keys">
        <tbody>
          {SHORTCUTS.map(([k, d]) => (
            <tr key={k}>
              <td>
                <kbd>{k}</kbd>
              </td>
              <td>{d}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </Modal>
  );
}
